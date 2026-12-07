//! Whether a call frame is part of the same machine or enters from outside.
//!
//! Mirrors rune's `Isolated`: a call which was started by the host (rather than
//! by an instruction inside the unit) exits the machine when it returns, while
//! an internal call just returns to its caller.

/// Whether a call frame exits the machine when it returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Isolated {
    /// An internal call: returning goes back to the caller's frame.
    None,
    /// A call from outside: returning exits the machine.
    Isolated,
}

impl Isolated {
    /// Test if returning from this frame exits the machine.
    #[inline]
    pub const fn is_isolated(self) -> bool {
        matches!(self, Isolated::Isolated)
    }
}
