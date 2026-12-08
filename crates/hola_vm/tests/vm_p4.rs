mod common;

use common::*;

/// `fn make_adder(x) { |y| x + y }`, assembled by hand.
///
/// `adder_body` takes one argument (`y`) and one capture (`x`), which arrives as
/// a one-tuple at slot `1` (the argument slot after `y`).
fn adder_unit() -> (Unit, Hash) {
    let mut asm = Asm::new();

    let body = asm.closure_function("adder_body", 1, 1);
    asm.allocate(4);
    asm.emit(Kind::TupleIndexGetAt {
        addr: Address::new(1),
        index: 0,
        out: Output::keep(Address::new(2)),
    });
    asm.arith(InstArithmeticOp::Add, 0, 2, 3);
    asm.ret(3);

    let make = asm.function("make_adder", 1, Call::Immediate);
    asm.allocate(2);
    asm.emit(Kind::Closure {
        hash: body,
        addr: Address::ZERO,
        count: 1,
        out: Output::keep(Address::new(1)),
    });
    asm.ret(1);

    let main = asm.function("main", 0, Call::Immediate);
    asm.allocate(4);
    asm.store_int(41, 0);
    asm.emit(Kind::Call {
        hash: make,
        addr: Address::ZERO,
        args: 1,
        out: Output::keep(Address::new(1)),
    });
    asm.store_int(1, 2);
    asm.emit(Kind::CallFn {
        function: Address::new(1),
        addr: Address::new(2),
        args: 1,
        out: Output::keep(Address::new(3)),
    });
    asm.ret(3);
    asm.entry_named("main", main);

    (asm.unit, main)
}

#[test]
fn closures_capture_values_from_their_frame() {
    let (unit, _) = adder_unit();
    let mut vm = Vm::without_runtime(Arc::new(unit));

    assert_eq!(vm.execute(["main"], []).unwrap(), Value::integer(42));
}

#[test]
fn a_closure_value_reports_its_shape() {
    let (unit, _) = adder_unit();
    let mut vm = Vm::without_runtime(Arc::new(unit.clone()));

    let make = Hash::type_hash(["make_adder"]);
    let closure = vm.call(make, vec![Value::integer(10)]).unwrap();

    let function = closure.borrow_ref::<Function>().unwrap();
    assert!(function.is_closure());
    assert_eq!(function.arity(), Some(1));
    assert_eq!(function.call_convention(), Call::Immediate);

    drop(function);

    // The value can be called from a host with its captures intact.
    assert_eq!(
        closure
            .borrow_ref::<Function>()
            .unwrap()
            .call([Value::integer(32)])
            .unwrap(),
        Value::integer(42)
    );
}

#[test]
fn closure_bodies_cannot_be_called_without_their_environment() {
    let (unit, _) = adder_unit();
    let mut vm = Vm::without_runtime(Arc::new(unit));

    let error = vm
        .call(Hash::type_hash(["adder_body"]), vec![Value::integer(1)])
        .unwrap_err();

    assert!(matches!(
        error.kind(),
        VmErrorKind::MissingEnvironment { .. }
    ));
}

#[test]
fn environment_instruction_builds_a_capture_tuple() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(4);
    asm.store_int(7, 0);
    asm.store_int(8, 1);
    asm.emit(Kind::Environment {
        addr: Address::ZERO,
        count: 2,
        out: Output::keep(Address::new(2)),
    });
    asm.emit(Kind::TupleIndexGetAt {
        addr: Address::new(2),
        index: 1,
        out: Output::keep(Address::new(3)),
    });
    asm.ret(3);
    asm.entry_named("main", main);

    let mut vm = Vm::without_runtime(Arc::new(asm.unit));
    assert_eq!(vm.execute(["main"], []).unwrap(), Value::integer(8));
}

#[test]
fn a_function_from_another_unit_is_reported() {
    // A closure belongs to the unit that created it. One execution runs one
    // unit (docs/hola/vm-architecture.md §6 #30), so a machine running a
    // different unit reports the value instead of building a second machine.
    let (unit, _) = adder_unit();

    let mut creator = Vm::without_runtime(Arc::new(unit));
    let closure = creator
        .call(Hash::type_hash(["make_adder"]), vec![Value::integer(1)])
        .unwrap();

    // A machine whose unit only knows how to call a function value.
    let mut asm = Asm::new();
    let main = asm.function("main", 2, Call::Immediate);
    asm.allocate(4);
    asm.emit(Kind::CallFn {
        function: Address::ZERO,
        addr: Address::new(1),
        args: 1,
        out: Output::keep(Address::new(2)),
    });
    asm.ret(2);
    asm.entry_named("main", main);

    let mut caller = Vm::without_runtime(Arc::new(asm.unit));

    let error = caller
        .execute(["main"], [closure, Value::integer(41)])
        .unwrap_err();

    assert!(
        matches!(error.kind(), hola_vm::VmErrorKind::ForeignFunction { .. }),
        "error: {error}"
    );

    // The machine is left usable afterwards.
    assert!(caller
        .execute(["main"], [Value::empty(), Value::integer(1)])
        .is_err());
}

#[test]
fn a_host_can_call_a_function_it_was_given() {
    // A host function which calls back into the function value it received.
    fn call_back(
        stack: &mut hola_bytecode::stack::Stack,
        addr: Address,
        _: usize,
        out: Output,
        _: &dyn hola_bytecode::host::HostCtx,
    ) -> Result<(), hola_vm::VmError> {
        let function = stack.at(addr).clone();
        let function = function.borrow_ref::<Function>()?.clone();

        let value = function.call([Value::integer(3)])?;
        stack.store(out, value).map_err(Into::into)
    }

    let (unit, _) = adder_unit();

    let mut asm = Asm::new();
    asm.unit = unit;

    // fn main() { let f = make_adder(39); call_back(f) }
    let main = asm.function("main", 0, Call::Immediate);
    asm.allocate(4);
    asm.store_int(39, 0);
    asm.emit(Kind::Call {
        hash: Hash::type_hash(["make_adder"]),
        addr: Address::ZERO,
        args: 1,
        out: Output::keep(Address::new(1)),
    });
    asm.emit(Kind::Call {
        hash: Hash::type_hash(["call_back"]),
        addr: Address::new(1),
        args: 1,
        out: Output::keep(Address::new(2)),
    });
    asm.ret(2);
    asm.entry_named("main", main);

    let mut context = RuntimeContext::new();
    context.function(
        ["call_back"],
        FunctionHandler::new("call_back", 1, call_back),
    );

    let mut vm = Vm::new(Arc::new(context), Arc::new(asm.unit));
    assert_eq!(vm.execute(["main"], []).unwrap(), Value::integer(42));
}

#[test]
fn captured_values_are_shared_with_the_closure() {
    // Capturing a list shares it: mutating it through the closure is visible to
    // the captured handle, and the value is not deep-copied.
    fn push_one(
        stack: &mut hola_bytecode::stack::Stack,
        addr: Address,
        _: usize,
        out: Output,
        _: &dyn hola_bytecode::host::HostCtx,
    ) -> Result<(), hola_vm::VmError> {
        let environment = stack.at(addr).clone();
        let captured = environment
            .borrow_ref::<hola_bytecode::value::Tuple>()?
            .clone();

        captured
            .get(0)
            .unwrap()
            .as_vec_mut()
            .unwrap()
            .push(Value::integer(1));

        stack.store(out, Value::unit()).map_err(Into::into)
    }

    let mut asm = Asm::new();
    let body = asm.closure_function("body", 0, 1);
    asm.allocate(2);
    asm.emit(Kind::Call {
        hash: Hash::type_hash(["push_one"]),
        addr: Address::ZERO,
        args: 1,
        out: Output::keep(Address::new(1)),
    });
    asm.ret(1);

    let make = asm.function("make", 1, Call::Immediate);
    asm.allocate(2);
    asm.emit(Kind::Closure {
        hash: body,
        addr: Address::ZERO,
        count: 1,
        out: Output::keep(Address::new(1)),
    });
    asm.ret(1);

    let main = asm.function("main", 1, Call::Immediate);
    asm.allocate(3);
    asm.emit(Kind::Call {
        hash: make,
        addr: Address::ZERO,
        args: 1,
        out: Output::keep(Address::new(1)),
    });
    asm.emit(Kind::CallFn {
        function: Address::new(1),
        addr: Address::new(2),
        args: 0,
        out: Output::keep(Address::new(2)),
    });
    asm.ret(0);
    asm.entry_named("main", main);

    let mut context = RuntimeContext::new();
    context.function(["push_one"], FunctionHandler::new("push_one", 1, push_one));

    let mut vm = Vm::new(Arc::new(context), Arc::new(asm.unit));

    // The list is passed in as the program's argument so the test can check it
    // afterwards.
    let list = Value::vec(vec![Value::integer(0)]);
    let list_handle = list.clone();

    vm.execute(["main"], [list]).unwrap();

    assert_eq!(list_handle.as_vec().unwrap().len(), 2);
}

#[test]
fn function_values_compare_by_hash() {
    let (unit, _) = adder_unit();
    let mut vm = Vm::without_runtime(Arc::new(unit));

    let make = Hash::type_hash(["make_adder"]);
    let a = vm.call(make, vec![Value::integer(1)]).unwrap();
    let b = vm.call(make, vec![Value::integer(2)]).unwrap();

    let a = a.borrow_ref::<Function>().unwrap();
    let b = b.borrow_ref::<Function>().unwrap();

    // A closure's identity is the function it wraps (the body), not the
    // function that created it; two closures of the same body compare equal even
    // though their captures differ. This is rune's `Function` semantics.
    assert_eq!(*a, *b);
    assert_eq!(a.hash(), Hash::type_hash(["adder_body"]));
    assert_ne!(a.hash(), make);
}
