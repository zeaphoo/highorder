//! Shared ownership with checked borrowing.
//!
//! Every value which is not a scalar is shared: a list, an object, a string, a
//! function or a future is handed from one stack slot to the next by cloning
//! the handle rather than the data. Mutation therefore happens through a borrow,
//! and a conflicting borrow is reported as an [`AccessError`] rather than
//! panicking or blocking — that is the contract rune's `Ref`/`Mut` guards
//! implement, and the VM relies on it (`obj[key] = obj[key] + 1` must fail
//! cleanly, not deadlock).
//!
//! # Implementation note
//!
//! rune implements this over `Arc` plus an atomic access state, which is what
//! lets a value be shared across threads. This port uses `Rc`/`RefCell` while
//! the VM is single-threaded (`!Send`, see `docs/hola/vm-migration.md` R1). The
//! observable behaviour — `borrow_ref`/`borrow_mut` failing with `AccessError`
//! on a conflicting borrow, and `strong_count` deciding ownership — is the
//! same; switching to the atomic version is a local change here when a `Send`
//! VM is needed.

use std::any::Any;
use std::cell::{Ref as CellRef, RefCell, RefMut as CellRefMut};
use std::fmt;
use std::rc::Rc;

/// A shared reference into a [`Shared`] value.
pub type Ref<'a, T> = CellRef<'a, T>;

/// A shared mutable reference into a [`Shared`] value.
pub type Mut<'a, T> = CellRefMut<'a, T>;

/// A shared value.
///
/// Cloning a `Shared` bumps a reference count; the value itself is never
/// copied.
pub struct Shared<T: ?Sized> {
    inner: Rc<RefCell<T>>,
}

impl<T> Shared<T> {
    /// Construct a new shared value.
    #[inline]
    pub fn new(value: T) -> Self {
        Self {
            inner: Rc::new(RefCell::new(value)),
        }
    }

    /// Type-erase the handle.
    #[inline]
    pub fn into_any(self) -> Shared<dyn Any>
    where
        T: 'static,
    {
        Shared { inner: self.inner }
    }
}

impl<T: ?Sized> Shared<T> {
    /// Borrow the value immutably.
    #[inline]
    pub fn borrow(&self) -> Result<Ref<'_, T>, AccessError> {
        self.inner.try_borrow().map_err(|_| AccessError {
            type_name: std::any::type_name::<T>(),
            kind: AccessErrorKind::Borrowed,
        })
    }

    /// Borrow the value mutably.
    #[inline]
    pub fn borrow_mut(&self) -> Result<Mut<'_, T>, AccessError> {
        self.inner.try_borrow_mut().map_err(|_| AccessError {
            type_name: std::any::type_name::<T>(),
            kind: AccessErrorKind::BorrowedMut,
        })
    }

    /// The number of live handles, including this one.
    #[inline]
    pub fn strong_count(&self) -> usize {
        Rc::strong_count(&self.inner)
    }

    /// Test if this is the only handle to the value.
    #[inline]
    pub fn is_owned(&self) -> bool {
        self.strong_count() == 1
    }

    /// Test if two handles point at the same value.
    #[inline]
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.inner, &other.inner)
    }
}

impl<T: ?Sized> Clone for Shared<T> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            inner: Rc::clone(&self.inner),
        }
    }
}

impl<T: ?Sized + fmt::Debug> fmt::Debug for Shared<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.inner.try_borrow() {
            Ok(value) => fmt::Debug::fmt(&*value, f),
            Err(..) => write!(f, "<borrowed>"),
        }
    }
}

/// Test if two handles point at the same value.
impl<T: ?Sized> PartialEq for Shared<T> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.ptr_eq(other)
    }
}

impl<T: ?Sized> Eq for Shared<T> {}

/// Why a borrow failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessErrorKind {
    /// The value was already borrowed immutably.
    Borrowed,
    /// The value was already borrowed (mutably or immutably).
    BorrowedMut,
    /// The value is not of the type the operation expected.
    TypeMismatch,
}

/// An error raised when a value cannot be accessed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccessError {
    type_name: &'static str,
    kind: AccessErrorKind,
}

impl AccessError {
    /// Construct an error for a value borrowed while it was already borrowed.
    #[inline]
    pub const fn borrowed(type_name: &'static str) -> Self {
        Self {
            type_name,
            kind: AccessErrorKind::Borrowed,
        }
    }

    /// Construct an error for a value borrowed mutably while it was borrowed.
    #[inline]
    pub const fn borrowed_mut(type_name: &'static str) -> Self {
        Self {
            type_name,
            kind: AccessErrorKind::BorrowedMut,
        }
    }

    /// Construct an error for a value of an unexpected type.
    #[inline]
    pub const fn type_mismatch(type_name: &'static str) -> Self {
        Self {
            type_name,
            kind: AccessErrorKind::TypeMismatch,
        }
    }

    /// The reason the access failed.
    #[inline]
    pub const fn kind(&self) -> AccessErrorKind {
        self.kind
    }

    /// The type of the value the access was attempted on.
    #[inline]
    pub const fn type_name(&self) -> &'static str {
        self.type_name
    }
}

impl fmt::Display for AccessError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind {
            AccessErrorKind::Borrowed => {
                write!(f, "cannot borrow `{}`, already borrowed", self.type_name)
            }
            AccessErrorKind::BorrowedMut => {
                write!(
                    f,
                    "cannot borrow `{}` mutably, already borrowed",
                    self.type_name
                )
            }
            AccessErrorKind::TypeMismatch => {
                write!(f, "value is not a `{}`", self.type_name)
            }
        }
    }
}

impl std::error::Error for AccessError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clones_share_the_same_value() {
        let a = Shared::new(String::from("hello"));
        let b = a.clone();

        assert!(a.ptr_eq(&b));
        assert_eq!(a.strong_count(), 2);
        assert!(!a.is_owned());

        a.borrow_mut().unwrap().push_str(" world");
        assert_eq!(&*b.borrow().unwrap(), "hello world");
    }

    #[test]
    fn conflicting_borrows_are_reported() {
        let value = Shared::new(1i64);

        let _shared = value.borrow().unwrap();
        let error = value.borrow_mut().unwrap_err();
        assert_eq!(error.kind(), AccessErrorKind::BorrowedMut);
        assert!(error.to_string().contains("mutably"));

        drop(_shared);

        let mut exclusive = value.borrow_mut().unwrap();
        *exclusive += 1;

        let error = value.borrow().unwrap_err();
        assert_eq!(error.kind(), AccessErrorKind::Borrowed);
    }

    #[test]
    fn erased_handles_downcast() {
        let shared = Shared::new(42i64).into_any();
        assert_eq!(*shared.borrow().unwrap().downcast_ref::<i64>().unwrap(), 42);
        assert!(shared.borrow().unwrap().downcast_ref::<u8>().is_none());
    }

    #[test]
    fn dropping_a_handle_keeps_the_value_alive() {
        let a = Shared::new(vec![1, 2, 3]);
        let b = a.clone();
        drop(a);
        assert_eq!(b.strong_count(), 1);
        assert_eq!(b.borrow().unwrap().len(), 3);
    }
}
