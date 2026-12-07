//! Shared tuples.
//!
//! Kept separate from [`Vec`](crate::value::Vec) even though both are a
//! sequence: a tuple is a fixed-shape value (what `Kind::Tuple2` builds, what
//! `Environment` reifies) while a list is a container. They answer to different
//! type hashes and therefore to different protocols.

use std::fmt;
use std::ops::{Deref, DerefMut};

use crate::dismantle::{Dismantle, Handover};
use crate::value::Value;

/// A shared tuple.
#[derive(Default, Clone, PartialEq)]
pub struct Tuple {
    inner: std::vec::Vec<Value>,
}

impl Tuple {
    /// Construct an empty tuple.
    #[inline]
    pub const fn new() -> Self {
        Self {
            inner: std::vec::Vec::new(),
        }
    }

    /// Construct a tuple from values.
    #[inline]
    pub fn from_values(values: std::vec::Vec<Value>) -> Self {
        Self { inner: values }
    }

    /// The number of elements.
    #[inline]
    pub fn len(&self) -> usize {
        self.inner.len()
    }

    /// Test if the tuple is empty.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    /// Get an element.
    #[inline]
    pub fn get(&self, index: usize) -> Option<&Value> {
        self.inner.get(index)
    }

    /// Get an element mutably.
    #[inline]
    pub fn get_mut(&mut self, index: usize) -> Option<&mut Value> {
        self.inner.get_mut(index)
    }

    /// Iterate over the elements.
    #[inline]
    pub fn iter(&self) -> std::slice::Iter<'_, Value> {
        self.inner.iter()
    }

    /// Access the elements as a slice.
    #[inline]
    pub fn as_slice(&self) -> &[Value] {
        &self.inner
    }
}

impl From<std::vec::Vec<Value>> for Tuple {
    #[inline]
    fn from(inner: std::vec::Vec<Value>) -> Self {
        Self { inner }
    }
}

impl Deref for Tuple {
    type Target = [Value];

    #[inline]
    fn deref(&self) -> &[Value] {
        &self.inner
    }
}

impl DerefMut for Tuple {
    #[inline]
    fn deref_mut(&mut self) -> &mut [Value] {
        &mut self.inner
    }
}

impl fmt::Debug for Tuple {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Tuple").field(&self.inner).finish()
    }
}

impl Tuple {
    /// Test two tuples for equality, element by element.
    ///
    /// Fails when the elements nest deeper than `depth::MAX_VALUE_DEPTH`.
    pub fn try_equal(&self, other: &Tuple) -> Result<bool, crate::error::VmError> {
        self.try_equal_at(other, 0)
    }

    /// Compare by content, carrying how deeply the walk has descended.
    pub fn try_equal_at(&self, other: &Tuple, depth: usize) -> Result<bool, crate::error::VmError> {
        if self.inner.len() != other.inner.len() {
            return Ok(false);
        }

        for (a, b) in self.inner.iter().zip(other.inner.iter()) {
            if !a.try_equal_at(b, depth)? {
                return Ok(false);
            }
        }

        Ok(true)
    }
}

impl Dismantle for Tuple {
    fn dismantle(&mut self, out: &mut Handover<'_>) {
        out.extend(std::mem::take(&mut self.inner));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexes_and_dismantles() {
        let mut tuple = Tuple::from_values(vec![Value::integer(1), Value::null()]);
        assert_eq!(tuple.len(), 2);
        assert_eq!(tuple.get(1), Some(&Value::null()));
        *tuple.get_mut(0).unwrap() = Value::integer(9);
        assert_eq!(tuple[0], Value::integer(9));

        let mut values = std::vec::Vec::new();
        tuple.dismantle(&mut Handover::new(&mut values));
        assert!(tuple.is_empty());
        assert_eq!(values.len(), 2);
    }
}
