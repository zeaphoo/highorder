use std::collections::{HashMap, HashSet};

use hola_parser::ast::{
    AstRoot, BinaryOperator, Expr, LiteralKind, LogicalOperator, NumberValue, ObjectNode,
    PropertyValue, UnaryOperator,
};
use hola_bytecode::{Address, Module, OpCode, Output, Value};

use crate::{CompileError, CompiledFile, CompiledProgram};

/// `Program.locals` lives in this stack slot for the whole module.
const LOCALS_SLOT: usize = 0;

/// Compile all top-level `Program` objects.
pub fn compile(root: &AstRoot) -> Result<CompiledFile, CompileError> {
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
        let mut seen = HashSet::with_capacity(programs.len());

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
        let module = Compiler::new().compile_program(program)?;
        compiled.push(CompiledProgram { name, module });
    }

    Ok(CompiledFile {
        programs: compiled,
        warnings,
    })
}

fn program_name(program: &ObjectNode) -> Result<Option<&str>, CompileError> {
    match program.properties.get("name") {
        None => Ok(None),
        Some(PropertyValue::Literal(LiteralKind::String(name))) => Ok(Some(name.as_str())),
        Some(_) => Err(CompileError::new("Program.name must be a string literal")),
    }
}

struct Compiler {
    module: Module,
    next_slot: usize,
}

impl Compiler {
    fn new() -> Self {
        Self {
            module: Module::new(),
            next_slot: 1,
        }
    }

    fn compile_program(mut self, program: &ObjectNode) -> Result<Module, CompileError> {
        self.emit(OpCode::ObjectCreate {
            out: Output::Stack(LOCALS_SLOT),
        });

        if let Some(value) = program.properties.get("locals") {
            let PropertyValue::Object(object) = value else {
                return Err(CompileError::new("Program.locals must be an object"));
            };

            self.compile_properties(&object.properties, LOCALS_SLOT)?;
        }

        for child in &program.children {
            self.compile_command(child)?;
        }

        self.emit(OpCode::Halt);
        Ok(self.module)
    }

    fn compile_command(&mut self, node: &ObjectNode) -> Result<(), CompileError> {
        if node.name == "DataProcess" {
            for child in &node.children {
                self.compile_command(child)?;
            }

            return Ok(());
        }

        let args_object = self.alloc();
        self.compile_properties(&node.properties, args_object)?;

        // Commands receive one argument: the object built from their
        // properties. This keeps the compiler independent of the object list;
        // the runtime validates and interprets it.
        let args_array = self.alloc();
        self.emit(OpCode::MakeArray {
            len: 1,
            out: Output::Stack(args_array),
        });

        let zero = self.alloc();
        self.load_const(Value::Integer(0), zero);
        self.emit(OpCode::IndexSet {
            array: Address::Stack(args_array),
            index: Address::Stack(zero),
            value: Address::Stack(args_object),
        });

        let result = self.alloc();
        self.emit(OpCode::CallHost {
            name: node.name.clone(),
            args: Address::Stack(args_array),
            out: Output::Stack(result),
        });

        if let Some(value) = node.properties.get("into") {
            let PropertyValue::Literal(LiteralKind::String(into)) = value else {
                return Err(CompileError::new(format!(
                    "{}.into must be a string literal",
                    node.name
                )));
            };

            if !is_identifier(into) {
                return Err(CompileError::new(format!(
                    "{}.into must be a single identifier, found `{into}`",
                    node.name
                )));
            }

            let key = self.alloc();
            self.load_string(into, key);
            self.emit(OpCode::ObjectSet {
                object: Address::Stack(LOCALS_SLOT),
                key: Address::Stack(key),
                value: Address::Stack(result),
            });
        }

        Ok(())
    }

    fn compile_properties(
        &mut self,
        properties: &HashMap<String, PropertyValue>,
        object_slot: usize,
    ) -> Result<(), CompileError> {
        self.emit(OpCode::ObjectCreate {
            out: Output::Stack(object_slot),
        });

        for (key, value) in properties {
            let key_slot = self.alloc();
            self.load_string(key, key_slot);

            let value_slot = self.alloc();
            self.compile_property(value, value_slot)?;

            self.emit(OpCode::ObjectSet {
                object: Address::Stack(object_slot),
                key: Address::Stack(key_slot),
                value: Address::Stack(value_slot),
            });
        }

        Ok(())
    }

    fn compile_property(
        &mut self,
        value: &PropertyValue,
        out_slot: usize,
    ) -> Result<(), CompileError> {
        match value {
            PropertyValue::Literal(literal) => {
                self.load_const(literal_to_value(literal), out_slot);
                Ok(())
            }
            PropertyValue::List(items) => self.compile_list(items, out_slot),
            PropertyValue::Object(object) => self.compile_properties(&object.properties, out_slot),
            PropertyValue::Expression(expr) => self.compile_expr(expr, out_slot),
        }
    }

    fn compile_list(
        &mut self,
        items: &[PropertyValue],
        out_slot: usize,
    ) -> Result<(), CompileError> {
        self.emit(OpCode::MakeArray {
            len: items.len(),
            out: Output::Stack(out_slot),
        });

        for (index, item) in items.iter().enumerate() {
            let value = self.alloc();
            self.compile_property(item, value)?;

            let index_slot = self.alloc();
            self.load_const(Value::Integer(index as i64), index_slot);

            self.emit(OpCode::IndexSet {
                array: Address::Stack(out_slot),
                index: Address::Stack(index_slot),
                value: Address::Stack(value),
            });
        }

        Ok(())
    }

    fn compile_expr(&mut self, expr: &Expr, out_slot: usize) -> Result<(), CompileError> {
        match expr {
            Expr::Literal(literal) => {
                self.load_const(literal_to_value(literal), out_slot);
                Ok(())
            }
            Expr::Grouping(inner) => self.compile_expr(inner, out_slot),
            Expr::List(items) => {
                self.emit(OpCode::MakeArray {
                    len: items.len(),
                    out: Output::Stack(out_slot),
                });

                for (index, item) in items.iter().enumerate() {
                    let value = self.alloc();
                    self.compile_expr(item, value)?;

                    let index_slot = self.alloc();
                    self.load_const(Value::Integer(index as i64), index_slot);

                    self.emit(OpCode::IndexSet {
                        array: Address::Stack(out_slot),
                        index: Address::Stack(index_slot),
                        value: Address::Stack(value),
                    });
                }

                Ok(())
            }
            Expr::Variable(name) => match name.as_str() {
                "locals" => {
                    self.emit(OpCode::Copy {
                        src: Address::Stack(LOCALS_SLOT),
                        out: Output::Stack(out_slot),
                    });
                    Ok(())
                }
                other => Err(CompileError::new(format!("unknown variable `{other}`"))),
            },
            Expr::Get(base, field) => {
                let base_slot = self.alloc();
                self.compile_expr(base, base_slot)?;

                let key_slot = self.alloc();
                self.load_string(field, key_slot);

                self.emit(OpCode::ObjectGet {
                    object: Address::Stack(base_slot),
                    key: Address::Stack(key_slot),
                    out: Output::Stack(out_slot),
                });

                Ok(())
            }
            Expr::ListGet(base, index) => {
                let base_slot = self.alloc();
                self.compile_expr(base, base_slot)?;

                let index_slot = self.alloc();
                self.compile_expr(index, index_slot)?;

                self.emit(OpCode::IndexGet {
                    array: Address::Stack(base_slot),
                    index: Address::Stack(index_slot),
                    out: Output::Stack(out_slot),
                });

                Ok(())
            }
            Expr::Unary(operator, inner) => {
                let value = self.alloc();
                self.compile_expr(inner, value)?;

                match operator {
                    UnaryOperator::Not => self.emit(OpCode::Not {
                        addr: Address::Stack(value),
                        out: Output::Stack(out_slot),
                    }),
                    UnaryOperator::Negate => self.emit(OpCode::Neg {
                        addr: Address::Stack(value),
                        out: Output::Stack(out_slot),
                    }),
                }

                Ok(())
            }
            Expr::Logical(left, operator, right) => {
                let lhs = self.alloc();
                self.compile_expr(left, lhs)?;

                let rhs = self.alloc();
                self.compile_expr(right, rhs)?;

                match operator {
                    LogicalOperator::And => self.emit(OpCode::And {
                        lhs: Address::Stack(lhs),
                        rhs: Address::Stack(rhs),
                        out: Output::Stack(out_slot),
                    }),
                    LogicalOperator::Or => self.emit(OpCode::Or {
                        lhs: Address::Stack(lhs),
                        rhs: Address::Stack(rhs),
                        out: Output::Stack(out_slot),
                    }),
                }

                Ok(())
            }
            Expr::Binary(left, operator, right) => {
                let lhs = self.alloc();
                self.compile_expr(left, lhs)?;

                let rhs = self.alloc();
                self.compile_expr(right, rhs)?;

                let out = Output::Stack(out_slot);
                let lhs = Address::Stack(lhs);
                let rhs = Address::Stack(rhs);

                match operator {
                    BinaryOperator::Add => self.emit(OpCode::Add { lhs, rhs, out }),
                    BinaryOperator::Subtract => self.emit(OpCode::Sub { lhs, rhs, out }),
                    BinaryOperator::Multiply => self.emit(OpCode::Mul { lhs, rhs, out }),
                    BinaryOperator::Divide => self.emit(OpCode::Div { lhs, rhs, out }),
                    BinaryOperator::Equal => self.emit(OpCode::Eq { lhs, rhs, out }),
                    BinaryOperator::NotEqual => self.emit(OpCode::Ne { lhs, rhs, out }),
                    BinaryOperator::Less => self.emit(OpCode::Lt { lhs, rhs, out }),
                    BinaryOperator::LessEqual => self.emit(OpCode::Le { lhs, rhs, out }),
                    BinaryOperator::Greater => self.emit(OpCode::Gt { lhs, rhs, out }),
                    BinaryOperator::GreaterEqual => self.emit(OpCode::Ge { lhs, rhs, out }),
                }

                Ok(())
            }
            Expr::Call(_, _) => Err(CompileError::new("function calls are not supported yet")),
        }
    }

    fn alloc(&mut self) -> usize {
        let slot = self.next_slot;
        self.next_slot += 1;
        slot
    }

    fn emit(&mut self, opcode: OpCode) {
        self.module.add_instruction(opcode);
    }

    fn load_const(&mut self, value: Value, out_slot: usize) {
        let index = self.module.add_constant(value);
        self.emit(OpCode::LoadConst {
            index,
            out: Output::Stack(out_slot),
        });
    }

    fn load_string(&mut self, value: &str, out_slot: usize) {
        self.load_const(Value::String(value.to_owned()), out_slot);
    }
}

fn literal_to_value(literal: &LiteralKind) -> Value {
    match literal {
        LiteralKind::String(value) | LiteralKind::Color(value) => Value::String(value.clone()),
        LiteralKind::Number(NumberValue::Int(value)) => Value::Integer(*value),
        LiteralKind::Number(NumberValue::Float(value)) => Value::Float(*value),
        LiteralKind::Bool(value) => Value::Bool(*value),
        LiteralKind::Null => Value::Null,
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
