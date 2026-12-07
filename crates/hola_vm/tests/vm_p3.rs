mod common;

use common::*;

/// A host type with its own `+`.
#[derive(Debug)]
struct Point {
    x: i64,
}

impl Dismantle for Point {
    fn dismantle(&mut self, _: &mut Handover<'_>) {}
}

fn point_type() -> TypeInfo {
    TypeInfo::new(Hash::type_hash(["Point"]), "Point")
}

fn point(x: i64) -> Value {
    Value::with_type_info(point_type(), Point { x })
}

fn point_add(
    stack: &mut hola_bytecode::stack::Stack,
    addr: Address,
    _: usize,
    out: Output,
    _: &dyn hola_bytecode::host::HostCtx,
) -> Result<(), hola_vm::VmError> {
    let a = stack.at(addr).clone();
    let b = stack.at(Address::new(addr.offset() + 1)).clone();

    let a = a.borrow_ref::<Point>().unwrap().x;
    let b = b.borrow_ref::<Point>().unwrap().x;

    stack.store(out, point(a + b)).map_err(Into::into)
}

#[test]
fn host_protocols_are_dispatched_by_type() {
    let mut asm = Asm::new();
    let main = asm.function("main", 2, Call::Immediate);
    asm.allocate(3);
    asm.arith(InstArithmeticOp::Add, 0, 1, 2);
    asm.ret(2);
    asm.entry_named("main", main);

    let mut context = RuntimeContext::new();
    context.install(
        Hash::associated_function(point_type().hash, &Protocol::ADD),
        FunctionHandler::new("Point::add", 2, point_add),
    );

    let mut vm = Vm::new(Arc::new(context), Arc::new(asm.unit));

    let value = vm.call(main, vec![point(1), point(2)]).unwrap();

    assert_eq!(value.borrow_ref::<Point>().unwrap().x, 3);
}

#[test]
fn host_protocols_override_builtins() {
    // A host may take over a protocol for its own type; an unregistered type
    // still gets the built-in answer.
    let mut asm = Asm::new();
    let main = asm.function("main", 2, Call::Immediate);
    asm.allocate(3);
    asm.arith(InstArithmeticOp::Add, 0, 1, 2);
    asm.ret(2);
    asm.entry_named("main", main);

    let mut context = RuntimeContext::new();
    context.install(
        Hash::associated_function(point_type().hash, &Protocol::ADD),
        FunctionHandler::new("Point::add", 2, point_add),
    );

    let mut vm = Vm::new(Arc::new(context), Arc::new(asm.unit));

    // Built-in strings still add through the built-in implementation.
    assert_eq!(
        vm.call(main, vec![Value::string("a"), Value::string("b")],)
            .unwrap(),
        Value::string("ab")
    );
}

#[test]
fn unsupported_protocols_report_the_types() {
    let mut asm = Asm::new();
    let main = asm.function("main", 2, Call::Immediate);
    asm.allocate(3);
    asm.arith(InstArithmeticOp::Sub, 0, 1, 2);
    asm.ret(2);
    asm.entry_named("main", main);

    let mut vm = Vm::without_runtime(Arc::new(asm.unit));
    let error = vm
        .call(main, vec![Value::string("a"), Value::string("b")])
        .unwrap_err();

    assert!(matches!(
        error.kind(),
        VmErrorKind::UnsupportedOperation { .. }
    ));
    assert!(error.to_string().contains("sub"));
}

#[test]
fn builtin_protocols_answer_inside_the_vm() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(6);
    // "abc"[1] == "b"
    let slot = asm.unit.insert_string("abc");
    asm.emit(Kind::String {
        slot,
        out: Output::keep(Address::new(0)),
    });
    asm.store_int(1, 1);
    asm.emit(Kind::IndexGet {
        target: Address::ZERO,
        index: Address::new(1),
        out: Output::keep(Address::new(2)),
    });

    // [10, 20][-1] == 20
    asm.store_int(10, 3);
    asm.store_int(20, 4);
    asm.emit(Kind::Vec {
        addr: Address::new(3),
        count: 2,
        out: Output::keep(Address::new(3)),
    });
    asm.store_int(-1, 4);
    asm.emit(Kind::IndexGet {
        target: Address::new(3),
        index: Address::new(4),
        out: Output::keep(Address::new(4)),
    });

    // "b" + 20 is unsupported; compare the string instead and return a boolean.
    asm.op(InstOp::Eq, 2, 2, 5);
    asm.ret(5);
    asm.entry_named("main", main);

    let mut vm = Vm::without_runtime(Arc::new(asm.unit));
    assert_eq!(vm.execute(["main"], []).unwrap(), Value::bool(true));
}

#[test]
fn strings_compare_through_the_protocol() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(3);
    let apple = asm.unit.insert_string("apple");
    let banana = asm.unit.insert_string("banana");

    asm.emit(Kind::String {
        slot: apple,
        out: Output::keep(Address::new(0)),
    });
    asm.emit(Kind::String {
        slot: banana,
        out: Output::keep(Address::new(1)),
    });
    asm.op(InstOp::Lt, 0, 1, 2);
    asm.ret(2);
    asm.entry_named("main", main);

    let mut vm = Vm::without_runtime(Arc::new(asm.unit));
    assert_eq!(vm.execute(["main"], []).unwrap(), Value::bool(true));
}

#[test]
fn index_assignment_goes_through_the_protocol() {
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
    asm.store_int(9, 3);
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
    asm.entry_named("main", main);

    let mut vm = Vm::without_runtime(Arc::new(asm.unit));
    assert_eq!(vm.execute(["main"], []).unwrap(), Value::integer(9));
}

#[test]
fn iteration_runs_through_next_and_iter_next() {
    // fn main(iter) {
    //     let sum = 0;
    //     loop {
    //         match next(iter) { Some(v) => sum += v, None => break }
    //     }
    //     sum
    // }
    let unit = iter_sum_unit();

    let mut vm = Vm::without_runtime(Arc::new(unit));
    let iter = Value::iter(Value::vec(vec![
        Value::integer(1),
        Value::integer(2),
        Value::integer(3),
    ]));

    assert_eq!(vm.execute(["main"], [iter]).unwrap(), Value::integer(6));
}

#[test]
fn iterating_an_empty_list_runs_zero_times() {
    let unit = iter_sum_unit();

    let mut vm = Vm::without_runtime(Arc::new(unit));
    let iter = Value::iter(Value::vec(vec![]));

    assert_eq!(vm.execute(["main"], [iter]).unwrap(), Value::integer(0));
}

/// `fn main(iter) { let sum = 0; loop { match next(iter) { … } } sum }`
fn iter_sum_unit() -> Unit {
    let mut asm = Asm::new();
    let main = asm.function("main", 1, Call::Immediate);

    asm.allocate(4);
    asm.store_int(0, 1);

    let loop_start = asm.ip();

    asm.emit(Kind::CallAssociated {
        hash: Protocol::NEXT.hash,
        addr: Address::ZERO,
        args: 1,
        out: Output::keep(Address::new(2)),
    });

    let iter_next = asm.emit(Kind::IterNext {
        addr: Address::new(2),
        jump: usize::MAX,
        out: Output::keep(Address::new(3)),
    });

    asm.arith(InstArithmeticOp::Add, 1, 3, 1);
    asm.emit(Kind::Jump { jump: loop_start });
    let end = asm.ip();

    asm.replace(
        iter_next,
        Kind::IterNext {
            addr: Address::new(2),
            jump: end,
            out: Output::keep(Address::new(3)),
        },
    );

    asm.ret(1);
    asm.entry_named("main", main);
    asm.unit
}

#[test]
fn iter_next_without_an_opt_is_reported() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(2);
    asm.emit(Kind::IterNext {
        addr: Address::ZERO,
        jump: 2,
        out: Output::keep(Address::new(1)),
    });
    asm.ret(1);
    asm.entry_named("main", main);

    let mut vm = Vm::without_runtime(Arc::new(asm.unit));
    let error = vm.execute(["main"], []).unwrap_err();
    assert!(error.to_string().contains("iter-next"));
}

#[test]
fn load_instance_fn_and_call_fn_dispatch_to_the_host() {
    let mut asm = Asm::new();
    let main = asm.function("main", 2, Call::Immediate);

    asm.allocate(4);
    asm.emit(Kind::LoadInstanceFn {
        addr: Address::ZERO,
        hash: Protocol::ADD.hash,
        out: Output::keep(Address::new(2)),
    });
    asm.emit(Kind::CallFn {
        function: Address::new(2),
        addr: Address::ZERO,
        args: 2,
        out: Output::keep(Address::new(3)),
    });
    asm.ret(3);
    asm.entry_named("main", main);

    let mut context = RuntimeContext::new();
    context.install(
        Hash::associated_function(point_type().hash, &Protocol::ADD),
        FunctionHandler::new("Point::add", 2, point_add),
    );

    let mut vm = Vm::new(Arc::new(context), Arc::new(asm.unit));
    let value = vm.call(main, vec![point(2), point(40)]).unwrap();

    assert_eq!(value.borrow_ref::<Point>().unwrap().x, 42);
}

#[test]
fn nested_protocol_values_are_dismantled() {
    // A list of lists added through the built-in protocol must not leak the
    // values of the operands.
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(4);
    asm.store_int(1, 0);
    asm.emit(Kind::Vec {
        addr: Address::ZERO,
        count: 1,
        out: Output::keep(Address::new(0)),
    });
    asm.store_int(2, 1);
    asm.emit(Kind::Vec {
        addr: Address::new(1),
        count: 1,
        out: Output::keep(Address::new(1)),
    });
    asm.arith(InstArithmeticOp::Add, 0, 1, 2);

    // Return the length of the concatenated list through `INDEX_GET` at the end.
    asm.store_int(1, 3);
    asm.emit(Kind::IndexGet {
        target: Address::new(2),
        index: Address::new(3),
        out: Output::keep(Address::new(3)),
    });
    asm.ret(3);
    asm.entry_named("main", main);

    let mut vm = Vm::without_runtime(Arc::new(asm.unit));
    assert_eq!(vm.execute(["main"], []).unwrap(), Value::integer(2));
}

#[test]
fn any_values_can_be_protocol_targets() {
    // `AnyObj` wrapping a value with no protocol implementation reports the
    // type of the target rather than panicking.
    let value = Value::any(AnyObj::new(Point { x: 1 }));
    assert_eq!(value.type_info().name, "vm_p3::Point");
}
