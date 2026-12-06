//! Shared Hola bytecode format.
//!
//! This crate defines the contract between the compiler, the VM and the
//! system host. It contains no execution logic:
//!
//! - `Value`   values
//! - `OpCode`  instructions
//! - `Module`  constants + instructions
//! - `Host`    system object interface implemented by `hola_system`
//!
//! ```text
//! hola_compiler ──▶ hola_bytecode ◀── hola_vm
//!                          ▲
//!                    hola_system
//! ```

pub mod host;
pub mod module;
pub mod opcode;
pub mod value;

pub use host::{Host, HostError, NoopHost};
pub use module::{Module, Program};
pub use opcode::{Address, OpCode, Output};
pub use value::Value;
