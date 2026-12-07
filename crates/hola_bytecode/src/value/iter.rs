//! Iterators.
//!
//! `Iter` is the value behind `Protocol::INTO_ITER` and `Protocol::NEXT`: it
//! holds a source value and how far through it the iteration is. This is
//! HOLA's counterpart of rune's iterator types, kept as data so that the
//! contract crate can answer the protocol and the VM can branch on the result
//! without knowing what is being iterated.

use std::fmt;

use crate::dismantle::{Dismantle, Handover};
use crate::value::Value;

/// A value being iterated.
#[derive(Debug, Clone)]
pub struct Iter {
    source: Value,
    index: i64,
}

impl Iter {
    /// Start iterating a value.
    pub fn new(source: Value) -> Self {
        Self { source, index: 0 }
    }

    /// The value being iterated.
    #[inline]
    pub fn source(&self) -> &Value {
        &self.source
    }

    /// The position of the iteration.
    #[inline]
    pub fn index(&self) -> i64 {
        self.index
    }

    /// Advance the iterator.
    ///
    /// Returns `None` once the source is exhausted. A source which cannot be
    /// iterated is exhausted immediately rather than failing, so that a host
    /// which registers `INTO_ITER` for an unsupported value gets an empty loop
    /// rather than a crash.
    pub fn next(&mut self) -> Option<Value> {
        let index = self.index;
        self.index += 1;

        if index < 0 {
            return None;
        }

        let index = index as usize;

        if let Some(vec) = self.source.as_vec() {
            return vec.get(index).cloned();
        }

        if let Some(tuple) = self.source.as_tuple() {
            return tuple.get(index).cloned();
        }

        if let Some(string) = self.source.as_string() {
            return string
                .as_str()
                .chars()
                .nth(index)
                .map(|c| Value::string(c.to_string()));
        }

        if let Some(range) = self.source.as_range() {
            let start = range.start.unwrap_or(0);
            let value = start.checked_add(index as i64)?;

            if let Some(end) = range.end {
                let past = if range.inclusive {
                    value > end
                } else {
                    value >= end
                };

                if past {
                    return None;
                }
            }

            return Some(Value::integer(value));
        }

        None
    }

    /// Iterate the source into a list, for diagnostics and tests.
    pub fn to_values(mut self) -> std::vec::Vec<Value> {
        let mut values = std::vec::Vec::new();

        while let Some(value) = self.next() {
            values.push(value);
        }

        values
    }
}

impl Dismantle for Iter {
    fn dismantle(&mut self, out: &mut Handover<'_>) {
        out.push(self.source.take());
    }
}

impl fmt::Display for Iter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<iter {} at {}>", self.source.type_name(), self.index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::Range;

    fn list(values: &[i64]) -> Value {
        Value::vec(values.iter().copied().map(Value::integer).collect())
    }

    #[test]
    fn iterates_lists_and_tuples() {
        assert_eq!(
            Iter::new(list(&[1, 2])).to_values(),
            vec![Value::integer(1), Value::integer(2)]
        );

        assert_eq!(
            Iter::new(Value::tuple(vec![Value::bool(true)])).to_values(),
            vec![Value::bool(true)]
        );
    }

    #[test]
    fn iterates_strings_by_character() {
        let expected = "héllo"
            .chars()
            .map(|c| Value::string(c.to_string()))
            .collect::<Vec<_>>();

        assert_eq!(Iter::new(Value::string("héllo")).to_values(), expected);
    }

    #[test]
    fn iterates_ranges() {
        assert_eq!(
            Iter::new(Value::range(Range::exclusive(1, 4))).to_values(),
            vec![Value::integer(1), Value::integer(2), Value::integer(3)]
        );

        assert_eq!(
            Iter::new(Value::range(Range::new(Some(1), Some(2), true))).to_values(),
            vec![Value::integer(1), Value::integer(2)]
        );
    }

    #[test]
    fn unsupported_sources_are_exhausted() {
        assert!(Iter::new(Value::integer(1)).to_values().is_empty());
    }
}
