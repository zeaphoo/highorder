mod common;

use common::*;

/// `fib(n) = if n < 2 { n } else { fib(n - 1) + fib(n - 2) }`
fn fib_unit() -> (Unit, Hash) {
    let mut asm = Asm::new();
    let fib = asm.function("fib", 1, Call::Immediate);

    let recurse = asm.label();

    asm.allocate(4);
    asm.store_int(2, 1);
    asm.op(InstOp::Lt, 0, 1, 2);
    asm.jump_if_not(Address::new(2), recurse);
    asm.ret(0);

    asm.place(recurse);
    asm.store_int(1, 1);
    asm.arith(InstArithmeticOp::Sub, 0, 1, 2);
    asm.call(fib, 2, 1, 3);

    asm.store_int(2, 1);
    asm.arith(InstArithmeticOp::Sub, 0, 1, 2);
    asm.call(fib, 2, 1, 2);

    asm.arith(InstArithmeticOp::Add, 3, 2, 3);
    asm.ret(3);

    (asm.finish(), fib)
}

#[test]
fn recursion_through_call_frames() {
    let (unit, fib) = fib_unit();
    let mut vm = Vm::without_runtime(Arc::new(unit));

    assert_eq!(
        vm.call(fib, vec![Value::integer(0)]).unwrap(),
        Value::integer(0)
    );
    assert_eq!(
        vm.call(fib, vec![Value::integer(1)]).unwrap(),
        Value::integer(1)
    );
    assert_eq!(
        vm.call(fib, vec![Value::integer(10)]).unwrap(),
        Value::integer(55)
    );
}

#[test]
fn nested_calls_and_locals() {
    // fn add(a, b) { a + b }
    let mut asm = Asm::new();
    let add = asm.function("add", 2, Call::Immediate);
    asm.allocate(3);
    asm.arith(InstArithmeticOp::Add, 0, 1, 2);
    asm.ret(2);

    // fn main() { add(add(1, 2), 3) }
    let main = asm.function("main", 0, Call::Immediate);
    asm.allocate(4);
    asm.store_int(1, 0);
    asm.store_int(2, 1);
    asm.call(add, 0, 2, 2);
    asm.store_int(3, 3);
    asm.call(add, 2, 2, 0);
    asm.ret(0);

    let mut unit = asm.finish();
    unit.insert_entry(Hash::type_hash(["main"]), main);

    let mut vm = Vm::without_runtime(Arc::new(unit));
    assert_eq!(vm.execute(["main"], []).unwrap(), Value::integer(6));

    // The machine is reusable: no state leaks between calls.
    assert_eq!(vm.execute(["main"], []).unwrap(), Value::integer(6));
}

#[test]
fn locals_are_per_frame() {
    // Both functions use slot 0 for different purposes; the frames keep them
    // apart, which is what the old absolute-slot VM could not do.
    let mut asm = Asm::new();

    let inner = asm.function("inner", 0, Call::Immediate);
    asm.allocate(1);
    asm.store_int(99, 0);
    asm.ret(0);

    let outer = asm.function("outer", 0, Call::Immediate);
    asm.allocate(2);
    asm.store_int(7, 0);
    asm.emit(Kind::Call {
        hash: inner,
        addr: Address::new(0),
        args: 0,
        out: Output::keep(Address::new(1)),
    });
    asm.arith(InstArithmeticOp::Add, 0, 1, 0);
    asm.ret(0);

    let mut unit = asm.finish();
    unit.insert_entry(Hash::type_hash(["outer"]), outer);

    let mut vm = Vm::without_runtime(Arc::new(unit));
    assert_eq!(vm.execute(["outer"], []).unwrap(), Value::integer(106));
}

#[test]
fn loops_with_backward_jumps() {
    // sum = 0; for i in 1..=10 { sum += i }
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    let loop_start = asm.label();
    let done = asm.label();

    asm.allocate(4);
    asm.store_int(0, 0); // sum
    asm.store_int(1, 1); // i
    asm.store_int(11, 2); // limit

    asm.place(loop_start);
    asm.op(InstOp::Lt, 1, 2, 3);
    asm.jump_if_not(Address::new(3), done);

    asm.arith(InstArithmeticOp::Add, 0, 1, 0);
    asm.store_int(1, 3);
    asm.arith(InstArithmeticOp::Add, 1, 3, 1);
    asm.jump(loop_start);

    asm.place(done);
    asm.ret(0);

    let mut unit = asm.finish();
    unit.insert_entry(Hash::type_hash(["main"]), main);

    let mut vm = Vm::without_runtime(Arc::new(unit));
    assert_eq!(vm.execute(["main"], []).unwrap(), Value::integer(55));
}

#[test]
fn lists_objects_and_strings() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(8);
    asm.store_int(1, 0);
    asm.store_int(2, 1);
    asm.emit(Kind::Vec {
        addr: Address::ZERO,
        count: 2,
        out: Output::keep(Address::new(3)),
    });

    // list[0] + list[-1] == 3
    asm.store_int(0, 4);
    asm.emit(Kind::IndexGet {
        target: Address::new(3),
        index: Address::new(4),
        out: Output::keep(Address::new(5)),
    });

    asm.store_int(-1, 4);
    asm.emit(Kind::IndexGet {
        target: Address::new(3),
        index: Address::new(4),
        out: Output::keep(Address::new(6)),
    });

    asm.arith(InstArithmeticOp::Add, 5, 6, 7);
    asm.ret(7);

    let mut unit = asm.finish();
    unit.insert_entry(Hash::type_hash(["main"]), main);

    let mut vm = Vm::without_runtime(Arc::new(unit));
    assert_eq!(vm.execute(["main"], []).unwrap(), Value::integer(3));
}

#[test]
fn objects_use_interned_key_sets() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(4);
    asm.store_int(10, 0);
    asm.store_int(20, 1);

    let keys = asm
        .unit
        .insert_object_keys(vec!["a".to_owned(), "b".to_owned()]);

    asm.emit(Kind::Object {
        addr: Address::ZERO,
        slot: keys,
        out: Output::keep(Address::new(2)),
    });

    asm.emit(Kind::ObjectIndexGetAt {
        addr: Address::new(2),
        slot: keys,
        index: 1,
        out: Output::keep(Address::new(3)),
    });

    asm.ret(3);

    let mut unit = asm.finish();
    unit.insert_entry(Hash::type_hash(["main"]), main);

    let mut vm = Vm::without_runtime(Arc::new(unit));
    assert_eq!(vm.execute(["main"], []).unwrap(), Value::integer(20));
}

#[test]
fn index_assignment_writes_in_place() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(5);
    asm.store_int(1, 0);
    asm.emit(Kind::Vec {
        addr: Address::ZERO,
        count: 1,
        out: Output::keep(Address::new(1)),
    });
    asm.store_int(0, 2);
    asm.store_int(42, 3);
    asm.emit(Kind::IndexSet {
        target: Address::new(1),
        index: Address::new(2),
        value: Address::new(3),
    });
    asm.emit(Kind::IndexGet {
        target: Address::new(1),
        index: Address::new(2),
        out: Output::keep(Address::new(4)),
    });
    asm.ret(4);

    let mut unit = asm.finish();
    unit.insert_entry(Hash::type_hash(["main"]), main);

    let mut vm = Vm::without_runtime(Arc::new(unit));
    assert_eq!(vm.execute(["main"], []).unwrap(), Value::integer(42));
}

#[test]
fn strings_concatenate_and_format() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    let hello = asm.unit.insert_string("hello ");
    let world = asm.unit.insert_string("world");
    let template = asm.unit.insert_string("{}!");

    asm.allocate(5);
    asm.emit(Kind::String {
        slot: hello,
        out: Output::keep(Address::new(0)),
    });
    asm.emit(Kind::String {
        slot: world,
        out: Output::keep(Address::new(1)),
    });
    asm.emit(Kind::StringConcat {
        addr: Address::ZERO,
        len: 2,
        size_hint: 0,
        out: Output::keep(Address::new(2)),
    });
    asm.emit(Kind::Format {
        spec: template,
        addr: Address::new(2),
        count: 1,
        out: Output::keep(Address::new(3)),
    });
    asm.ret(3);

    let mut unit = asm.finish();
    unit.insert_entry(Hash::type_hash(["main"]), main);

    let mut vm = Vm::without_runtime(Arc::new(unit));
    assert_eq!(
        vm.execute(["main"], []).unwrap(),
        Value::string("hello world!")
    );
}

#[test]
fn truthiness_drives_conditional_jumps() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    let empty_branch = asm.label();
    let done = asm.label();

    asm.allocate(2);
    asm.emit(Kind::Vec {
        addr: Address::ZERO,
        count: 0,
        out: Output::keep(Address::new(0)),
    });
    asm.jump_if_not(Address::new(0), empty_branch);
    asm.store_int(1, 1);
    asm.ret(1);

    asm.place(empty_branch);
    asm.store_int(2, 1);
    asm.jump(done);

    asm.place(done);
    asm.ret(1);

    let mut unit = asm.finish();
    unit.insert_entry(Hash::type_hash(["main"]), main);

    let mut vm = Vm::without_runtime(Arc::new(unit));

    // An empty list is false, so `JumpIfNot` jumps and main returns 2.
    assert_eq!(vm.execute(["main"], []).unwrap(), Value::integer(2));
}

#[test]
fn globals_are_read_and_written() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    let slot = asm.unit.declare_global(
        Hash::type_hash(["locals"]),
        Some(hola_bytecode::const_value::ConstValue::Signed(5)),
    );

    asm.allocate(2);
    asm.emit(Kind::GlobalGet {
        slot,
        out: Output::keep(Address::new(0)),
    });
    asm.store_int(7, 1);
    asm.emit(Kind::GlobalSet {
        slot,
        value: Address::new(1),
    });
    asm.emit(Kind::GlobalGet {
        slot,
        out: Output::keep(Address::new(1)),
    });
    asm.arith(InstArithmeticOp::Add, 0, 1, 0);
    asm.ret(0);

    let mut unit = asm.finish();
    unit.insert_entry(Hash::type_hash(["main"]), main);

    let mut vm = Vm::without_runtime(Arc::new(unit));
    assert_eq!(vm.execute(["main"], []).unwrap(), Value::integer(12));
}

#[test]
fn functions_are_values() {
    let mut asm = Asm::new();

    let add_one = asm.function("add_one", 1, Call::Immediate);
    asm.allocate(2);
    asm.store_int(1, 1);
    asm.arith(InstArithmeticOp::Add, 0, 1, 0);
    asm.ret(0);

    let main = asm.function("main", 0, Call::Immediate);
    asm.allocate(3);
    asm.emit(Kind::LoadFn {
        hash: add_one,
        out: Output::keep(Address::new(0)),
    });
    asm.store_int(41, 1);
    asm.emit(Kind::CallFn {
        function: Address::new(0),
        addr: Address::new(1),
        args: 1,
        out: Output::keep(Address::new(2)),
    });
    asm.ret(2);

    let mut unit = asm.finish();
    unit.insert_entry(Hash::type_hash(["main"]), main);

    let mut vm = Vm::without_runtime(Arc::new(unit));
    assert_eq!(vm.execute(["main"], []).unwrap(), Value::integer(42));
}

#[test]
fn bitwise_and_shift() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(4);
    asm.store_int(0b1100, 0);
    asm.store_int(0b1010, 1);
    asm.emit(Kind::Bitwise {
        op: InstBitwiseOp::BitAnd,
        a: Address::new(0),
        b: Address::new(1),
        out: Output::keep(Address::new(2)),
    });
    asm.store_int(1, 1);
    asm.emit(Kind::Shift {
        op: InstShiftOp::Shl,
        a: Address::new(2),
        b: Address::new(1),
        out: Output::keep(Address::new(3)),
    });
    asm.ret(3);

    let mut unit = asm.finish();
    unit.insert_entry(Hash::type_hash(["main"]), main);

    let mut vm = Vm::without_runtime(Arc::new(unit));
    assert_eq!(vm.execute(["main"], []).unwrap(), Value::integer(0b10000));
}

#[test]
fn host_functions_receive_frame_arguments() {
    fn double(
        stack: &mut hola_bytecode::stack::Stack,
        addr: Address,
        _: usize,
        out: Output,
        _: &dyn hola_bytecode::host::HostCtx,
    ) -> Result<(), hola_bytecode::error::VmError> {
        let value = stack.at(addr).clone();
        let doubled = Value::integer(value.as_signed().unwrap() * 2);
        stack.store(out, doubled).unwrap();
        Ok(())
    }

    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    let host = Hash::type_hash(["double"]);
    asm.allocate(2);
    asm.store_int(21, 0);
    asm.call(host, 0, 1, 1);
    asm.ret(1);

    let mut unit = asm.finish();
    unit.insert_entry(Hash::type_hash(["main"]), main);

    let mut context = RuntimeContext::new();
    context.function(["double"], FunctionHandler::new("double", 1, double));

    let mut vm = Vm::new(Arc::new(context), Arc::new(unit));
    assert_eq!(vm.execute(["main"], []).unwrap(), Value::integer(42));
}

#[test]
fn errors_carry_the_instruction_pointer() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(3);
    asm.store_int(1, 0);
    asm.store_int(0, 1);
    asm.arith(InstArithmeticOp::Div, 0, 1, 2);
    asm.ret(2);

    let mut unit = asm.finish();
    unit.insert_entry(Hash::type_hash(["main"]), main);

    let mut vm = Vm::without_runtime(Arc::new(unit));
    let error = vm.execute(["main"], []).unwrap_err();

    assert!(matches!(error.kind(), VmErrorKind::DivideByZero));
    assert_eq!(error.ip(), Some(3));
    assert!(error.to_string().contains("divide by zero"));
}

#[test]
fn missing_functions_are_reported() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);
    asm.allocate(1);
    asm.call(Hash::type_hash(["nope"]), 0, 0, 0);
    asm.ret(0);

    let mut unit = asm.finish();
    unit.insert_entry(Hash::type_hash(["main"]), main);

    let mut vm = Vm::without_runtime(Arc::new(unit));
    let error = vm.execute(["main"], []).unwrap_err();
    assert!(matches!(error.kind(), VmErrorKind::MissingFunction { .. }));
}

#[test]
fn argument_counts_are_checked() {
    let (unit, fib) = fib_unit();
    let mut vm = Vm::without_runtime(Arc::new(unit));

    let error = vm.call(fib, vec![]).unwrap_err();
    assert!(matches!(
        error.kind(),
        VmErrorKind::BadArgumentCount {
            expected: hola_bytecode::handler::Arity::Exact(1),
            actual: 0
        }
    ));
}

#[test]
fn budget_limits_execution() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);
    let spin = asm.label();
    asm.allocate(1);
    asm.place(spin);
    asm.jump(spin);

    let mut unit = asm.finish();
    unit.insert_entry(Hash::type_hash(["main"]), main);

    let mut vm = Vm::without_runtime(Arc::new(unit)).with_budget(100);
    let error = vm.execute(["main"], []).unwrap_err();
    assert!(matches!(error.kind(), VmErrorKind::BudgetExhausted));
    assert_eq!(vm.budget().remaining(), Some(0));
}

#[test]
fn object_fields_are_assigned_in_place() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    let keys = asm.unit.insert_object_keys(vec!["a".to_owned()]);

    asm.allocate(4);
    asm.store_int(1, 0);

    asm.emit(Kind::Object {
        addr: Address::ZERO,
        slot: keys,
        out: Output::keep(Address::new(1)),
    });

    asm.store_int(2, 0);

    asm.emit(Kind::ObjectIndexSet {
        target: Address::new(1),
        slot: keys,
        index: 0,
        value: Address::new(0),
    });

    asm.emit(Kind::ObjectIndexGetAt {
        addr: Address::new(1),
        slot: keys,
        index: 0,
        out: Output::keep(Address::new(2)),
    });

    asm.ret(2);

    let mut unit = asm.finish();
    unit.insert_entry(Hash::type_hash(["main"]), main);

    let mut vm = Vm::without_runtime(Arc::new(unit));
    assert_eq!(vm.execute(["main"], []).unwrap(), Value::integer(2));
}

#[test]
fn move_swap_and_drop() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(4);
    asm.store_int(7, 0);
    asm.store_int(8, 1);

    // Swap the two values: slot 0 is now 8.
    asm.emit(Kind::Swap {
        a: Address::ZERO,
        b: Address::new(1),
    });

    // Move slot 1 (7) to slot 2, leaving slot 1 empty.
    asm.emit(Kind::Move {
        addr: Address::new(1),
        out: Output::keep(Address::new(2)),
    });

    asm.arith(InstArithmeticOp::Add, 0, 2, 3);
    asm.ret(3);

    let mut unit = asm.finish();
    unit.insert_entry(Hash::type_hash(["main"]), main);

    let mut vm = Vm::without_runtime(Arc::new(unit));
    assert_eq!(vm.execute(["main"], []).unwrap(), Value::integer(15));

    // Dropping a value leaves the slot empty.
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);
    asm.allocate(2);
    asm.store_int(1, 0);
    asm.emit(Kind::Drop {
        addr: Address::ZERO,
    });
    asm.ret(0);

    let mut unit = asm.finish();
    unit.insert_entry(Hash::type_hash(["main"]), main);

    let mut vm = Vm::without_runtime(Arc::new(unit));
    assert!(vm.execute(["main"], []).unwrap().is_empty());
}

#[test]
fn objects_compare_by_content() {
    let mut a = Object::new();
    a.insert("x", Value::integer(1));
    let mut b = Object::new();
    b.insert("x", Value::integer(1));

    assert_eq!(Value::object(a), Value::object(b));
}

#[test]
fn units_can_be_shared_by_several_machines() {
    let (unit, fib) = fib_unit();
    let unit = Arc::new(unit);

    let mut first = Vm::without_runtime(unit.clone());
    let mut second = Vm::without_runtime(unit.clone());

    assert_eq!(
        first.call(fib, vec![Value::integer(6)]).unwrap(),
        Value::integer(8)
    );
    assert_eq!(
        second.call(fib, vec![Value::integer(7)]).unwrap(),
        Value::integer(13)
    );
}

#[test]
fn a_handler_reaches_only_the_capabilities_it_is_given() {
    use hola_bytecode::host::HostCtx;

    // What a handler can see: the globals of the execution, its budget and its
    // cancellation flag — and nothing else (`docs/hola/vm-architecture.md` §2.5).
    fn probe(
        stack: &mut hola_bytecode::stack::Stack,
        _: Address,
        _: usize,
        out: Output,
        host: &dyn HostCtx,
    ) -> Result<(), hola_bytecode::error::VmError> {
        // Slot 0 is declared by the unit below; slot 9 is not.
        let absent = host.global_get(9).is_none() && !host.global_set(9, Value::integer(0));

        let written = host.global_set(0, Value::string("from the host"));
        let read_back = host
            .global_get(0)
            .and_then(|value| value.as_string().map(|s| s.len()));

        let spent = host.consume(5);
        let leftover = host.consume(10_000);

        let cancelled = host.is_cancelled();

        stack
            .store(
                out,
                Value::tuple(vec![
                    Value::bool(absent),
                    Value::bool(written),
                    Value::integer(read_back.unwrap_or(0) as i64),
                    Value::bool(spent && !leftover),
                    Value::bool(cancelled),
                ]),
            )
            .map_err(Into::into)
    }

    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);
    asm.allocate(2);
    asm.emit(Kind::Call {
        hash: Hash::type_hash(["probe"]),
        addr: Address::ZERO,
        args: 0,
        out: Output::keep(Address::ZERO),
    });
    asm.ret(0);
    asm.entry_named("main", main);

    let mut unit = asm.finish();
    unit.declare_global(Hash::type_hash(["g"]), None);

    let mut context = RuntimeContext::new();
    context.function(["probe"], FunctionHandler::new("probe", 0, probe));

    let mut vm = Vm::new(Arc::new(context), Arc::new(unit)).with_budget(100);
    let value = vm.execute(["main"], []).unwrap();

    let tuple = value.borrow_ref::<hola_bytecode::value::Tuple>().unwrap();
    let flags: Vec<bool> = tuple
        .iter()
        .map(|value| value.as_bool().unwrap_or(false))
        .collect();

    // slot 9 missing; slot 0 written; 13 bytes read back; budget spent then
    // refused; and the flag was not raised.
    assert!(flags[0], "an undeclared slot is not reachable");
    assert!(flags[1], "a declared slot is writable");
    assert_eq!(tuple.get(2).unwrap().as_signed(), Some(13));
    assert!(flags[3], "the budget was consumed and then refused");
    assert!(!flags[4], "nothing asked the machine to stop");
}

#[test]
fn a_cancelled_machine_stops_and_says_so() {
    use hola_bytecode::error::HaltedInfo;
    use hola_vm::{CancelFlag, VmOutcome};

    let (unit, main) = fib_unit();

    // A flag raised before the machine starts is seen by the very first
    // checkpoint, with no instruction run.
    let flag = CancelFlag::new();
    flag.cancel();

    let mut vm = Vm::without_runtime(Arc::new(unit.clone())).with_cancel(flag.clone());
    let error = vm.call(main, vec![Value::integer(5)]).unwrap_err();

    assert!(
        matches!(
            error.kind(),
            VmErrorKind::Halted {
                halt: HaltedInfo::Cancelled
            }
        ),
        "error: {error}"
    );

    // The driver sees it as its own outcome, not as an exhausted budget: a host
    // reports "the client went away" differently from "this page ran too long".
    let mut execution =
        VmExecution::new(Vm::without_runtime(Arc::new(unit)).with_cancel(flag.clone()));
    execution.vm_mut().push_entry_frame(0);

    let outcome = block_on(execution.resume()).unwrap();
    assert!(
        matches!(outcome, VmOutcome::Cancelled),
        "outcome: {outcome:?}"
    );

    // A machine which was never cancelled runs normally.
    let mut vm = Vm::without_runtime(Arc::new(fib_unit().0));
    let value = vm.call(main, vec![Value::integer(5)]).unwrap();
    assert_eq!(value, Value::integer(5));
}
