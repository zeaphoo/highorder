//! Option-like values.
//!
//! Mirrors rune's `Option<T>` as far as the VM needs it: an iterator's `next()`
//! produces one of these, and `Kind::IterNext` branches on it. The name is `Opt`
//! rather than `Option` so that referring to it does not shadow the prelude type
//! inside the crate.

use std::fmt;

use crate::dismantle::{Dismantle, Handover};
use crate::value::Value;

/// An optional value.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Opt {
    value: std::option::Option<Value>,
}

impl Opt {
    /// `Some(value)`.
    pub fn some(value: Value) -> Self {
        Self {
            value: std::option::Option::Some(value),
        }
    }

    /// `None`.
    pub fn none() -> Self {
        Self {
            value: std::option::Option::None,
        }
    }

    /// Construct from a standard option.
    pub fn new(value: std::option::Option<Value>) -> Self {
        Self { value }
    }

    /// Test if a value is present.
    pub fn is_some(&self) -> bool {
        self.value.is_some()
    }

    /// Test if no value is present.
    pub fn is_none(&self) -> bool {
        self.value.is_none()
    }

    /// Borrow the value.
    pub fn as_ref(&self) -> std::option::Option<&Value> {
        self.value.as_ref()
    }

    /// Take the value.
    pub fn into_option(self) -> std::option::Option<Value> {
        self.value
    }

    /// Take the value, leaving `None` behind.
    pub fn take(&mut self) -> std::option::Option<Value> {
        self.value.take()
    }
}

impl From<std::option::Option<Value>> for Opt {
    fn from(value: std::option::Option<Value>) -> Self {
        Self::new(value)
    }
}

impl fmt::Display for Opt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.value {
            std::option::Option::Some(value) => write!(f, "some({value})"),
            std::option::Option::None => write!(f, "none"),
        }
    }
}

impl Opt {
    /// Test two options for equality.
    ///
    /// Fails when the values nest deeper than `depth::MAX_VALUE_DEPTH`.
    pub fn try_equal(&self, other: &Opt) -> Result<bool, crate::error::VmError> {
        self.try_equal_at(other, 0)
    }

    /// Compare by content, carrying how deeply the walk has descended.
    pub fn try_equal_at(&self, other: &Opt, depth: usize) -> Result<bool, crate::error::VmError> {
        match (&self.value, &other.value) {
            (std::option::Option::Some(a), std::option::Option::Some(b)) => {
                a.try_equal_at(b, depth)
            }
            (std::option::Option::None, std::option::Option::None) => Ok(true),
            _ => Ok(false),
        }
    }
}

impl Dismantle for Opt {
    fn dismantle(&mut self, out: &mut Handover<'_>) {
        if let std::option::Option::Some(value) = self.value.take() {
            out.push(value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn some_and_none() {
        let some = Opt::some(Value::integer(1));
        assert!(some.is_some());
        assert_eq!(some.as_ref(), Some(&Value::integer(1)));
        assert_eq!(some.to_string(), "some(1)");

        let none = Opt::none();
        assert!(none.is_none());
        assert_eq!(none.to_string(), "none");
    }

    #[test]
    fn dismantles_the_inner_value() {
        let mut some = Opt::some(Value::vec(vec![Value::integer(1)]));
        let mut values = std::vec::Vec::new();
        some.dismantle(&mut Handover::new(&mut values));
        assert!(some.is_none());
        assert_eq!(values.len(), 1);
    }
}
