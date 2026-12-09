//! AST → `Unit` lowering.
//!
//! The compiler emits the new contract directly: frame-relative slots, inline
//! literals, static string/constant tables and entries keyed by hash. What the
//! old compiler emitted as `CallHost { name }` is now `Call { hash }`, and what
//! it emitted as `ObjectCreate` + `ObjectSet` is now a single `Kind::Object`
//! over a pre-interned key set.
//!
//! Every `Program` is a function taking no arguments; its `locals` object lives
//! in slot 0 for the whole program, which is what `into:` writes back into.

use hola_bytecode::const_value::ConstValue;
use hola_bytecode::inst::{Address, Inst, InstArithmeticOp, InstOp, InstValue, Kind, Output};
use hola_bytecode::unit::{Call, Unit, UnitFn};
use hola_core::Hash;
use hola_parser::ast::{
    AstRoot, BinaryOperator, Expr, ExprKind, LiteralKind, LogicalOperator, NumberValue, ObjectNode,
    Properties, PropertyValue, PropertyValueKind, UnaryOperator,
};

use crate::{CompileError, CompiledFile, CompiledProgram, FunctionRegistry};

/// The slot holding the `locals` object for the whole program.
const LOCALS_SLOT: usize = 0;

/// Compile all top-level `Program` objects, without checking call sites.
pub fn compile(root: &AstRoot) -> Result<CompiledFile, CompileError> {
    compile_with(root, &FunctionRegistry::unchecked())
}

/// Compile all top-level `Program` objects, checking every call site.
pub fn compile_with(
    root: &AstRoot,
    registry: &FunctionRegistry,
) -> Result<CompiledFile, CompileError> {
    let programs: Vec<&ObjectNode> = root
        .objects
        .iter()
        .filter(|object| object.name == "Program")
        .collect();

    if programs.is_empty() {
        return Err(CompileError::new(
            "no Program entry found; use `highorder serve` for Page-based apps",
        ));
    }

    let mut warnings = Vec::new();

    if programs.len() == 1 {
        if program_name(programs[0])?.is_none() {
            warnings.push(
                "Program has no name; it can be run directly but cannot be selected with --program"
                    .to_owned(),
            );
        }
    } else {
        let mut seen = std::collections::HashSet::with_capacity(programs.len());

        for (index, program) in programs.iter().enumerate() {
            let Some(name) = program_name(program)? else {
                return Err(CompileError::new(format!(
                    "multiple Programs require names; Program #{} has no name",
                    index + 1
                )));
            };

            if !seen.insert(name) {
                return Err(CompileError::new(format!(
                    "duplicate Program name `{name}`"
                )));
            }
        }
    }

    let mut compiled = Vec::with_capacity(programs.len());

    for program in programs {
        let name = program_name(program)?.map(ToOwned::to_owned);
        let unit = Compiler::new(name.as_deref(), registry).compile_program(program)?;
        compiled.push(CompiledProgram { name, unit });
    }

    Ok(CompiledFile {
        programs: compiled,
        warnings,
    })
}

fn program_name(program: &ObjectNode) -> Result<Option<&str>, CompileError> {
    let Some(value) = program.properties.get("name") else {
        return Ok(None);
    };

    match &value.kind {
        PropertyValueKind::Literal(LiteralKind::String(name)) => Ok(Some(name.as_str())),
        _ => Err(CompileError::new("Program.name must be a string literal")
            .at(value.span, program.name_span_or_whole())),
    }
}

struct Compiler<'r> {
    unit: Unit,
    /// What a call site is allowed to name.
    registry: &'r FunctionRegistry,
    next_slot: usize,
    /// The entry name the unit is compiled under (`Program.name` or `main`).
    name: String,
    /// The object-tree path currently being compiled, e.g.
    /// `["Program", "home", "ConsoleOut", "text"]`.
    ///
    /// This is what a *runtime* error reports for the instruction it happened
    /// at: the tree now carries spans, but a `Unit` does not, so the path is
    /// still the only thing the machine can say. Compile-time problems use the
    /// spans (`CompileError::render`).
    path: Vec<String>,
    /// Jumps whose target is a label not placed yet.
    pending_jumps: Vec<(usize, u32)>,
    /// Placed labels.
    labels: Vec<(u32, usize)>,
    next_label: u32,
}

impl<'r> Compiler<'r> {
    fn new(name: Option<&str>, registry: &'r FunctionRegistry) -> Self {
        let mut path = vec!["Program".to_owned()];

        if let Some(name) = name {
            path.push(name.to_owned());
        }

        Self {
            unit: Unit::new(),
            registry,
            next_slot: 1,
            name: name.unwrap_or("main").to_owned(),
            path,
            pending_jumps: Vec::new(),
            labels: Vec::new(),
            next_label: 0,
        }
    }

    /// Push a path component for as long as the closure runs.
    fn with_path<T>(&mut self, component: impl Into<String>, f: impl FnOnce(&mut Self) -> T) -> T {
        self.path.push(component.into());
        let result = f(self);
        self.path.pop();
        result
    }

    fn compile_program(mut self, program: &ObjectNode) -> Result<Unit, CompileError> {
        let hash = Hash::type_hash([self.name.as_str()]);

        self.unit.insert_function(
            hash,
            UnitFn::Offset {
                offset: 0,
                call: Call::Immediate,
                args: 0,
                captures: None,
            },
        );
        self.unit.insert_entry(hash, hash);
        self.unit.set_name(hash, self.name.clone());

        // The frame size is only known once the body is compiled, so the
        // prologue is emitted first and patched afterwards.
        let prologue = self.emit(Kind::Allocate { size: 0 });

        // `locals` is an object in slot 0 for the whole program.
        match program.properties.get("locals") {
            Some(value) => match &value.kind {
                PropertyValueKind::Object(locals) => {
                    self.compile_object(&locals.properties, LOCALS_SLOT)?;
                }
                _ => {
                    return Err(CompileError::new("Program.locals must be an object")
                        .at(value.span, value.span))
                }
            },
            None => self.compile_object(&Properties::new(), LOCALS_SLOT)?,
        }

        for child in &program.children {
            self.compile_command(child)?;
        }

        self.emit(Kind::ReturnUnit);

        let size = self.next_slot;
        self.unit
            .replace_instruction(prologue, Inst::new(Kind::Allocate { size }));

        self.patch_jumps();

        Ok(self.unit)
    }

    fn compile_command(&mut self, node: &ObjectNode) -> Result<(), CompileError> {
        let name = node.name.clone();
        self.with_path(name, |compiler| compiler.compile_command_inner(node))
    }

    fn compile_command_inner(&mut self, node: &ObjectNode) -> Result<(), CompileError> {
        // A tombstone for a construct which was removed: a file written before
        // that deserves a pointed message rather than the generic one below.
        // It can go once no such file is expected to exist.
        if node.name == "DataProcess" {
            return Err(CompileError::new(
                "`DataProcess` was removed: commands already run in document order, so write them as siblings",
            )
            .at(node.name_span_or_whole(), node.span));
        }

        // A command is one call with one argument object. Its children used to
        // be skipped in silence, which is how a nested command block vanished;
        // until nested execution exists (events, `Action` steps) say so instead.
        if let Some(child) = node.children.first() {
            return Err(CompileError::new(format!(
                "`{}` is a command and cannot contain `{}` here; commands run in document order as siblings",
                node.name, child.name
            ))
            .at(child.name_span_or_whole(), child.span));
        }

        // A command receives exactly one argument: the object built from its
        // properties. The runtime validates and interprets that object.
        let args_slot = self.alloc();
        self.compile_object(&node.properties, args_slot)?;

        let result = self.alloc();
        self.resolve(&node.name, node.name_span_or_whole())?;

        let hash = Hash::type_hash([node.name.as_str()]);
        self.unit.set_name(hash, node.name.clone());

        self.emit(Kind::Call {
            hash,
            addr: Address::new(args_slot),
            args: 1,
            out: Output::keep(Address::new(result)),
        });

        // Every command may be asynchronous — HOLA has no `async` syntax, so the
        // wait is implicit (`docs/hola/vm-async.md` §3). `Await` means "wait if
        // it is not ready": a command which returned a plain value costs one
        // instruction, one which returned a `Future` suspends here.
        self.emit(Kind::Await {
            addr: Address::new(result),
            out: Output::keep(Address::new(result)),
        });

        if let Some(value) = node.properties.get("into") {
            let PropertyValueKind::Literal(LiteralKind::String(into)) = &value.kind else {
                return Err(CompileError::new(format!(
                    "{}.into must be a string literal",
                    node.name
                ))
                .at(value.span, value.span));
            };

            if !is_identifier(into) {
                return Err(CompileError::new(format!(
                    "{}.into must be a single identifier, found `{into}`",
                    node.name
                ))
                .at(value.span, value.span));
            }

            let key = self.alloc();
            let slot = self.unit.insert_string(into);

            self.emit(Kind::String {
                slot,
                out: Output::keep(Address::new(key)),
            });

            self.emit(Kind::IndexSet {
                target: Address::new(LOCALS_SLOT),
                index: Address::new(key),
                value: Address::new(result),
            });
        }

        Ok(())
    }

    /// Compile an object literal into `out`.
    ///
    /// Keys are sorted so that the bytecode is reproducible, and interned as one
    /// key set so that `Kind::Object` needs no per-field string. The source's
    /// own order is not reproducible across two files which differ only in it,
    /// and the runtime looks keys up by name anyway.
    fn compile_object(&mut self, properties: &Properties, out: usize) -> Result<(), CompileError> {
        let mut entries = properties.iter().collect::<Vec<_>>();
        entries.sort_by(|a, b| a.key.cmp(&b.key));

        let first = self.alloc_n(entries.len());

        for (index, property) in entries.iter().enumerate() {
            let key = property.key.clone();

            self.with_path(key, |compiler| {
                compiler.compile_property(&property.value, first + index)
            })?;
        }

        let keys = entries
            .iter()
            .map(|property| property.key.clone())
            .collect::<Vec<_>>();

        let slot = self.unit.insert_object_keys(keys);

        self.emit(Kind::Object {
            addr: Address::new(first),
            slot,
            out: Output::keep(Address::new(out)),
        });

        Ok(())
    }

    fn compile_property(
        &mut self,
        value: &PropertyValue,
        out_slot: usize,
    ) -> Result<(), CompileError> {
        match &value.kind {
            PropertyValueKind::Literal(literal) => {
                self.load_literal(literal, out_slot);
                Ok(())
            }
            PropertyValueKind::List(items) => self.compile_list(items, out_slot),
            PropertyValueKind::Object(object) => {
                // A value is built from properties only, so children here are
                // not data the compiler can produce — they used to be dropped,
                // which made a nested block disappear without a word.
                if let Some(child) = object.children.first() {
                    return Err(CompileError::new(format!(
                        "an object used as a value cannot contain `{}`; put the commands in a command position or a list",
                        child.name
                    ))
                    .at(child.name_span_or_whole(), child.span));
                }

                self.compile_object(&object.properties, out_slot)
            }
            PropertyValueKind::Expression(expr) => self.compile_expr(expr, out_slot),
        }
    }

    fn compile_list(
        &mut self,
        items: &[PropertyValue],
        out_slot: usize,
    ) -> Result<(), CompileError> {
        let first = self.alloc_n(items.len());

        for (index, item) in items.iter().enumerate() {
            self.compile_property(item, first + index)?;
        }

        self.emit(Kind::Vec {
            addr: Address::new(first),
            count: items.len(),
            out: Output::keep(Address::new(out_slot)),
        });

        Ok(())
    }

    fn compile_expr(&mut self, expr: &Expr, out_slot: usize) -> Result<(), CompileError> {
        let out = Output::keep(Address::new(out_slot));

        match &expr.kind {
            ExprKind::Literal(literal) => {
                self.load_literal(literal, out_slot);
                Ok(())
            }
            ExprKind::Grouping(inner) => self.compile_expr(inner, out_slot),
            ExprKind::List(items) => {
                let first = self.alloc_n(items.len());

                for (index, item) in items.iter().enumerate() {
                    self.compile_expr(item, first + index)?;
                }

                self.emit(Kind::Vec {
                    addr: Address::new(first),
                    count: items.len(),
                    out,
                });

                Ok(())
            }
            ExprKind::Variable(name) => match name.as_str() {
                "locals" => {
                    self.emit(Kind::Copy {
                        addr: Address::new(LOCALS_SLOT),
                        out,
                    });
                    Ok(())
                }
                other => Err(CompileError::new(format!("unknown variable `{other}`"))
                    .at(expr.span, expr.span)),
            },
            ExprKind::Get(base, field) => {
                let base_slot = self.alloc();
                self.compile_expr(base, base_slot)?;

                let slot = self.unit.insert_object_keys(vec![field.clone()]);

                self.emit(Kind::ObjectIndexGetAt {
                    addr: Address::new(base_slot),
                    slot,
                    index: 0,
                    out,
                });

                Ok(())
            }
            ExprKind::ListGet(base, index) => {
                let base_slot = self.alloc();
                self.compile_expr(base, base_slot)?;

                let index_slot = self.alloc();
                self.compile_expr(index, index_slot)?;

                self.emit(Kind::IndexGet {
                    target: Address::new(base_slot),
                    index: Address::new(index_slot),
                    out,
                });

                Ok(())
            }
            ExprKind::Is(value, name) | ExprKind::As(value, name) => {
                // A type name which is not a type is a typo, not a runtime
                // question: `value is nope` would otherwise answer `false`
                // for ever.
                if !hola_bytecode::convert::is_type_name(name) {
                    return Err(CompileError::new(format!("unknown type name `{name}`"))
                        .at(expr.span, expr.span));
                }

                // `number` asks "is this numeric at all", which a conversion
                // cannot answer: `as number` used to mean `as float`, and
                // `str(1 as float)` is "1" — indistinguishable from an int.
                if matches!(expr.kind, ExprKind::As(..)) && name == "number" {
                    return Err(CompileError::new(
                        "`as` needs a concrete type: write `as int` or `as float` (`number` only asks whether a value is numeric)",
                    )
                    .at(expr.span, expr.span));
                }

                // The type name travels as a string value, which is what the
                // instruction compares against (`InstOp::Is`/`As` take it as an
                // ordinary operand, not as an immediate).
                let value_slot = self.alloc();
                self.compile_expr(value, value_slot)?;

                let name_slot = self.alloc();
                let slot = self.unit.insert_string(name.clone());

                self.emit(Kind::String {
                    slot,
                    out: Output::keep(Address::new(name_slot)),
                });

                let operator = match expr.kind {
                    ExprKind::Is(..) => InstOp::Is,
                    _ => InstOp::As,
                };

                self.op(operator, value_slot, name_slot, out);
                Ok(())
            }
            ExprKind::OptionalGet(base, field) => {
                // `base?.field` is `.` with a check: `null` base gives `null`
                // and the access is skipped (`expressions.md` §5.2). The slot is
                // filled with `null` first so the skipped path still has an
                // answer.
                let base_slot = self.alloc();
                self.compile_expr(base, base_slot)?;

                self.emit(Kind::Store {
                    value: InstValue::Null,
                    out,
                });

                let end = self.fresh_label();
                self.jump_if_null_to(base_slot, end);

                let slot = self.unit.insert_object_keys(vec![field.clone()]);

                self.emit(Kind::ObjectIndexGetAt {
                    addr: Address::new(base_slot),
                    slot,
                    index: 0,
                    out,
                });

                self.place_label(end);
                Ok(())
            }
            ExprKind::Slice(target, start, end) => {
                let target_slot = self.alloc();
                self.compile_expr(target, target_slot)?;

                let bound = |compiler: &mut Self,
                             bound: &Option<Box<Expr>>|
                 -> Result<Option<Address>, CompileError> {
                    let Some(bound) = bound else {
                        return Ok(None);
                    };

                    let slot = compiler.alloc();
                    compiler.compile_expr(bound, slot)?;
                    Ok(Some(Address::new(slot)))
                };

                let start = bound(self, start)?;
                let end = bound(self, end)?;

                self.emit(Kind::IndexSlice {
                    target: Address::new(target_slot),
                    start,
                    end,
                    out,
                });

                Ok(())
            }
            ExprKind::Unary(operator, inner) => {
                let value = self.alloc();
                self.compile_expr(inner, value)?;

                match operator {
                    UnaryOperator::Not => {
                        self.emit(Kind::Not {
                            addr: Address::new(value),
                            out,
                        });
                    }
                    UnaryOperator::Negate => {
                        self.emit(Kind::Neg {
                            addr: Address::new(value),
                            out,
                        });
                    }
                }

                Ok(())
            }
            ExprKind::Logical(left, operator, right) => {
                // `&&` / `||` short-circuit (`docs/hola/expressions.md` §5.4)
                // and always produce a boolean, so the right-hand side is only
                // compiled into the taken path.
                let lhs = self.alloc();
                self.compile_expr(left, lhs)?;

                let end = self.fresh_label();

                match operator {
                    LogicalOperator::And => {
                        let is_false = self.fresh_label();

                        self.jump_if_not_to(lhs, is_false);

                        let rhs = self.alloc();
                        self.compile_expr(right, rhs)?;
                        self.jump_if_not_to(rhs, is_false);

                        self.store_bool(true, out_slot);
                        self.jump_to(end);
                        self.place_label(is_false);
                        self.store_bool(false, out_slot);
                    }
                    LogicalOperator::Or => {
                        let is_true = self.fresh_label();

                        self.jump_if_to(lhs, is_true);

                        let rhs = self.alloc();
                        self.compile_expr(right, rhs)?;
                        self.jump_if_to(rhs, is_true);

                        self.store_bool(false, out_slot);
                        self.jump_to(end);
                        self.place_label(is_true);
                        self.store_bool(true, out_slot);
                    }
                }

                self.place_label(end);
                Ok(())
            }
            ExprKind::Binary(left, operator, right) => {
                let lhs = self.alloc();
                self.compile_expr(left, lhs)?;

                let rhs = self.alloc();
                self.compile_expr(right, rhs)?;

                match operator {
                    BinaryOperator::Add => self.arith(InstArithmeticOp::Add, lhs, rhs, out),
                    BinaryOperator::Subtract => self.arith(InstArithmeticOp::Sub, lhs, rhs, out),
                    BinaryOperator::Multiply => self.arith(InstArithmeticOp::Mul, lhs, rhs, out),
                    BinaryOperator::Divide => {
                        // HOLA's `/` always produces a float, while the VM keeps
                        // rune's integer division — so the operands are widened
                        // here (docs/hola/vm-migration.md R4).
                        let lhs = self.widen_to_float(lhs)?;
                        let rhs = self.widen_to_float(rhs)?;
                        self.arith(InstArithmeticOp::Div, lhs, rhs, out);
                    }
                    BinaryOperator::Modulo => {
                        self.arith(InstArithmeticOp::Rem, lhs, rhs, out);
                    }
                    BinaryOperator::Power => {
                        self.arith(InstArithmeticOp::Pow, lhs, rhs, out);
                    }
                    BinaryOperator::In => {
                        self.op(InstOp::In, lhs, rhs, out);
                    }
                    BinaryOperator::Equal => self.op(InstOp::Eq, lhs, rhs, out),
                    BinaryOperator::NotEqual => self.op(InstOp::Neq, lhs, rhs, out),
                    BinaryOperator::Less => self.op(InstOp::Lt, lhs, rhs, out),
                    BinaryOperator::LessEqual => self.op(InstOp::Le, lhs, rhs, out),
                    BinaryOperator::Greater => self.op(InstOp::Gt, lhs, rhs, out),
                    BinaryOperator::GreaterEqual => self.op(InstOp::Ge, lhs, rhs, out),
                }

                Ok(())
            }
            ExprKind::Conditional(condition, then, other) => {
                // Lazy: only the taken branch is evaluated.
                let cond = self.alloc();
                self.compile_expr(condition, cond)?;

                let other_label = self.fresh_label();
                let end = self.fresh_label();

                self.jump_if_not_to(cond, other_label);

                self.compile_expr(then, out_slot)?;
                self.jump_to(end);

                self.place_label(other_label);
                self.compile_expr(other, out_slot)?;

                self.place_label(end);
                Ok(())
            }
            ExprKind::Coalesce(left, right) => {
                // `left ?? right`: `left` unless it is `null`, and `right` is
                // only evaluated when it is.
                let lhs = self.alloc();
                self.compile_expr(left, lhs)?;

                let null_label = self.fresh_label();
                let end = self.fresh_label();

                self.jump_if_null_to(lhs, null_label);
                self.emit(Kind::Copy {
                    addr: Address::new(lhs),
                    out,
                });
                self.jump_to(end);

                self.place_label(null_label);
                self.compile_expr(right, out_slot)?;

                self.place_label(end);
                Ok(())
            }
            ExprKind::Call(callee, args) => {
                // A call is lowered like a command: the callee's dotted name is
                // hashed into a `Call`, and the runtime decides whether
                // anything answers to it. The compiler knows no function names,
                // so adding `fn.today` is a host change only.
                let path = call_path(callee).ok_or_else(|| {
                    CompileError::new(
                        "only a name or a dotted name can be called, such as `len(x)` or `fn.now()`",
                    )
                    .at(expr.span, expr.span)
                })?;

                self.resolve(&path.join("."), expr.span)?;

                let hash = Hash::type_hash(path.as_slice());

                // Recorded so a call to something absent reads
                // "no function named `fn.now`" instead of a hash.
                self.unit.set_name(hash, path.join("."));

                let first = self.alloc_n(args.len());

                // The whole call sits under the callee's name, so a failure
                // inside it reads `Program.body.ConsoleOut.text.len` rather
                // than stopping at the property which contained the call.
                self.with_path(path.join("."), |compiler| {
                    for (index, arg) in args.iter().enumerate() {
                        compiler.compile_expr(arg, first + index)?;
                    }

                    // HOLA has no `async` syntax, so a *command* is awaited
                    // implicitly; a call is a pure function returning a value,
                    // and awaiting it would only add an instruction
                    // (`vm-async.md` §3).
                    compiler.emit(Kind::Call {
                        hash,
                        addr: Address::new(first),
                        args: args.len(),
                        out,
                    });

                    Ok(())
                })
            }
        }
    }

    /// Check that `name` is something a program may call.
    ///
    /// The registry is what the host declared it installs, so `fn.nope` or a
    /// command nobody implements is reported here — where it is written, with a
    /// line and a column — instead of the first time that line runs.
    fn resolve(&self, name: &str, span: hola_parser::ast::Span) -> Result<(), CompileError> {
        if self.registry.allows(name) {
            return Ok(());
        }

        let known = self.registry.iter().collect::<Vec<_>>();

        // A message which lists everything is unreadable once a host has a
        // hundred objects; name the neighbours instead.
        let suggestions = known
            .iter()
            .filter(|candidate| candidate.starts_with(name) || name.starts_with(**candidate))
            .take(3)
            .copied()
            .collect::<Vec<_>>();

        let mut message = format!("no function named `{name}`");

        if !suggestions.is_empty() {
            message.push_str(&format!(" (did you mean {}?)", suggestions.join(", ")));
        }

        Err(CompileError::new(message).at(span, span))
    }

    fn arith(&mut self, op: InstArithmeticOp, a: usize, b: usize, out: Output) {
        self.emit(Kind::Arithmetic {
            op,
            a: Address::new(a),
            b: Address::new(b),
            out,
        });
    }

    fn op(&mut self, op: InstOp, a: usize, b: usize, out: Output) {
        self.emit(Kind::Op {
            op,
            a: Address::new(a),
            b: Address::new(b),
            out,
        });
    }

    /// `value as float`, materialising the type name as a static string.
    fn widen_to_float(&mut self, value: usize) -> Result<usize, CompileError> {
        let name = self.alloc();
        let slot = self.unit.insert_string("float");

        self.emit(Kind::String {
            slot,
            out: Output::keep(Address::new(name)),
        });

        let out = self.alloc();

        self.emit(Kind::Op {
            op: InstOp::As,
            a: Address::new(value),
            b: Address::new(name),
            out: Output::keep(Address::new(out)),
        });

        Ok(out)
    }

    // -- labels and forward jumps -----------------------------------------

    fn fresh_label(&mut self) -> u32 {
        let label = self.next_label;
        self.next_label += 1;
        label
    }

    fn place_label(&mut self, label: u32) {
        let ip = self.unit.instructions_len();
        self.labels.push((label, ip));
    }

    fn jump_to(&mut self, label: u32) {
        let ip = self.emit(Kind::Jump { jump: usize::MAX });
        self.pending_jumps.push((ip, label));
    }

    fn jump_if_to(&mut self, cond: usize, label: u32) {
        let ip = self.emit(Kind::JumpIf {
            cond: Address::new(cond),
            jump: usize::MAX,
        });
        self.pending_jumps.push((ip, label));
    }

    fn jump_if_null_to(&mut self, cond: usize, label: u32) {
        let ip = self.emit(Kind::JumpIfNull {
            cond: Address::new(cond),
            jump: usize::MAX,
        });
        self.pending_jumps.push((ip, label));
    }

    fn jump_if_not_to(&mut self, cond: usize, label: u32) {
        let ip = self.emit(Kind::JumpIfNot {
            cond: Address::new(cond),
            jump: usize::MAX,
        });
        self.pending_jumps.push((ip, label));
    }

    /// Resolve every pending jump to the instruction its label was placed at.
    fn patch_jumps(&mut self) {
        for (ip, label) in std::mem::take(&mut self.pending_jumps) {
            let target = self
                .labels
                .iter()
                .find(|(candidate, _)| *candidate == label)
                .map(|(_, ip)| *ip)
                .unwrap_or_else(|| panic!("label {label} was never placed"));

            let kind = match self.unit.instruction_at(ip).unwrap().unwrap().0.kind {
                Kind::Jump { .. } => Kind::Jump { jump: target },
                Kind::JumpIf { cond, .. } => Kind::JumpIf { cond, jump: target },
                Kind::JumpIfNot { cond, .. } => Kind::JumpIfNot { cond, jump: target },
                Kind::JumpIfNull { cond, .. } => Kind::JumpIfNull { cond, jump: target },
                other => panic!("cannot patch a non-jump instruction: {other:?}"),
            };

            self.unit.replace_instruction(ip, Inst::new(kind));
        }

        self.labels.clear();
    }

    fn store_bool(&mut self, value: bool, out_slot: usize) {
        self.emit(Kind::Store {
            value: InstValue::Bool(value),
            out: Output::keep(Address::new(out_slot)),
        });
    }

    fn alloc(&mut self) -> usize {
        let slot = self.next_slot;
        self.next_slot += 1;
        slot
    }

    /// Reserve `count` contiguous slots.
    fn alloc_n(&mut self, count: usize) -> usize {
        let first = self.next_slot;
        self.next_slot += count;
        first
    }

    fn emit(&mut self, kind: Kind) -> usize {
        let ip = self.unit.instructions_len();
        let location = self.path.join(".");

        self.unit.push_instruction(Inst::new(kind));
        self.unit.set_location(ip, location);
        ip
    }

    fn load_literal(&mut self, literal: &LiteralKind, out_slot: usize) {
        let out = Output::keep(Address::new(out_slot));

        let value = match literal {
            // A colour literal is carried as a string until the language has a
            // colour type; this matches the old compiler's behaviour.
            LiteralKind::String(value) | LiteralKind::Color(value) => {
                let slot = self.unit.insert_string(value);
                self.emit(Kind::String { slot, out });
                return;
            }
            LiteralKind::Number(NumberValue::Int(value)) => InstValue::Signed(*value),
            LiteralKind::Number(NumberValue::Float(value)) => InstValue::Float(*value),
            LiteralKind::Bool(value) => InstValue::Bool(*value),
            LiteralKind::Null => InstValue::Null,
        };

        self.emit(Kind::Store { value, out });
    }
}

/// The dotted name a call site refers to, e.g. `["fn", "len"]`.
///
/// `Get` is how the parser spells `fn.len` in a call position, so a chain of
/// them is a path rather than a field read.
fn call_path(callee: &Expr) -> Option<Vec<&str>> {
    match &callee.kind {
        ExprKind::Variable(name) => Some(vec![name.as_str()]),
        ExprKind::Get(base, field) => {
            let mut path = call_path(base)?;
            path.push(field.as_str());
            Some(path)
        }
        _ => None,
    }
}

fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();

    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }

    chars.all(|value| value.is_ascii_alphanumeric() || value == '_')
}

// The constant pool is part of the contract but the current lowering only needs
// inline literals and static strings; this keeps the import honest until a
// property needs a composite constant.
const _: fn(ConstValue) = |_| {};
