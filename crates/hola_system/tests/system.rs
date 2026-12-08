use hola_bytecode::error::VmError;
use hola_bytecode::handler::{FunctionHandler, RuntimeContext};
use hola_bytecode::host::{BlockingWork, HostCtx, HostFuture};
use hola_bytecode::inst::{Address, Output};
use hola_bytecode::shared::Shared;
use hola_bytecode::stack::Stack;
use hola_bytecode::value::{Object, Value};
use hola_bytecode::Hash;
use hola_system::{ConsoleHost, MemoryConsole, NAMES};

fn object(entries: &[(&str, Value)]) -> Value {
    let mut object = Object::new();

    for (key, value) in entries {
        object.insert(*key, value.clone());
    }

    Value::object(object)
}

fn handler<'a>(context: &'a RuntimeContext, name: &str) -> &'a FunctionHandler {
    context
        .get(&Hash::type_hash([name]))
        .unwrap_or_else(|| panic!("`{name}` should be installed"))
}

/// A host context which has no machine behind it.
///
/// It runs blocking work inline and cannot build futures, which is the contract
/// of `DetachedHost` plus the one thing the system objects need: somewhere for a
/// blocking read to happen.
struct TestHost;

impl HostCtx for TestHost {
    fn global_get(&self, _: usize) -> Option<Value> {
        None
    }

    fn global_set(&self, _: usize, _: Value) -> bool {
        false
    }

    fn consume(&self, _: usize) -> bool {
        true
    }

    fn is_cancelled(&self) -> bool {
        false
    }

    fn future(&self, _: HostFuture) -> Option<Value> {
        None
    }

    fn blocking(&self, work: BlockingWork) -> Option<Value> {
        work().ok()
    }
}

/// Call a handler with the given arguments, returning what it stored.
fn call(context: &RuntimeContext, name: &str, args: Vec<Value>) -> Result<Value, VmError> {
    let handler = handler(context, name);
    let mut stack = Stack::new();

    for arg in &args {
        stack.push(arg.clone());
    }

    let out = Address::new(args.len());
    stack.resize(args.len() + 1).unwrap();

    handler.call(
        &mut stack,
        Address::ZERO,
        args.len(),
        Output::keep(out),
        &TestHost,
    )?;
    Ok(stack.at(out).clone())
}

fn install(console: Shared<MemoryConsole>) -> RuntimeContext {
    let mut context = RuntimeContext::new();
    ConsoleHost::new(console).install(&mut context);
    context
}

#[test]
fn the_declared_names_are_what_install_registers() {
    // `NAMES` is what the compiler checks call sites against. If it listed a
    // name `install` does not register, a working program would be rejected; if
    // it missed one, a broken program would only fail when that line ran.
    let context = install(Shared::new(MemoryConsole::new()));

    assert_eq!(context.len(), NAMES.len(), "installed: {NAMES:?}");

    for name in NAMES {
        let path = name.split('.').collect::<Vec<_>>();
        assert!(
            context.get(&Hash::type_hash(path)).is_some(),
            "`{name}` is declared but not installed"
        );
    }
}

#[test]
fn console_out_writes_text_and_default_newline() {
    let console = Shared::new(MemoryConsole::new());
    let context = install(console.clone());

    let value = call(
        &context,
        "ConsoleOut",
        vec![object(&[("text", Value::string("Hello"))])],
    )
    .unwrap();

    assert!(value.is_null());
    assert_eq!(console.borrow().unwrap().output(), "Hello\n");
}

#[test]
fn console_out_end_can_disable_the_newline() {
    let console = Shared::new(MemoryConsole::new());
    let context = install(console.clone());

    call(
        &context,
        "ConsoleOut",
        vec![object(&[
            ("text", Value::string("a")),
            ("end", Value::string("")),
        ])],
    )
    .unwrap();

    assert_eq!(console.borrow().unwrap().output(), "a");
}

#[test]
fn console_out_binary_mode_is_not_supported_yet() {
    let console = Shared::new(MemoryConsole::new());
    let context = install(console.clone());

    let error = call(
        &context,
        "ConsoleOut",
        vec![object(&[
            ("text", Value::string("x")),
            ("mode", Value::string("binary")),
        ])],
    )
    .unwrap_err();

    assert!(error.to_string().contains("not supported yet"));
}

#[test]
fn console_input_writes_prompt_and_returns_line() {
    let console = Shared::new(MemoryConsole::with_input(["hi"]));
    let context = install(console.clone());

    let value = call(
        &context,
        "ConsoleInput",
        vec![object(&[
            ("prompt", Value::string("type something: ")),
            ("into", Value::string("line")),
        ])],
    )
    .unwrap();

    assert_eq!(value, Value::string("hi"));
    assert_eq!(console.borrow().unwrap().output(), "type something: ");
}

#[test]
fn console_input_at_eof_returns_null() {
    let console = Shared::new(MemoryConsole::new());
    let context = install(console.clone());

    let value = call(
        &context,
        "ConsoleInput",
        vec![object(&[("into", Value::string("line"))])],
    )
    .unwrap();

    assert!(value.is_null());
}

#[test]
fn console_input_requires_into() {
    let console = Shared::new(MemoryConsole::new());
    let context = install(console.clone());

    let error = call(&context, "ConsoleInput", vec![object(&[])]).unwrap_err();
    assert!(error.to_string().contains("requires `into`"));
}

#[test]
fn handlers_check_their_argument_count() {
    let console = Shared::new(MemoryConsole::new());
    let context = install(console.clone());

    let error = call(&context, "ConsoleOut", vec![]).unwrap_err();
    assert!(error.to_string().contains("expected 1 argument, got 0"));
}

#[test]
fn a_command_needs_a_non_object_argument() {
    let console = Shared::new(MemoryConsole::new());
    let context = install(console.clone());

    let error = call(&context, "ConsoleOut", vec![Value::integer(1)]).unwrap_err();
    assert!(error.to_string().contains("expected `object`"));
}
