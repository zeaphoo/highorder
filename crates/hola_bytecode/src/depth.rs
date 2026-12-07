//! How deeply a walk over a value graph is allowed to nest.
//!
//! Comparing two values ([`Value::try_equal`]) and formatting one (`Value`'s
//! `Display`) descend into the values a container holds. A list nested ten
//! thousand deep costs three lines of HOLA to build, and recursing over it
//! exhausts the stack long before it runs out of elements — and a stack
//! overflow in Rust aborts the process, which is not an error a program can
//! catch.
//!
//! # Where the bound lives
//!
//! The depth travels **as an argument**, not in a thread local: `try_equal_at`
//! and the `Displayer` wrapper each take a `usize`. rune keeps it in its
//! environment, so that a walk which reaches a host-implemented protocol
//! function keeps counting; HOLA has no ambient state at all
//! (`docs/hola/vm-architecture.md` §0), and the one boundary a value walk can
//! cross is a protocol function, which gets the depth from its caller.
//!
//! The same used to be true of **execution nesting** (a host function calling
//! back into a script). That is gone: one execution runs one unit, a function
//! value from another unit reports [`VmErrorKind::ForeignFunction`], and a
//! handler is not given the capability to start a machine (§6 #30).
//!
//! [`Value::try_equal`]: crate::value::Value::try_equal
//! [`VmErrorKind::ForeignFunction`]: crate::error::VmErrorKind::ForeignFunction

/// How deeply a walk over a value graph is allowed to nest.
///
/// Comparing two tuples nested between 300 and 400 deep is enough to exhaust an
/// 8 MiB stack in an unoptimised build, so the bound sits well under that:
/// 64 levels is far more than any expression needs, and a graph deeper than
/// that is a loop which built it, which belongs in a diagnostic rather than a
/// crash.
///
/// The bound counts container levels: two graphs of exactly this depth still
/// compare, and the level past it reports [`MaxValueDepth`]; formatting, which
/// cannot fail, reads as `…` instead.
///
/// Dropping a graph is bounded differently, since a destructor cannot fail: a
/// graph of values is taken apart over a worklist instead, see [`dismantle`].
///
/// [`MaxValueDepth`]: crate::error::VmErrorKind::MaxValueDepth
/// [`dismantle`]: crate::dismantle
pub const MAX_VALUE_DEPTH: usize = 64;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bound_is_well_under_what_a_stack_holds() {
        // A level of the walk is two `Value` frames plus a borrow guard; 64
        // levels stay far below the 8 MiB stack the note above measured.
        assert!(MAX_VALUE_DEPTH >= 32);
        assert!(MAX_VALUE_DEPTH <= 128);
    }
}
