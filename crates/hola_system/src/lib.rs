//! Hola system objects.
//!
//! This crate implements the system objects the VM calls through
//! `Kind::Call` — currently `ConsoleOut` and `ConsoleInput`. It does not parse
//! the AST and does not execute bytecode: it installs native functions into a
//! [`hola_bytecode::handler::RuntimeContext`], which the VM then calls by hash.
//! Console abstractions are provided for the host process.

pub mod console;
pub mod data;
pub mod host;

pub use console::{Console, MemoryConsole, StdConsole};
pub use host::{ConsoleHost, NAMES};
