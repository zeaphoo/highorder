//! Protocol dispatch.
//!
//! Mirrors rune's `ProtocolCaller`: everything a value can do — add, compare,
//! index, iterate, … — is answered through a [`Protocol`], so a host type and a
//! built-in type are called the same way.
//!
//! Lookup order is the same as rune's: the [`RuntimeContext`] first (a host may
//! register, override or extend any protocol for a type), then the built-in
//! implementations in [`hola_bytecode::protocol_impl`].
//!
//! Protocol handlers take the target as their **first argument**, so a handler
//! registered for `ADD` has arity 2 and can read `stack.at(addr)` and
//! `stack.at(addr + 1)`.
//!
//! [`RuntimeContext`]: hola_bytecode::handler::RuntimeContext
//! [`Protocol`]: hola_core::Protocol

use hola_bytecode::error::VmError;
use hola_bytecode::protocol_impl;
use hola_bytecode::value::Value;
use hola_core::Protocol;

/// Something which can dispatch a protocol to an implementation.
pub trait ProtocolCaller {
    /// Apply `protocol` to `target` with `args`.
    ///
    /// `Ok(None)` means no implementation was found, which the caller reports
    /// as an unsupported operation.
    fn call(
        &mut self,
        protocol: &'static Protocol,
        target: Value,
        args: &[Value],
    ) -> Result<Option<Value>, VmError>;
}

/// A caller with no runtime context: built-in implementations only.
///
/// This is what formatting and diagnostics use when there is no machine at
/// hand, mirroring rune's `NoVm`.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoVm;

impl ProtocolCaller for NoVm {
    fn call(
        &mut self,
        protocol: &'static Protocol,
        target: Value,
        args: &[Value],
    ) -> Result<Option<Value>, VmError> {
        protocol_impl::call_builtin(protocol, &target, args)
    }
}
