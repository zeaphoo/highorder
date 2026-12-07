//! Asking an execution to stop.
//!
//! A budget bounds work ([`Budget`](crate::budget)); a cancellation flag bounds
//! *time and interest*: a client disconnected, a request timed out, the process
//! is shutting down. The two are deliberately separate — a budget is
//! deterministic and stops at the same instruction every run, while a
//! cancellation can arrive anywhere, so the halt they produce is different too
//! ([`VmHalt::Limited`](crate::VmHalt::Limited) vs
//! [`VmHalt::Cancelled`](crate::VmHalt::Cancelled)).
//!
//! The flag is a shared atomic, so the thing holding the request handle can set
//! it while the machine is running — or while it is suspended on a future, which
//! is the case that matters for a server: tokio cancels by dropping the task, and
//! a machine which is *not* dropped (a pooled one, or one driven by a
//! supervisor) needs a way to be told.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Whether an execution has been asked to stop.
///
/// Cloning shares the flag, so a handle outside the machine can raise it.
#[derive(Debug, Clone, Default)]
pub struct CancelFlag {
    cancelled: Arc<AtomicBool>,
}

impl CancelFlag {
    /// A flag which is not set.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Ask the execution to stop.
    #[inline]
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// Test if the execution has been asked to stop.
    #[inline]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// Clear the flag, for a machine which is being reused.
    #[inline]
    pub fn reset(&self) {
        self.cancelled.store(false, Ordering::Relaxed);
    }

    /// Test if two handles share the flag.
    #[inline]
    pub fn is_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.cancelled, &other.cancelled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_clear_and_is_shared_by_clones() {
        let flag = CancelFlag::new();
        let handle = flag.clone();

        assert!(!flag.is_cancelled());
        assert!(flag.is_same(&handle));

        handle.cancel();
        assert!(flag.is_cancelled(), "the clone raised the same flag");

        flag.reset();
        assert!(!handle.is_cancelled());

        assert!(!flag.is_same(&CancelFlag::new()));
    }

    #[test]
    fn a_flag_can_be_raised_from_another_thread() {
        let flag = CancelFlag::new();
        let handle = flag.clone();

        std::thread::spawn(move || handle.cancel())
            .join()
            .expect("the writer should not panic");

        assert!(flag.is_cancelled());
    }
}
