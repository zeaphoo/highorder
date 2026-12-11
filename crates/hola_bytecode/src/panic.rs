//! Panic reasons and panic values.
//!
//! Mirrors rune's split between a statically known [`PanicReason`] (an
//! instruction field) and a [`Panic`] value (what a program hands around). A
//! panic is a value so that it can be stored, passed to a handler and reported
//! with its own message — rune does the same (`Value` holds a `Panic`).
//!
//! HOLA has no `Result`/`Option` yet, so a panic is the only "try-able" value in
//! P2: `Kind::Try` re-raises it. Result/Option and `Protocol::TRY` arrive with
//! protocol dispatch in P3.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::dismantle::{Dismantle, Handover};

/// A statically known panic reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PanicReason {
    /// A pattern did not match where it unconditionally had to.
    UnmatchedPattern,
    /// Code the compiler proved unreachable was reached.
    Unreachable,
    /// A panic raised by the compiler without a more specific reason.
    Custom,
}

impl PanicReason {
    /// The identifier of the reason, used in disassembly and diagnostics.
    pub const fn ident(self) -> &'static str {
        match self {
            PanicReason::UnmatchedPattern => "unmatched-pattern",
            PanicReason::Unreachable => "unreachable",
            PanicReason::Custom => "custom",
        }
    }

    /// The human-readable message of the reason.
    pub const fn message(self) -> &'static str {
        match self {
            PanicReason::UnmatchedPattern => "pattern did not match",
            PanicReason::Unreachable => "reached unreachable code",
            PanicReason::Custom => "panic",
        }
    }
}

impl fmt::Display for PanicReason {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.ident())
    }
}

/// A panic value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Panic {
    reason: PanicReason,
    message: String,
}

impl Panic {
    /// Construct a panic with an explicit message.
    pub fn new(reason: PanicReason, message: impl Into<String>) -> Self {
        Self {
            reason,
            message: message.into(),
        }
    }

    /// Construct a panic from a statically known reason.
    pub fn from_reason(reason: PanicReason) -> Self {
        Self {
            reason,
            message: reason.message().to_owned(),
        }
    }

    /// The reason of the panic.
    #[inline]
    pub const fn reason(&self) -> PanicReason {
        self.reason
    }

    /// The message of the panic.
    #[inline]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for Panic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl Dismantle for Panic {
    #[inline]
    fn dismantle(&mut self, _: &mut Handover<'_>) {
        // A panic is made of a reason and a string, not of values.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reason_display_and_message() {
        assert_eq!(
            PanicReason::UnmatchedPattern.to_string(),
            "unmatched-pattern"
        );
        assert_eq!(
            PanicReason::Unreachable.message(),
            "reached unreachable code"
        );
        assert_eq!(PanicReason::Custom.to_string(), "custom");
    }

    #[test]
    fn panic_from_reason_and_message() {
        let panic = Panic::from_reason(PanicReason::Unreachable);
        assert_eq!(panic.reason(), PanicReason::Unreachable);
        assert_eq!(panic.to_string(), "reached unreachable code");

        let panic = Panic::new(PanicReason::Custom, "boom");
        assert_eq!(panic.message(), "boom");
        assert_eq!(panic, Panic::new(PanicReason::Custom, "boom"));
    }
}
