//! The virtual machine.
//!
//! Mirrors rune's `runtime/vm.rs`: a machine is an instruction pointer, a stack
//! partitioned into call frames, the unit being executed, the native functions
//! it can call and the global slots it can read. Everything else is a table
//! lookup or a protocol dispatch — there is no per-instruction allocation and
//! no per-instruction clone of the instruction itself.
//!
//! The run loop returns a [`VmHalt`] rather than a value: "the program
//! returned", "the budget ran out" (and, from P5, "it yielded" / "it is
//! awaiting") are different outcomes, and conflating them is what made the old
//! VM unable to have call frames at all.

use std::sync::Arc;

use hola_bytecode::any_obj::AnyObj;
use hola_bytecode::dismantle::Worklist;
use hola_bytecode::error::{HaltedInfo, TraceFrame, VmError, VmErrorKind};
use hola_bytecode::handler::FunctionHandler;
use hola_bytecode::handler::RuntimeContext;
use hola_bytecode::host::{BlockingExecutor, BlockingWork, HostCtx, HostFuture};
use hola_bytecode::inst::{Address, Inst, Kind, Output};
use hola_bytecode::panic::Panic;
use hola_bytecode::stack::Stack;
use hola_bytecode::unit::{Call, Unit, UnitFn};
use hola_bytecode::value::{Inline, Object, Opt, Range, Tuple, Value};
use hola_core::{Hash, Protocol, ToTypeHash, Type};

use crate::awaited::Awaited;
use crate::budget::Budget;
use crate::cancel::CancelFlag;
use crate::format;
use crate::function::Function;
use crate::future::Future;
use crate::generator::Generator;
use crate::globals::Globals;
use crate::isolated::Isolated;
use crate::protocol_caller::ProtocolCaller;
use crate::stream::Stream;
use crate::vm_diagnostics::VmDiagnostics;
use crate::vm_execution::VmExecution;

pub(crate) mod ops;

pub use crate::vm_halt::VmHalt;

/// A call frame.
///
/// `ip` is where execution resumes when this frame returns; `top` is the
/// absolute stack index the frame starts at, which is the base every
/// [`Address`] in the frame is relative to; `out` is where the return value
/// goes in the *caller's* frame, and is `None` for the frame the host entered
/// through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallFrame {
    /// The instruction pointer to return to.
    pub ip: usize,
    /// The absolute stack index the frame starts at.
    pub top: usize,
    /// Whether returning from this frame exits the machine.
    pub isolated: Isolated,
    /// Where the return value is written in the caller's frame.
    pub out: Option<Output>,
}

/// An active `on_error` region.
struct Handler {
    /// The instruction to jump to when a catchable error arrives.
    label: usize,
    /// Where the `error` object is stored in the protected frame.
    out: Address,
    /// The absolute stack length when the region was entered.
    stack_len: usize,
    /// The call-frame depth at entry; a nested call is unwound to it.
    frame_depth: usize,
}

/// The virtual machine.
pub struct Vm {
    context: Arc<RuntimeContext>,
    unit: Arc<Unit>,
    ip: usize,
    last_ip_len: usize,
    stack: Stack,
    call_frames: Vec<CallFrame>,
    handlers: Vec<Handler>,
    transactions: Vec<Vec<Value>>,
    globals: Globals,
    worklist: Worklist,
    budget: Budget,
    cancel: CancelFlag,
    blocking: Option<Arc<dyn BlockingExecutor>>,
}

impl Vm {
    /// Construct a machine for a unit.
    pub fn new(context: Arc<RuntimeContext>, unit: Arc<Unit>) -> Self {
        Self {
            context,
            globals: Globals::new(unit.globals_len()),
            unit,
            ip: 0,
            last_ip_len: 0,
            stack: Stack::new(),
            call_frames: Vec::new(),
            handlers: Vec::new(),
            transactions: Vec::new(),
            worklist: Worklist::new(),
            budget: Budget::unlimited(),
            cancel: CancelFlag::new(),
            blocking: None,
        }
    }

    /// Construct a machine for a unit which needs no native functions.
    pub fn without_runtime(unit: Arc<Unit>) -> Self {
        Self::new(Arc::new(RuntimeContext::new()), unit)
    }

    /// Use a pre-allocated stack.
    #[must_use]
    pub fn with_stack(mut self, stack: Stack) -> Self {
        self.stack = stack;
        self
    }

    /// Use the given storage for the unit's globals.
    #[must_use]
    pub fn with_globals(mut self, globals: Globals) -> Self {
        self.globals = globals;
        self
    }

    /// Use the given instruction budget.
    ///
    /// A budget is per *execution*: pass a clone of the same handle to the
    /// machines it nests, which is what [`Vm::spawn_vm`] does.
    #[must_use]
    pub fn with_budget(mut self, budget: impl Into<Budget>) -> Self {
        self.budget = budget.into();
        self
    }

    /// The instruction budget.
    #[inline]
    pub fn budget(&self) -> &Budget {
        &self.budget
    }

    /// Replace the limit of the budget.
    ///
    /// Used by a driver which reuses a machine, and by the host when it drives
    /// a stream or a generator of its own.
    #[inline]
    pub fn set_budget(&mut self, limit: usize) {
        self.budget.set(limit);
    }

    /// Use the given cancellation flag, so a handle outside the machine can ask
    /// it to stop.
    #[must_use]
    pub fn with_cancel(mut self, cancel: CancelFlag) -> Self {
        self.cancel = cancel;
        self
    }

    /// The cancellation flag of this machine.
    #[inline]
    pub fn cancel_flag(&self) -> &CancelFlag {
        &self.cancel
    }

    /// Use the given blocking executor for work a host must not run on this
    /// thread (a console read, a synchronous database driver).
    ///
    /// The executor belongs to whoever drives the execution, the same way the
    /// cancellation flag does: the VM does not own a thread pool.
    #[must_use]
    pub fn with_blocking(mut self, blocking: Arc<dyn BlockingExecutor>) -> Self {
        self.blocking = Some(blocking);
        self
    }

    /// Ask the machine to stop.
    ///
    /// The run loop checks this with the same checkpoint that takes budget, and
    /// reports [`VmHalt::Cancelled`].
    #[inline]
    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    /// Split the machine into the stack a handler writes to, and the
    /// capabilities it reads.
    ///
    /// A handler gets both at once, so the borrow has to be taken field by
    /// field: `&mut self` cannot produce an `&mut Stack` and an `&Self` at the
    /// same time.
    #[inline]
    fn handler_parts(&mut self) -> (&mut Stack, VmHost<'_>) {
        let Self {
            stack,
            globals,
            budget,
            cancel,
            blocking,
            ..
        } = self;

        (
            stack,
            VmHost {
                globals,
                budget,
                cancel,
                blocking: blocking.as_ref(),
            },
        )
    }

    /// Call a native handler with the arguments already on the stack.
    ///
    /// This is the only place a handler is entered, so it is the only place
    /// which has to split the borrow between the stack it writes and the
    /// capabilities it reads.
    #[inline]
    pub(crate) fn call_handler_at(
        &mut self,
        handler: &FunctionHandler,
        addr: Address,
        args: usize,
        out: Output,
    ) -> Result<(), VmError> {
        let (stack, host) = self.handler_parts();
        handler.call(stack, addr, args, out, &host)
    }

    /// The stack.
    #[inline]
    pub fn stack(&self) -> &Stack {
        &self.stack
    }

    /// The stack, mutably.
    #[inline]
    pub fn stack_mut(&mut self) -> &mut Stack {
        &mut self.stack
    }

    /// The unit being executed.
    #[inline]
    pub fn unit(&self) -> &Arc<Unit> {
        &self.unit
    }

    /// The unit being executed, mutably. Call [`Vm::clear`] afterwards.
    #[inline]
    pub fn unit_mut(&mut self) -> &mut Arc<Unit> {
        &mut self.unit
    }

    /// The runtime context.
    #[inline]
    pub fn context(&self) -> &Arc<RuntimeContext> {
        &self.context
    }

    /// The runtime context, mutably.
    #[inline]
    pub fn context_mut(&mut self) -> &mut Arc<RuntimeContext> {
        &mut self.context
    }

    /// The global slots of the machine.
    #[inline]
    pub fn globals(&self) -> &Globals {
        &self.globals
    }

    /// The global slots of the machine, mutably.
    #[inline]
    pub fn globals_mut(&mut self) -> &mut Globals {
        &mut self.globals
    }

    /// The call frames currently on the stack.
    #[inline]
    pub fn call_frames(&self) -> &[CallFrame] {
        &self.call_frames
    }

    /// The current instruction pointer.
    #[inline]
    pub fn ip(&self) -> usize {
        self.ip
    }

    /// Set the instruction pointer.
    #[inline]
    pub fn set_ip(&mut self, ip: usize) {
        self.ip = ip;
    }

    /// Test if the machine runs the given unit and context.
    pub fn is_same(&self, context: &Arc<RuntimeContext>, unit: &Arc<Unit>) -> bool {
        Arc::ptr_eq(&self.context, context) && Arc::ptr_eq(&self.unit, unit)
    }

    /// Reset the machine, taking the values it held apart.
    pub fn clear(&mut self) {
        self.dismantle_clear();
        self.call_frames.clear();
        self.handlers.clear();
        self.transactions.clear();
        self.ip = 0;
    }

    /// Call the entry named `name` with the given arguments.
    ///
    /// This is how a host runs a program: the arguments are placed in the new
    /// frame's slots and the machine runs until the entry returns.
    pub fn execute<N, I>(&mut self, name: N, args: I) -> Result<Value, VmError>
    where
        N: ToTypeHash,
        I: IntoIterator<Item = Value>,
    {
        let name = name.to_type_hash();

        let hash = self
            .unit
            .entry(&name)
            .or_else(|| {
                if self.unit.function(&name).is_some() {
                    Some(name)
                } else {
                    None
                }
            })
            .ok_or_else(|| self.missing_function(name))?;

        self.call(hash, args)
    }

    /// Call the function with the given hash with the given arguments.
    pub fn call<I>(&mut self, hash: Hash, args: I) -> Result<Value, VmError>
    where
        I: IntoIterator<Item = Value>,
    {
        self.enter(hash, args)?;
        self.complete()
    }

    /// Position the machine at `hash` with `args`, without running it.
    ///
    /// This is the entry a driver wants: it does what [`Vm::call`] does up to
    /// but not including the run, so an execution which may await can be handed
    /// to [`VmExecution`](crate::VmExecution) in the right state. Entering at
    /// instruction zero, which is what a machine with no frame would do, is only
    /// the entry by accident.
    pub fn enter<I>(&mut self, hash: Hash, args: I) -> Result<(), VmError>
    where
        I: IntoIterator<Item = Value>,
    {
        let info = *self
            .unit
            .function(&hash)
            .ok_or_else(|| self.missing_function(hash))?;

        let args = args.into_iter().collect::<Vec<_>>();

        if args.len() != info.args() {
            return Err(VmError::new(VmErrorKind::BadArgumentCount {
                expected: hola_bytecode::handler::Arity::Exact(info.args()),
                actual: args.len(),
            }));
        }

        if info.captures().is_some() {
            return Err(VmError::new(VmErrorKind::MissingEnvironment { hash }));
        }

        if info.call() != Call::Immediate {
            return Err(VmError::unimplemented(
                "calling an async/stream/generator function from the host (P5)",
            ));
        }

        self.dismantle_clear();
        self.call_frames.clear();
        self.handlers.clear();
        self.transactions.clear();
        self.ip = info.offset();

        for arg in args {
            self.stack.push(arg);
        }

        // The frame the host entered through: its arguments are its first
        // slots, and returning from it exits the machine.
        self.push_entry_frame(info.offset());
        Ok(())
    }

    /// Call a function by instruction offset with an optional environment.
    ///
    /// Used by [`Function`] to call a function value, including from another
    /// machine (a closure's captured values are the hidden last argument).
    pub(crate) fn call_offset(
        &mut self,
        offset: usize,
        args: Vec<Value>,
        environment: std::option::Option<Vec<Value>>,
    ) -> Result<Value, VmError> {
        self.dismantle_clear();
        self.call_frames.clear();
        self.handlers.clear();
        self.transactions.clear();
        self.ip = offset;

        for arg in args {
            self.stack.push(arg);
        }

        if let Some(environment) = environment {
            self.stack.push(Value::tuple(environment));
        }

        self.call_frames.push(CallFrame {
            ip: offset,
            top: 0,
            isolated: Isolated::Isolated,
            out: None,
        });

        self.complete()
    }

    /// Push the frame a host entry runs in.
    ///
    /// The arguments must already be in the first slots of the stack. `Vm::call`
    /// does this internally; a driver which sets up its own arguments (a
    /// future, a generator) uses it directly.
    pub fn push_entry_frame(&mut self, offset: usize) {
        self.call_frames.push(CallFrame {
            ip: offset,
            top: 0,
            isolated: Isolated::Isolated,
            out: None,
        });
    }

    /// Convert the machine into an execution, which can be resumed.
    pub fn into_execution(self) -> VmExecution<Vm> {
        VmExecution::new(self)
    }

    /// Run until the machine exits, returning the value the entry returned.
    pub fn complete(&mut self) -> Result<Value, VmError> {
        match self.run(None)? {
            VmHalt::Exited(addr) => Ok(match addr {
                Some(addr) => self.stack.at(addr).clone(),
                None => Value::unit(),
            }),
            VmHalt::Limited => Err(VmError::new(VmErrorKind::BudgetExhausted)),
            VmHalt::Cancelled => Err(VmError::new(VmErrorKind::Halted {
                halt: HaltedInfo::Cancelled,
            })),
            VmHalt::Yielded(..) => Err(VmError::new(VmErrorKind::Halted {
                halt: HaltedInfo::Yielded,
            })),
            VmHalt::Awaited(..) => Err(VmError::new(VmErrorKind::Halted {
                halt: HaltedInfo::Awaited,
            })),
        }
    }

    /// Run until the machine halts.
    pub fn run(&mut self, diagnostics: Option<&mut dyn VmDiagnostics>) -> Result<VmHalt, VmError> {
        let mut diagnostics = diagnostics;
        self.run_with(&mut diagnostics)
    }

    /// Run until the machine halts, keeping the diagnostics slot alive across
    /// the whole run so that a driver can reborrow it per instruction.
    pub(crate) fn run_with(
        &mut self,
        diagnostics: &mut Option<&mut dyn VmDiagnostics>,
    ) -> Result<VmHalt, VmError> {
        loop {
            if !self.budget.take() {
                return Ok(VmHalt::Limited);
            }

            // The same checkpoint as the budget: a machine which is asking to
            // stop is reported as `Cancelled`, not as `Limited`, so a host can
            // tell "this page ran too long" from "the client went away".
            if self.cancel.is_cancelled() {
                return Ok(VmHalt::Cancelled);
            }

            let ip = self.ip;

            let Some((inst, len)) = self.unit.instruction_at(ip)? else {
                return Err(VmError::new(VmErrorKind::IpOutOfBounds { ip }));
            };

            self.last_ip_len = len;
            self.ip += len;

            let result = self.execute_inst(inst, ip, diagnostics);

            match result {
                Ok(None) => {}
                Ok(Some(halt)) => return Ok(halt),
                Err(error) => {
                    let error = error.with_ip(ip);

                    // A unit compiled from source has a source table, so the
                    // error can say `file:line:column` rather than a byte
                    // range. A hand-assembled unit in a VM test has no source;
                    // it keeps the span-only form.
                    let error = match self.unit.span_at_with_file(ip) {
                        Some((file, span)) => {
                            let source = self.unit.source_name(file).map(|name| {
                                let (line, column) = self
                                    .unit
                                    .source_position(file, span)
                                    .unwrap_or((1, span.start + 1));

                                hola_bytecode::error::SourceLocation {
                                    file,
                                    name: name.to_owned(),
                                    line,
                                    column,
                                    span,
                                }
                            });

                            match source {
                                Some(source) => error.with_source(source),
                                None => error.with_span(span),
                            }
                        }
                        None => error,
                    };

                    let error = match self.unit.location_at(ip) {
                        Some(location) => error.with_location(location.to_owned()),
                        None => error,
                    };

                    if error.is_catchable() {
                        if let Some(handler) = self.handlers.pop() {
                            // A failure inside a nested call is caught in the
                            // frame which installed the handler: unwind the
                            // frames above it before jumping.
                            while self.call_frames.len() > handler.frame_depth {
                                if let Some(frame) = self.call_frames.pop() {
                                    self.stack.pop_stack_top(frame.top, &mut self.worklist);
                                }
                            }

                            let relative = handler.stack_len.saturating_sub(self.stack.top());
                            self.stack
                                .dismantle_to(Address::new(relative), &mut self.worklist);
                            self.stack
                                .store(Output::keep(handler.out), error.as_value())?;
                            self.ip = self.unit.translate(handler.label)?;

                            continue;
                        }
                    }

                    return Err(self.unwind(error));
                }
            }
        }
    }

    // -- instruction dispatch --------------------------------------------

    fn execute_inst(
        &mut self,
        inst: Inst,
        at: usize,
        diagnostics: &mut Option<&mut dyn VmDiagnostics>,
    ) -> Result<Option<VmHalt>, VmError> {
        match inst.kind {
            Kind::Allocate { size } => {
                self.stack.resize(size)?;
                Ok(None)
            }
            Kind::Store { value, out } => {
                self.store(out, Value::from(value))?;
                Ok(None)
            }
            Kind::Constant { hash, out } => {
                let value = self
                    .unit
                    .constant(&hash)
                    .ok_or_else(|| VmError::new(VmErrorKind::MissingConstant { hash }))?;

                self.store(out, Value::from(value))?;
                Ok(None)
            }
            Kind::Copy { addr, out } => {
                self.stack.copy(addr, out, &mut self.worklist)?;
                Ok(None)
            }
            Kind::Move { addr, out } => {
                if out.as_addr() != Some(addr) {
                    let value = self.take(addr)?;
                    self.store(out, value)?;
                }

                Ok(None)
            }
            Kind::Drop { addr } => {
                let value = self.take(addr)?;
                self.worklist.dismantle(value);
                Ok(None)
            }
            Kind::Swap { a, b } => {
                self.stack.swap(a, b)?;
                Ok(None)
            }
            Kind::Return { addr } => {
                let value = self.stack.at(addr).clone();
                self.op_return(value)
            }
            Kind::ReturnUnit => self.op_return(Value::unit()),
            Kind::Jump { jump } => {
                self.ip = self.unit.translate(jump)?;
                Ok(None)
            }
            Kind::JumpIf { cond, jump } => {
                if ops::is_truthy(self.stack.at(cond)) {
                    self.ip = self.unit.translate(jump)?;
                }

                Ok(None)
            }
            Kind::JumpIfNot { cond, jump } => {
                if !ops::is_truthy(self.stack.at(cond)) {
                    self.ip = self.unit.translate(jump)?;
                }

                Ok(None)
            }
            Kind::JumpIfNull { cond, jump } => {
                if self.stack.at(cond).is_null() {
                    self.ip = self.unit.translate(jump)?;
                }

                Ok(None)
            }
            Kind::Call {
                hash,
                addr,
                args,
                out,
            } => self.op_call(hash, addr, args, out, at, diagnostics),
            Kind::CallOffset {
                offset,
                call,
                addr,
                args,
                out,
            } => self.call_offset_fn(offset, call, addr, args, Isolated::None, out),
            Kind::CallFn {
                function,
                addr,
                args,
                out,
            } => self.op_call_fn(function, addr, args, out),
            Kind::LoadFn { hash, out } => {
                let function = self.lookup_function_by_hash(hash)?;
                self.store(out, function)?;
                Ok(None)
            }
            Kind::VecPush { target, value } => self.op_vec_push(target, value),
            Kind::Vec { addr, count, out } => {
                let values = self.take_range(addr, count)?;
                self.store(out, Value::vec(values))?;
                Ok(None)
            }
            Kind::Tuple1 { addr, out } => self.op_tuple(&addr, out),
            Kind::Tuple2 { addr, out } => self.op_tuple(&addr, out),
            Kind::Tuple3 { addr, out } => self.op_tuple(&addr, out),
            Kind::Tuple4 { addr, out } => self.op_tuple(&addr, out),
            Kind::Tuple { addr, count, out } => {
                let values = self.take_range(addr, count)?;
                self.store(out, Value::tuple(values))?;
                Ok(None)
            }
            Kind::Object { addr, slot, out } => self.op_object(addr, slot, out),
            Kind::ObjectIndexGetAt {
                addr,
                slot,
                index,
                out,
            } => self.op_object_index_get(addr, slot, index, out),
            Kind::ObjectIndexSet {
                target,
                slot,
                index,
                value,
            } => self.op_object_index_set(target, slot, index, value),
            Kind::IndexGet { target, index, out } => self.op_index_get(target, index, out),
            Kind::IndexSlice {
                target,
                start,
                end,
                out,
            } => self.op_index_slice(target, start, end, out),
            Kind::IndexSet {
                target,
                index,
                value,
            } => self.op_index_set(target, index, value),
            Kind::IterNew { source, out } => self.op_iter_new(source, out),
            Kind::IterNext { addr, jump, out } => self.op_iter_next(addr, jump, out),
            Kind::TupleIndexGetAt { addr, index, out } => {
                let value = self.stack.at(addr).clone();
                let tuple = value
                    .as_tuple()
                    .ok_or_else(|| VmError::new(VmErrorKind::expected("tuple", &value)))?;

                let value = tuple.get(index).cloned().ok_or_else(|| {
                    VmError::new(VmErrorKind::IndexOutOfBounds {
                        index: index as i64,
                        len: tuple.len(),
                    })
                })?;

                drop(tuple);
                self.store(out, value)?;
                Ok(None)
            }
            Kind::TupleIndexSet {
                target,
                index,
                value,
            } => {
                let value = self.stack.at(value).clone();
                let target_value = self.stack.at(target).clone();

                let mut tuple = target_value
                    .as_any()
                    .and_then(|object| object.borrow_mut::<Tuple>().ok())
                    .ok_or_else(|| VmError::new(VmErrorKind::expected("tuple", &target_value)))?;

                let len = tuple.len();

                let slot = tuple.get_mut(index).ok_or_else(|| {
                    VmError::new(VmErrorKind::IndexOutOfBounds {
                        index: index as i64,
                        len,
                    })
                })?;

                self.worklist.replace(slot, value);
                Ok(None)
            }
            Kind::Range { range, out } => self.op_range(range, out),
            Kind::GlobalGet { slot, out } => {
                let value = self.globals.get(slot)?;

                let value = if value.is_empty() {
                    match self.unit.global(slot) {
                        Some(init) => {
                            let value = Value::from(init);
                            self.globals.set(slot, value.clone())?;
                            value
                        }
                        // A slot the host never wrote reads as `null`, because
                        // expression evaluation propagates missing values as
                        // `null` (`docs/hola/expressions.md` §5.2). The value
                        // is cached so repeated reads and host inspection agree.
                        None => {
                            let value = Value::null();
                            self.globals.set(slot, value.clone())?;
                            value
                        }
                    }
                } else {
                    value
                };

                self.store(out, value)?;
                Ok(None)
            }
            Kind::GlobalSet { slot, value } => {
                let value = self.stack.at(value).clone();
                self.globals.set(slot, value)?;
                Ok(None)
            }
            Kind::String { slot, out } => {
                let value = self
                    .unit
                    .string(slot)
                    .ok_or_else(|| VmError::new(VmErrorKind::MissingStaticString { slot }))?;

                self.store(out, Value::string(value.as_str()))?;
                Ok(None)
            }
            Kind::StringConcat {
                addr,
                len,
                size_hint: _,
                out,
            } => {
                let mut buffer = std::string::String::new();

                for value in self.stack.slice_at(addr, len)? {
                    match value.as_string() {
                        Some(value) => buffer.push_str(value.as_str()),
                        None => {
                            return Err(VmError::new(VmErrorKind::ExpectedType {
                                expected: "string",
                                actual: value.type_info(),
                            }))
                        }
                    }
                }

                self.store(out, Value::string(buffer))?;
                Ok(None)
            }
            Kind::Format {
                spec,
                addr,
                count,
                out,
            } => {
                let template = self
                    .unit
                    .string(spec)
                    .ok_or_else(|| VmError::new(VmErrorKind::MissingStaticString { slot: spec }))?;

                let template = template.as_str().to_owned();
                let values = self.stack.slice_at(addr, count)?;
                let formatted = format::format(&template, values)?;

                self.store(out, Value::string(formatted))?;
                Ok(None)
            }
            Kind::Arithmetic { op, a, b, out } => {
                let a = self.stack.at(a).clone();
                let b = self.stack.at(b).clone();
                let value = ops::arithmetic(self, op, a, b)?;
                self.store(out, value)?;
                Ok(None)
            }
            Kind::Bitwise { op, a, b, out } => {
                let a = self.stack.at(a).clone();
                let b = self.stack.at(b).clone();
                let value = ops::bitwise(self, op, a, b)?;
                self.store(out, value)?;
                Ok(None)
            }
            Kind::Shift { op, a, b, out } => {
                let a = self.stack.at(a).clone();
                let b = self.stack.at(b).clone();
                let value = ops::shift(self, op, a, b)?;
                self.store(out, value)?;
                Ok(None)
            }
            Kind::AssignArithmetic { op, target, value } => {
                let a = self.stack.at(target).clone();
                let b = self.stack.at(value).clone();
                let value = ops::arithmetic(self, op, a, b)?;
                self.stack
                    .store_with(target.output(), value, &mut self.worklist)?;
                Ok(None)
            }
            Kind::AssignBitwise { op, target, value } => {
                let a = self.stack.at(target).clone();
                let b = self.stack.at(value).clone();
                let value = ops::bitwise(self, op, a, b)?;
                self.stack
                    .store_with(target.output(), value, &mut self.worklist)?;
                Ok(None)
            }
            Kind::AssignShift { op, target, value } => {
                let a = self.stack.at(target).clone();
                let b = self.stack.at(value).clone();
                let value = ops::shift(self, op, a, b)?;
                self.stack
                    .store_with(target.output(), value, &mut self.worklist)?;
                Ok(None)
            }
            Kind::Op { op, a, b, out } => {
                let a = self.stack.at(a).clone();
                let b = self.stack.at(b).clone();
                let value = ops::binary(self, op, a, b)?;
                self.store(out, value)?;
                Ok(None)
            }
            Kind::Not { addr, out } => {
                let value = Value::bool(!ops::is_truthy(self.stack.at(addr)));
                self.store(out, value)?;
                Ok(None)
            }
            Kind::Neg { addr, out } => {
                let value = self.stack.at(addr).clone();
                let value = ops::neg(self, value)?;
                self.store(out, value)?;
                Ok(None)
            }
            Kind::Try { addr, out } => {
                let value = self.stack.at(addr).clone();

                // A panic is raised by `try`, the way rune's `?` re-raises a
                // failed `Result`. Result/Option and `Protocol::TRY` arrive
                // with protocol dispatch (P3).
                if let Some(object) = value.as_any() {
                    if let Ok(panic) = object.borrow_ref::<Panic>() {
                        return Err(VmError::panic(panic.clone()));
                    }
                }

                match ProtocolCaller::call(self, &Protocol::TRY, value.clone(), &[])? {
                    Some(value) => self.store(out, value)?,
                    None => self.store(out, value)?,
                }

                Ok(None)
            }
            Kind::Panic { reason } => Err(VmError::panic(Panic::from_reason(reason))),
            Kind::MatchType { .. } | Kind::MatchSequence { .. } | Kind::MatchObject { .. } => {
                Err(VmError::unimplemented("pattern matching (P3)"))
            }
            Kind::PushHandler { label, out } => {
                self.handlers.push(Handler {
                    label,
                    out,
                    stack_len: self.stack.len(),
                    frame_depth: self.call_frames.len(),
                });
                Ok(None)
            }
            Kind::PopHandler => {
                self.handlers.pop();
                Ok(None)
            }
            Kind::Raise { addr } => {
                let value = self.stack.at(addr).clone();
                Err(VmError::raised(value))
            }
            Kind::BeginTransaction => {
                self.transactions.push(self.globals.snapshot()?);
                Ok(None)
            }
            Kind::CommitTransaction => {
                self.transactions.pop();
                Ok(None)
            }
            Kind::RollbackTransaction => {
                if let Some(snapshot) = self.transactions.pop() {
                    self.globals.restore(snapshot)?;
                }
                Ok(None)
            }
            Kind::Await { addr, out } => self.op_await(addr, out),
            Kind::Yield { addr, out } => {
                let value = self.stack.at(addr).clone();
                Ok(Some(VmHalt::Yielded(value, out)))
            }
            Kind::YieldUnit { out } => Ok(Some(VmHalt::Yielded(Value::unit(), out))),
            Kind::CallAssociated {
                hash,
                addr,
                args,
                out,
            } => {
                // The instance is the first of the arguments at `addr`.
                let target = self.stack.at(addr).clone();
                let associated = Hash::associated_function(target.type_hash(), hash);

                if self.unit.function(&associated).is_some()
                    || self.context.get(&associated).is_some()
                {
                    return self.op_call(associated, addr, args, out, at, diagnostics);
                }

                // Built-in protocols are not registered as functions, so an
                // associated call can also name one of them (this is how a
                // compiled loop asks a list for `next`).
                let Some(protocol) = Protocol::from_hash(hash) else {
                    return Err(self.missing_function(associated));
                };

                let mut values = Vec::with_capacity(args.saturating_sub(1));

                for index in 1..args {
                    values.push(self.stack.at(Address::new(addr.offset() + index)).clone());
                }

                match ProtocolCaller::call(self, protocol, target, &values)? {
                    Some(value) => {
                        self.store(out, value)?;
                        Ok(None)
                    }
                    None => Err(self.missing_function(associated)),
                }
            }
            Kind::LoadInstanceFn { addr, hash, out } => {
                let target = self.stack.at(addr).clone();
                let associated = Hash::associated_function(target.type_hash(), hash);
                self.store(out, Value::type_value(Type::new(associated)))?;
                Ok(None)
            }
            Kind::Closure {
                hash,
                addr,
                count,
                out,
            } => self.op_closure(hash, addr, count, out),
            Kind::Environment { addr, count, out } => {
                let values = self.take_range(addr, count)?;
                self.store(out, Value::tuple(values))?;
                Ok(None)
            }
        }
    }

    // -- calls and frames -------------------------------------------------

    /// Await the future at `addr`.
    ///
    /// An unstarted execution is spliced into this machine as an ordinary call
    /// frame (rune's optimisation), so awaiting an async call costs no nested
    /// machine. Anything else halts with `VmHalt::Awaited` and the driver polls
    /// it.
    /// `await` a value, or pass it through when it is already a value.
    ///
    /// This is the one deliberate HOLA dialect choice in the instruction set
    /// (`docs/hola/vm-async.md` §3): the language has no `async`/`await`, so the
    /// compiler puts an `Await` after every command and the instruction means
    /// **"wait if it is not ready"**. A command which returned a plain value
    /// costs one instruction and stores it again; a command which returned a
    /// `Future` suspends here.
    fn op_await(&mut self, addr: Address, out: Output) -> Result<Option<VmHalt>, VmError> {
        let value = self.stack.at(addr).clone();

        // A scalar, a container, a function — anything which is not a future is
        // already the answer.
        let taken = match value.as_any() {
            Some(object) => match object.borrow_mut::<Future>() {
                Ok(mut future) => future.take(),
                Err(..) => None,
            },
            None => None,
        };

        let Some(mut future) = taken else {
            // Not a future, or a `Future` handle which was already taken (there
            // is nothing to wait for and nothing to pass through — the latter
            // cannot be told apart from a plain value here, so it passes
            // through, which is what a program would want anyway).
            self.store(out, value)?;
            return Ok(None);
        };

        if let Some(nested) = future.take_unstarted_vm() {
            self.splice_call(nested, out)?;
            return Ok(None);
        }

        Ok(Some(VmHalt::Awaited(Awaited::Future { future, out })))
    }

    /// Splice an unstarted machine into this one as a call frame.
    ///
    /// The values it holds become the arguments of the frame, which is what
    /// keeps awaiting an async call from needing a nested machine.
    pub(crate) fn splice_call(&mut self, mut vm: Vm, out: Output) -> Result<(), VmError> {
        let top = self.stack.push_frame_from(vm.stack_mut());
        let ip = std::mem::replace(&mut self.ip, vm.ip);

        self.call_frames.push(CallFrame {
            ip,
            top,
            isolated: Isolated::None,
            out: Some(out),
        });

        Ok(())
    }

    /// Build a machine which has not run yet, for an async call.
    fn spawn_vm(&self, offset: usize, addr: Address, args: usize) -> Result<Vm, VmError> {
        let values = self.stack.slice_at(addr, args)?.to_vec();

        let mut vm = Vm::new(self.context.clone(), self.unit.clone())
            .with_globals(self.globals.clone())
            // The machines one execution nests draw from the same permits, so a
            // program cannot escape the bound by nesting (`budget` module docs).
            .with_budget(self.budget.clone());

        for value in values {
            vm.stack.push(value);
        }

        vm.ip = offset;
        vm.call_frames.push(CallFrame {
            ip: offset,
            top: 0,
            isolated: Isolated::Isolated,
            out: None,
        });

        Ok(vm)
    }

    /// Build a closure from the captured values at `addr`.
    fn op_closure(
        &mut self,
        hash: Hash,
        addr: Address,
        count: usize,
        out: Output,
    ) -> Result<Option<VmHalt>, VmError> {
        let info = *self
            .unit
            .function(&hash)
            .ok_or_else(|| self.missing_function(hash))?;

        let UnitFn::Offset {
            offset,
            call,
            args,
            captures,
        } = info;

        match captures {
            Some(expected) if expected == count => {}
            Some(expected) => {
                return Err(VmError::new(VmErrorKind::BadArgumentCount {
                    expected: hola_bytecode::handler::Arity::Exact(expected),
                    actual: count,
                }))
            }
            None => {
                return Err(VmError::new(VmErrorKind::BadArgumentCount {
                    expected: hola_bytecode::handler::Arity::Exact(0),
                    actual: count,
                }))
            }
        }

        let environment = self.take_range(addr, count)?;

        let function = Function::from_vm_closure(
            self.context.clone(),
            self.unit.clone(),
            self.globals.clone(),
            offset,
            call,
            args,
            environment,
            hash,
        );

        self.store(
            out,
            Value::any(hola_bytecode::any_obj::AnyObj::new(function)),
        )?;

        Ok(None)
    }

    fn op_call(
        &mut self,
        hash: Hash,
        addr: Address,
        args: usize,
        out: Output,
        at: usize,
        diagnostics: &mut Option<&mut dyn VmDiagnostics>,
    ) -> Result<Option<VmHalt>, VmError> {
        if let Some(diagnostics) = diagnostics.as_deref_mut() {
            diagnostics.function_used(&self.context, hash, at)?;
        }

        if let Some(info) = self.unit.function(&hash).copied() {
            if info.captures().is_some() {
                return Err(VmError::new(VmErrorKind::MissingEnvironment { hash }));
            }

            if args != info.args() {
                return Err(VmError::new(VmErrorKind::BadArgumentCount {
                    expected: hola_bytecode::handler::Arity::Exact(info.args()),
                    actual: args,
                }));
            }

            return self.call_offset_fn(
                info.offset(),
                info.call(),
                addr,
                args,
                Isolated::None,
                out,
            );
        }

        if let Some(handler) = self.context.get(&hash).cloned() {
            self.call_handler_at(&handler, addr, args, out)?;
            return Ok(None);
        }

        Err(self.missing_function(hash))
    }

    /// The error for a call to a function nothing answers to.
    ///
    /// The compiler records the dotted name of every call site, so the message
    /// can name the function instead of showing the hash it searched for.
    fn missing_function(&self, hash: Hash) -> VmError {
        VmError::new(VmErrorKind::MissingFunction {
            hash,
            name: self.unit.name(hash).map(ToOwned::to_owned),
        })
    }

    fn op_call_fn(
        &mut self,
        function: Address,
        addr: Address,
        args: usize,
        out: Output,
    ) -> Result<Option<VmHalt>, VmError> {
        let value = self.stack.at(function).clone();

        // `LoadInstanceFn` produces the associated function's hash wrapped in a
        // type; calling it dispatches to that function with the instance as the
        // first argument (rune does the same).
        if let Some(Inline::Type(ty)) = value.as_inline() {
            return self.op_call(
                ty.type_hash(),
                addr,
                args,
                out,
                self.ip,
                &mut std::option::Option::None,
            );
        }

        let function = {
            let object = value
                .as_any()
                .ok_or_else(|| VmError::new(VmErrorKind::expected("function", &value)))?;

            object
                .borrow_ref::<Function>()
                .map_err(|_| VmError::new(VmErrorKind::expected("function", &value)))?
                .clone()
        };

        function.call_with_vm(self, addr, args, out)
    }

    pub(crate) fn call_offset_fn(
        &mut self,
        offset: usize,
        call: Call,
        addr: Address,
        args: usize,
        isolated: Isolated,
        out: Output,
    ) -> Result<Option<VmHalt>, VmError> {
        match call {
            Call::Immediate => {
                self.push_call_frame(offset, addr, args, isolated, out)?;
                Ok(None)
            }
            Call::Async => {
                let vm = self.spawn_vm(offset, addr, args)?;
                let future = Future::from_execution(VmExecution::new(vm));
                self.store(out, Value::any(AnyObj::new(future)))?;
                Ok(None)
            }
            Call::Stream => {
                let vm = self.spawn_vm(offset, addr, args)?;
                self.store(out, Value::any(AnyObj::new(Stream::new(vm))))?;
                Ok(None)
            }
            Call::Generator => {
                let vm = self.spawn_vm(offset, addr, args)?;
                self.store(out, Value::any(AnyObj::new(Generator::new(vm))))?;
                Ok(None)
            }
            _ => Err(VmError::unimplemented("unknown calling convention")),
        }
    }

    /// Push a call frame, handing it the arguments at `addr`.
    pub(crate) fn push_call_frame(
        &mut self,
        offset: usize,
        addr: Address,
        args: usize,
        isolated: Isolated,
        out: Output,
    ) -> Result<(), VmError> {
        let top = self.stack.swap_top(addr, args)?;
        let ip = std::mem::replace(&mut self.ip, offset);

        self.call_frames.push(CallFrame {
            ip,
            top,
            isolated,
            out: Some(out),
        });

        Ok(())
    }

    /// Pop the current call frame, returning whether it was the machine's entry
    /// and where its return value goes.
    pub(crate) fn pop_call_frame(&mut self) -> Result<(Isolated, Option<Output>), VmError> {
        let Some(frame) = self.call_frames.pop() else {
            self.stack.pop_stack_top(0, &mut self.worklist);
            return Ok((Isolated::Isolated, None));
        };

        self.stack.pop_stack_top(frame.top, &mut self.worklist);
        self.ip = frame.ip;

        Ok((frame.isolated, frame.out))
    }

    /// Pop a call frame without checking for isolation, for internal calls.
    ///
    /// Part of the rune-shaped API: `splice_call` (P5) uses it when an awaited
    /// call is spliced in as a normal frame.
    #[allow(dead_code)]
    pub(crate) fn pop_call_frame_from_call(&mut self) -> Result<Option<usize>, VmError> {
        let Some(frame) = self.call_frames.pop() else {
            return Ok(None);
        };

        self.stack.pop_stack_top(frame.top, &mut self.worklist);
        Ok(Some(std::mem::replace(&mut self.ip, frame.ip)))
    }

    fn op_return(&mut self, value: Value) -> Result<Option<VmHalt>, VmError> {
        let (isolated, out) = self.pop_call_frame()?;

        let out = match out {
            Some(out) => {
                self.store(out, value)?;
                out
            }
            None => {
                let addr = self.stack.push(value);
                addr.output()
            }
        };

        if isolated.is_isolated() {
            Ok(Some(VmHalt::Exited(out.as_addr())))
        } else {
            Ok(None)
        }
    }

    fn lookup_function_by_hash(&self, hash: Hash) -> Result<Value, VmError> {
        if let Some(info) = self.unit.function(&hash).copied() {
            return Ok(Value::any(hola_bytecode::any_obj::AnyObj::new(
                Function::from_offset(
                    self.context.clone(),
                    self.unit.clone(),
                    self.globals.clone(),
                    info.offset(),
                    info.call(),
                    info.args(),
                    hash,
                ),
            )));
        }

        if let Some(handler) = self.context.get(&hash).cloned() {
            return Ok(Value::any(hola_bytecode::any_obj::AnyObj::new(
                Function::from_handler(handler, hash),
            )));
        }

        Err(self.missing_function(hash))
    }

    // -- containers ------------------------------------------------------

    fn op_tuple(&mut self, addrs: &[Address], out: Output) -> Result<Option<VmHalt>, VmError> {
        let mut values = Vec::with_capacity(addrs.len());

        for addr in addrs {
            values.push(self.take(*addr)?);
        }

        self.store(out, Value::tuple(values))?;
        Ok(None)
    }

    fn op_object(
        &mut self,
        addr: Address,
        slot: usize,
        out: Output,
    ) -> Result<Option<VmHalt>, VmError> {
        let unit = self.unit.clone();
        let keys = unit
            .object_keys(slot)
            .ok_or_else(|| VmError::new(VmErrorKind::MissingObjectKeys { slot }))?;

        let values = self.take_range(addr, keys.len())?;
        let mut object = Object::with_capacity(keys.len());

        for (key, value) in keys.iter().zip(values) {
            object.insert(key.as_str(), value);
        }

        self.store(out, Value::object(object))?;
        Ok(None)
    }

    fn op_object_index_get(
        &mut self,
        addr: Address,
        slot: usize,
        index: usize,
        out: Output,
    ) -> Result<Option<VmHalt>, VmError> {
        let unit = self.unit.clone();
        let keys = unit
            .object_keys(slot)
            .ok_or_else(|| VmError::new(VmErrorKind::MissingObjectKeys { slot }))?;

        let key = keys
            .get(index)
            .ok_or_else(|| VmError::new(VmErrorKind::MissingObjectKeys { slot }))?;

        let target = self.stack.at(addr).clone();
        let value = match target.as_object() {
            Some(object) => object.get(key).cloned().unwrap_or_else(Value::null),
            // A missing object propagates as `null` (`expressions.md` §5.2).
            None if target.is_null() => Value::null(),
            None => return Err(VmError::new(VmErrorKind::expected("object", &target))),
        };

        self.store(out, value)?;
        Ok(None)
    }

    fn op_object_index_set(
        &mut self,
        target: Address,
        slot: usize,
        index: usize,
        value: Address,
    ) -> Result<Option<VmHalt>, VmError> {
        let unit = self.unit.clone();
        let keys = unit
            .object_keys(slot)
            .ok_or_else(|| VmError::new(VmErrorKind::MissingObjectKeys { slot }))?;

        let key = keys
            .get(index)
            .ok_or_else(|| VmError::new(VmErrorKind::MissingObjectKeys { slot }))?;

        let value = self.stack.at(value).clone();
        let object_value = self.stack.at(target).clone();

        let mut object = object_value
            .as_object_mut()
            .ok_or_else(|| VmError::new(VmErrorKind::expected("object", &object_value)))?;

        match object.get_mut(key) {
            Some(slot) => self.worklist.replace(slot, value),
            None => {
                object.insert(key.as_str(), value);
            }
        }

        Ok(None)
    }

    fn op_index_get(
        &mut self,
        target: Address,
        index: Address,
        out: Output,
    ) -> Result<Option<VmHalt>, VmError> {
        let target_value = self.stack.at(target).clone();
        let index_value = self.stack.at(index).clone();

        // HOLA: indexing a missing value propagates `null`
        // (`docs/hola/expressions.md` §5.2).
        if target_value.is_null() {
            self.store(out, Value::null())?;
            return Ok(None);
        }

        let target_info = target_value.type_info();
        let index_info = index_value.type_info();

        match ProtocolCaller::call(self, &Protocol::INDEX_GET, target_value, &[index_value])? {
            Some(value) => {
                self.store(out, value)?;
                Ok(None)
            }
            None => Err(VmError::new(VmErrorKind::UnsupportedIndexGet {
                target: target_info,
                index: index_info,
            })),
        }
    }

    fn op_index_slice(
        &mut self,
        target: Address,
        start: Option<Address>,
        end: Option<Address>,
        out: Output,
    ) -> Result<Option<VmHalt>, VmError> {
        let value = self.stack.at(target).clone();

        // A bound is an ordinary expression, so it can be missing too. Reading
        // `null` as "the default" is what a slice of a missing value needs;
        // §5.2's propagation already answered the target.
        let bound = |vm: &mut Self, addr: Option<Address>| -> Result<Option<i64>, VmError> {
            let Some(addr) = addr else {
                return Ok(None);
            };

            let value = vm.stack.at(addr).clone();

            if value.is_null() {
                return Ok(None);
            }

            match value.as_signed() {
                Some(bound) => Ok(Some(bound)),
                None => Err(VmError::new(VmErrorKind::ExpectedType {
                    expected: "int",
                    actual: value.type_info(),
                })),
            }
        };

        let start = bound(self, start)?;
        let end = bound(self, end)?;

        let sliced = hola_bytecode::convert::slice(&value, start, end).map_err(|error| {
            VmError::new(VmErrorKind::ExpectedType {
                expected: "string, list or tuple",
                actual: error.actual,
            })
        })?;

        self.store(out, sliced)?;
        Ok(None)
    }

    fn op_index_set(
        &mut self,
        target: Address,
        index: Address,
        value: Address,
    ) -> Result<Option<VmHalt>, VmError> {
        let target_value = self.stack.at(target).clone();
        let index_value = self.stack.at(index).clone();
        let value = self.stack.at(value).clone();

        let target_info = target_value.type_info();
        let index_info = index_value.type_info();

        match ProtocolCaller::call(
            self,
            &Protocol::INDEX_SET,
            target_value,
            &[index_value, value],
        )? {
            Some(_) => Ok(None),
            None => Err(VmError::new(VmErrorKind::UnsupportedIndexSet {
                target: target_info,
                index: index_info,
            })),
        }
    }

    /// Advance the iterator at `addr` by one step.
    ///
    /// The value is the `Opt` produced by `Protocol::NEXT`: `Some(value)` stores
    /// the element and continues, `None` jumps past the loop. This is rune's
    /// contract; the compiler emits it from `Foreach`-like constructs.
    fn op_vec_push(&mut self, target: Address, value: Address) -> Result<Option<VmHalt>, VmError> {
        let target_value = self.stack.at(target).clone();
        let value = self.stack.at(value).clone();

        let mut list = target_value
            .as_vec_mut()
            .ok_or_else(|| VmError::new(VmErrorKind::expected("list", &target_value)))?;

        list.push(value);
        Ok(None)
    }

    fn op_iter_new(&mut self, source: Address, out: Output) -> Result<Option<VmHalt>, VmError> {
        let value = self.stack.at(source).clone();

        // `Each.over` is a collection, not a string: a string is one value, so
        // iterating its characters is a different operation (`flow.md` §3.1).
        if !(value.is_vec() || value.is_tuple() || value.is_range()) {
            return Err(VmError::new(VmErrorKind::expected("list", &value)));
        }

        self.store(out, Value::iter(value))?;
        Ok(None)
    }

    fn op_iter_next(
        &mut self,
        addr: Address,
        jump: usize,
        out: Output,
    ) -> Result<Option<VmHalt>, VmError> {
        let value = self.stack.at(addr).clone();

        if value.is_iter() {
            let next = {
                let mut iter = value.as_iter_mut().expect("checked above");
                iter.next()
            };

            match next {
                Some(element) => self.store(out, element)?,
                None => self.ip = self.unit.translate(jump)?,
            }

            return Ok(None);
        }

        let opt = value
            .as_any()
            .and_then(|object| object.borrow_ref::<Opt>().ok())
            .ok_or_else(|| {
                VmError::new(VmErrorKind::UnsupportedUnaryOperation {
                    op: "iter-next",
                    value: value.type_info(),
                })
            })?;

        let Some(element) = opt.as_ref().cloned() else {
            self.ip = self.unit.translate(jump)?;
            return Ok(None);
        };

        drop(opt);
        self.store(out, element)?;
        Ok(None)
    }

    fn op_range(
        &mut self,
        range: hola_bytecode::inst::InstRange,
        out: Output,
    ) -> Result<Option<VmHalt>, VmError> {
        use hola_bytecode::inst::InstRange;

        let read = |value: &Value| -> Result<Option<i64>, VmError> {
            match value.as_signed() {
                Some(value) => Ok(Some(value)),
                None => Err(VmError::new(VmErrorKind::expected("int", value))),
            }
        };

        let range = match range {
            InstRange::RangeFrom { start } => Range::new(read(self.stack.at(start))?, None, false),
            InstRange::RangeFull => Range::new(None, None, false),
            InstRange::RangeInclusive { start, end } => {
                Range::new(read(self.stack.at(start))?, read(self.stack.at(end))?, true)
            }
            InstRange::RangeToInclusive { end } => {
                Range::new(None, read(self.stack.at(end))?, true)
            }
            InstRange::RangeTo { end } => Range::new(None, read(self.stack.at(end))?, false),
            InstRange::Range { start, end } => Range::new(
                read(self.stack.at(start))?,
                read(self.stack.at(end))?,
                false,
            ),
        };

        self.store(out, Value::range(range))?;
        Ok(None)
    }

    // -- helpers ---------------------------------------------------------

    pub(crate) fn store(&mut self, out: Output, value: Value) -> Result<(), VmError> {
        self.stack.store_with(out, value, &mut self.worklist)?;
        Ok(())
    }

    fn take(&mut self, addr: Address) -> Result<Value, VmError> {
        Ok(self.stack.at_mut(addr)?.take())
    }

    fn take_range(&mut self, addr: Address, count: usize) -> Result<Vec<Value>, VmError> {
        if count == 0 {
            return Ok(Vec::new());
        }

        let values = self.stack.slice_at_mut(addr, count)?;
        Ok(values.iter_mut().map(Value::take).collect())
    }

    fn dismantle_clear(&mut self) {
        self.stack.dismantle_clear(&mut self.worklist);
    }

    /// Pop every frame, recording where each one was called from, and clear the
    /// stack.
    ///
    /// The machine is left reusable — which is what makes a failed `execute`
    /// not leak values into the next one — and the error carries the call chain
    /// as [`TraceFrame`]s.
    fn unwind(&mut self, mut error: VmError) -> VmError {
        while let Some(frame) = self.call_frames.pop() {
            // The frame the host entered through is not a call site, so it does
            // not contribute a trace entry.
            if !frame.isolated.is_isolated() {
                error.push_frame(TraceFrame {
                    ip: frame.ip,
                    span: self.unit.span_at(frame.ip),
                    location: self.unit.location_at(frame.ip).map(str::to_owned),
                });
            }

            self.stack.pop_stack_top(frame.top, &mut self.worklist);
            self.ip = frame.ip;
        }

        self.stack.dismantle_clear(&mut self.worklist);
        self.handlers.clear();
        self.transactions.clear();
        self.ip = 0;

        error
    }
}

impl ProtocolCaller for Vm {
    fn call(
        &mut self,
        protocol: &'static Protocol,
        target: Value,
        args: &[Value],
    ) -> Result<Option<Value>, VmError> {
        let hash = Hash::associated_function(target.type_hash(), protocol.hash);

        // A host-registered implementation wins, which lets a host extend even
        // a built-in type.
        if let Some(handler) = self.context.get(&hash).cloned() {
            return Ok(Some(self.call_handler(handler, target, args)?));
        }

        hola_bytecode::protocol_impl::call_builtin(protocol, &target, args)
    }
}

impl Vm {
    /// Call a native handler with `target` as its first argument.
    ///
    /// The arguments are placed on the stack above the current frame, which is
    /// exactly how a call from an instruction would hand them over, and the
    /// scratch area is taken apart afterwards.
    fn call_handler(
        &mut self,
        handler: FunctionHandler,
        target: Value,
        args: &[Value],
    ) -> Result<Value, VmError> {
        let base = self.stack.push(target);

        for arg in args {
            self.stack.push(arg.clone());
        }

        let out = self.stack.push(Value::empty());

        let result = self.call_handler_at(&handler, base, 1 + args.len(), out.output());
        let value = self.stack.at(out).clone();

        self.stack.dismantle_to(base, &mut self.worklist);
        result?;

        Ok(value)
    }
}

impl Drop for Vm {
    fn drop(&mut self) {
        // The values the machine is holding are taken apart iteratively, so a
        // deeply nested program does not unwind through the native stack when
        // the machine is dropped.
        self.dismantle_clear();
        self.call_frames.clear();
        self.globals = Globals::empty();
    }
}

/// The capabilities a handler gets while a machine is running.
///
/// This is the whole of what a native function may do to the execution: reach
/// the global slots, take budget, observe cancellation. It cannot touch the
/// instruction pointer, the frames or the unit, which is what keeps a buggy
/// host from corrupting the machine (`docs/hola/io-objects.md` §8).
struct VmHost<'a> {
    globals: &'a Globals,
    budget: &'a Budget,
    cancel: &'a CancelFlag,
    blocking: Option<&'a Arc<dyn BlockingExecutor>>,
}

impl HostCtx for VmHost<'_> {
    #[inline]
    fn global_get(&self, slot: usize) -> Option<Value> {
        self.globals.get(slot).ok()
    }

    #[inline]
    fn global_set(&self, slot: usize, value: Value) -> bool {
        self.globals.set(slot, value).is_ok()
    }

    #[inline]
    fn consume(&self, units: usize) -> bool {
        self.budget.consume(units)
    }

    #[inline]
    fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    #[inline]
    fn future(&self, future: HostFuture) -> Option<Value> {
        Some(Value::any(AnyObj::new(
            crate::future::Future::from_host_future(future),
        )))
    }

    fn blocking(&self, work: BlockingWork) -> Option<Value> {
        // Without an executor the work still has to happen: the machine is
        // being driven synchronously (a CLI, a test), so running it here is the
        // only thing that can be done — and it is what the caller asked for.
        let future = match self.blocking {
            Some(executor) => executor.spawn(work),
            None => HostFuture::new(async move { work() }),
        };

        self.future(future)
    }
}
