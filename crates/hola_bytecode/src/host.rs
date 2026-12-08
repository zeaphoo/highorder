//! What a native function may do to the execution it runs inside.
//!
//! A handler is given the stack it writes to and a [`HostCtx`], and nothing
//! else: it cannot see the instruction pointer, the call frames or the unit, so
//! a buggy host cannot corrupt the machine (`docs/hola/vm-architecture.md`
//! §2.5). What it *can* do is take budget, observe cancellation, and read or
//! write the execution's global slots.
//!
//! The trait is deliberately about **capabilities**, not about state a handler
//! wants to keep: process-wide dependencies (a connection pool, a console) are
//! captured when the handler is registered, while everything which is per
//! execution — the budget, the cancellation flag, the globals — comes from here.
//! A handler that captures an `Rc<RefCell<..>>` per request gets the two mixed
//! up, which is why [`FunctionHandler::with_state`] takes a shared state rather
//! than a per-execution one.
//!
//! [`FunctionHandler::with_state`]: crate::handler::FunctionHandler::with_state

use std::future::Future as StdFuture;
use std::pin::Pin;
use std::sync::Mutex;
use std::task::{Context, Poll};

use crate::error::VmError;
use crate::value::Value;

/// A future a host hands the machine.
///
/// The runtime owns the value which wraps one of these, so a system object
/// cannot build it itself: it asks the execution for one through
/// [`HostCtx::future`].
///
/// The `Mutex` is not for contention — an execution is polled by one thread at a
/// time, and polling needs `&mut`. It is there so the value which holds the
/// future is `Sync`, which is what [`AnyObj`](crate::any_obj::AnyObj) requires,
/// and so a host may hand over a future which is `!Sync` itself.
pub struct HostFuture {
    inner: Mutex<Pin<Box<dyn StdFuture<Output = Result<Value, VmError>> + Send>>>,
}

impl HostFuture {
    /// Wrap a host future.
    #[inline]
    pub fn new<F>(future: F) -> Self
    where
        F: StdFuture<Output = Result<Value, VmError>> + Send + 'static,
    {
        Self {
            inner: Mutex::new(Box::pin(future)),
        }
    }

    /// Wrap a future which is already boxed.
    #[inline]
    pub fn from_boxed(
        future: Pin<Box<dyn StdFuture<Output = Result<Value, VmError>> + Send>>,
    ) -> Self {
        Self {
            inner: Mutex::new(future),
        }
    }
}

impl std::fmt::Debug for HostFuture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HostFuture")
    }
}

impl StdFuture for HostFuture {
    type Output = Result<Value, VmError>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();

        let mut future = this
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        future.as_mut().poll(cx)
    }
}

/// Work a host wants to run off the machine's thread.
///
/// This is how a blocking dependency (a console read, a synchronous database
/// driver) is used without holding a runtime worker: the execution is given a
/// [`BlockingExecutor`] by whoever drives it, and the work is handed to that.
pub type BlockingWork = Box<dyn FnOnce() -> Result<Value, VmError> + Send + 'static>;

/// Where a host runs work which must not block the machine.
///
/// The runtime does not own a thread pool — `tokio` does — so the executor is
/// installed on the machine by whatever drives the execution
/// ([`Vm::with_blocking`](https://docs.rs/hola_vm)), the same way a cancellation
/// flag is.
pub trait BlockingExecutor: Send + Sync {
    /// Run `work` somewhere else and produce a value the machine will wait for.
    fn spawn(&self, work: BlockingWork) -> HostFuture;
}

/// The execution a native function runs inside.
///
/// Every method takes `&self`: the globals are shared, the budget is atomic and
/// the cancellation flag is atomic, so a handler does not need exclusive access
/// to the machine (which it could not have — it is writing to the stack).
pub trait HostCtx {
    /// Read a global slot.
    ///
    /// `None` when the unit declares no such slot; `Some(Value::empty())` when
    /// it does but nothing has been written yet.
    fn global_get(&self, slot: usize) -> Option<Value>;

    /// Write a global slot.
    ///
    /// Returns `false` when the unit declares no such slot.
    fn global_set(&self, slot: usize, value: Value) -> bool;

    /// Take `units` permits from the execution's budget.
    ///
    /// A machine takes a permit per instruction for the work it runs itself, so
    /// a native loop has to take one per step or a budgeted program can still
    /// spend unbounded time inside a single call. Returns `false` once the
    /// budget is gone, which the handler reports like any other error.
    fn consume(&self, units: usize) -> bool;

    /// Test if the execution has been asked to stop.
    ///
    /// The machine checks this between instructions, so this only matters for a
    /// handler which is about to spend a long time in one call.
    fn is_cancelled(&self) -> bool;

    /// Make a value which the machine will wait for.
    ///
    /// `None` when the execution cannot build one (a handler called outside any
    /// machine), in which case the handler reports an error of its own.
    fn future(&self, future: HostFuture) -> Option<Value>;

    /// Run `work` off the machine's thread and make a value it will wait for.
    ///
    /// `None` when the execution has no blocking executor and cannot build a
    /// future at all; a system object then either runs the work inline or
    /// reports the error, whichever its contract says.
    fn blocking(&self, work: BlockingWork) -> Option<Value>;
}

/// A host context for a machine which is not driving an execution.
///
/// This is what [`Function::call`] hands a handler it invokes directly: there
/// is no unit to reach and nothing to budget, so doing anything is allowed and
/// nothing is reachable.
///
/// [`Function::call`]: https://docs.rs/hola_vm
#[derive(Debug, Clone, Copy, Default)]
pub struct DetachedHost;

impl HostCtx for DetachedHost {
    #[inline]
    fn global_get(&self, _: usize) -> Option<Value> {
        None
    }

    #[inline]
    fn global_set(&self, _: usize, _: Value) -> bool {
        false
    }

    #[inline]
    fn consume(&self, _: usize) -> bool {
        true
    }

    #[inline]
    fn is_cancelled(&self) -> bool {
        false
    }

    #[inline]
    fn future(&self, _: HostFuture) -> Option<Value> {
        None
    }

    #[inline]
    fn blocking(&self, _: BlockingWork) -> Option<Value> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_detached_host_allows_everything_and_reaches_nothing() {
        let host = DetachedHost;

        assert!(host.global_get(0).is_none());
        assert!(!host.global_set(0, Value::integer(1)));
        assert!(host.consume(1_000_000));
        assert!(!host.is_cancelled());
        assert!(host
            .future(HostFuture::new(async { Ok(Value::unit()) }))
            .is_none());
        assert!(host.blocking(Box::new(|| Ok(Value::unit()))).is_none());
    }
}
