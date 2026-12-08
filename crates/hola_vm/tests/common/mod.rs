//! Shared helpers for the VM's integration tests.
//!
//! The VM is tested independently of the compiler: every test assembles a
//! [`Unit`] by hand with [`Asm`] and runs it. This module is the single
//! assembler and the single set of assertions, so a test file contains only the
//! program it is about.
//!
//! # Example
//!
//! ```ignore
//! mod common;
//! use common::*;
//!
//! #[test]
//! fn adds_two_numbers() {
//!     let mut asm = Asm::new();
//!     let main = asm.function("main", 0, Call::Immediate);
//!     asm.allocate(3);
//!     asm.store_int(2, 0);
//!     asm.store_int(3, 1);
//!     asm.arith(InstArithmeticOp::Add, 0, 1, 2);
//!     asm.ret(2);
//!     asm.entry("main");
//!
//!     assert_eq!(run(asm.finish(), vec![]).unwrap(), Value::integer(5));
//! }
//! ```

#![allow(dead_code, unused_imports)]

use std::future::Future as StdFuture;
use std::task::Waker;

pub use hola_bytecode::any_obj::{AnyObj, TypeInfo};
pub use hola_bytecode::const_value::ConstValue;
pub use hola_bytecode::dismantle::{Dismantle, Handover};
pub use hola_bytecode::error::{HaltedInfo, TraceFrame, VmError, VmErrorKind};
pub use hola_bytecode::handler::{FunctionHandler, RuntimeContext};
pub use hola_bytecode::inst::{
    Address, Inst, InstArithmeticOp, InstBitwiseOp, InstOp, InstRange, InstShiftOp, InstValue,
    Kind, Output,
};
pub use hola_bytecode::panic::{Panic, PanicReason};
pub use hola_bytecode::stack::Stack;
pub use hola_bytecode::unit::{Call, Unit, UnitFn};
pub use hola_bytecode::value::{
    Inline, Iter, Object, Opt, Range, String as ValueString, Tuple, Value, Vec as ValueVec,
};
pub use hola_core::{Hash, Protocol};
pub use hola_vm::{
    budget, Function, Future, Generator, GeneratorState, Globals, NoVm, Panic as VmPanic,
    ProtocolCaller, Stream, Vm, VmDiagnostics, VmExecution, VmHalt, VmOutcome, VmResume,
};
pub use std::sync::Arc;

/// A label for a forward jump.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Label(u32);

/// A tiny assembler over a [`Unit`], with label patching for forward jumps.
pub struct Asm {
    /// The unit being built. Public so tests can reach the tables the assembler
    /// does not wrap (entries, locations, function names).
    pub unit: Unit,
    pending: Vec<(usize, Label)>,
    labels: Vec<(Label, usize)>,
    next_label: u32,
}

impl Asm {
    /// Start an empty unit.
    pub fn new() -> Self {
        Self {
            unit: Unit::new(),
            pending: Vec::new(),
            labels: Vec::new(),
            next_label: 0,
        }
    }

    /// Continue building an existing unit.
    pub fn from_unit(unit: Unit) -> Self {
        Self {
            unit,
            pending: Vec::new(),
            labels: Vec::new(),
            next_label: 0,
        }
    }

    /// The instruction pointer the next instruction will be at.
    pub fn ip(&self) -> usize {
        self.unit.instructions_len()
    }

    /// Emit an instruction, returning its instruction pointer.
    pub fn emit(&mut self, kind: Kind) -> usize {
        let ip = self.unit.instructions_len();
        self.unit.push_instruction(Inst::new(kind));
        ip
    }

    /// Replace an instruction previously emitted (used to patch a jump whose
    /// target depended on code emitted later).
    pub fn replace(&mut self, ip: usize, kind: Kind) {
        self.unit.replace_instruction(ip, Inst::new(kind));
    }

    /// Resolve every pending jump and return the unit.
    pub fn finish(mut self) -> Unit {
        for (ip, label) in std::mem::take(&mut self.pending) {
            let target = self
                .labels
                .iter()
                .find(|(candidate, _)| *candidate == label)
                .map(|(_, ip)| *ip)
                .unwrap_or_else(|| panic!("label {label:?} was never placed"));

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
        self.unit
    }

    // -- labels ---------------------------------------------------------

    /// Create a fresh label.
    pub fn label(&mut self) -> Label {
        let label = Label(self.next_label);
        self.next_label += 1;
        label
    }

    /// Place a label at the current instruction pointer.
    pub fn place(&mut self, label: Label) {
        let ip = self.unit.instructions_len();
        self.labels.push((label, ip));
    }

    /// Jump to a label.
    pub fn jump(&mut self, label: Label) -> usize {
        let ip = self.emit(Kind::Jump { jump: usize::MAX });
        self.pending.push((ip, label));
        ip
    }

    /// Jump to a label when the condition is truthy.
    pub fn jump_if(&mut self, cond: Address, label: Label) -> usize {
        let ip = self.emit(Kind::JumpIf {
            cond,
            jump: usize::MAX,
        });
        self.pending.push((ip, label));
        ip
    }

    /// Jump to a label when the condition is falsy.
    pub fn jump_if_not(&mut self, cond: Address, label: Label) -> usize {
        let ip = self.emit(Kind::JumpIfNot {
            cond,
            jump: usize::MAX,
        });
        self.pending.push((ip, label));
        ip
    }

    /// Jump to a label when the condition is `null`.
    pub fn jump_if_null(&mut self, cond: Address, label: Label) -> usize {
        let ip = self.emit(Kind::JumpIfNull {
            cond,
            jump: usize::MAX,
        });
        self.pending.push((ip, label));
        ip
    }

    // -- values and slots -----------------------------------------------

    /// Store an inline value.
    pub fn store(&mut self, value: InstValue, out: usize) {
        self.emit(Kind::Store {
            value,
            out: Output::keep(Address::new(out)),
        });
    }

    /// Store an integer.
    pub fn store_int(&mut self, value: i64, out: usize) {
        self.store(InstValue::Signed(value), out);
    }

    /// Store a float.
    pub fn store_float(&mut self, value: f64, out: usize) {
        self.store(InstValue::Float(value), out);
    }

    /// Store a boolean.
    pub fn store_bool(&mut self, value: bool, out: usize) {
        self.store(InstValue::Bool(value), out);
    }

    /// Store `null`.
    pub fn store_null(&mut self, out: usize) {
        self.store(InstValue::Null, out);
    }

    /// Store a static string (interned in the unit).
    pub fn store_string(&mut self, text: &str, out: usize) {
        let slot = self.unit.insert_string(text);

        self.emit(Kind::String {
            slot,
            out: Output::keep(Address::new(out)),
        });
    }

    /// Make sure the frame has `size` slots.
    pub fn allocate(&mut self, size: usize) {
        self.emit(Kind::Allocate { size });
    }

    // -- operations -----------------------------------------------------

    /// Apply an arithmetic operation.
    pub fn arith(&mut self, op: InstArithmeticOp, a: usize, b: usize, out: usize) {
        self.emit(Kind::Arithmetic {
            op,
            a: Address::new(a),
            b: Address::new(b),
            out: Output::keep(Address::new(out)),
        });
    }

    /// Apply a bitwise operation.
    pub fn bitwise(&mut self, op: InstBitwiseOp, a: usize, b: usize, out: usize) {
        self.emit(Kind::Bitwise {
            op,
            a: Address::new(a),
            b: Address::new(b),
            out: Output::keep(Address::new(out)),
        });
    }

    /// Apply a shift operation.
    pub fn shift(&mut self, op: InstShiftOp, a: usize, b: usize, out: usize) {
        self.emit(Kind::Shift {
            op,
            a: Address::new(a),
            b: Address::new(b),
            out: Output::keep(Address::new(out)),
        });
    }

    /// Apply an arithmetic operation in place.
    pub fn assign_arith(&mut self, op: InstArithmeticOp, target: usize, value: usize) {
        self.emit(Kind::AssignArithmetic {
            op,
            target: Address::new(target),
            value: Address::new(value),
        });
    }

    /// Apply a bitwise operation in place.
    pub fn assign_bitwise(&mut self, op: InstBitwiseOp, target: usize, value: usize) {
        self.emit(Kind::AssignBitwise {
            op,
            target: Address::new(target),
            value: Address::new(value),
        });
    }

    /// Apply a shift operation in place.
    pub fn assign_shift(&mut self, op: InstShiftOp, target: usize, value: usize) {
        self.emit(Kind::AssignShift {
            op,
            target: Address::new(target),
            value: Address::new(value),
        });
    }

    /// Apply a protocol-dispatched binary operation.
    pub fn op(&mut self, op: InstOp, a: usize, b: usize, out: usize) {
        self.emit(Kind::Op {
            op,
            a: Address::new(a),
            b: Address::new(b),
            out: Output::keep(Address::new(out)),
        });
    }

    /// Negate a value.
    pub fn neg(&mut self, addr: usize, out: usize) {
        self.emit(Kind::Neg {
            addr: Address::new(addr),
            out: Output::keep(Address::new(out)),
        });
    }

    /// Logical negation of a value.
    pub fn not(&mut self, addr: usize, out: usize) {
        self.emit(Kind::Not {
            addr: Address::new(addr),
            out: Output::keep(Address::new(out)),
        });
    }

    /// Build a list from `count` values at `addr`.
    pub fn vec(&mut self, addr: usize, count: usize, out: usize) {
        self.emit(Kind::Vec {
            addr: Address::new(addr),
            count,
            out: Output::keep(Address::new(out)),
        });
    }

    /// Build a tuple from `count` values at `addr`.
    pub fn tuple(&mut self, addr: usize, count: usize, out: usize) {
        self.emit(Kind::Tuple {
            addr: Address::new(addr),
            count,
            out: Output::keep(Address::new(out)),
        });
    }

    /// Build an object with the interned key set `slot`.
    pub fn object(&mut self, addr: usize, slot: usize, out: usize) {
        self.emit(Kind::Object {
            addr: Address::new(addr),
            slot,
            out: Output::keep(Address::new(out)),
        });
    }

    /// Read a field of an object through a static key set.
    pub fn object_get(&mut self, addr: usize, slot: usize, index: usize, out: usize) {
        self.emit(Kind::ObjectIndexGetAt {
            addr: Address::new(addr),
            slot,
            index,
            out: Output::keep(Address::new(out)),
        });
    }

    /// Write a field of an object through a static key set.
    pub fn object_set(&mut self, target: usize, slot: usize, index: usize, value: usize) {
        self.emit(Kind::ObjectIndexSet {
            target: Address::new(target),
            slot,
            index,
            value: Address::new(value),
        });
    }

    /// Read `target[index]`.
    pub fn index_get(&mut self, target: usize, index: usize, out: usize) {
        self.emit(Kind::IndexGet {
            target: Address::new(target),
            index: Address::new(index),
            out: Output::keep(Address::new(out)),
        });
    }

    /// Write `target[index] = value`.
    pub fn index_set(&mut self, target: usize, index: usize, value: usize) {
        self.emit(Kind::IndexSet {
            target: Address::new(target),
            index: Address::new(index),
            value: Address::new(value),
        });
    }

    /// Read a tuple element.
    pub fn tuple_get(&mut self, addr: usize, index: usize, out: usize) {
        self.emit(Kind::TupleIndexGetAt {
            addr: Address::new(addr),
            index,
            out: Output::keep(Address::new(out)),
        });
    }

    /// Write a tuple element.
    pub fn tuple_set(&mut self, target: usize, index: usize, value: usize) {
        self.emit(Kind::TupleIndexSet {
            target: Address::new(target),
            index,
            value: Address::new(value),
        });
    }

    /// Build a range.
    pub fn range(&mut self, range: InstRange, out: usize) {
        self.emit(Kind::Range {
            range,
            out: Output::keep(Address::new(out)),
        });
    }

    /// Read a global slot.
    pub fn global_get(&mut self, slot: usize, out: usize) {
        self.emit(Kind::GlobalGet {
            slot,
            out: Output::keep(Address::new(out)),
        });
    }

    /// Write a global slot.
    pub fn global_set(&mut self, slot: usize, value: usize) {
        self.emit(Kind::GlobalSet {
            slot,
            value: Address::new(value),
        });
    }

    /// Concatenate `len` strings at `addr`.
    pub fn string_concat(&mut self, addr: usize, len: usize, out: usize) {
        self.emit(Kind::StringConcat {
            addr: Address::new(addr),
            len,
            size_hint: 0,
            out: Output::keep(Address::new(out)),
        });
    }

    /// Format `count` values at `addr` with the template in `spec` slot.
    pub fn format(&mut self, spec: usize, addr: usize, count: usize, out: usize) {
        self.emit(Kind::Format {
            spec,
            addr: Address::new(addr),
            count,
            out: Output::keep(Address::new(out)),
        });
    }

    // -- calls -----------------------------------------------------------

    /// Call a function by hash.
    pub fn call(&mut self, hash: Hash, addr: usize, args: usize, out: usize) -> usize {
        self.emit(Kind::Call {
            hash,
            addr: Address::new(addr),
            args,
            out: Output::keep(Address::new(out)),
        })
    }

    /// Call a known function offset.
    pub fn call_offset(
        &mut self,
        offset: usize,
        call: Call,
        addr: usize,
        args: usize,
        out: usize,
    ) -> usize {
        self.emit(Kind::CallOffset {
            offset,
            call,
            addr: Address::new(addr),
            args,
            out: Output::keep(Address::new(out)),
        })
    }

    /// Call the function value at `function`.
    pub fn call_fn(&mut self, function: usize, addr: usize, args: usize, out: usize) -> usize {
        self.emit(Kind::CallFn {
            function: Address::new(function),
            addr: Address::new(addr),
            args,
            out: Output::keep(Address::new(out)),
        })
    }

    /// Load a function value by hash.
    pub fn load_fn(&mut self, hash: Hash, out: usize) {
        self.emit(Kind::LoadFn {
            hash,
            out: Output::keep(Address::new(out)),
        });
    }

    /// Call an associated function (`self` is the first argument at `addr`).
    pub fn call_associated(&mut self, hash: Hash, addr: usize, args: usize, out: usize) -> usize {
        self.emit(Kind::CallAssociated {
            hash,
            addr: Address::new(addr),
            args,
            out: Output::keep(Address::new(out)),
        })
    }

    /// Return the value at `addr`.
    pub fn ret(&mut self, addr: usize) -> usize {
        self.emit(Kind::Return {
            addr: Address::new(addr),
        })
    }

    /// Return unit.
    pub fn ret_unit(&mut self) -> usize {
        self.emit(Kind::ReturnUnit)
    }

    // -- declarations ----------------------------------------------------

    /// Declare a function starting at the current instruction pointer.
    pub fn function(&mut self, name: &str, args: usize, call: Call) -> Hash {
        let hash = Hash::type_hash([name]);

        self.unit.insert_function(
            hash,
            UnitFn::Offset {
                offset: self.ip(),
                call,
                args,
                captures: None,
            },
        );

        hash
    }

    /// Declare a function which captures `captures` values.
    pub fn closure_function(&mut self, name: &str, args: usize, captures: usize) -> Hash {
        let hash = Hash::type_hash([name]);

        self.unit.insert_function(
            hash,
            UnitFn::Offset {
                offset: self.ip(),
                call: Call::Immediate,
                args,
                captures: Some(captures),
            },
        );

        hash
    }

    /// Register `hash` as the entry named `name`.
    pub fn entry_named(&mut self, name: &str, hash: Hash) {
        self.unit.insert_entry(Hash::type_hash([name]), hash);
    }

    /// Register the function `name` as the entry `name`.
    pub fn entry(&mut self, name: &str) -> Hash {
        let hash = Hash::type_hash([name]);
        self.unit.insert_entry(hash, hash);
        hash
    }

    /// Declare a global slot.
    pub fn global(&mut self, name: &str, init: Option<ConstValue>) -> usize {
        self.unit.declare_global(Hash::type_hash([name]), init)
    }

    /// Intern an object key set.
    pub fn keys(&mut self, keys: &[&str]) -> usize {
        self.unit
            .insert_object_keys(keys.iter().map(|key| (*key).to_owned()).collect::<Vec<_>>())
    }

    /// Intern a static string.
    pub fn string(&mut self, text: &str) -> usize {
        self.unit.insert_string(text)
    }
}

impl Default for Asm {
    fn default() -> Self {
        Self::new()
    }
}

// -- running ------------------------------------------------------------

/// Run `unit`'s `main` entry with the given arguments.
pub fn run(unit: Unit, args: Vec<Value>) -> Result<Value, VmError> {
    run_named(unit, "main", args)
}

/// Run the entry named `name` with the given arguments.
pub fn run_named(unit: Unit, name: &str, args: Vec<Value>) -> Result<Value, VmError> {
    let mut vm = Vm::without_runtime(Arc::new(unit));
    vm.execute([name], args)
}

/// Run an entry with a prepared runtime context.
pub fn run_in(
    context: RuntimeContext,
    unit: Unit,
    name: &str,
    args: Vec<Value>,
) -> Result<Value, VmError> {
    let mut vm = Vm::new(Arc::new(context), Arc::new(unit));
    vm.execute([name], args)
}

/// Run an entry with an instruction budget.
pub fn run_budgeted(
    budget: usize,
    unit: Unit,
    name: &str,
    args: Vec<Value>,
) -> Result<Value, VmError> {
    let mut vm = Vm::new(Arc::new(RuntimeContext::new()), Arc::new(unit)).with_budget(budget);
    vm.execute([name], args)
}

/// Poll a future to completion.
///
/// The futures the VM tests drive complete without external wakeups (a machine
/// run, or a ready host future), so a no-op waker is enough.
pub fn block_on<F: StdFuture>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    let waker = Waker::noop();
    let mut cx = std::task::Context::from_waker(waker);

    loop {
        match future.as_mut().poll(&mut cx) {
            std::task::Poll::Ready(value) => return value,
            std::task::Poll::Pending => std::thread::yield_now(),
        }
    }
}

/// Drive an entry as a future, returning the outcome.
pub fn run_as_future(unit: Unit, name: &str, args: Vec<Value>) -> Result<VmOutcome, VmError> {
    let entry = Hash::type_hash([name]);

    let mut vm = Vm::without_runtime(Arc::new(unit));

    let Some(info) = vm.unit().function(&entry).copied() else {
        return Err(VmError::new(VmErrorKind::MissingFunction {
            hash: entry,
            name: None,
        }));
    };

    for arg in args {
        vm.stack_mut().push(arg);
    }

    vm.set_ip(info.offset());
    vm.push_entry_frame(info.offset());

    block_on(VmExecution::new(vm).resume())
}

// -- assertions ---------------------------------------------------------

/// Extract the error from a run, panicking with the program result otherwise.
#[track_caller]
pub fn error_of(result: Result<Value, VmError>) -> VmError {
    match result {
        Ok(value) => panic!("expected an error, got {value}"),
        Err(error) => error,
    }
}

/// Extract the error kind from a run.
#[track_caller]
pub fn kind_of(result: Result<Value, VmError>) -> VmErrorKind {
    error_of(result).into_kind()
}

/// Assert the error happened at the given object-tree location.
#[track_caller]
pub fn assert_location(error: &VmError, expected: &str) {
    assert_eq!(error.location(), Some(expected), "error: {error}");
}

/// Assert the error carries exactly these trace locations, innermost first.
#[track_caller]
pub fn assert_trace(error: &VmError, expected: &[&str]) {
    let actual = error
        .trace()
        .iter()
        .map(|frame| frame.location.as_deref().unwrap_or("<none>"))
        .collect::<Vec<_>>();

    assert_eq!(actual, expected, "error: {error}");
}

/// Assert the error message contains `needle`.
#[track_caller]
pub fn assert_message(error: &VmError, needle: &str) {
    let message = error.to_string();
    assert!(
        message.contains(needle),
        "expected {message:?} to contain {needle:?}"
    );
}

/// Assert the error happened at the given instruction pointer.
#[track_caller]
pub fn assert_ip(error: &VmError, expected: usize) {
    assert_eq!(error.ip(), Some(expected), "error: {error}");
}
