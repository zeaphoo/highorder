//! Source spans.
//!
//! Kept deliberately tiny: HOLA's error reporting points at a path in the
//! object tree (`Program.xxx.yyy`) plus a byte range in the source file, so a
//! span is a range plus the file it came from.

use std::fmt;

/// A byte range in a source file.
#[derive(
    Debug,
    Default,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
)]
pub struct Span {
    /// Start of the span, inclusive.
    pub start: usize,
    /// End of the span, exclusive.
    pub end: usize,
}

impl Span {
    /// A span which points at nothing.
    pub const EMPTY: Span = Span { start: 0, end: 0 };

    /// Construct a new span.
    #[inline]
    pub const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    /// The length of the span in bytes.
    #[inline]
    pub const fn len(&self) -> usize {
        self.end.saturating_sub(self.start)
    }

    /// Test if the span is empty.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.start >= self.end
    }

    /// Test if the span contains the given byte offset.
    #[inline]
    pub const fn contains(&self, offset: usize) -> bool {
        offset >= self.start && offset < self.end
    }
}

impl fmt::Display for Span {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}..{}", self.start, self.end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basics() {
        let span = Span::new(3, 8);
        assert_eq!(span.len(), 5);
        assert!(!span.is_empty());
        assert!(span.contains(3));
        assert!(!span.contains(8));
        assert_eq!(Span::EMPTY.len(), 0);
        assert_eq!(span.to_string(), "3..8");
    }
}
