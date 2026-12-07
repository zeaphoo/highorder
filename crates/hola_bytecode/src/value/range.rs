//! Ranges.
//!
//! HOLA's `1..10`, `1..=10`, `..10`, `1..` and `..`. Kept as a value type so
//! that ranges can be stored, passed and indexed like anything else.

use std::fmt;

use crate::dismantle::{Dismantle, Handover};

/// A range value.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Range {
    /// The start of the range, if bounded.
    pub start: Option<i64>,
    /// The end of the range, if bounded.
    pub end: Option<i64>,
    /// Whether the end is included.
    pub inclusive: bool,
}

impl Range {
    /// Construct a range.
    #[inline]
    pub const fn new(start: Option<i64>, end: Option<i64>, inclusive: bool) -> Self {
        Self {
            start,
            end,
            inclusive,
        }
    }

    /// A range from `start` to `end`, exclusive.
    #[inline]
    pub const fn exclusive(start: i64, end: i64) -> Self {
        Self::new(Some(start), Some(end), false)
    }

    /// Test if the range is empty.
    pub fn is_empty(&self) -> bool {
        match (self.start, self.end) {
            (Some(start), Some(end)) => {
                if self.inclusive {
                    start > end
                } else {
                    start >= end
                }
            }
            _ => false,
        }
    }

    /// Test if the range contains `value`.
    pub fn contains(&self, value: i64) -> bool {
        if let Some(start) = self.start {
            if value < start {
                return false;
            }
        }

        match self.end {
            None => true,
            Some(end) if self.inclusive => value <= end,
            Some(end) => value < end,
        }
    }

    /// The number of elements, if bounded.
    pub fn len(&self) -> Option<usize> {
        match (self.start, self.end) {
            (Some(start), Some(end)) if !self.is_empty() => {
                let len = end - start + i64::from(self.inclusive);
                usize::try_from(len).ok()
            }
            (Some(_), Some(_)) => Some(0),
            _ => None,
        }
    }
}

impl fmt::Display for Range {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(start) = self.start {
            write!(f, "{start}")?;
        }

        write!(f, "..")?;

        if self.inclusive {
            write!(f, "=")?;
        }

        if let Some(end) = self.end {
            write!(f, "{end}")?;
        }

        Ok(())
    }
}

impl Dismantle for Range {
    #[inline]
    fn dismantle(&mut self, _: &mut Handover<'_>) {
        // A range is made of two integers.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_matches_the_source_syntax() {
        assert_eq!(Range::exclusive(1, 10).to_string(), "1..10");
        assert_eq!(Range::new(Some(1), Some(10), true).to_string(), "1..=10");
        assert_eq!(Range::new(None, Some(10), false).to_string(), "..10");
        assert_eq!(Range::new(Some(1), None, false).to_string(), "1..");
        assert_eq!(Range::new(None, None, false).to_string(), "..");
    }

    #[test]
    fn bounds() {
        let range = Range::exclusive(1, 4);
        assert!(range.contains(1));
        assert!(range.contains(3));
        assert!(!range.contains(4));
        assert_eq!(range.len(), Some(3));

        let inclusive = Range::new(Some(1), Some(4), true);
        assert!(inclusive.contains(4));
        assert_eq!(inclusive.len(), Some(4));

        let open = Range::new(Some(1), None, false);
        assert!(open.contains(1000));
        assert_eq!(open.len(), None);
        assert!(Range::exclusive(4, 4).is_empty());
        assert_eq!(Range::exclusive(4, 4).len(), Some(0));
    }
}
