//! Type-erased shared values.
//!
//! This is HOLA's counterpart of rune's `AnyObj`: a [`Value`] which is not a
//! scalar holds one of these. It carries
//!
//! 1. a [`TypeInfo`] — the hash and readable name of the type, which is what
//!    `type_of`, protocol lookup and diagnostics use;
//! 2. a type-erased [`Shared`] handle, so the value can be borrowed as the type
//!    it is;
//! 3. an optional dismantle hook, so a graph of values can be taken apart
//!    iteratively (see [`crate::dismantle`]).
//!
//! rune derives all three with `#[derive(Any)]`. HOLA does not use macros, so
//! the hook is installed by [`AnyObj::new`] for anything implementing
//! [`Dismantle`], and the type information is derived from the Rust type name.

use std::any::Any;
use std::fmt;

use hola_core::Hash;

use crate::dismantle::{Dismantle, Handover};
use crate::shared::{AccessError, Mut, Ref, Shared};

/// Static information about a type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TypeInfo {
    /// The hash naming the type.
    pub hash: Hash,
    /// The readable name of the type.
    pub name: &'static str,
}

impl TypeInfo {
    /// Derive the information of a Rust type.
    ///
    /// The hash is derived from the bare type name (e.g. `Object`), which is
    /// what a host registers its handlers under. Two types with the same bare
    /// name in different modules would collide; use [`TypeInfo::new`] to give a
    /// host type an explicit path instead.
    pub fn of<T: 'static + ?Sized>() -> Self {
        let name = std::any::type_name::<T>();
        let bare = name.rsplit("::").next().unwrap_or(name);

        Self {
            hash: Hash::type_hash([bare]),
            name,
        }
    }

    /// Construct type information explicitly.
    pub const fn new(hash: Hash, name: &'static str) -> Self {
        Self { hash, name }
    }
}

impl fmt::Display for TypeInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name)
    }
}

/// The dismantle hook stored in an [`AnyObj`].
type DismantleFn = fn(&mut dyn Any, &mut Handover<'_>);

fn dismantle_impl<T>(value: &mut dyn Any, out: &mut Handover<'_>)
where
    T: 'static + Dismantle,
{
    if let Some(value) = value.downcast_mut::<T>() {
        value.dismantle(out);
    }
}

/// A type-erased shared value.
pub struct AnyObj {
    type_info: TypeInfo,
    value: Shared<dyn Any>,
    dismantle: DismantleFn,
}

impl AnyObj {
    /// Construct a new type-erased value.
    pub fn new<T>(value: T) -> Self
    where
        T: 'static + Dismantle,
    {
        Self {
            type_info: TypeInfo::of::<T>(),
            value: Shared::new(value).into_any(),
            dismantle: dismantle_impl::<T>,
        }
    }

    /// Construct a new type-erased value with explicit type information.
    ///
    /// This is what a host uses to give a type a stable, path-qualified name,
    /// e.g. `["ConsoleOut"]`, instead of the bare Rust type name.
    pub fn with_type_info<T>(type_info: TypeInfo, value: T) -> Self
    where
        T: 'static + Dismantle,
    {
        Self {
            type_info,
            value: Shared::new(value).into_any(),
            dismantle: dismantle_impl::<T>,
        }
    }

    /// The type information of the value.
    #[inline]
    pub const fn type_info(&self) -> TypeInfo {
        self.type_info
    }

    /// The hash naming the type of the value.
    #[inline]
    pub const fn type_hash(&self) -> Hash {
        self.type_info.hash
    }

    /// Test if the value is of type `T`.
    pub fn is<T: 'static>(&self) -> bool {
        self.value
            .borrow()
            .map(|value| value.is::<T>())
            .unwrap_or(false)
    }

    /// Borrow the value as `T`.
    pub fn borrow_ref<T: 'static>(&self) -> Result<Ref<'_, T>, AccessError> {
        let value = self.value.borrow()?;

        Ref::filter_map(value, |value| value.downcast_ref::<T>())
            .map_err(|_| AccessError::type_mismatch(self.type_info.name))
    }

    /// Borrow the value as `T` mutably.
    pub fn borrow_mut<T: 'static>(&self) -> Result<Mut<'_, T>, AccessError> {
        let value = self.value.borrow_mut()?;

        Mut::filter_map(value, |value| value.downcast_mut::<T>())
            .map_err(|_| AccessError::type_mismatch(self.type_info.name))
    }

    /// Test if this is the only handle to the value.
    #[inline]
    pub fn is_owned(&self) -> bool {
        self.value.is_owned()
    }

    /// Test if two handles point at the same value.
    #[inline]
    pub fn ptr_eq(&self, other: &Self) -> bool {
        self.value.ptr_eq(&other.value)
    }

    /// Take the value apart, handing its contents over to `out`.
    ///
    /// Only does anything when this is the only handle: a value which is still
    /// shared is left in place, since it is not being dropped.
    pub fn dismantle(&self, out: &mut Handover<'_>) {
        if !self.is_owned() {
            return;
        }

        let Ok(mut value) = self.value.borrow_mut() else {
            return;
        };

        (self.dismantle)(&mut *value, out);
    }
}

impl Clone for AnyObj {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            type_info: self.type_info,
            value: self.value.clone(),
            dismantle: self.dismantle,
        }
    }
}

impl fmt::Debug for AnyObj {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AnyObj")
            .field("type", &self.type_info.name)
            .field("owned", &self.is_owned())
            .finish()
    }
}

impl PartialEq for AnyObj {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.ptr_eq(other)
    }
}

impl Eq for AnyObj {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::Object;

    #[test]
    fn type_info_from_type() {
        let info = TypeInfo::of::<Object>();
        assert_eq!(info.name, "hola_bytecode::value::object::Object");
        assert_eq!(info.hash, Hash::type_hash(["Object"]));
    }

    #[test]
    fn borrow_checks_the_type() {
        let object = AnyObj::new(Object::new());

        assert!(object.is::<Object>());
        assert!(!object.is::<u32>());
        assert!(object.borrow_ref::<Object>().is_ok());
        assert!(object.borrow_mut::<Object>().is_ok());

        let error = object.borrow_ref::<u32>().unwrap_err();
        assert_eq!(error.kind(), crate::shared::AccessErrorKind::TypeMismatch);
    }

    #[test]
    fn explicit_type_info() {
        let object = AnyObj::with_type_info(
            TypeInfo::new(Hash::type_hash(["ConsoleOut"]), "ConsoleOut"),
            Object::new(),
        );

        assert_eq!(object.type_hash(), Hash::type_hash(["ConsoleOut"]));
        assert_eq!(object.type_info().name, "ConsoleOut");
    }

    #[test]
    fn clones_share_and_ownership_is_reported() {
        let a = AnyObj::new(Object::new());
        assert!(a.is_owned());

        let b = a.clone();
        assert!(!a.is_owned());
        assert!(a.ptr_eq(&b));
        assert_eq!(a, b);
    }

    #[test]
    fn conflicting_borrow_is_reported() {
        let object = AnyObj::new(Object::new());
        let _shared = object.borrow_ref::<Object>().unwrap();
        assert!(object.borrow_mut::<Object>().is_err());
    }
}
