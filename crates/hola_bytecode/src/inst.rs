//! The instruction set.
//!
//! This module is the counterpart of rune's `runtime/inst.rs`: it owns the
//! instruction encoding, the addresses instructions use and the operations they
//! refer to. There is deliberately **no `opcode.rs`** — an "opcode" is a
//! [`Kind`], an instruction is an [`Inst`], and both live here together with
//! [`Address`]/[`Output`] so that an instruction stays [`Copy`].
//!
//! Design constraints inherited from rune:
//!
//! - [`Inst`] is `Copy` and contains no allocation. Anything named (functions,
//!   types, static strings, object key sets, constants) is addressed by
//!   [`Hash`] or by a slot index into a [`Unit`](crate::unit::Unit) table.
//! - Jump targets are **relative** offsets, translated by
//!   [`Unit::translate`](crate::unit::Unit::translate), so a unit can be
//!   relinked and functions can be cut out of the instruction stream.
//! - [`Address`] is relative to the top of the current call frame. There is no
//!   constant address space: literals are materialised with
//!   [`Kind::Store`] using an inline [`InstValue`].
//!
//! Deviations from rune are marked `HOLA:` and listed in
//! `docs/hola/vm-architecture.md` §6.

use std::fmt;

use serde::{Deserialize, Serialize};

use hola_core::{Hash, Type};

use crate::panic::PanicReason;
use crate::unit::Call;

/// How an instruction addresses a value on the stack.
///
/// The offset is relative to the top of the current call frame, which is what
/// makes recursion and stack slot reuse work: the same instruction addresses
/// the same slot in every invocation.
#[derive(Default, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(transparent)]
pub struct Address {
    offset: usize,
}

impl Address {
    /// The first possible address, i.e. the first slot of the current frame.
    pub const ZERO: Address = Address { offset: 0 };

    /// An invalid address.
    pub const INVALID: Address = Address { offset: usize::MAX };

    /// Construct a new address.
    #[inline]
    pub const fn new(offset: usize) -> Self {
        Self { offset }
    }

    /// Get the offset of the address.
    #[inline]
    pub const fn offset(self) -> usize {
        self.offset
    }

    /// Test if the address is invalid.
    #[inline]
    pub const fn is_invalid(self) -> bool {
        self.offset == usize::MAX
    }

    /// Use this address as an output.
    #[inline]
    pub const fn output(self) -> Output {
        Output {
            offset: self.offset,
        }
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.offset == usize::MAX {
            write!(f, "invalid")
        } else {
            self.offset.fmt(f)
        }
    }
}

impl fmt::Debug for Address {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// What to do with the output of an instruction.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(transparent)]
pub struct Output {
    offset: usize,
}

impl Output {
    /// Keep the result at the given address.
    #[inline]
    pub const fn keep(addr: Address) -> Self {
        assert!(
            addr.offset() != usize::MAX,
            "cannot construct an output from an invalid address"
        );
        Self {
            offset: addr.offset(),
        }
    }

    /// Discard the result.
    #[inline]
    pub const fn discard() -> Self {
        Self { offset: usize::MAX }
    }

    /// Get the address the output is kept at, if it is kept.
    #[inline]
    pub const fn as_addr(&self) -> Option<Address> {
        if self.offset == usize::MAX {
            None
        } else {
            Some(Address {
                offset: self.offset,
            })
        }
    }

    /// Test if the output is discarded.
    #[inline]
    pub const fn is_discard(&self) -> bool {
        self.offset == usize::MAX
    }
}

impl fmt::Display for Output {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.offset == usize::MAX {
            write!(f, "discard")
        } else {
            write!(f, "keep({})", self.offset)
        }
    }
}

impl fmt::Debug for Output {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// A single instruction.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Inst {
    /// The kind of the instruction.
    pub kind: Kind,
}

impl Inst {
    /// Construct a new instruction.
    #[inline]
    pub const fn new(kind: Kind) -> Self {
        Self { kind }
    }
}

impl fmt::Display for Inst {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.kind.fmt(f)
    }
}

/// An inline value which can be materialised by [`Kind::Store`].
///
/// Everything here is `Copy`; anything else (strings, objects, lists) is either
/// a slot in the unit's tables or a `Constant` lookup by hash.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum InstValue {
    /// The unit value.
    Unit,
    /// HOLA: the `null` value.
    Null,
    /// A boolean.
    Bool(bool),
    /// A character.
    Char(char),
    /// A signed integer.
    Signed(i64),
    /// An unsigned integer.
    Unsigned(u64),
    /// A float.
    Float(f64),
    /// A type.
    Type(Type),
    /// A type or function hash.
    Hash(Hash),
}

impl fmt::Display for InstValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InstValue::Unit => write!(f, "unit"),
            InstValue::Null => write!(f, "null"),
            InstValue::Bool(value) => value.fmt(f),
            InstValue::Char(value) => write!(f, "{value:?}"),
            InstValue::Signed(value) => value.fmt(f),
            InstValue::Unsigned(value) => value.fmt(f),
            InstValue::Float(value) => value.fmt(f),
            InstValue::Type(value) => value.fmt(f),
            InstValue::Hash(value) => write!(f, "{value:?}"),
        }
    }
}

/// Range limits of a range expression.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum InstRange {
    /// `start..`
    RangeFrom { start: Address },
    /// `..`
    RangeFull,
    /// `start..=end`
    RangeInclusive { start: Address, end: Address },
    /// `..=end`
    RangeToInclusive { end: Address },
    /// `..end`
    RangeTo { end: Address },
    /// `start..end`
    Range { start: Address, end: Address },
}

impl fmt::Display for InstRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InstRange::RangeFrom { start } => write!(f, "{start}.."),
            InstRange::RangeFull => write!(f, ".."),
            InstRange::RangeInclusive { start, end } => write!(f, "{start}..={end}"),
            InstRange::RangeToInclusive { end } => write!(f, "..={end}"),
            InstRange::RangeTo { end } => write!(f, "..{end}"),
            InstRange::Range { start, end } => write!(f, "{start}..{end}"),
        }
    }
}

/// Binary operations which dispatch through a protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InstOp {
    /// `a as T`
    As,
    /// `a is T`
    Is,
    /// `a is not T`
    IsNot,
    /// `a && b` (both sides already evaluated).
    And,
    /// `a || b` (both sides already evaluated).
    Or,
    /// `a == b`
    Eq,
    /// `a != b`
    Neq,
    /// `a < b`
    Lt,
    /// `a <= b`
    Le,
    /// `a > b`
    Gt,
    /// `a >= b`
    Ge,
    /// HOLA: `a in b` (membership), which rune has no instruction for.
    In,
}

impl InstOp {
    /// The name of the operation.
    pub const fn name(self) -> &'static str {
        match self {
            InstOp::As => "as",
            InstOp::Is => "is",
            InstOp::IsNot => "is-not",
            InstOp::And => "and",
            InstOp::Or => "or",
            InstOp::Eq => "eq",
            InstOp::Neq => "neq",
            InstOp::Lt => "lt",
            InstOp::Le => "le",
            InstOp::Gt => "gt",
            InstOp::Ge => "ge",
            InstOp::In => "in",
        }
    }
}

impl fmt::Display for InstOp {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Arithmetic operations, each backed by a checked integer path and a float
/// path (see `hola_vm::vm::ops`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InstArithmeticOp {
    /// Addition.
    Add,
    /// Subtraction.
    Sub,
    /// Multiplication.
    Mul,
    /// Division.
    Div,
    /// Remainder.
    Rem,
    /// HOLA: `a ** b`, which rune lowers to a native function instead.
    Pow,
}

impl InstArithmeticOp {
    /// The name of the operation.
    pub const fn name(self) -> &'static str {
        match self {
            InstArithmeticOp::Add => "add",
            InstArithmeticOp::Sub => "sub",
            InstArithmeticOp::Mul => "mul",
            InstArithmeticOp::Div => "div",
            InstArithmeticOp::Rem => "rem",
            InstArithmeticOp::Pow => "pow",
        }
    }
}

impl fmt::Display for InstArithmeticOp {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Bitwise operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InstBitwiseOp {
    /// `a & b`
    BitAnd,
    /// `a ^ b`
    BitXor,
    /// `a | b`
    BitOr,
    /// HOLA: `~a`, which rune has no instruction for.
    BitNot,
}

impl InstBitwiseOp {
    /// The name of the operation.
    pub const fn name(self) -> &'static str {
        match self {
            InstBitwiseOp::BitAnd => "bit-and",
            InstBitwiseOp::BitXor => "bit-xor",
            InstBitwiseOp::BitOr => "bit-or",
            InstBitwiseOp::BitNot => "bit-not",
        }
    }
}

impl fmt::Display for InstBitwiseOp {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Shift operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InstShiftOp {
    /// `a << b`
    Shl,
    /// `a >> b`
    Shr,
}

impl InstShiftOp {
    /// The name of the operation.
    pub const fn name(self) -> &'static str {
        match self {
            InstShiftOp::Shl => "shl",
            InstShiftOp::Shr => "shr",
        }
    }
}

impl fmt::Display for InstShiftOp {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The kind of an instruction.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    /// Make sure the current call frame has `size` slots.
    Allocate { size: usize },
    /// Store an inline value at `out`.
    Store { value: InstValue, out: Output },
    /// Store the constant named by `hash` at `out`.
    Constant { hash: Hash, out: Output },
    /// Copy a value from `addr` to `out`.
    Copy { addr: Address, out: Output },
    /// Move a value from `addr` to `out`.
    Move { addr: Address, out: Output },
    /// Drop the value at `addr`.
    Drop { addr: Address },
    /// Swap the values at `a` and `b`.
    Swap { a: Address, b: Address },
    /// Return the value at `addr` from the current call frame.
    Return { addr: Address },
    /// Return unit from the current call frame.
    ReturnUnit,
    /// Jump to the relative offset `jump`.
    Jump { jump: usize },
    /// Jump to `jump` if the value at `cond` is `true`.
    JumpIf { cond: Address, jump: usize },
    /// Jump to `jump` if the value at `cond` is `false`.
    JumpIfNot { cond: Address, jump: usize },
    /// HOLA: jump to `jump` if the value at `cond` is `null`.
    ///
    /// Inserted by the compiler for null propagation, `??` and `?.`; the VM
    /// itself has no notion of null being special.
    JumpIfNull { cond: Address, jump: usize },
    /// Call the function named by `hash` with `args` arguments at `addr`.
    Call {
        hash: Hash,
        addr: Address,
        args: usize,
        out: Output,
    },
    /// Call a known function offset with `args` arguments at `addr`.
    CallOffset {
        offset: usize,
        call: Call,
        addr: Address,
        args: usize,
        out: Output,
    },
    /// Call the function value at `function` with `args` arguments at `addr`.
    CallFn {
        function: Address,
        addr: Address,
        args: usize,
        out: Output,
    },
    /// Load the function named by `hash`.
    LoadFn { hash: Hash, out: Output },
    /// Call the associated function `hash` on the instance at `addr`.
    CallAssociated {
        hash: Hash,
        addr: Address,
        args: usize,
        out: Output,
    },
    /// Load the associated function `hash` of the instance at `addr`.
    LoadInstanceFn {
        addr: Address,
        hash: Hash,
        out: Output,
    },
    /// Construct a closure from the captures at `addr`.
    Closure {
        hash: Hash,
        addr: Address,
        count: usize,
        out: Output,
    },
    /// Reify the `count` captures at `addr` as an environment.
    Environment {
        addr: Address,
        count: usize,
        out: Output,
    },
    /// Push `value` onto the list at `target`.
    VecPush { target: Address, value: Address },
    /// Construct a list from the `count` values at `addr`.
    Vec {
        addr: Address,
        count: usize,
        out: Output,
    },
    /// Construct a 1-tuple.
    Tuple1 { addr: [Address; 1], out: Output },
    /// Construct a 2-tuple.
    Tuple2 { addr: [Address; 2], out: Output },
    /// Construct a 3-tuple.
    Tuple3 { addr: [Address; 3], out: Output },
    /// Construct a 4-tuple.
    Tuple4 { addr: [Address; 4], out: Output },
    /// Construct a tuple from the `count` values at `addr`.
    Tuple {
        addr: Address,
        count: usize,
        out: Output,
    },
    /// Construct an object with the keys in slot `slot`, values at `addr`.
    Object {
        addr: Address,
        slot: usize,
        out: Output,
    },
    /// Get field `index` (from key set `slot`) of the object at `addr`.
    ObjectIndexGetAt {
        addr: Address,
        slot: usize,
        index: usize,
        out: Output,
    },
    /// Set field `index` (from key set `slot`) of the object at `target`.
    ObjectIndexSet {
        target: Address,
        slot: usize,
        index: usize,
        value: Address,
    },
    /// Get `target[index]`.
    IndexGet {
        target: Address,
        index: Address,
        out: Output,
    },
    /// Set `target[index] = value`.
    IndexSet {
        target: Address,
        index: Address,
        value: Address,
    },
    /// Get `target[start:end]`, a slice.
    ///
    /// An omitted bound is `None` rather than a value, so "from the start" and
    /// "a slot holding `null`" cannot be confused. Negative bounds count from
    /// the end and out-of-range bounds clamp, as `docs/hola/expressions.md`
    /// §5.5 describes.
    IndexSlice {
        target: Address,
        start: Option<Address>,
        end: Option<Address>,
        out: Output,
    },
    /// Get tuple element `index` of the value at `addr`.
    TupleIndexGetAt {
        addr: Address,
        index: usize,
        out: Output,
    },
    /// Set tuple element `index` of the value at `target`.
    TupleIndexSet {
        target: Address,
        index: usize,
        value: Address,
    },
    /// Construct a range.
    Range { range: InstRange, out: Output },
    /// Read the global at `slot`.
    GlobalGet { slot: usize, out: Output },
    /// Write the global at `slot`.
    GlobalSet { slot: usize, value: Address },
    /// Load the static string in `slot`.
    String { slot: usize, out: Output },
    /// Concatenate the `len` strings at `addr`.
    StringConcat {
        addr: Address,
        len: usize,
        size_hint: usize,
        out: Output,
    },
    /// Format the `count` values at `args` using the spec in `spec` slot.
    Format {
        spec: usize,
        addr: Address,
        count: usize,
        out: Output,
    },
    /// Apply an arithmetic operation.
    Arithmetic {
        op: InstArithmeticOp,
        a: Address,
        b: Address,
        out: Output,
    },
    /// Apply a bitwise operation.
    Bitwise {
        op: InstBitwiseOp,
        a: Address,
        b: Address,
        out: Output,
    },
    /// Apply a shift operation.
    Shift {
        op: InstShiftOp,
        a: Address,
        b: Address,
        out: Output,
    },
    /// Apply an arithmetic operation in place on `target`.
    AssignArithmetic {
        op: InstArithmeticOp,
        target: Address,
        value: Address,
    },
    /// Apply a bitwise operation in place on `target`.
    AssignBitwise {
        op: InstBitwiseOp,
        target: Address,
        value: Address,
    },
    /// Apply a shift operation in place on `target`.
    AssignShift {
        op: InstShiftOp,
        target: Address,
        value: Address,
    },
    /// Apply a protocol-dispatched binary operation.
    Op {
        op: InstOp,
        a: Address,
        b: Address,
        out: Output,
    },
    /// Logical negation of the value at `addr`.
    Not { addr: Address, out: Output },
    /// Numeric negation of the value at `addr`.
    Neg { addr: Address, out: Output },
    /// `try` the value at `addr`, unwrapping it.
    Try { addr: Address, out: Output },
    /// Raise a panic with the given reason.
    Panic { reason: PanicReason },
    /// Match the type of the value at `addr`.
    MatchType {
        hash: Hash,
        variant_hash: Hash,
        addr: Address,
        out: Output,
    },
    /// Match the shape of the sequence at `addr`.
    MatchSequence {
        hash: Hash,
        len: usize,
        exact: bool,
        addr: Address,
        out: Output,
    },
    /// Match the keys in slot `slot` against the object at `addr`.
    MatchObject {
        slot: usize,
        exact: bool,
        addr: Address,
        out: Output,
    },
    /// Start iterating the list/tuple/range at `source`.
    ///
    /// The result is an [`crate::value::Iter`] in `out`; `IterNext` advances it.
    /// Strings are deliberately not accepted: `Each.over` is a collection, and
    /// a string is a value, not a list of characters (`docs/hola/flow.md` §3.1).
    IterNew { source: Address, out: Output },
    /// Advance the iterator at `addr`, jumping to `jump` when exhausted.
    IterNext {
        addr: Address,
        jump: usize,
        out: Output,
    },
    /// Install a failure handler at `label`; the caught error object goes to
    /// `out` (`docs/hola/failure.md` §13).
    PushHandler { label: usize, out: Address },
    /// Remove the innermost failure handler.
    PopHandler,
    /// Re-raise the error object at `addr`.
    Raise { addr: Address },
    /// Snapshot the globals for a `Transaction`.
    BeginTransaction,
    /// Keep the changes made since `BeginTransaction`.
    CommitTransaction,
    /// Restore the snapshot taken by `BeginTransaction`.
    RollbackTransaction,
    /// Await the future at `addr`.
    Await { addr: Address, out: Output },
    /// Yield the value at `addr`.
    Yield { addr: Address, out: Output },
    /// Yield unit.
    YieldUnit { out: Output },
}

impl Kind {
    /// The mnemonic of the instruction, used by [`Inst`]'s `Display`.
    pub const fn name(&self) -> &'static str {
        match self {
            Kind::Allocate { .. } => "allocate",
            Kind::Store { .. } => "store",
            Kind::Constant { .. } => "constant",
            Kind::Copy { .. } => "copy",
            Kind::Move { .. } => "move",
            Kind::Drop { .. } => "drop",
            Kind::Swap { .. } => "swap",
            Kind::Return { .. } => "return",
            Kind::ReturnUnit => "return-unit",
            Kind::Jump { .. } => "jump",
            Kind::JumpIf { .. } => "jump-if",
            Kind::JumpIfNot { .. } => "jump-if-not",
            Kind::JumpIfNull { .. } => "jump-if-null",
            Kind::Call { .. } => "call",
            Kind::CallOffset { .. } => "call-offset",
            Kind::CallFn { .. } => "call-fn",
            Kind::LoadFn { .. } => "load-fn",
            Kind::CallAssociated { .. } => "call-associated",
            Kind::LoadInstanceFn { .. } => "load-instance-fn",
            Kind::Closure { .. } => "closure",
            Kind::Environment { .. } => "environment",
            Kind::VecPush { .. } => "vec-push",
            Kind::Vec { .. } => "vec",
            Kind::Tuple1 { .. } => "tuple-1",
            Kind::Tuple2 { .. } => "tuple-2",
            Kind::Tuple3 { .. } => "tuple-3",
            Kind::Tuple4 { .. } => "tuple-4",
            Kind::Tuple { .. } => "tuple",
            Kind::Object { .. } => "object",
            Kind::ObjectIndexGetAt { .. } => "object-index-get-at",
            Kind::ObjectIndexSet { .. } => "object-index-set",
            Kind::IndexGet { .. } => "index-get",
            Kind::IndexSet { .. } => "index-set",
            Kind::IndexSlice { .. } => "index-slice",
            Kind::TupleIndexGetAt { .. } => "tuple-index-get-at",
            Kind::TupleIndexSet { .. } => "tuple-index-set",
            Kind::Range { .. } => "range",
            Kind::GlobalGet { .. } => "global-get",
            Kind::GlobalSet { .. } => "global-set",
            Kind::String { .. } => "string",
            Kind::StringConcat { .. } => "string-concat",
            Kind::Format { .. } => "format",
            Kind::Arithmetic { .. } => "arithmetic",
            Kind::Bitwise { .. } => "bitwise",
            Kind::Shift { .. } => "shift",
            Kind::AssignArithmetic { .. } => "assign-arithmetic",
            Kind::AssignBitwise { .. } => "assign-bitwise",
            Kind::AssignShift { .. } => "assign-shift",
            Kind::Op { .. } => "op",
            Kind::Not { .. } => "not",
            Kind::Neg { .. } => "neg",
            Kind::Try { .. } => "try",
            Kind::Panic { .. } => "panic",
            Kind::MatchType { .. } => "match-type",
            Kind::MatchSequence { .. } => "match-sequence",
            Kind::MatchObject { .. } => "match-object",
            Kind::IterNew { .. } => "iter-new",
            Kind::IterNext { .. } => "iter-next",
            Kind::PushHandler { .. } => "push-handler",
            Kind::PopHandler => "pop-handler",
            Kind::Raise { .. } => "raise",
            Kind::BeginTransaction => "begin-transaction",
            Kind::CommitTransaction => "commit-transaction",
            Kind::RollbackTransaction => "rollback-transaction",
            Kind::Await { .. } => "await",
            Kind::Yield { .. } => "yield",
            Kind::YieldUnit { .. } => "yield-unit",
        }
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())?;

        match self {
            Kind::Allocate { size } => write!(f, " {size}"),
            Kind::Store { value, out } => write!(f, " {value} {out}"),
            Kind::Constant { hash, out } => write!(f, " {hash:?} {out}"),
            Kind::Copy { addr, out } | Kind::Move { addr, out } => write!(f, " {addr} {out}"),
            Kind::Drop { addr } => write!(f, " {addr}"),
            Kind::Swap { a, b } => write!(f, " {a} {b}"),
            Kind::Return { addr } => write!(f, " {addr}"),
            Kind::ReturnUnit => Ok(()),
            Kind::Jump { jump } => write!(f, " {jump}"),
            Kind::JumpIf { cond, jump }
            | Kind::JumpIfNot { cond, jump }
            | Kind::JumpIfNull { cond, jump } => write!(f, " {cond} {jump}"),
            Kind::Call {
                hash,
                addr,
                args,
                out,
            } => write!(f, " {hash:?} {addr} {args} {out}"),
            Kind::CallOffset {
                offset,
                call,
                addr,
                args,
                out,
            } => write!(f, " {offset} {call} {addr} {args} {out}"),
            Kind::CallFn {
                function,
                addr,
                args,
                out,
            } => write!(f, " {function} {addr} {args} {out}"),
            Kind::LoadFn { hash, out } => write!(f, " {hash:?} {out}"),
            Kind::CallAssociated {
                hash,
                addr,
                args,
                out,
            } => write!(f, " {hash:?} {addr} {args} {out}"),
            Kind::LoadInstanceFn { addr, hash, out } => write!(f, " {addr} {hash:?} {out}"),
            Kind::Closure {
                hash,
                addr,
                count,
                out,
            } => write!(f, " {hash:?} {addr} {count} {out}"),
            Kind::Environment { addr, count, out } => write!(f, " {addr} {count} {out}"),
            Kind::VecPush { target, value } => write!(f, " {target} {value}"),
            Kind::Vec { addr, count, out } => write!(f, " {addr} {count} {out}"),
            Kind::Tuple1 { addr, out } => write!(f, " {addr:?} {out}"),
            Kind::Tuple2 { addr, out } => write!(f, " {addr:?} {out}"),
            Kind::Tuple3 { addr, out } => write!(f, " {addr:?} {out}"),
            Kind::Tuple4 { addr, out } => write!(f, " {addr:?} {out}"),
            Kind::Tuple { addr, count, out } => write!(f, " {addr} {count} {out}"),
            Kind::Object { addr, slot, out } => write!(f, " {addr} {slot} {out}"),
            Kind::ObjectIndexGetAt {
                addr,
                slot,
                index,
                out,
            } => write!(f, " {addr} {slot} {index} {out}"),
            Kind::ObjectIndexSet {
                target,
                slot,
                index,
                value,
            } => write!(f, " {target} {slot} {index} {value}"),
            Kind::IndexGet { target, index, out } => write!(f, " {target} {index} {out}"),
            Kind::IndexSlice {
                target,
                start,
                end,
                out,
            } => write!(f, " {target} {start:?} {end:?} {out}"),
            Kind::IndexSet {
                target,
                index,
                value,
            } => write!(f, " {target} {index} {value}"),
            Kind::TupleIndexGetAt { addr, index, out } => write!(f, " {addr} {index} {out}"),
            Kind::TupleIndexSet {
                target,
                index,
                value,
            } => write!(f, " {target} {index} {value}"),
            Kind::Range { range, out } => write!(f, " {range} {out}"),
            Kind::GlobalGet { slot, out } => write!(f, " {slot} {out}"),
            Kind::GlobalSet { slot, value } => write!(f, " {slot} {value}"),
            Kind::String { slot, out } => write!(f, " {slot} {out}"),
            Kind::StringConcat {
                addr,
                len,
                size_hint,
                out,
            } => write!(f, " {addr} {len} {size_hint} {out}"),
            Kind::Format {
                spec,
                addr,
                count,
                out,
            } => write!(f, " {spec} {addr} {count} {out}"),
            Kind::Arithmetic { op, a, b, out } => write!(f, " {op} {a} {b} {out}"),
            Kind::Bitwise { op, a, b, out } => write!(f, " {op} {a} {b} {out}"),
            Kind::Shift { op, a, b, out } => write!(f, " {op} {a} {b} {out}"),
            Kind::AssignArithmetic { op, target, value } => write!(f, " {op} {target} {value}"),
            Kind::AssignBitwise { op, target, value } => write!(f, " {op} {target} {value}"),
            Kind::AssignShift { op, target, value } => write!(f, " {op} {target} {value}"),
            Kind::Op { op, a, b, out } => write!(f, " {op} {a} {b} {out}"),
            Kind::Not { addr, out } | Kind::Neg { addr, out } | Kind::Try { addr, out } => {
                write!(f, " {addr} {out}")
            }
            Kind::Panic { reason } => write!(f, " {reason}"),
            Kind::MatchType {
                hash,
                variant_hash,
                addr,
                out,
            } => write!(f, " {hash:?} {variant_hash:?} {addr} {out}"),
            Kind::MatchSequence {
                hash,
                len,
                exact,
                addr,
                out,
            } => write!(f, " {hash:?} {len} {exact} {addr} {out}"),
            Kind::MatchObject {
                slot,
                exact,
                addr,
                out,
            } => write!(f, " {slot} {exact} {addr} {out}"),
            Kind::IterNew { source, out } => write!(f, " {source} {out}"),
            Kind::IterNext { addr, jump, out } => write!(f, " {addr} {jump} {out}"),
            Kind::PushHandler { label, out } => write!(f, " {label} {out}"),
            Kind::PopHandler => Ok(()),
            Kind::Raise { addr } => write!(f, " {addr}"),
            Kind::BeginTransaction | Kind::CommitTransaction | Kind::RollbackTransaction => Ok(()),
            Kind::Await { addr, out } => write!(f, " {addr} {out}"),
            Kind::Yield { addr, out } => write!(f, " {addr} {out}"),
            Kind::YieldUnit { out } => write!(f, " {out}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_copy<T: Copy>() {}

    #[test]
    fn inst_is_copy_and_small() {
        assert_copy::<Inst>();
        assert_eq!(size_of::<Inst>(), size_of::<Kind>());
        // Keeps the "instruction is a value, not an allocation" invariant
        // honest. Largest variant is `CallOffset`.
        assert!(
            size_of::<Inst>() <= 48,
            "Inst is {} bytes",
            size_of::<Inst>()
        );
    }

    #[test]
    fn output_roundtrip() {
        let addr = Address::new(3);
        assert_eq!(addr.output().as_addr(), Some(addr));
        assert_eq!(Output::discard().as_addr(), None);
        assert!(Output::discard().is_discard());
        assert_eq!(addr.to_string(), "3");
        assert_eq!(Output::keep(addr).to_string(), "keep(3)");
        assert_eq!(Output::discard().to_string(), "discard");
        assert_eq!(Address::INVALID.to_string(), "invalid");
        assert!(Address::INVALID.is_invalid());
    }

    #[test]
    fn display_matches_style() {
        let inst = Inst::new(Kind::Store {
            value: InstValue::Signed(42),
            out: Output::keep(Address::new(1)),
        });
        assert_eq!(inst.to_string(), "store 42 keep(1)");

        let inst = Inst::new(Kind::Arithmetic {
            op: InstArithmeticOp::Add,
            a: Address::new(0),
            b: Address::new(1),
            out: Output::keep(Address::new(2)),
        });
        assert_eq!(inst.to_string(), "arithmetic add 0 1 keep(2)");

        assert_eq!(Inst::new(Kind::ReturnUnit).to_string(), "return-unit");
    }

    #[test]
    fn every_kind_has_a_name() {
        // Guards against adding a `Kind` without extending `name()`.
        let inst = Inst::new(Kind::Panic {
            reason: PanicReason::Custom,
        });
        assert_eq!(inst.to_string(), "panic custom");
    }
}
