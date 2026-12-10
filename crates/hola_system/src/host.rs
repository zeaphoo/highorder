//! `ConsoleOut` and `ConsoleInput` as native functions.
//!
//! This is HOLA's counterpart of a rune module: it installs one
//! [`FunctionHandler`] per system object into the [`RuntimeContext`] the VM
//! runs against. A command in the unit is compiled to
//! `Call { hash: type_hash(["ConsoleOut"]), .. }`, so the object name is the
//! only thing the two sides share.
//!
//! The console itself is state, and HOLA has no macros to close over it, so the
//! handler is installed with [`FunctionHandler::with_state`] over a
//! `Shared<C>`. That keeps the console injectable (tests use
//! [`MemoryConsole`](crate::MemoryConsole)) without a thread-local, and shared
//! between every execution of an app.

use std::io;

use hola_bytecode::error::{VmError, VmErrorKind};
use hola_bytecode::handler::{FunctionHandler, RuntimeContext};
use hola_bytecode::inst::Address;
use hola_bytecode::shared::Shared;
use hola_bytecode::stack::Stack;
use hola_bytecode::value::{Object, Value};

use crate::console::Console;

/// The names this module answers to.
///
/// Declared here, next to the `install` which registers them, because the
/// compiler checks call sites against this list *before* a program runs: a
/// command nobody implements is a compile error, not a surprise at runtime.
/// `hola_system/tests/system.rs` asserts that `install` registers exactly these.
pub const NAMES: &[&str] = &[
    "ConsoleOut",
    "ConsoleInput",
    "Assert",
    "Load",
    "Save",
    "Update",
    "CreateObject",
    "UpdateObject",
    "DeleteObject",
];

/// Installs the `ConsoleOut` / `ConsoleInput` handlers.
pub struct ConsoleHost<C> {
    console: Shared<C>,
}

impl<C> ConsoleHost<C>
where
    C: Console + Send + Sync + 'static,
{
    /// Construct a host over the given console.
    pub fn new(console: Shared<C>) -> Self {
        Self { console }
    }

    /// Install the system objects into a runtime context.
    pub fn install(&self, context: &mut RuntimeContext) {
        let console = self.console.clone();

        context.function(
            ["ConsoleOut"],
            FunctionHandler::with_shared("ConsoleOut", 1, move |stack, addr, _, out, _host| {
                let (text, end) = {
                    let argument = object_argument(stack, addr)?;

                    let text = argument
                        .get("text")
                        .ok_or_else(|| host_error("ConsoleOut requires `text`"))?;

                    let text = stringify(text);

                    let end = match argument.get("end") {
                        None => "\n".to_owned(),
                        Some(value) => match value.as_string() {
                            Some(end) => end.as_str().to_owned(),
                            None => {
                                return Err(host_error(format!(
                                    "ConsoleOut.end must be a string, found {}",
                                    type_name(value)
                                )))
                            }
                        },
                    };

                    if let Some(mode) = argument.get("mode") {
                        match mode.as_string() {
                            Some(mode) if mode.as_str() == "text" => {}
                            _ => {
                                return Err(host_error(format!(
                                    "ConsoleOut.mode `{}` is not supported yet",
                                    stringify(mode)
                                )))
                            }
                        }
                    }

                    (text, end)
                };

                console
                    .borrow_mut()
                    .map_err(VmError::from)?
                    .write(&format!("{text}{end}"))
                    .map_err(io_error)?;

                stack.store(out, Value::null()).map_err(VmError::from)?;
                Ok(())
            }),
        );

        let console = self.console.clone();

        context.function(
            ["ConsoleInput"],
            FunctionHandler::with_shared("ConsoleInput", 1, move |stack, addr, _, out, host| {
                let prompt = {
                    let argument = object_argument(stack, addr)?;

                    match argument.get("into") {
                        Some(into) => match into.as_string() {
                            Some(into) if !into.is_empty() => {}
                            _ => return Err(host_error("ConsoleInput.into must be a string")),
                        },
                        None => return Err(host_error("ConsoleInput requires `into`")),
                    }

                    argument.get("prompt").map(stringify)
                };

                if let Some(prompt) = prompt {
                    console
                        .borrow_mut()
                        .map_err(VmError::from)?
                        .write(&prompt)
                        .map_err(io_error)?;
                }

                // Reading a line blocks, so it runs where the host says
                // blocking work goes — and the machine waits for the value
                // (`HostCtx::blocking`). The program is unaware: the
                // compiler put an `Await` after every command.
                let console = console.clone();

                let work = Box::new(move || {
                    let line = console
                        .borrow_mut()
                        .map_err(VmError::from)?
                        .read_line()
                        .map_err(io_error)?;

                    Ok(match line {
                        Some(line) => Value::string(line),
                        None => Value::null(),
                    })
                });

                let value = host
                    .blocking(work)
                    .ok_or_else(|| host_error("this execution cannot wait for a value"))?;

                stack.store(out, value).map_err(VmError::from)?;
                Ok(())
            }),
        );

        context.function(
            ["Assert"],
            FunctionHandler::new("Assert", 1, |stack, addr, _, out, _host| {
                let (passes, message, code, details) = {
                    let argument = object_argument(stack, addr)?;

                    let condition = argument
                        .get("condition")
                        .ok_or_else(|| host_error("Assert.condition is required"))?;

                    let passes = hola_bytecode::convert::is_truthy(condition);
                    let message = argument
                        .get("message")
                        .and_then(|value| value.as_string().map(|value| value.as_str().to_owned()))
                        .ok_or_else(|| host_error("Assert.message must be a string"))?;
                    let code = argument
                        .get("code")
                        .and_then(|value| value.as_string().map(|value| value.as_str().to_owned()))
                        .unwrap_or_else(|| "assert_failed".to_owned());
                    let details = argument.get("details").cloned();

                    (passes, message, code, details)
                };

                if passes {
                    stack.store(out, Value::null()).map_err(VmError::from)?;
                    Ok(())
                } else {
                    Err(VmError::assertion(code, message, details))
                }
            }),
        );

        crate::data::install(context);
    }
}

fn object_argument<'a>(
    stack: &'a Stack,
    addr: Address,
) -> Result<hola_bytecode::shared::Ref<'a, Object>, VmError> {
    let value = stack.at(addr);

    let object = value.as_object().ok_or_else(|| {
        VmError::new(VmErrorKind::ExpectedType {
            expected: "object",
            actual: value.type_info(),
        })
    })?;

    Ok(object)
}

fn host_error(message: impl Into<String>) -> VmError {
    VmError::new(VmErrorKind::Host {
        message: message.into(),
    })
}

fn io_error(error: io::Error) -> VmError {
    VmError::new(VmErrorKind::Host {
        message: error.to_string(),
    })
}

fn stringify(value: &Value) -> String {
    if value.is_null() {
        return "null".to_owned();
    }

    if value.is_unit() {
        return String::new();
    }

    if let Some(string) = value.as_string() {
        return string.as_str().to_owned();
    }

    value.to_string()
}

fn type_name(value: &Value) -> &'static str {
    if value.is_null() {
        "null"
    } else if value.is_bool() {
        "bool"
    } else if value.is_number() {
        "number"
    } else if value.is_string() {
        "string"
    } else if value.is_vec() {
        "list"
    } else if value.is_object() {
        "object"
    } else if value.is_tuple() {
        "tuple"
    } else if value.is_range() {
        "range"
    } else {
        "value"
    }
}
