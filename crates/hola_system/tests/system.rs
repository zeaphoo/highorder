use std::collections::HashMap;

use hola_bytecode::{Host, Value};
use hola_system::{ConsoleHost, MemoryConsole};

fn object(entries: &[(&str, Value)]) -> Value {
    let mut map = HashMap::new();

    for (key, value) in entries {
        map.insert((*key).to_string(), value.clone());
    }

    Value::Object(map)
}

#[test]
fn console_out_writes_text_and_default_newline() {
    let mut console = MemoryConsole::new();
    let mut host = ConsoleHost::new(&mut console);
    let args = [object(&[("text", Value::String("Hello".to_string()))])];

    let value = host.call("ConsoleOut", &args).unwrap();

    assert_eq!(value, Value::Null);
    assert_eq!(console.output(), "Hello\n");
}

#[test]
fn console_out_end_can_disable_the_newline() {
    let mut console = MemoryConsole::new();
    let mut host = ConsoleHost::new(&mut console);
    let args = [object(&[
        ("text", Value::String("a".to_string())),
        ("end", Value::String(String::new())),
    ])];

    host.call("ConsoleOut", &args).unwrap();

    assert_eq!(console.output(), "a");
}

#[test]
fn console_out_binary_mode_is_not_supported_yet() {
    let mut console = MemoryConsole::new();
    let mut host = ConsoleHost::new(&mut console);
    let args = [object(&[
        ("text", Value::String("x".to_string())),
        ("mode", Value::String("binary".to_string())),
    ])];

    let error = host.call("ConsoleOut", &args).unwrap_err();

    assert!(error.to_string().contains("not supported yet"));
}

#[test]
fn console_input_writes_prompt_and_returns_line() {
    let mut console = MemoryConsole::with_input(["hi"]);
    let mut host = ConsoleHost::new(&mut console);
    let args = [object(&[
        ("prompt", Value::String("type something: ".to_string())),
        ("into", Value::String("line".to_string())),
    ])];

    let value = host.call("ConsoleInput", &args).unwrap();

    assert_eq!(value, Value::String("hi".to_string()));
    assert_eq!(console.output(), "type something: ");
}

#[test]
fn console_input_at_eof_returns_null() {
    let mut console = MemoryConsole::new();
    let mut host = ConsoleHost::new(&mut console);
    let args = [object(&[("into", Value::String("line".to_string()))])];

    let value = host.call("ConsoleInput", &args).unwrap();

    assert_eq!(value, Value::Null);
}

#[test]
fn console_input_requires_into() {
    let mut console = MemoryConsole::new();
    let mut host = ConsoleHost::new(&mut console);

    let error = host.call("ConsoleInput", &[object(&[])]).unwrap_err();

    assert!(error.to_string().contains("requires `into`"));
}

#[test]
fn unknown_system_object_is_an_error() {
    let mut console = MemoryConsole::new();
    let mut host = ConsoleHost::new(&mut console);

    let error = host.call("NotACommand", &[object(&[])]).unwrap_err();

    assert!(error.to_string().contains("unknown system object `NotACommand`"));
}
