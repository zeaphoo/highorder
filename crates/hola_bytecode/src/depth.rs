//! Bounds on how deeply the runtime may nest.
//!
//! Two things recurse over a graph built at runtime rather than over the source
//! which produced it, so neither can be bounded by the compiler:
//!
//! - **walking a value**: comparing two values ([`Value::try_equal`]) and
//!   formatting one (`Value`'s `Display`) descend into the values a container
//!   holds. A list nested ten thousand deep costs three lines of HOLA to build,
//!   and recursing over it exhausts the stack long before it runs out of
//!   elements (see the measurements in [`MAX_VALUE_DEPTH`]).
//! - **nesting executions**: a host function which calls back into a script
//!   (a callback handed to `sort`, a protocol function the script implements)
//!   cannot splice the call into the machine which is running, because the
//!   native frame in between needs the result to return. It builds a machine of
//!   its own instead, which costs native frames per level, and the level is not
//!   bounded by anything the compiler applies.
//!
//! Rust aborts the process when the stack overflows, and that abort is not an
//! error a program can catch. Both are therefore bounded here, and both bounds
//! are reported as ordinary [`VmError`]s: [`VmErrorKind::MaxValueDepth`] and
//! [`VmErrorKind::MaxExecutionDepth`].
//!
//! [`Value::try_equal`]: crate::value::Value::try_equal
//! [`VmError`]: crate::error::VmError
//!
//! # Why thread local
//!
//! The counters are not fields of the walker or of the machine, because both
//! nest across a boundary which has no handle on the level below it:
//!
//! - a comparison which reaches a protocol function implemented by the host
//!   runs through native frames of its own, and
//! - a native function calling a script function runs a machine of its own.
//!
//! A counter kept in a local variable would start from zero again on the other
//! side of that boundary, and the bound would never be reached. Thread local
//! state is shared by everything on the one thread an execution runs on, which
//! is exactly the scope the bound needs. Values are `!Send`, so a single value
//! graph never spans threads.

use std::cell::Cell;

use crate::error::{VmError, VmErrorKind};

/// How deeply a walk over a value graph is allowed to nest.
///
/// Comparing two tuples nested between 300 and 400 deep is enough to exhaust an
/// 8 MiB stack in an unoptimised build, so the bound sits well under that:
/// 64 levels is far more than any expression needs, and a graph deeper than
/// that is a loop which built it, which belongs in a diagnostic rather than a
/// crash.
///
/// The bound counts container levels: two graphs of exactly this depth still
/// compare, and the level past it reports the error.
///
/// Dropping a graph is bounded differently, since a destructor cannot fail: a
/// graph of values is taken apart over a worklist instead, see [`dismantle`].
///
/// [`dismantle`]: crate::dismantle
pub const MAX_VALUE_DEPTH: usize = 64;

/// How deeply executions are allowed to nest.
///
/// A level costs a little under 18 KiB in an unoptimised build, which exhausts
/// the 2 MiB stack a test thread runs on at around 120 levels; 32 keeps a wide
/// margin while leaving room for the nesting a callback-heavy program does.
pub const MAX_EXECUTION_DEPTH: usize = 32;

thread_local! {
    static VALUE_DEPTH: Cell<usize> = const { Cell::new(0) };
    static EXECUTION_DEPTH: Cell<usize> = const { Cell::new(0) };
}

/// Enter a level of a walk over a value graph.
///
/// The level is left again when the returned guard is dropped, including when
/// the walk ends in an error, so the counter cannot be left raised.
#[inline]
pub fn enter_value() -> Result<EnterValue, VmError> {
    VALUE_DEPTH.with(|depth| {
        if depth.get() >= MAX_VALUE_DEPTH {
            return Err(VmError::new(VmErrorKind::MaxValueDepth {
                max: MAX_VALUE_DEPTH,
            }));
        }

        depth.set(depth.get() + 1);
        Ok(EnterValue { _priv: () })
    })
}

/// The guard returned by [`enter_value`].
#[derive(Debug)]
#[must_use = "the level is left when the guard is dropped"]
#[non_exhaustive]
pub struct EnterValue {
    _priv: (),
}

impl Drop for EnterValue {
    #[inline]
    fn drop(&mut self) {
        VALUE_DEPTH.with(|depth| depth.set(depth.get().saturating_sub(1)));
    }
}

/// How deeply a walk over a value graph is nested right now.
///
/// Reported by the `MaxValueDepth` diagnostic and used by tests.
#[inline]
pub fn value_depth() -> usize {
    VALUE_DEPTH.with(|depth| depth.get())
}

/// Enter a level of execution nesting.
///
/// Used wherever a machine is nested inside a native frame: [`Function::call`]
/// and the slow path which builds a machine for a foreign unit.
///
/// [`Function::call`]: https://docs.rs/hola_vm
#[inline]
pub fn enter_execution() -> Result<EnterExecution, VmError> {
    EXECUTION_DEPTH.with(|depth| {
        if depth.get() >= MAX_EXECUTION_DEPTH {
            return Err(VmError::new(VmErrorKind::MaxExecutionDepth {
                max: MAX_EXECUTION_DEPTH,
            }));
        }

        depth.set(depth.get() + 1);
        Ok(EnterExecution { _priv: () })
    })
}

/// The guard returned by [`enter_execution`].
#[derive(Debug)]
#[must_use = "the level is left when the guard is dropped"]
#[non_exhaustive]
pub struct EnterExecution {
    _priv: (),
}

impl Drop for EnterExecution {
    #[inline]
    fn drop(&mut self) {
        EXECUTION_DEPTH.with(|depth| depth.set(depth.get().saturating_sub(1)));
    }
}

/// How deeply executions are nested right now.
#[inline]
pub fn execution_depth() -> usize {
    EXECUTION_DEPTH.with(|depth| depth.get())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_depth_is_bounded_and_restored() {
        assert_eq!(value_depth(), 0);

        let mut guards = std::vec::Vec::new();

        for level in 1..=MAX_VALUE_DEPTH {
            guards.push(enter_value().expect("within the bound"));
            assert_eq!(value_depth(), level);
        }

        let error = enter_value().expect_err("the bound is reached");
        assert!(matches!(
            error.kind(),
            VmErrorKind::MaxValueDepth { max } if *max == MAX_VALUE_DEPTH
        ));

        // The failed attempt did not raise the counter.
        assert_eq!(value_depth(), MAX_VALUE_DEPTH);

        guards.clear();
        assert_eq!(value_depth(), 0);
    }

    #[test]
    fn execution_depth_is_bounded_and_restored() {
        assert_eq!(execution_depth(), 0);

        let mut guards = std::vec::Vec::new();

        for level in 1..=MAX_EXECUTION_DEPTH {
            guards.push(enter_execution().expect("within the bound"));
            assert_eq!(execution_depth(), level);
        }

        let error = enter_execution().expect_err("the bound is reached");
        assert!(matches!(
            error.kind(),
            VmErrorKind::MaxExecutionDepth { max } if *max == MAX_EXECUTION_DEPTH
        ));

        guards.clear();
        assert_eq!(execution_depth(), 0);
    }

    #[test]
    fn the_two_counters_are_independent() {
        let _value = enter_value().unwrap();
        let _execution = enter_execution().unwrap();

        assert_eq!(value_depth(), 1);
        assert_eq!(execution_depth(), 1);

        drop(_value);
        assert_eq!(value_depth(), 0);
        assert_eq!(execution_depth(), 1, "the execution level is untouched");
    }
}
