//! Instruction budgets.
//!
//! A budget bounds how much work one execution may do: the machine takes one
//! permit per instruction and halts with [`VmHalt::Limited`] when there are no
//! permits left. That covers the case a program loops forever or unfolds a range
//! that never ends, which the compiler cannot see.
//!
//! [`VmHalt::Limited`]: crate::vm::VmHalt::Limited
//!
//! # Why it is a handle and not a counter
//!
//! A budget belongs to an *execution*, not to a machine: the machines one
//! execution nests — an `async` call, a stream or a generator — must draw from
//! the same permits, or a program could escape the bound by nesting. rune gets
//! that for free by keeping the counter in a thread local; HOLA deliberately
//! has no ambient state (`docs/hola/vm-architecture.md` §0), so the counter is
//! an `Arc<AtomicUsize>` which [`Vm`](crate::Vm) clones when it spawns a nested
//! machine.
//!
//! # Why it is not cancellation
//!
//! A budget is deterministic: the same program stops at the same instruction
//! every time, which is what makes it testable. A client which went away is
//! not: that is [`Vm::cancel`](crate::Vm), a separate flag with a separate halt
//! ([`VmHalt::Cancelled`], §6 #27).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// A budget which never runs out.
const UNLIMITED: usize = usize::MAX;

/// The instruction budget of an execution.
///
/// Cloning shares the permits: every machine in one execution holds a clone of
/// the same budget.
#[derive(Debug, Clone)]
pub struct Budget {
    remaining: Arc<AtomicUsize>,
}

impl Budget {
    /// A budget which never runs out.
    #[inline]
    pub fn unlimited() -> Self {
        Self::with_remaining(UNLIMITED)
    }

    /// A budget of `limit` instructions.
    ///
    /// `usize::MAX` means unlimited, which is also what a missing limit means.
    #[inline]
    pub fn new(limit: usize) -> Self {
        Self::with_remaining(limit)
    }

    #[inline]
    fn with_remaining(limit: usize) -> Self {
        Self {
            remaining: Arc::new(AtomicUsize::new(limit)),
        }
    }

    /// Test if no limit is in effect.
    #[inline]
    pub fn is_unlimited(&self) -> bool {
        self.remaining.load(Ordering::Relaxed) == UNLIMITED
    }

    /// The permits left, or `None` when unlimited.
    ///
    /// Both this and [`Budget::take`] may be called from a host which is
    /// watching the execution; only one machine consumes.
    #[inline]
    pub fn remaining(&self) -> Option<usize> {
        match self.remaining.load(Ordering::Relaxed) {
            UNLIMITED => None,
            remaining => Some(remaining),
        }
    }

    /// Replace the limit, discarding what has been consumed.
    #[inline]
    pub fn set(&self, limit: usize) {
        self.remaining.store(limit, Ordering::Relaxed);
    }

    /// Take one permit.
    ///
    /// Returns `false` once the budget is exhausted, which the machine's own
    /// loop turns into `VmHalt::Limited`.
    #[inline]
    pub fn take(&self) -> bool {
        self.consume(1)
    }

    /// Take `units` permits.
    ///
    /// This is what a native loop calls: the machine only takes a permit for
    /// the instructions it runs itself, so a host which walks a value has to
    /// take one per step or a budgeted program can still spend unbounded time
    /// inside a single call.
    #[inline]
    pub fn consume(&self, units: usize) -> bool {
        let remaining = self.remaining.load(Ordering::Relaxed);

        if remaining == UNLIMITED {
            return true;
        }

        if remaining < units {
            return false;
        }

        // One machine consumes at a time, so a load/store pair is enough; a
        // `fetch_sub` would only make the common path more expensive.
        self.remaining.store(remaining - units, Ordering::Relaxed);
        true
    }

    /// Test if two handles share permits.
    #[inline]
    pub fn is_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.remaining, &other.remaining)
    }
}

impl Default for Budget {
    #[inline]
    fn default() -> Self {
        Self::unlimited()
    }
}

impl From<usize> for Budget {
    #[inline]
    fn from(limit: usize) -> Self {
        Self::new(limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlimited_by_default() {
        let budget = Budget::unlimited();

        assert!(budget.is_unlimited());
        assert_eq!(budget.remaining(), None);

        for _ in 0..1_000 {
            assert!(budget.take());
        }
    }

    #[test]
    fn counts_down_and_stops() {
        let budget = Budget::new(3);

        assert_eq!(budget.remaining(), Some(3));
        assert!(budget.take());
        assert!(budget.take());
        assert!(budget.consume(1));
        assert!(!budget.take());
        assert_eq!(budget.remaining(), Some(0));

        // A failed take does not go below zero.
        assert!(!budget.take());
        assert_eq!(budget.remaining(), Some(0));
    }

    #[test]
    fn consuming_more_than_is_left_fails_without_spending() {
        let budget = Budget::new(10);

        assert!(!budget.consume(11));
        assert_eq!(budget.remaining(), Some(10));

        assert!(budget.consume(10));
        assert_eq!(budget.remaining(), Some(0));
    }

    #[test]
    fn clones_share_the_permits() {
        let a = Budget::new(2);
        let b = a.clone();

        assert!(a.is_same(&b));
        assert!(a.take());
        assert!(b.take());
        assert!(!a.take(), "the clone spent from the same budget");

        assert!(!a.is_same(&Budget::new(2)));
    }

    #[test]
    fn setting_replaces_what_is_left() {
        let budget = Budget::new(1);
        assert!(budget.take());
        assert!(!budget.take());

        budget.set(5);
        assert_eq!(budget.remaining(), Some(5));

        budget.set(UNLIMITED);
        assert!(budget.is_unlimited());
    }
}
