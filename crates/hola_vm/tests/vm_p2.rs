mod common;

use common::*;

/// `div(a, b) = a / b`, which fails when `b` is zero.
fn div_unit() -> (Unit, Hash) {
    let mut asm = Asm::new();
    let div = asm.function("div", 2, Call::Immediate);
    asm.emit(Kind::Allocate { size: 3 });
    asm.emit(Kind::Arithmetic {
        op: InstArithmeticOp::Div,
        a: Address::ZERO,
        b: Address::new(1),
        out: Output::keep(Address::new(2)),
    });
    asm.emit(Kind::Return {
        addr: Address::new(2),
    });
    (asm.unit, div)
}

#[test]
fn panics_are_values() {
    let panic = Panic::new(PanicReason::Custom, "boom");
    let value = Value::any(AnyObj::new(panic.clone()));

    assert!(value.as_any().unwrap().is::<Panic>());
    assert_eq!(
        value
            .as_any()
            .unwrap()
            .borrow_ref::<Panic>()
            .unwrap()
            .message(),
        "boom"
    );

    let error = hola_bytecode::error::VmError::panic(panic);
    assert!(matches!(error.kind(), VmErrorKind::Panic { .. }));
    assert!(error.to_string().contains("panic: boom"));
}

#[test]
fn try_reraises_a_panic_value() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.emit(Kind::Allocate { size: 2 });
    asm.emit(Kind::Store {
        value: InstValue::Null,
        out: Output::keep(Address::ZERO),
    });

    // A panic is materialised by a host the way a failing operation would hand
    // one over, then `try` re-raises it.
    asm.emit(Kind::Call {
        hash: Hash::type_hash(["host.panic"]),
        addr: Address::ZERO,
        args: 0,
        out: Output::keep(Address::new(0)),
    });
    asm.emit(Kind::Try {
        addr: Address::new(0),
        out: Output::keep(Address::new(1)),
    });
    asm.emit(Kind::Return {
        addr: Address::new(1),
    });
    asm.entry_named("main", main);

    let mut context = hola_bytecode::handler::RuntimeContext::new();
    context.function(
        ["host.panic"],
        hola_bytecode::handler::FunctionHandler::new("host.panic", 0, |stack, _, _, out, _host| {
            let value = Value::any(AnyObj::new(Panic::from_reason(PanicReason::Unreachable)));
            stack
                .store(out, value)
                .map_err(hola_bytecode::error::VmError::from)
        }),
    );

    let mut vm = Vm::new(Arc::new(context), Arc::new(asm.unit));
    let error = vm.execute(["main"], []).unwrap_err();

    assert!(matches!(error.kind(), VmErrorKind::Panic { .. }));
    assert!(error.to_string().contains("reached unreachable code"));
}

#[test]
fn static_panics_carry_their_reason() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);
    asm.emit(Kind::Panic {
        reason: PanicReason::UnmatchedPattern,
    });
    asm.entry_named("main", main);

    let mut vm = Vm::without_runtime(Arc::new(asm.unit));
    let error = vm.execute(["main"], []).unwrap_err();

    assert!(error.to_string().contains("pattern did not match"));
    assert_eq!(error.ip(), Some(0));
}

#[test]
fn errors_unwind_with_a_trace() {
    // main calls div(1, 0) twice-nested through `outer`.
    let (unit, div) = div_unit();

    let mut asm = Asm::new();
    // Start from a fresh unit but reuse the same shape: build all three
    // functions in one unit.
    asm.unit = unit;

    // Compiler-style patch: the `div` function is already at offset 0, so
    // append `outer` and `main` after it.
    let outer = asm.function("outer", 0, Call::Immediate);
    asm.emit(Kind::Allocate { size: 3 });
    asm.store_int(1, 0);
    asm.store_int(0, 1);
    asm.emit(Kind::Call {
        hash: div,
        addr: Address::ZERO,
        args: 2,
        out: Output::keep(Address::new(2)),
    });
    asm.emit(Kind::Return {
        addr: Address::new(2),
    });

    let main = asm.function("main", 0, Call::Immediate);
    asm.emit(Kind::Allocate { size: 2 });
    asm.emit(Kind::Call {
        hash: outer,
        addr: Address::ZERO,
        args: 0,
        out: Output::keep(Address::new(0)),
    });
    asm.emit(Kind::Return {
        addr: Address::ZERO,
    });
    asm.entry_named("main", main);

    // Give each call site a location, as the compiler does.
    asm.unit.set_location(6, "Program.home.outer");
    asm.unit.set_location(9, "Program.home.main");

    let mut vm = Vm::without_runtime(Arc::new(asm.unit));
    let error = vm.execute(["main"], []).unwrap_err();

    assert!(matches!(error.kind(), VmErrorKind::DivideByZero));
    assert_eq!(error.trace().len(), 2, "trace: {:?}", error.trace());
    assert!(error.to_string().contains("in Program.home.outer"));
    assert!(error.to_string().contains("in Program.home.main"));
}

#[test]
fn an_error_leaves_the_machine_reusable() {
    let (unit, div) = div_unit();

    let mut asm = Asm::from_unit(unit);
    let good = asm.function("good", 0, Call::Immediate);
    asm.emit(Kind::Allocate { size: 2 });
    asm.store_int(1, 0);
    asm.store_int(2, 1);
    asm.emit(Kind::Arithmetic {
        op: InstArithmeticOp::Add,
        a: Address::ZERO,
        b: Address::new(1),
        out: Output::keep(Address::new(0)),
    });
    asm.emit(Kind::Return {
        addr: Address::ZERO,
    });

    let unit = Arc::new(asm.unit);
    let mut vm = Vm::without_runtime(unit);

    // Fail first.
    let error = vm
        .call(div, vec![Value::integer(1), Value::integer(0)])
        .unwrap_err();
    assert!(error.to_string().contains("divide by zero"));

    // Nothing is left on the stack, and the machine still runs.
    assert_eq!(vm.stack().len(), 0);
    assert!(vm.call_frames().is_empty());
    assert_eq!(vm.ip(), 0);

    assert_eq!(
        vm.call(div, vec![Value::integer(8), Value::integer(2)])
            .unwrap(),
        Value::decimal("4")
    );
    assert_eq!(vm.call(good, vec![]).unwrap(), Value::integer(3));
}

#[test]
fn errors_inside_hosts_are_unwound_the_same_way() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.emit(Kind::Allocate { size: 2 });
    asm.emit(Kind::Call {
        hash: Hash::type_hash(["fail"]),
        addr: Address::ZERO,
        args: 0,
        out: Output::keep(Address::ZERO),
    });
    asm.emit(Kind::Return {
        addr: Address::ZERO,
    });
    asm.entry_named("main", main);

    let mut context = hola_bytecode::handler::RuntimeContext::new();
    context.function(
        ["fail"],
        hola_bytecode::handler::FunctionHandler::new("fail", 0, |_, _, _, _, _| {
            Err(hola_bytecode::error::VmError::host("host said no"))
        }),
    );

    let mut vm = Vm::new(Arc::new(context), Arc::new(asm.unit));
    let error = vm.execute(["main"], []).unwrap_err();

    assert!(error.to_string().contains("host said no"));
    assert_eq!(vm.stack().len(), 0);
    assert!(vm.call_frames().is_empty());
}
