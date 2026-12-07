//! Shared lists.
//!
//! A list is HOLA's `[1, 2, 3]` (and the target of `Kind::Vec`). It is shared
//! and mutated through a borrow, so `list[0] = 1` writes in place instead of
//! copying the list.

use std::fmt;
use std::ops::{Deref, DerefMut};

use crate::dismantle::{Dismantle, Handover};
use crate::value::Value;

/// A shared list.
#[derive(Default, Clone, PartialEq)]
pub struct Vec {
    inner: std::vec::Vec<Value>,
}

impl Vec {
    /// Construct an empty list.
    #[inline]
    pub const fn new() -> Self {
        Self {
            inner: std::vec::Vec::new(),
        }
    }

    /// Construct an empty list with the given capacity.
    #[inline]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            inner: std::vec::Vec::with_capacity(capacity),
        }
    }

    /// The number of elements.
    #[inline]
    pub fn len(&self) -> usize {
        self.inner.len()
    }

    /// Test if the list is empty.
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

    /// Push an element.
    #[inline]
    pub fn push(&mut self, value: Value) {
        self.inner.push(value);
    }

    /// Insert an element at `index`.
    #[inline]
    pub fn insert(&mut self, index: usize, value: Value) {
        self.inner.insert(index, value);
    }

    /// Remove the element at `index`.
    #[inline]
    pub fn remove(&mut self, index: usize) -> Option<Value> {
        if index < self.inner.len() {
            Some(self.inner.remove(index))
        } else {
            None
        }
    }

    /// Iterate over the elements.
    #[inline]
    pub fn iter(&self) -> std::slice::Iter<'_, Value> {
        self.inner.iter()
    }

    /// Iterate over the elements mutably.
    #[inline]
    pub fn iter_mut(&mut self) -> std::slice::IterMut<'_, Value> {
        self.inner.iter_mut()
    }

    /// Access the elements as a slice.
    #[inline]
    pub fn as_slice(&self) -> &[Value] {
        &self.inner
    }
}

impl From<std::vec::Vec<Value>> for Vec {
    #[inline]
    fn from(inner: std::vec::Vec<Value>) -> Self {
        Self { inner }
    }
}

impl FromIterator<Value> for Vec {
    #[inline]
    fn from_iter<T: IntoIterator<Item = Value>>(iter: T) -> Self {
        Self {
            inner: iter.into_iter().collect(),
        }
    }
}

impl Deref for Vec {
    type Target = [Value];

    #[inline]
    fn deref(&self) -> &[Value] {
        &self.inner
    }
}

impl DerefMut for Vec {
    #[inline]
    fn deref_mut(&mut self) -> &mut [Value] {
        &mut self.inner
    }
}

impl fmt::Debug for Vec {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl Vec {
    /// Test two lists for equality, element by element.
    ///
    /// Fails when the elements nest deeper than `depth::MAX_VALUE_DEPTH`.
    pub fn try_equal(&self, other: &Vec) -> Result<bool, crate::error::VmError> {
        self.try_equal_at(other, 0)
    }

    /// Compare by content, carrying how deeply the walk has descended.
    pub fn try_equal_at(&self, other: &Vec, depth: usize) -> Result<bool, crate::error::VmError> {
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

impl Dismantle for Vec {
    fn dismantle(&mut self, out: &mut Handover<'_>) {
        // `take` leaves the list empty, so the elements are moved out in one
        // pass instead of being dropped one level at a time.
        out.extend(std::mem::take(&mut self.inner));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mutate_and_index() {
        let mut vec = Vec::new();
        vec.push(Value::integer(1));
        vec.push(Value::integer(2));
        assert_eq!(vec.len(), 2);
        assert_eq!(vec.get(0), Some(&Value::integer(1)));

        *vec.get_mut(1).unwrap() = Value::integer(3);
        assert_eq!(vec[1], Value::integer(3));

        assert_eq!(vec.remove(0), Some(Value::integer(1)));
        assert_eq!(vec.len(), 1);
        assert_eq!(vec.remove(5), None);
    }

    #[test]
    fn dismantle_moves_elements_out() {
        let mut vec = Vec::from(vec![Value::integer(1), Value::integer(2)]);
        let mut values = std::vec::Vec::new();
        vec.dismantle(&mut Handover::new(&mut values));
        assert!(vec.is_empty());
        assert_eq!(values.len(), 2);
    }
}
