mod common;

use common::*;

/// `async fn double(x) { x * 2 }` and `fn main() { await double(21) }`.
fn async_double_unit() -> Unit {
    let mut asm = Asm::new();

    let double = asm.function("double", 1, Call::Async);
    asm.allocate(3);
    asm.store_int(2, 1);
    asm.arith(InstArithmeticOp::Mul, 0, 1, 2);
    asm.ret(2);

    let main = asm.function("main", 0, Call::Immediate);
    asm.allocate(3);
    asm.store_int(21, 0);
    asm.emit(Kind::Call {
        hash: double,
        addr: Address::ZERO,
        args: 1,
        out: Output::keep(Address::new(1)),
    });
    asm.emit(Kind::Await {
        addr: Address::new(1),
        out: Output::keep(Address::new(2)),
    });
    asm.ret(2);
    asm.entry_named("main", main);

    asm.unit
}

/// A unit whose `main` awaits whatever `host.future` hands back.
fn await_host_unit() -> Unit {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(3);
    asm.emit(Kind::Call {
        hash: Hash::type_hash(["host.future"]),
        addr: Address::ZERO,
        args: 0,
        out: Output::keep(Address::ZERO),
    });
    asm.emit(Kind::Await {
        addr: Address::ZERO,
        out: Output::keep(Address::new(1)),
    });
    asm.ret(1);
    asm.entry_named("main", main);

    asm.unit
}

fn context_with_future<F>(future: F) -> RuntimeContext
where
    F: std::future::Future<Output = Result<Value, VmError>> + Send + Sync + 'static,
{
    // One handler per context, so the future is built inside it.
    let future = hola_bytecode::shared::Shared::new(Some(future));

    let mut context = RuntimeContext::new();
    context.function(
        ["host.future"],
        FunctionHandler::with_state("host.future", 0, future, |future: &mut Option<F>, stack, _, _, out, _host| {
            let future = future
                .take()
                .ok_or_else(|| VmError::host("the future was already taken"))?;

            let value = Value::any(AnyObj::new(Future::from_host(future)));
            stack.store(out, value).map_err(Into::into)
        }),
    );

    context
}

#[test]
fn awaiting_an_async_call_splices_it_in() {
    let mut vm = Vm::without_runtime(Arc::new(async_double_unit()));

    assert_eq!(vm.execute(["main"], []).unwrap(), Value::integer(42));

    // The spliced frame is gone; only the value the entry returned is left.
    assert!(vm.call_frames().is_empty());
    assert_eq!(vm.stack().len(), 1);
    assert_eq!(vm.stack().at(Address::ZERO), &Value::integer(42));
}

#[test]
fn awaiting_a_pending_host_future_reports_the_halt() {
    let context = context_with_future(std::future::pending::<Result<Value, VmError>>());
    let vm = Vm::new(Arc::new(context), Arc::new(await_host_unit()));

    let error = VmExecution::new(vm).complete().unwrap_err();

    assert!(matches!(
        error.kind(),
        hola_bytecode::error::VmErrorKind::Halted {
            halt: HaltedInfo::Awaited
        }
    ));
}

#[test]
fn a_future_aware_driver_gets_the_awaited_value() {
    let context = context_with_future(async { Ok(Value::integer(7)) });
    let mut execution = VmExecution::new(Vm::new(Arc::new(context), Arc::new(await_host_unit())));

    match block_on(execution.resume()).unwrap() {
        VmOutcome::Complete(value) => assert_eq!(value, Value::integer(7)),
        other => panic!("expected completion, got {other:?}"),
    }
}

#[test]
fn a_generator_yields_and_finishes() {
    let mut asm = Asm::new();

    let gen = asm.function("gen", 0, Call::Generator);
    asm.allocate(2);
    asm.store_int(1, 0);
    asm.emit(Kind::Yield {
        addr: Address::ZERO,
        out: Output::keep(Address::new(1)),
    });
    asm.store_int(2, 0);
    asm.emit(Kind::Yield {
        addr: Address::ZERO,
        out: Output::keep(Address::new(1)),
    });
    asm.emit(Kind::ReturnUnit);

    let main = asm.function("main", 0, Call::Immediate);
    asm.allocate(1);
    asm.emit(Kind::Call {
        hash: gen,
        addr: Address::ZERO,
        args: 0,
        out: Output::keep(Address::ZERO),
    });
    asm.ret(0);
    asm.entry_named("main", main);

    let mut vm = Vm::without_runtime(Arc::new(asm.unit));
    let value = vm.execute(["main"], []).unwrap();

    let mut generator = value.borrow_mut::<Generator>().expect("a generator");

    assert_eq!(generator.next().unwrap(), Some(Value::integer(1)));
    assert_eq!(generator.next().unwrap(), Some(Value::integer(2)));
    assert_eq!(generator.next().unwrap(), None);
    assert!(generator.is_done());
}

#[test]
fn a_stream_yields_values_and_stops() {
    let mut asm = Asm::new();

    let stream = asm.function("stream", 0, Call::Stream);
    asm.allocate(2);
    asm.store_int(10, 0);
    asm.emit(Kind::Yield {
        addr: Address::ZERO,
        out: Output::keep(Address::new(1)),
    });
    asm.store_int(20, 0);
    asm.emit(Kind::Yield {
        addr: Address::ZERO,
        out: Output::keep(Address::new(1)),
    });
    asm.emit(Kind::ReturnUnit);

    let main = asm.function("main", 0, Call::Immediate);
    asm.allocate(1);
    asm.emit(Kind::Call {
        hash: stream,
        addr: Address::ZERO,
        args: 0,
        out: Output::keep(Address::ZERO),
    });
    asm.ret(0);
    asm.entry_named("main", main);

    let mut vm = Vm::without_runtime(Arc::new(asm.unit));
    let value = vm.execute(["main"], []).unwrap();

    let mut stream = value.borrow_mut::<Stream>().expect("a stream");

    assert_eq!(stream.next().unwrap(), Some(Value::integer(10)));
    assert_eq!(stream.next().unwrap(), Some(Value::integer(20)));
    assert_eq!(stream.next().unwrap(), None);
    assert!(stream.is_done());
}

#[test]
fn a_generator_can_be_resumed_with_a_value() {
    let mut asm = Asm::new();

    // fn gen() { let v = yield 1; return v }
    let gen = asm.function("gen", 0, Call::Generator);
    asm.allocate(2);
    asm.store_int(1, 0);
    asm.emit(Kind::Yield {
        addr: Address::ZERO,
        out: Output::keep(Address::ZERO),
    });
    asm.ret(0);

    let main = asm.function("main", 0, Call::Immediate);
    asm.allocate(1);
    asm.emit(Kind::Call {
        hash: gen,
        addr: Address::ZERO,
        args: 0,
        out: Output::keep(Address::ZERO),
    });
    asm.ret(0);
    asm.entry_named("main", main);

    let mut vm = Vm::without_runtime(Arc::new(asm.unit));
    let value = vm.execute(["main"], []).unwrap();

    let mut generator = value.borrow_mut::<Generator>().expect("a generator");

    assert_eq!(
        generator.next().unwrap(),
        Some(Value::integer(1)),
        "the first step yields"
    );
    assert_eq!(
        generator.resume(Value::integer(99)).unwrap(),
        GeneratorState::Complete(Value::integer(99)),
        "the resumed value is returned"
    );
    assert!(generator.is_done());
}

#[test]
fn select_returns_the_first_ready_future() {
    // fn main(first, second) { select(first, second) }
    let mut asm = Asm::new();
    let main = asm.function("main", 2, Call::Immediate);

    asm.allocate(3);
    asm.emit(Kind::Select {
        addr: Address::ZERO,
        len: 2,
        value: Output::keep(Address::new(2)),
    });
    asm.ret(2);
    asm.entry_named("main", main);

    let unit = Arc::new(asm.unit);
    let entry = Hash::type_hash(["main"]);

    let mut vm = Vm::without_runtime(unit);
    let offset = vm.unit().function(&entry).unwrap().offset();

    vm.stack_mut()
        .push(Value::any(AnyObj::new(Future::from_value(Value::integer(
            1,
        )))));
    vm.stack_mut()
        .push(Value::any(AnyObj::new(Future::from_host(
            std::future::pending(),
        ))));

    vm.set_ip(offset);
    vm.push_entry_frame(offset);

    let mut execution = VmExecution::new(vm);

    match block_on(execution.resume()).unwrap() {
        VmOutcome::Complete(value) => assert_eq!(value, Value::integer(1)),
        other => panic!("expected completion, got {other:?}"),
    }
}

#[test]
fn budget_limits_a_generator_body() {
    let mut asm = Asm::new();

    let stream = asm.function("spin", 0, Call::Stream);
    asm.allocate(1);
    let spin = asm.ip();
    asm.emit(Kind::Jump { jump: spin });

    let main = asm.function("main", 0, Call::Immediate);
    asm.allocate(1);
    asm.emit(Kind::Call {
        hash: stream,
        addr: Address::ZERO,
        args: 0,
        out: Output::keep(Address::ZERO),
    });
    asm.ret(0);
    asm.entry_named("main", main);

    let mut vm = Vm::without_runtime(Arc::new(asm.unit));
    let value = vm.execute(["main"], []).unwrap();
    let mut stream = value.borrow_mut::<Stream>().expect("a stream");

    stream.set_budget(20);
    let error = stream.next().unwrap_err();
    assert!(error.to_string().contains("limited"), "error: {error}");
}

#[test]
fn diagnostics_are_reported_from_async_bodies() {
    struct Collect {
        hashes: Vec<Hash>,
    }

    impl VmDiagnostics for Collect {
        fn function_used(
            &mut self,
            _: &RuntimeContext,
            hash: Hash,
            _: usize,
        ) -> Result<(), VmError> {
            self.hashes.push(hash);
            Ok(())
        }
    }

    fn host_noop(
        _: &mut hola_bytecode::stack::Stack,
        _: Address,
        _: usize,
        _: Output,
        _: &dyn hola_bytecode::host::HostCtx,
    ) -> Result<(), VmError> {
        Ok(())
    }

    let mut asm = Asm::new();

    // async fn work() { host.noop() }
    let work = asm.function("work", 0, Call::Async);
    asm.allocate(1);
    asm.emit(Kind::Call {
        hash: Hash::type_hash(["host.noop"]),
        addr: Address::ZERO,
        args: 0,
        out: Output::keep(Address::ZERO),
    });
    asm.emit(Kind::ReturnUnit);

    let main = asm.function("main", 0, Call::Immediate);
    asm.allocate(2);
    asm.emit(Kind::Call {
        hash: work,
        addr: Address::ZERO,
        args: 0,
        out: Output::keep(Address::ZERO),
    });
    asm.emit(Kind::Await {
        addr: Address::ZERO,
        out: Output::keep(Address::new(1)),
    });
    asm.emit(Kind::ReturnUnit);
    asm.entry_named("main", main);

    let mut context = RuntimeContext::new();
    context.function(
        ["host.noop"],
        FunctionHandler::new("host.noop", 0, host_noop),
    );

    let mut execution = VmExecution::new(Vm::new(Arc::new(context), Arc::new(asm.unit)));
    let mut diagnostics = Collect { hashes: Vec::new() };

    // The entry has to be started the same way `Vm::call` would.
    let entry = Hash::type_hash(["main"]);
    let offset = execution.vm().unit().function(&entry).unwrap().offset();
    execution.vm_mut().set_ip(offset);
    execution.vm_mut().push_entry_frame(offset);

    block_on(execution.resume().with_diagnostics(&mut diagnostics)).unwrap();

    assert!(
        diagnostics.hashes.contains(&Hash::type_hash(["host.noop"])),
        "diagnostics: {:?}",
        diagnostics.hashes
    );
}

#[test]
fn a_driver_can_complete_asynchronously() {
    let unit = async_double_unit();
    let entry = Hash::type_hash(["main"]);

    let mut vm = Vm::without_runtime(Arc::new(unit));
    let offset = vm.unit().function(&entry).unwrap().offset();
    vm.set_ip(offset);
    vm.push_entry_frame(offset);

    let value = block_on(VmExecution::new(vm).async_complete()).unwrap();
    assert_eq!(value, Value::integer(42));
}

#[test]
fn async_entry_points_are_futures() {
    let unit = async_double_unit();
    let mut execution = VmExecution::new(Vm::without_runtime(Arc::new(unit)));

    let entry = Hash::type_hash(["main"]);
    let offset = execution.vm().unit().function(&entry).unwrap().offset();
    execution.vm_mut().set_ip(offset);
    execution.vm_mut().push_entry_frame(offset);

    let outcome = block_on(execution.resume()).unwrap();

    match outcome {
        VmOutcome::Complete(value) => assert_eq!(value, Value::integer(42)),
        other => panic!("expected completion, got {other:?}"),
    }
}
