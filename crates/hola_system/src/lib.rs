//! Hola system objects.
//!
//! This crate implements the system objects provided to the VM through
//! [`hola_bytecode::Host`]. It does not parse the AST and does not execute
//! bytecode; the VM calls [`ConsoleHost`] through `CallHost` instructions.
//! Console abstractions are provided for the host process.

pub mod console;
pub mod host;

pub use console::{Console, MemoryConsole, StdConsole};
pub use host::ConsoleHost;
