//! Host contract between the VM and `hola_system`.
//!
//! The VM executes `CallHost` instructions; `hola_system` implements [`Host`]
//! and supplies system objects such as `ConsoleOut` / `ConsoleInput`.
//! This crate owns the interface so the compiler, VM and `hola_system` can depend on
//! the bytecode contract without depending on each other.

use std::fmt;

use crate::value::Value;

/// Error raised by a host implementation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostError {
    pub message: String,
}

impl HostError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for HostError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for HostError {}

/// Interface implemented by `hola_system`.
pub trait Host {
    /// Call a system object with positional arguments.
    fn call(&mut self, name: &str, args: &[Value]) -> Result<Value, HostError>;
}

/// Host used when no system host is installed. Any `CallHost` fails.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopHost;

impl Host for NoopHost {
    fn call(&mut self, name: &str, _args: &[Value]) -> Result<Value, HostError> {
        Err(HostError::new(format!(
            "no system host installed for `{name}`"
        )))
    }
}
