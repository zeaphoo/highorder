//! Instruction budget.
//!
//! Mirrors rune's `budget`: execution counts instructions and stops with
//! `VmHalt::Limited` when the count runs out, so a host can bound how long an
//! embedded program may run. Budgeting is off by default.
//!
//! The counter lives in a thread-local cell, which is what lets [`Vm::run`] and
//! native functions agree on it without threading a parameter through every
//! operation. HOLA is single-threaded per machine, so a `Cell` is enough — no
//! atomics.
//!
//! [`Vm::run`]: crate::vm::Vm::run

use std::cell::Cell;

/// A budget which never runs out.
const UNLIMITED: usize = usize::MAX;

thread_local! {
    static BUDGET: Cell<usize> = const { Cell::new(UNLIMITED) };
}

/// Take one unit of budget.
///
/// Returns `false` when the budget is exhausted, which the run loop turns into
/// `VmHalt::Limited`.
#[inline]
pub fn take() -> bool {
    BUDGET.with(|budget| {
        let value = budget.get();

        if value == UNLIMITED {
            return true;
        }

        if value == 0 {
            return false;
        }

        budget.set(value - 1);
        true
    })
}

/// Run `f` with the given instruction budget.
///
/// The previous budget is restored afterwards, so budgeted and unbudgeted work
/// can be nested.
pub fn with<R>(budget: usize, f: impl FnOnce() -> R) -> R {
    let previous = BUDGET.with(|cell| cell.replace(budget));
    let guard = Guard { previous };
    let result = f();
    drop(guard);
    result
}

/// Set the budget of the current thread, returning the previous one.
pub fn set(budget: usize) -> usize {
    BUDGET.with(|cell| cell.replace(budget))
}

/// The budget left on the current thread, or `None` when unlimited.
pub fn remaining() -> Option<usize> {
    BUDGET.with(|cell| match cell.get() {
        UNLIMITED => None,
        value => Some(value),
    })
}

struct Guard {
    previous: usize,
}

impl Drop for Guard {
    fn drop(&mut self) {
        BUDGET.with(|cell| cell.set(self.previous));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlimited_by_default() {
        assert!(remaining().is_none());
        assert!(take());
    }

    #[test]
    fn counts_down_and_stops() {
        let limited = with(3, || {
            let mut taken = 0;

            while take() {
                taken += 1;
            }

            taken
        });

        assert_eq!(limited, 3);
        assert!(remaining().is_none());
    }

    #[test]
    fn restores_the_previous_budget() {
        set(10);
        let inner = with(2, || {
            take();
            remaining()
        });
        assert_eq!(inner, Some(1));
        assert_eq!(remaining(), Some(10));
        set(UNLIMITED);
    }
}
