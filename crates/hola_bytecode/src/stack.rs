//! The value stack.
//!
//! The stack is partitioned into call frames: `top` is the absolute index the
//! current frame starts at, and every [`Address`] an instruction carries is
//! relative to it. That is what makes recursion work — the same instruction
//! addresses the same slot in every invocation — and it is why the old
//! absolute-slot VM could not grow call frames.
//!
//! Writes go through [`Stack::store`], which hands the value being overwritten
//! to a [`Worklist`] instead of dropping it in place, so that a graph of values
//! is taken apart iteratively (see [`crate::dismantle`]).

use std::fmt;

use crate::dismantle::Worklist;
use crate::inst::{Address, Output};
use crate::value::Value;

/// Makes [`Value`] usable in a `static` before the VM is `Send`/`Sync`.
///
/// [`EMPTY`] is an inline, never-mutated value with no interior mutability, so
/// handing out `&'static` references to it from any thread is sound. This
/// mirrors rune's `AssertSync` wrapper and disappears when `Value` becomes
/// `Sync` (see `docs/hola/vm-migration.md` R1).
struct AssertSync<T>(T);

unsafe impl<T> Sync for AssertSync<T> {}

/// A value slot which has never been written. Returned by [`Stack::at`] when
/// the address is out of bounds, mirroring rune.
static EMPTY: AssertSync<Value> = AssertSync(Value::empty());

/// The value stack.
#[derive(Debug, Default)]
pub struct Stack {
    stack: Vec<Value>,
    top: usize,
}

impl Stack {
    /// Construct an empty stack.
    #[inline]
    pub const fn new() -> Self {
        Self {
            stack: Vec::new(),
            top: 0,
        }
    }

    /// Construct an empty stack with the given capacity.
    #[inline]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            stack: Vec::with_capacity(capacity),
            top: 0,
        }
    }

    /// The absolute index the current call frame starts at.
    #[inline]
    pub const fn top(&self) -> usize {
        self.top
    }

    /// Set the index the current call frame starts at.
    ///
    /// This is used when a call frame is pushed or popped; it does not touch
    /// the values themselves.
    #[inline]
    pub fn set_top(&mut self, top: usize) {
        debug_assert!(top <= self.stack.len(), "top must not exceed the stack");
        self.top = top;
    }

    /// The total number of values on the stack, across all frames.
    #[inline]
    pub fn len(&self) -> usize {
        self.stack.len()
    }

    /// Test if the stack is empty.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.stack.is_empty()
    }

    /// The address of the next free slot, relative to the current frame.
    #[inline]
    pub fn addr(&self) -> Address {
        Address::new(self.stack.len().saturating_sub(self.top))
    }

    /// Read the value at a frame-relative address.
    ///
    /// Out-of-bounds reads yield [`Value::empty`] rather than failing, which is
    /// what rune does: the compiler is responsible for addressing valid slots,
    /// and a read past them must not abort the machine mid-instruction.
    #[inline]
    pub fn at(&self, addr: Address) -> &Value {
        let index = self.top.wrapping_add(addr.offset());
        self.stack.get(index).unwrap_or(&EMPTY.0)
    }

    /// Read the value at an absolute index.
    ///
    /// Only for tests and tooling; instructions use frame-relative addresses.
    #[inline]
    pub fn at_absolute(&self, index: usize) -> Option<&Value> {
        self.stack.get(index)
    }

    /// Write to the value at a frame-relative address.
    ///
    /// Unlike a read, a write must address a live slot: growing the stack
    /// implicitly would hide a compiler bug and make frame sizes meaningless.
    #[inline]
    pub fn at_mut(&mut self, addr: Address) -> Result<&mut Value, StackError> {
        let index = self
            .top
            .checked_add(addr.offset())
            .ok_or(StackError { addr })?;

        self.stack.get_mut(index).ok_or(StackError { addr })
    }

    /// Read a slice of values starting at a frame-relative address.
    pub fn slice_at(&self, addr: Address, len: usize) -> Result<&[Value], SliceError> {
        let start = self.top.checked_add(addr.offset()).ok_or(SliceError::new(
            addr,
            len,
            self.top,
            self.stack.len(),
        ))?;

        let end =
            start
                .checked_add(len)
                .ok_or(SliceError::new(addr, len, self.top, self.stack.len()))?;

        self.stack
            .get(start..end)
            .ok_or(SliceError::new(addr, len, self.top, self.stack.len()))
    }

    /// Read a slice of values starting at a frame-relative address, mutably.
    pub fn slice_at_mut(&mut self, addr: Address, len: usize) -> Result<&mut [Value], SliceError> {
        let top = self.top;
        let stack_len = self.stack.len();

        let start = top
            .checked_add(addr.offset())
            .ok_or(SliceError::new(addr, len, top, stack_len))?;

        let end = start
            .checked_add(len)
            .ok_or(SliceError::new(addr, len, top, stack_len))?;

        self.stack
            .get_mut(start..end)
            .ok_or(SliceError::new(addr, len, top, stack_len))
    }

    /// Push a value onto the stack.
    pub fn push(&mut self, value: Value) -> Address {
        let addr = self.addr();
        self.stack.push(value);
        addr
    }

    /// Pop a value off the stack.
    pub fn pop(&mut self) -> Option<Value> {
        if self.stack.len() <= self.top {
            return None;
        }

        self.stack.pop()
    }

    /// Swap the values at two frame-relative addresses.
    pub fn swap(&mut self, a: Address, b: Address) -> Result<(), StackError> {
        if a == b {
            return Ok(());
        }

        let a = self
            .top
            .checked_add(a.offset())
            .ok_or(StackError { addr: a })?;
        let b = self
            .top
            .checked_add(b.offset())
            .ok_or(StackError { addr: b })?;

        if a >= self.stack.len() || b >= self.stack.len() {
            return Err(StackError {
                addr: Address::new(a.max(b) - self.top),
            });
        }

        self.stack.swap(a, b);
        Ok(())
    }

    /// Make sure the current frame has `size` slots.
    ///
    /// Shrinking does not take values apart; use [`Stack::dismantle_to`] for
    /// that. This is what `Kind::Allocate` uses.
    pub fn resize(&mut self, size: usize) -> Result<(), StackError> {
        let addr = self.addr();
        let len = self.top.checked_add(size).ok_or(StackError { addr })?;
        self.stack.resize(len, Value::empty());
        Ok(())
    }

    /// Store a value at the given output, dropping the value it replaces.
    ///
    /// This is the host-facing store, mirroring rune's `Memory::store`: a
    /// native function does not own the machine's worklist. The VM uses
    /// [`Stack::store_with`], which takes the replaced value apart iteratively.
    pub fn store(&mut self, out: Output, value: Value) -> Result<(), StackError> {
        let Some(addr) = out.as_addr() else {
            return Ok(());
        };

        *self.at_mut(addr)? = value;
        Ok(())
    }

    /// Store a value at the given output, handing the value it replaces to the
    /// worklist.
    ///
    /// This is the store the VM itself uses, so that a graph of values is taken
    /// apart iteratively rather than by its destructor.
    pub fn store_with(
        &mut self,
        out: Output,
        value: Value,
        work: &mut Worklist,
    ) -> Result<(), StackError> {
        let Some(addr) = out.as_addr() else {
            work.dismantle(value);
            return Ok(());
        };

        work.replace(self.at_mut(addr)?, value);
        Ok(())
    }

    /// Copy the value at `from` to `out`.
    pub fn copy(
        &mut self,
        from: Address,
        out: Output,
        work: &mut Worklist,
    ) -> Result<(), StackError> {
        if out.as_addr() == Some(from) {
            return Ok(());
        }

        let value = self.at(from).clone();
        self.store_with(out, value, work)
    }

    /// Open a new call frame over the `len` values starting at `addr`.
    ///
    /// The values are appended to the top of the stack and become the bottom of
    /// the new frame, which is what hands the arguments to the callee. The old
    /// stack top is returned so the caller can restore it when the frame is
    /// popped.
    pub fn swap_top(&mut self, addr: Address, len: usize) -> Result<usize, StackError> {
        let old_len = self.stack.len();

        if len == 0 {
            return Ok(std::mem::replace(&mut self.top, old_len));
        }

        let start = self
            .top
            .checked_add(addr.offset())
            .ok_or(StackError { addr })?;

        let end = start.checked_add(len).ok_or(StackError { addr })?;

        if end > old_len {
            return Err(StackError { addr });
        }

        // Handing a value over is a handle bump, so this moves the arguments
        // instead of copying them. The originals stay where they were, below
        // the new frame, and are truncated when the frame is popped.
        self.stack.extend_from_within(start..end);
        Ok(std::mem::replace(&mut self.top, old_len))
    }

    /// Pop back to `top`, taking the values of the current frame apart.
    pub fn pop_stack_top(&mut self, top: usize, work: &mut Worklist) {
        if let Some(values) = self.stack.get_mut(self.top..) {
            work.dismantle_all(values.iter_mut());
        }

        self.stack.truncate(self.top);
        self.top = top;
    }

    /// Truncate the stack at the given frame-relative address, taking the
    /// discarded values apart.
    pub fn dismantle_to(&mut self, addr: Address, work: &mut Worklist) {
        let Some(len) = self.top.checked_add(addr.offset()) else {
            return;
        };

        if let Some(values) = self.stack.get_mut(len..) {
            work.dismantle_all(values.iter_mut());
        }

        self.stack.truncate(len);
    }

    /// Clear the current frame, taking the values it held apart.
    pub fn dismantle_clear(&mut self, work: &mut Worklist) {
        work.dismantle_all(self.stack.iter_mut());
        self.stack.clear();
        self.top = 0;
    }

    /// Clear the current frame, dropping the values it held.
    pub fn clear(&mut self) {
        self.stack.clear();
        self.top = 0;
    }

    /// Drain the values of the current frame.
    pub fn drain(&mut self) -> impl DoubleEndedIterator<Item = Value> + '_ {
        self.stack.drain(self.top..)
    }

    /// Open a new frame over the values of `other`, draining them.
    ///
    /// The values `other` was working over become the argument slots of a new
    /// frame here. Returns the previous stack top, for the caller's
    /// `CallFrame`.
    pub fn push_frame_from(&mut self, other: &mut Stack) -> usize {
        let old_len = self.stack.len();
        self.stack.extend(other.stack.drain(..));
        other.top = 0;
        std::mem::replace(&mut self.top, old_len)
    }
}

/// An error raised when an address does not point at a live slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StackError {
    /// The offending address.
    pub addr: Address,
}

impl fmt::Display for StackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "tried to access out-of-bounds stack entry {}", self.addr)
    }
}

impl std::error::Error for StackError {}

/// An error raised when a slice does not fit on the stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SliceError {
    /// The offending address.
    pub addr: Address,
    /// The requested length.
    pub len: usize,
    /// The top of the frame the slice was taken from.
    pub top: usize,
    /// The size of the stack.
    pub stack: usize,
}

impl SliceError {
    const fn new(addr: Address, len: usize, top: usize, stack: usize) -> Self {
        Self {
            addr,
            len,
            top,
            stack,
        }
    }
}

impl fmt::Display for SliceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "tried to access out-of-bounds stack slice {}-{} in frame {}-{}",
            self.addr,
            self.addr.offset() + self.len,
            self.top,
            self.stack
        )
    }
}

impl std::error::Error for SliceError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_pop_and_addresses_are_frame_relative() {
        let mut stack = Stack::new();
        assert_eq!(stack.push(Value::integer(1)), Address::ZERO);
        assert_eq!(stack.push(Value::integer(2)), Address::new(1));
        assert_eq!(stack.at(Address::ZERO), &Value::integer(1));
        assert_eq!(stack.at(Address::new(1)), &Value::integer(2));

        // Entering a frame makes the same relative address refer to a different
        // slot.
        stack.set_top(1);
        assert_eq!(stack.addr(), Address::new(1));
        assert_eq!(stack.at(Address::ZERO), &Value::integer(2));
    }

    #[test]
    fn out_of_bounds_reads_are_empty_and_writes_fail() {
        let mut stack = Stack::new();
        stack.push(Value::integer(1));

        assert!(stack.at(Address::new(42)).is_empty());
        assert_eq!(
            stack.at_mut(Address::new(42)).unwrap_err(),
            StackError {
                addr: Address::new(42)
            }
        );
        assert!(stack.slice_at(Address::ZERO, 2).is_err());
        assert_eq!(stack.slice_at(Address::ZERO, 1).unwrap().len(), 1);
    }

    #[test]
    fn store_takes_the_old_value_apart() {
        let mut work = Worklist::new();
        let mut stack = Stack::new();
        let addr = stack.push(Value::vec(vec![Value::integer(1)]));

        stack
            .store_with(addr.output(), Value::integer(2), &mut work)
            .unwrap();

        assert_eq!(stack.at(addr), &Value::integer(2));
        // The list which was overwritten was dismantled, so nothing is waiting.
        assert!(work.is_empty());
    }

    #[test]
    fn swap_top_opens_a_frame_over_the_arguments() {
        let mut stack = Stack::new();
        stack.push(Value::integer(1)); // caller slot 0
        stack.push(Value::integer(2)); // argument at 1
        stack.push(Value::integer(3)); // argument at 2

        let old_top = stack.swap_top(Address::new(1), 2).unwrap();
        assert_eq!(old_top, 0);

        // The arguments now start at the new frame's address zero.
        assert_eq!(stack.at(Address::ZERO), &Value::integer(2));
        assert_eq!(stack.at(Address::new(1)), &Value::integer(3));

        let mut work = Worklist::new();
        stack.pop_stack_top(old_top, &mut work);

        // The callee's frame is gone; the caller's temporaries (which include
        // the argument slots) are still there for it to dismantle.
        assert_eq!(stack.len(), 3);
        assert_eq!(stack.top(), 0);
        assert_eq!(stack.at(Address::ZERO), &Value::integer(1));
        assert_eq!(stack.at(Address::new(1)), &Value::integer(2));
    }

    #[test]
    fn resize_grows_the_current_frame() {
        let mut stack = Stack::new();
        stack.push(Value::integer(1));
        stack.resize(3).unwrap();
        assert_eq!(stack.len(), 3);
        assert!(stack.at(Address::new(2)).is_empty());
        assert_eq!(stack.addr(), Address::new(3));
    }

    #[test]
    fn dismantle_to_truncates_and_dismantles() {
        let mut stack = Stack::new();
        stack.push(Value::integer(1));
        stack.push(Value::vec(vec![Value::integer(2)]));

        let mut work = Worklist::new();
        stack.dismantle_to(Address::new(1), &mut work);
        assert_eq!(stack.len(), 1);
        assert!(work.is_empty());
    }

    #[test]
    fn push_frame_from_moves_values() {
        // The receiving side already holds a value of its own.
        let mut target = Stack::new();
        target.push(Value::integer(0));

        // `source` holds what the awaited execution was working over: here two
        // arguments. They become the argument slots of the new frame.
        let mut source = Stack::new();
        source.push(Value::integer(1));
        source.push(Value::integer(2));

        let old_top = target.push_frame_from(&mut source);

        // The frame starts where the appended values were placed.
        assert_eq!(old_top, 0);
        assert_eq!(target.top(), 1);
        assert_eq!(target.at(Address::ZERO), &Value::integer(1));
        assert_eq!(target.at(Address::new(1)), &Value::integer(2));

        // `source` gave everything up.
        assert!(source.is_empty());
        assert_eq!(source.top(), 0);
    }
}
