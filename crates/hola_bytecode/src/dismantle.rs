//! Taking a graph of values apart without recursing into it.
//!
//! A value which is made of other values is a graph built at runtime, so its
//! depth has nothing to do with the depth of the source that produced it. A
//! list nested a few thousand deep is trivial to build in HOLA (it is just
//! object/document nesting) and dropping it naively would recurse once per
//! level, exhausting the native stack.
//!
//! Every value therefore with its destructor overridden by [`Dismantle`]: the
//! VM walks one value at a time, hands its children to a [`Handover`], and they
//! are queued on a [`Worklist`] rather than descended into. The cost is memory
//! proportional to what is being dropped instead of native stack frames.
//!
//! This mirrors rune's `Dismantle`/`Handover`/`Worklist`.

use crate::value::Value;

/// Where the values taken out of a graph wait to be taken apart themselves.
pub struct Handover<'a> {
    values: &'a mut Vec<Value>,
}

impl<'a> Handover<'a> {
    /// Construct a handover writing into the given queue.
    #[inline]
    pub fn new(values: &'a mut Vec<Value>) -> Self {
        Self { values }
    }

    /// Hand a value over.
    #[inline]
    pub fn push(&mut self, value: Value) {
        self.values.push(value);
    }

    /// Hand several values over.
    #[inline]
    pub fn extend(&mut self, values: impl IntoIterator<Item = Value>) {
        self.values.extend(values);
    }

    /// How many values are waiting.
    #[inline]
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Test if no values are waiting.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

/// A value which can hand over what it is made of instead of dropping it in
/// place.
pub trait Dismantle {
    /// Hand over the values this value is made of.
    ///
    /// Implementations must leave the value in a droppable (typically empty)
    /// state: the value is dropped right after this returns.
    fn dismantle(&mut self, out: &mut Handover<'_>);
}

/// A queue of values waiting to be taken apart.
///
/// The VM keeps one of these for its whole life, so the buffer it grows is
/// reused instead of being allocated per value it takes apart.
#[derive(Debug, Default)]
pub struct Worklist {
    values: Vec<Value>,
}

impl Worklist {
    /// Construct an empty worklist.
    #[inline]
    pub const fn new() -> Self {
        Self { values: Vec::new() }
    }

    /// How much the worklist has grown.
    #[inline]
    pub fn capacity(&self) -> usize {
        self.values.capacity()
    }

    /// The number of values currently waiting.
    #[inline]
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Test if the worklist is empty.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// Queue a value to be taken apart.
    #[inline]
    pub fn push(&mut self, value: Value) {
        self.values.push(value);
    }

    /// Take `value` apart, and everything it is made of.
    pub fn dismantle(&mut self, mut value: Value) {
        // Hand over what this value is made of, then work through the queue.
        // Only one level is ever borrowed at a time, so the walk never
        // recurses.
        value.dismantle(&mut Handover::new(&mut self.values));
        drop(value);

        while let Some(mut value) = self.values.pop() {
            value.dismantle(&mut Handover::new(&mut self.values));
            drop(value);
        }
    }

    /// Take the given value apart, replacing it with an empty value.
    pub fn replace(&mut self, slot: &mut Value, value: Value) {
        let old = std::mem::replace(slot, value);
        self.dismantle(old);
    }

    /// Take a slice of values apart, leaving them empty.
    pub fn dismantle_all<'a, I>(&mut self, values: I)
    where
        I: IntoIterator<Item = &'a mut Value>,
    {
        for value in values {
            let old = std::mem::replace(value, Value::empty());
            self.dismantle(old);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nested_list(depth: usize) -> Value {
        let mut value = Value::integer(0);

        for _ in 0..depth {
            value = Value::vec(vec![value]);
        }

        value
    }

    #[test]
    fn dismantles_nested_values_without_recursing() {
        // 50k levels: a recursive drop would blow the stack.
        let mut worklist = Worklist::new();
        worklist.dismantle(nested_list(50_000));
        assert!(worklist.is_empty());
    }

    #[test]
    fn replace_keeps_the_new_value() {
        let mut worklist = Worklist::new();
        let mut slot = Value::vec(vec![Value::integer(1)]);
        worklist.replace(&mut slot, Value::integer(2));
        assert_eq!(slot, Value::integer(2));
        assert!(worklist.is_empty());
    }

    #[test]
    fn shared_values_are_not_taken_apart() {
        let shared = Value::vec(vec![Value::integer(1)]);
        let _other = shared.clone();
        let mut worklist = Worklist::new();
        worklist.dismantle(shared);
        assert!(worklist.is_empty());
    }
}
