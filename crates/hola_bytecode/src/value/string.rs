//! Shared strings.
//!
//! A string is a value like any other: cloning it bumps a handle, and it is
//! mutated through a borrow. This is a newtype (rather than `std::string::String`
//! stored directly) so that it has a stable type name and hash, which is what
//! `type_of` and protocol lookup use.

use std::fmt;
use std::ops::Deref;

use crate::dismantle::{Dismantle, Handover};

/// A shared string.
#[derive(Default, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct String {
    inner: std::string::String,
}

impl String {
    /// Construct a new string.
    #[inline]
    pub fn new(value: impl Into<std::string::String>) -> Self {
        Self {
            inner: value.into(),
        }
    }

    /// Access the string as a `&str`.
    #[inline]
    pub fn as_str(&self) -> &str {
        &self.inner
    }

    /// The length of the string in characters.
    ///
    /// HOLA indexes and slices strings by character, so this is the length
    /// users see. Use [`String::byte_len`] for the encoded size.
    #[inline]
    pub fn len(&self) -> usize {
        self.inner.chars().count()
    }

    /// The length of the string in bytes.
    #[inline]
    pub fn byte_len(&self) -> usize {
        self.inner.len()
    }

    /// Test if the string is empty.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    /// Append a string slice.
    #[inline]
    pub fn push_str(&mut self, value: &str) {
        self.inner.push_str(value);
    }

    /// Access the underlying owned string.
    #[inline]
    pub fn as_mut_string(&mut self) -> &mut std::string::String {
        &mut self.inner
    }

    /// Convert into the underlying owned string.
    #[inline]
    pub fn into_std_string(self) -> std::string::String {
        self.inner
    }
}

impl Deref for String {
    type Target = str;

    #[inline]
    fn deref(&self) -> &str {
        &self.inner
    }
}

impl From<&str> for String {
    #[inline]
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<std::string::String> for String {
    #[inline]
    fn from(value: std::string::String) -> Self {
        Self::new(value)
    }
}

impl From<String> for std::string::String {
    #[inline]
    fn from(value: String) -> Self {
        value.inner
    }
}

impl fmt::Display for String {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.inner)
    }
}

impl fmt::Debug for String {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl Dismantle for String {
    #[inline]
    fn dismantle(&mut self, _: &mut Handover<'_>) {
        // A string is made of characters, not values.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn length_is_counted_in_characters() {
        let string = String::new("héllo");
        assert_eq!(string.len(), 5);
        assert_eq!(string.byte_len(), 6);
        assert_eq!(string.as_str(), "héllo");
        assert!(!string.is_empty());
    }

    #[test]
    fn pushes_and_converts() {
        let mut string = String::from("a");
        string.push_str("b");
        assert_eq!(&*string, "ab");
        assert_eq!(string.into_std_string(), "ab");
        assert_eq!(String::from(std::string::String::from("x")).as_str(), "x");
    }
}
