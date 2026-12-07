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
//! # Implementation
//!
//! The handle is an `Arc<RwLock<T>>`, so a `Shared` becomes `Send + Sync` as
//! soon as `T` does — which is what lets the machine live in a `tokio` task
//! (see `docs/hola/vm-architecture.md` §0 and `vm-migration.md` R14).
//!
//! A conflicting borrow is mapped onto [`AccessError`] from `try_read` /
//! `try_write`, so the observable behaviour is the `RefCell` behaviour this
//! replaced. Two consequences are worth knowing:
//!
//! - **guards are `!Send`**, which means holding one across an `.await` is a
//!   compile error rather than a discipline a reviewer has to catch;
//! - the lock never blocks and never poisons: `try_*` reports a conflict, so a
//!   panic in a host function cannot brick a value the document still shares.
//!
//! The lock is `parking_lot`'s rather than `std`'s: measured on the VM benches
//! it costs about half as much on the borrow-heavy paths (`object` +12% vs
//! +27%, `iter` +14% vs +21% against the previous `RefCell`). The numbers and
//! the decision are in `docs/hola/vm-migration.md` R14.
//!
//! [`Ref`]/[`Mut`] are not the `RwLock` guards themselves: `AnyObj` erases its
//! type to `dyn Any` and projects the borrow back to a concrete `T`, which needs
//! `RwLockReadGuard::map` (still unstable). The wrapper below does the same job
//! on stable: it holds the erased guard and re-derives `&T` on each `deref`,
//! which costs one `TypeId` comparison per access.

use std::any::Any;
use std::fmt;
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use parking_lot::{RwLock, RwLockReadGuard, RwLockWriteGuard};

/// A shared reference into a value erased as `dyn Any`, projected to `T`.
///
/// Holding one keeps the value borrowed, so no `borrow_mut` can be made while
/// it is alive. `!Send`: a borrow must not outlive the synchronous stretch that
/// made it.
pub struct Ref<'a, T> {
    guard: RwLockReadGuard<'a, dyn Any + Send + Sync>,
    value: PhantomData<&'a T>,
}

impl<'a, T: 'static> Ref<'a, T> {
    /// Project an erased borrow onto `T`.
    ///
    /// `None` when the value is not a `T`, which the caller reports as
    /// [`AccessErrorKind::TypeMismatch`].
    #[inline]
    pub fn downcast(guard: RwLockReadGuard<'a, dyn Any + Send + Sync>) -> Option<Self> {
        guard.downcast_ref::<T>()?;

        Some(Self {
            guard,
            value: PhantomData,
        })
    }
}

impl<T: 'static> Deref for Ref<'_, T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &Self::Target {
        // The type was checked when the borrow was made, and the guard cannot
        // outlive the value, so this cannot fail.
        self.guard
            .downcast_ref::<T>()
            .expect("the borrow was type-checked when it was made")
    }
}

/// A mutable reference into a value erased as `dyn Any`, projected to `T`.
///
/// See [`Ref`] for the reasoning; this is the exclusive counterpart.
pub struct Mut<'a, T> {
    guard: RwLockWriteGuard<'a, dyn Any + Send + Sync>,
    value: PhantomData<&'a mut T>,
}

impl<'a, T: 'static> Mut<'a, T> {
    /// Project an erased exclusive borrow onto `T`.
    #[inline]
    pub fn downcast(guard: RwLockWriteGuard<'a, dyn Any + Send + Sync>) -> Option<Self> {
        guard.downcast_ref::<T>()?;

        Some(Self {
            guard,
            value: PhantomData,
        })
    }
}

impl<T: 'static> Deref for Mut<'_, T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &Self::Target {
        self.guard
            .downcast_ref::<T>()
            .expect("the borrow was type-checked when it was made")
    }
}

impl<T: 'static> DerefMut for Mut<'_, T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.guard
            .downcast_mut::<T>()
            .expect("the borrow was type-checked when it was made")
    }
}

impl<T: fmt::Debug + 'static> fmt::Debug for Ref<'_, T> {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&**self, f)
    }
}

impl<T: fmt::Display + 'static> fmt::Display for Ref<'_, T> {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&**self, f)
    }
}

impl<T: fmt::Debug + 'static> fmt::Debug for Mut<'_, T> {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&**self, f)
    }
}

impl<T: fmt::Display + 'static> fmt::Display for Mut<'_, T> {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&**self, f)
    }
}

/// A shared value.
///
/// Cloning a `Shared` bumps a reference count; the value itself is never
/// copied.
pub struct Shared<T: ?Sized> {
    inner: Arc<RwLock<T>>,
}

impl<T> Shared<T> {
    /// Construct a new shared value.
    #[inline]
    pub fn new(value: T) -> Self {
        Self {
            inner: Arc::new(RwLock::new(value)),
        }
    }

    /// Type-erase the handle.
    ///
    /// The erased type carries `Send + Sync` because a `Value` has to be `Send`
    /// to live in a `tokio` task (`docs/hola/vm-architecture.md` §0): a bare
    /// `dyn Any` would make every non-scalar value `!Send`.
    #[inline]
    pub fn into_any(self) -> Shared<dyn Any + Send + Sync>
    where
        T: Any + Send + Sync,
    {
        Shared { inner: self.inner }
    }
}

impl<T: ?Sized> Shared<T> {
    /// Borrow the value immutably.
    ///
    /// Several immutable borrows may be live at once, which is what makes
    /// `x == x` and `[x, x]` work.
    #[inline]
    pub fn borrow(&self) -> Result<RwLockReadGuard<'_, T>, AccessError> {
        read_guard(&self.inner).ok_or_else(|| AccessError {
            type_name: std::any::type_name::<T>(),
            kind: AccessErrorKind::Borrowed,
        })
    }

    /// Borrow the value mutably.
    #[inline]
    pub fn borrow_mut(&self) -> Result<RwLockWriteGuard<'_, T>, AccessError> {
        write_guard(&self.inner).ok_or_else(|| AccessError {
            type_name: std::any::type_name::<T>(),
            kind: AccessErrorKind::BorrowedMut,
        })
    }

    /// The number of live handles, including this one.
    #[inline]
    pub fn strong_count(&self) -> usize {
        Arc::strong_count(&self.inner)
    }

    /// Test if this is the only handle to the value.
    #[inline]
    pub fn is_owned(&self) -> bool {
        self.strong_count() == 1
    }

    /// Test if two handles point at the same value.
    #[inline]
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }
}

/// Take a read guard, mapping the two failure modes apart.
///
/// `WouldBlock` is a borrow conflict, which the caller reports. Poisoning means
/// a writer panicked; the value is still consistent enough to hand out, and a
/// panic in the host must not make the value unusable for the rest of the
/// document.
#[inline]
fn read_guard<T: ?Sized>(lock: &RwLock<T>) -> Option<RwLockReadGuard<'_, T>> {
    lock.try_read()
}

/// Take a write guard; see [`read_guard`].
#[inline]
fn write_guard<T: ?Sized>(lock: &RwLock<T>) -> Option<RwLockWriteGuard<'_, T>> {
    lock.try_write()
}

impl<T: ?Sized> Clone for Shared<T> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<T: ?Sized + fmt::Debug> fmt::Debug for Shared<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.borrow() {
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
    fn several_readers_do_not_conflict() {
        // `x == x` compares the same handle twice, and `[x, x]` formats the
        // same value twice while both borrows are alive, so a read must not
        // shut another read out.
        let value = Shared::new(String::from("same"));

        let a = value.borrow().unwrap();
        let b = value.borrow().unwrap();

        assert_eq!(&*a, &*b);
        std::mem::drop((a, b));

        assert!(value.borrow_mut().is_ok());
    }

    #[test]
    fn erased_handles_downcast() {
        let shared = Shared::new(42i64).into_any();
        assert_eq!(*shared.borrow().unwrap().downcast_ref::<i64>().unwrap(), 42);
        assert!(shared.borrow().unwrap().downcast_ref::<u8>().is_none());
    }

    #[test]
    fn projected_borrows_keep_the_value_borrowed() {
        let shared = Shared::new(42i64).into_any();

        let borrow: Ref<'_, i64> = Ref::downcast(shared.borrow().unwrap()).unwrap();
        assert_eq!(*borrow, 42);

        // Still borrowed, so an exclusive borrow must be refused.
        assert!(shared.borrow_mut().is_err());

        drop(borrow);
        assert!(shared.borrow_mut().is_ok());
    }

    #[test]
    fn projected_exclusive_borrows_write_through() {
        let shared = Shared::new(String::from("a")).into_any();

        let mut borrow: Mut<'_, String> = Mut::downcast(shared.borrow_mut().unwrap()).unwrap();
        borrow.push_str("b");
        drop(borrow);

        assert_eq!(
            shared.borrow().unwrap().downcast_ref::<String>().unwrap(),
            "ab"
        );
    }

    #[test]
    fn dropping_a_handle_keeps_the_value_alive() {
        let a = Shared::new(vec![1, 2, 3]);
        let b = a.clone();
        drop(a);
        assert_eq!(b.strong_count(), 1);
        assert_eq!(b.borrow().unwrap().len(), 3);
    }

    #[test]
    fn a_shared_value_can_cross_threads() {
        // `Value` becomes `Send` on this property alone; see `vm-migration.md`
        // R14. `!Send` types (a borrow) are not sent, only the handle.
        fn assert_send_sync<T: Send + Sync>() {}

        assert_send_sync::<Shared<String>>();
        assert_send_sync::<Shared<dyn Any + Send + Sync>>();

        let value = Shared::new(1i64);
        let handle = value.clone();

        let joined = std::thread::spawn(move || {
            let mut borrow = handle.borrow_mut().unwrap();
            *borrow += 1;
        })
        .join();

        joined.expect("the writer should not panic");
        assert_eq!(*value.borrow().unwrap(), 2);
    }

    #[test]
    fn a_write_in_flight_is_a_conflict_not_a_waited_for_lock() {
        use std::sync::mpsc;

        let value = Shared::new(1i64);
        let handle = value.clone();

        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel::<()>();

        let writer = std::thread::spawn(move || {
            let _guard = handle.borrow_mut().unwrap();
            started_tx.send(()).unwrap();
            release_rx.recv().unwrap();
        });

        started_rx.recv().unwrap();

        // The other thread holds the write guard: this must report, not block.
        let error = value.borrow().unwrap_err();
        assert_eq!(error.kind(), AccessErrorKind::Borrowed);

        release_tx.send(()).unwrap();
        writer.join().unwrap();

        assert!(value.borrow().is_ok());
    }
}
