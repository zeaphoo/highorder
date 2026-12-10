//! Storage for the unit's static slots.
//!
//! Mirrors rune's `Globals`: a handle to a fixed set of slots which can be read
//! and written while a machine is running, and shared with the host.
//!
//! HOLA's `locals`, `user`, `app`, `route`, … are globals. Reading a slot which
//! the host never wrote yields `null` rather than an error, because the
//! expression rules say a missing value propagates as `null`
//! (`docs/hola/expressions.md` §5.2).

use hola_bytecode::error::{VmError, VmErrorKind};
use hola_bytecode::shared::Shared;
use hola_bytecode::value::Value;

/// A handle to the unit's static slots.
#[derive(Debug, Clone)]
pub struct Globals {
    values: Shared<Vec<Value>>,
}

impl Globals {
    /// Construct storage for `len` slots.
    pub fn new(len: usize) -> Self {
        Self {
            values: Shared::new(vec![Value::empty(); len]),
        }
    }

    /// Construct storage with no slots.
    pub fn empty() -> Self {
        Self::new(0)
    }

    /// The number of slots.
    pub fn len(&self) -> usize {
        self.values.borrow().map(|values| values.len()).unwrap_or(0)
    }

    /// Test if there are no slots.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Read a slot.
    pub fn get(&self, slot: usize) -> Result<Value, VmError> {
        let values = self.values.borrow().map_err(VmError::from)?;

        values
            .get(slot)
            .cloned()
            .ok_or(VmError::new(VmErrorKind::MissingGlobal { slot }))
    }

    /// Write a slot.
    pub fn set(&self, slot: usize, value: Value) -> Result<(), VmError> {
        let mut values = self.values.borrow_mut().map_err(VmError::from)?;

        let slot = values
            .get_mut(slot)
            .ok_or(VmError::new(VmErrorKind::MissingGlobal { slot }))?;

        *slot = value;
        Ok(())
    }

    /// Copy the current slot values, for a transaction snapshot.
    pub fn snapshot(&self) -> Result<Vec<Value>, VmError> {
        let values = self.values.borrow().map_err(VmError::from)?;
        Ok(values.clone())
    }

    /// Restore a snapshot taken by [`Globals::snapshot`].
    pub fn restore(&self, snapshot: Vec<Value>) -> Result<(), VmError> {
        let mut values = self.values.borrow_mut().map_err(VmError::from)?;

        if values.len() != snapshot.len() {
            return Err(VmError::host("transaction snapshot has the wrong size"));
        }

        *values = snapshot;
        Ok(())
    }

    /// Test if two handles refer to the same storage.
    pub fn is_same(&self, other: &Self) -> bool {
        self.values.ptr_eq(&other.values)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes_slots() {
        let globals = Globals::new(2);
        assert!(globals.get(0).unwrap().is_empty());
        globals.set(0, Value::integer(1)).unwrap();
        assert_eq!(globals.get(0).unwrap(), Value::integer(1));
        assert!(globals.get(2).is_err());
        assert!(globals.set(2, Value::null()).is_err());
    }

    #[test]
    fn clones_share_storage() {
        let a = Globals::new(1);
        let b = a.clone();
        assert!(a.is_same(&b));
        a.set(0, Value::null()).unwrap();
        assert!(b.get(0).unwrap().is_null());
        assert!(!a.is_same(&Globals::new(1)));
    }
}
