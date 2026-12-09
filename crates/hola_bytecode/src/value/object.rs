//! Shared objects.
//!
//! An object is HOLA's `{ key: value }`, and the thing the whole document model
//! is built out of. Two decisions matter here:
//!
//! - Keys are interned `Arc<str>`s, so inserting a field whose key came from a
//!   unit's `static_object_keys` slot costs a pointer bump rather than an
//!   allocation. `HashMap<Arc<str>, _>` still looks up by `&str`, so
//!   `object.get("name")` works unchanged.
//! - The map is a `HashMap` with the default hasher; a `Map<Hash, _>`-style
//!   pre-hashed field map (what rune uses) is a later optimisation, tracked in
//!   `docs/hola/vm-migration.md` R2.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use crate::dismantle::{Dismantle, Handover};
use crate::value::Value;

/// A shared object.
#[derive(Default, Clone, PartialEq)]
pub struct Object {
    inner: HashMap<Arc<str>, Value>,
}

impl Object {
    /// Construct an empty object.
    #[inline]
    pub fn new() -> Self {
        Self {
            inner: HashMap::new(),
        }
    }

    /// Construct an empty object with the given capacity.
    #[inline]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            inner: HashMap::with_capacity(capacity),
        }
    }

    /// The number of fields.
    #[inline]
    pub fn len(&self) -> usize {
        self.inner.len()
    }

    /// Test if the object has no fields.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    /// Insert a field, returning the previous value.
    #[inline]
    pub fn insert(&mut self, key: impl Into<Arc<str>>, value: Value) -> Option<Value> {
        self.inner.insert(key.into(), value)
    }

    /// Insert a field with an already interned key.
    ///
    /// This is the fast path used by `Kind::Object*`, where the key comes from
    /// a `static_object_keys` slot and is interned once per unit.
    #[inline]
    pub fn insert_interned(&mut self, key: Arc<str>, value: Value) -> Option<Value> {
        self.inner.insert(key, value)
    }

    /// Get a field.
    #[inline]
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.inner.get(key)
    }

    /// Get a field mutably.
    #[inline]
    pub fn get_mut(&mut self, key: &str) -> Option<&mut Value> {
        self.inner.get_mut(key)
    }

    /// Remove a field.
    #[inline]
    pub fn remove(&mut self, key: &str) -> Option<Value> {
        self.inner.remove(key)
    }

    /// Test if a field exists.
    #[inline]
    pub fn contains_key(&self, key: &str) -> bool {
        self.inner.contains_key(key)
    }

    /// Iterate over the fields.
    #[inline]
    pub fn iter(&self) -> impl Iterator<Item = (&Arc<str>, &Value)> {
        self.inner.iter()
    }

    /// Iterate over the fields mutably.
    #[inline]
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&Arc<str>, &mut Value)> {
        self.inner.iter_mut()
    }

    /// The fields, in an unspecified order.
    #[inline]
    pub fn keys(&self) -> impl Iterator<Item = &Arc<str>> {
        self.inner.keys()
    }

    /// Access the underlying map.
    #[inline]
    pub fn as_map(&self) -> &HashMap<Arc<str>, Value> {
        &self.inner
    }
}

impl From<HashMap<Arc<str>, Value>> for Object {
    #[inline]
    fn from(inner: HashMap<Arc<str>, Value>) -> Self {
        Self { inner }
    }
}

impl FromIterator<(Arc<str>, Value)> for Object {
    #[inline]
    fn from_iter<T: IntoIterator<Item = (Arc<str>, Value)>>(iter: T) -> Self {
        Self {
            inner: iter.into_iter().collect(),
        }
    }
}

impl fmt::Debug for Object {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Sorted for the same reason `Value`'s display sorts: the map's own
        // order is a hash order, so it is not the same twice.
        let mut fields = self.iter().collect::<std::vec::Vec<_>>();
        fields.sort_by(|a, b| a.0.cmp(b.0));

        let mut debug = f.debug_map();

        for (key, value) in fields {
            debug.entry(&&**key, value);
        }

        debug.finish()
    }
}

impl Object {
    /// Test two objects for equality, comparing the same keys' values.
    ///
    /// Key order does not matter, and a key present on only one side makes the
    /// two unequal. Fails when the values nest deeper than
    /// `depth::MAX_VALUE_DEPTH`.
    pub fn try_equal(&self, other: &Object) -> Result<bool, crate::error::VmError> {
        self.try_equal_at(other, 0)
    }

    /// Compare by content, carrying how deeply the walk has descended.
    pub fn try_equal_at(
        &self,
        other: &Object,
        depth: usize,
    ) -> Result<bool, crate::error::VmError> {
        if self.inner.len() != other.inner.len() {
            return Ok(false);
        }

        for (key, a) in &self.inner {
            let Some(b) = other.inner.get(key) else {
                return Ok(false);
            };

            if !a.try_equal_at(b, depth)? {
                return Ok(false);
            }
        }

        Ok(true)
    }
}

impl Dismantle for Object {
    fn dismantle(&mut self, out: &mut Handover<'_>) {
        out.extend(std::mem::take(&mut self.inner).into_values());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_get_and_remove() {
        let mut object = Object::new();
        assert!(object.is_empty());

        object.insert("name", Value::integer(1));
        assert_eq!(object.len(), 1);
        assert!(object.contains_key("name"));
        assert_eq!(object.get("name"), Some(&Value::integer(1)));
        assert_eq!(object.get("missing"), None);

        *object.get_mut("name").unwrap() = Value::integer(2);
        assert_eq!(object.get("name"), Some(&Value::integer(2)));

        assert_eq!(object.remove("name"), Some(Value::integer(2)));
        assert!(object.is_empty());
    }

    #[test]
    fn interned_keys_are_used_for_whole_key_sets() {
        let mut object = Object::new();
        let key: Arc<str> = Arc::from("done");

        assert_eq!(object.insert_interned(key.clone(), Value::bool(true)), None);
        assert_eq!(object.get("done"), Some(&Value::bool(true)));
        assert_eq!(
            object.insert_interned(key, Value::bool(false)),
            Some(Value::bool(true))
        );
    }

    #[test]
    fn dismantle_moves_values_out() {
        let mut object = Object::new();
        object.insert("a", Value::integer(1));
        object.insert("b", Value::integer(2));

        let mut values = std::vec::Vec::new();
        object.dismantle(&mut Handover::new(&mut values));
        assert!(object.is_empty());
        assert_eq!(values.len(), 2);
    }
}
