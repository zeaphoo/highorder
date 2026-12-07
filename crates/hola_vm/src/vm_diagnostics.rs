//! Runtime diagnostics hooks.
//!
//! Mirrors rune's `VmDiagnostics`: the machine reports every native function it
//! calls, and a diagnostics implementation decides what to record (deprecation
//! warnings, coverage, tracing). The VM itself never allocates for this; it
//! passes the context and the instruction pointer.

use hola_bytecode::error::VmError;
use hola_bytecode::handler::RuntimeContext;
use hola_core::Hash;

/// Hooks the machine calls while it runs.
///
/// `Send` is part of the contract: the driver hands one to a
/// [`VmResume`](crate::VmResume) which is awaited inside a request task, so the
/// borrow of the diagnostics has to cross thread boundaries with it
/// (`docs/hola/vm-architecture.md` §0).
pub trait VmDiagnostics: Send {
    /// A function was called.
    fn function_used(
        &mut self,
        context: &RuntimeContext,
        hash: Hash,
        at: usize,
    ) -> Result<(), VmError>;
}

/// The no-op implementation, used when diagnostics are disabled.
impl VmDiagnostics for () {
    #[inline]
    fn function_used(&mut self, _: &RuntimeContext, _: Hash, _: usize) -> Result<(), VmError> {
        Ok(())
    }
}
