//! System object implementations exposed to the VM through `CallHost`.

use std::collections::HashMap;

use hola_bytecode::{Host, HostError, Value};

use crate::console::Console;

/// Host that implements `ConsoleOut` and `ConsoleInput`.
pub struct ConsoleHost<'a, C: Console> {
    console: &'a mut C,
}

impl<'a, C: Console> ConsoleHost<'a, C> {
    pub fn new(console: &'a mut C) -> Self {
        Self { console }
    }

    fn console_out(&mut self, args: &[Value]) -> Result<Value, HostError> {
        let object = object_arg("ConsoleOut", args)?;

        let text = object
            .get("text")
            .ok_or_else(|| host_error("ConsoleOut requires `text`"))?;
        let text = stringify(text);

        let end = match object.get("end") {
            None => "\n".to_owned(),
            Some(Value::String(end)) => end.clone(),
            Some(other) => {
                return Err(host_error(format!(
                    "ConsoleOut.end must be a string, found {}",
                    type_name(other)
                )))
            }
        };

        if let Some(mode) = object.get("mode") {
            match mode {
                Value::String(mode) if mode == "text" => {}
                other => {
                    return Err(host_error(format!(
                        "ConsoleOut.mode `{}` is not supported yet",
                        stringify(other)
                    )))
                }
            }
        }

        self.console
            .write(&format!("{text}{end}"))
            .map_err(io_error)?;

        Ok(Value::Null)
    }

    fn console_input(&mut self, args: &[Value]) -> Result<Value, HostError> {
        let object = object_arg("ConsoleInput", args)?;

        match object.get("into") {
            Some(Value::String(into)) if !into.is_empty() => {}
            Some(_) => return Err(host_error("ConsoleInput.into must be a string")),
            None => return Err(host_error("ConsoleInput requires `into`")),
        }

        if let Some(prompt) = object.get("prompt") {
            self.console.write(&stringify(prompt)).map_err(io_error)?;
        }

        match self.console.read_line().map_err(io_error)? {
            Some(line) => Ok(Value::String(line)),
            None => Ok(Value::Null),
        }
    }
}

impl<C: Console> Host for ConsoleHost<'_, C> {
    fn call(&mut self, name: &str, args: &[Value]) -> Result<Value, HostError> {
        match name {
            "ConsoleOut" => self.console_out(args),
            "ConsoleInput" => self.console_input(args),
            other => Err(host_error(format!("unknown system object `{other}`"))),
        }
    }
}

fn object_arg<'a>(name: &str, args: &'a [Value]) -> Result<&'a HashMap<String, Value>, HostError> {
    match args.first() {
        Some(Value::Object(object)) => Ok(object),
        _ => Err(host_error(format!("{name} expects an object argument"))),
    }
}

fn host_error(message: impl Into<String>) -> HostError {
    HostError::new(message)
}

fn io_error(error: std::io::Error) -> HostError {
    HostError::new(error.to_string())
}

fn stringify(value: &Value) -> String {
    match value {
        Value::String(value) => value.clone(),
        Value::Integer(value) => value.to_string(),
        Value::Float(value) => value.to_string(),
        Value::Bool(value) => value.to_string(),
        Value::Null => "null".to_owned(),
        other => format!("{other}"),
    }
}

fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Integer(_) | Value::Float(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "list",
        Value::Object(_) => "object",
        Value::Tuple(_) => "tuple",
        Value::Range(..) => "range",
        Value::Function(_) => "function",
        Value::Exception(..) => "exception",
    }
}
