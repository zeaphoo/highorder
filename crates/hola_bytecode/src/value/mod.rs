//! Values.
//!
//! A [`Value`] is what sits in a stack slot. It is either an [`Inline`] scalar
//! (unit, null, bool, char, int, uint, float, type, hash) or an [`AnyObj`]
//! handle to a shared value such as a string, list, tuple, object, range,
//! `bigint` or `decimal`.
//!
//! Cloning a `Value` is therefore either a copy or a reference-count bump —
//! never a deep copy. That is the single most important property the VM relies
//! on: an instruction reads its operands by cloning them (rune does the same),
//! and a deep clone would make every object access quadratic.

use std::fmt;

use hola_core::{Hash, Type};

use crate::any_obj::{AnyObj, TypeInfo};
use crate::const_value::ConstValue;
use crate::depth;
use crate::dismantle::{Dismantle, Handover};
use crate::error::VmError;
use crate::inst::InstValue;
use crate::shared::{Mut, Ref};

use self::bigint::BigIntValue;
use self::date::{DateTimeValue, DateValue};
use self::decimal::DecimalValue;

/// `Value` has to be `Send`: one machine is driven inside a `tokio` task, and
/// its stack is moved into the execution future (see
/// `docs/hola/vm-architecture.md` §0). This fails the build if a payload type
/// stops being `Send + Sync`.
const _: () = {
    const fn assert_send<T: Send>() {}
    assert_send::<Value>();
};

pub mod bigint;
pub mod date;
pub mod decimal;
pub mod iter;
pub mod object;
pub mod opt;
pub mod range;
pub mod string;
pub mod tuple;
pub mod vec;

pub use self::iter::Iter;
pub use self::object::Object;
pub use self::opt::Opt;
pub use self::range::Range;
pub use self::string::String;
pub use self::tuple::Tuple;
pub use self::vec::Vec;

/// A scalar value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Inline {
    /// A value which cannot be constructed from the language: what a slot holds
    /// when it has never been written.
    Empty,
    /// The unit value, produced by a function which returns nothing.
    Unit,
    /// The `null` value.
    Null,
    /// A boolean.
    Bool(bool),
    /// A character.
    Char(char),
    /// A signed 64-bit integer.
    Signed(i64),
    /// An unsigned 64-bit integer.
    Unsigned(u64),
    /// A 64-bit float.
    Float(f64),
    /// A type.
    Type(Type),
    /// A type or function hash.
    Hash(Hash),
}

impl Inline {
    /// The type information of the scalar.
    pub const fn type_info(&self) -> TypeInfo {
        match self {
            Inline::Empty => TypeInfo::new(Hash::new(0x1), "empty"),
            Inline::Unit => TypeInfo::new(Hash::new(0x2), "unit"),
            Inline::Null => TypeInfo::new(Hash::new(0x3), "null"),
            Inline::Bool(_) => TypeInfo::new(Hash::new(0x4), "bool"),
            Inline::Char(_) => TypeInfo::new(Hash::new(0x5), "char"),
            Inline::Signed(_) => TypeInfo::new(Hash::new(0x6), "int"),
            Inline::Unsigned(_) => TypeInfo::new(Hash::new(0x7), "uint"),
            Inline::Float(_) => TypeInfo::new(Hash::new(0x8), "float"),
            Inline::Type(_) => TypeInfo::new(Hash::new(0x9), "type"),
            Inline::Hash(_) => TypeInfo::new(Hash::new(0xa), "hash"),
        }
    }
}

/// The representation of a [`Value`].
#[derive(Debug, Clone, PartialEq)]
pub enum Repr {
    /// A scalar.
    Inline(Inline),
    /// A shared value.
    Any(AnyObj),
}

/// The names and hashes of the container types.
///
/// A container is a Rust struct behind `AnyObj`, so the default
/// [`TypeInfo::of`] would name it after its Rust path
/// (`hola_bytecode::value::string::String`), which is what a program's author
/// would then see in an error. These name the types the way HOLA does.
fn string_info() -> TypeInfo {
    TypeInfo::new(Hash::type_hash(["string"]), "string")
}

fn list_info() -> TypeInfo {
    TypeInfo::new(Hash::type_hash(["list"]), "list")
}

fn tuple_info() -> TypeInfo {
    TypeInfo::new(Hash::type_hash(["tuple"]), "tuple")
}

fn object_info() -> TypeInfo {
    TypeInfo::new(Hash::type_hash(["object"]), "object")
}

fn range_info() -> TypeInfo {
    TypeInfo::new(Hash::type_hash(["range"]), "range")
}

fn bigint_info() -> TypeInfo {
    TypeInfo::new(Hash::type_hash(["bigint"]), "bigint")
}

fn decimal_info() -> TypeInfo {
    TypeInfo::new(Hash::type_hash(["decimal"]), "decimal")
}

fn date_info() -> TypeInfo {
    TypeInfo::new(Hash::type_hash(["date"]), "date")
}

fn datetime_info() -> TypeInfo {
    TypeInfo::new(Hash::type_hash(["datetime"]), "datetime")
}

/// A value.
#[derive(Debug, Clone)]
pub struct Value {
    repr: Repr,
}

impl Value {
    /// Construct a value from its representation.
    #[inline]
    pub const fn from_repr(repr: Repr) -> Self {
        Self { repr }
    }

    /// A slot which has never been written.
    #[inline]
    pub const fn empty() -> Self {
        Self {
            repr: Repr::Inline(Inline::Empty),
        }
    }

    /// The unit value.
    #[inline]
    pub const fn unit() -> Self {
        Self {
            repr: Repr::Inline(Inline::Unit),
        }
    }

    /// The `null` value.
    #[inline]
    pub const fn null() -> Self {
        Self {
            repr: Repr::Inline(Inline::Null),
        }
    }

    /// A boolean.
    #[inline]
    pub const fn bool(value: bool) -> Self {
        Self {
            repr: Repr::Inline(Inline::Bool(value)),
        }
    }

    /// A character.
    #[inline]
    pub const fn char(value: char) -> Self {
        Self {
            repr: Repr::Inline(Inline::Char(value)),
        }
    }

    /// A signed integer.
    #[inline]
    pub const fn integer(value: i64) -> Self {
        Self {
            repr: Repr::Inline(Inline::Signed(value)),
        }
    }

    /// An unsigned integer.
    #[inline]
    pub const fn unsigned(value: u64) -> Self {
        Self {
            repr: Repr::Inline(Inline::Unsigned(value)),
        }
    }

    /// A float.
    #[inline]
    pub const fn float(value: f64) -> Self {
        Self {
            repr: Repr::Inline(Inline::Float(value)),
        }
    }

    /// A type.
    #[inline]
    pub const fn type_value(value: Type) -> Self {
        Self {
            repr: Repr::Inline(Inline::Type(value)),
        }
    }

    /// A hash value.
    #[inline]
    pub const fn hash(value: Hash) -> Self {
        Self {
            repr: Repr::Inline(Inline::Hash(value)),
        }
    }

    /// A string.
    pub fn string(value: impl Into<String>) -> Self {
        Self::any(AnyObj::with_type_info(string_info(), value.into()))
    }

    /// A list.
    pub fn vec(values: std::vec::Vec<Value>) -> Self {
        Self::any(AnyObj::with_type_info(list_info(), Vec::from(values)))
    }

    /// A list built from an iterator.
    pub fn list(values: impl IntoIterator<Item = Value>) -> Self {
        Self::any(AnyObj::with_type_info(list_info(), Vec::from_iter(values)))
    }

    /// A tuple.
    pub fn tuple(values: std::vec::Vec<Value>) -> Self {
        Self::any(AnyObj::with_type_info(
            tuple_info(),
            Tuple::from_values(values),
        ))
    }

    /// An object.
    pub fn object(object: Object) -> Self {
        Self::any(AnyObj::with_type_info(object_info(), object))
    }

    /// A range.
    pub fn range(range: Range) -> Self {
        Self::any(AnyObj::with_type_info(range_info(), range))
    }

    /// An arbitrary-precision integer, parsed from its decimal text.
    ///
    /// The text comes from the compiler or from a JSON document, both of which
    /// have already validated it; an invalid string is a bytecode bug, not a
    /// program one.
    pub fn bigint(text: &str) -> Self {
        Self::from_bigint(
            BigIntValue::parse(text).unwrap_or_else(|| panic!("invalid bigint literal `{text}`")),
        )
    }

    /// An arbitrary-precision integer from an already parsed value.
    pub fn from_bigint(value: BigIntValue) -> Self {
        Self::any(AnyObj::with_type_info(bigint_info(), value))
    }

    /// A decimal, parsed from its literal text (`12.50`, `1e3`).
    pub fn decimal(text: &str) -> Self {
        Self::from_decimal(
            DecimalValue::parse(text).unwrap_or_else(|| panic!("invalid decimal literal `{text}`")),
        )
    }

    /// A decimal from an already parsed value.
    pub fn from_decimal(value: DecimalValue) -> Self {
        Self::any(AnyObj::with_type_info(decimal_info(), value))
    }

    /// A calendar date, already validated by the compiler or a cast.
    pub fn date(text: &str) -> Self {
        Self::date_value(DateValue::parse(text).unwrap_or_else(|| panic!("invalid date `{text}`")))
    }

    pub fn date_value(value: DateValue) -> Self {
        Self::any(AnyObj::with_type_info(date_info(), value))
    }

    /// A UTC instant, already validated by the compiler or a cast.
    pub fn datetime(text: &str) -> Self {
        Self::datetime_value(
            DateTimeValue::parse(text).unwrap_or_else(|| panic!("invalid datetime `{text}`")),
        )
    }

    pub fn datetime_value(value: DateTimeValue) -> Self {
        Self::any(AnyObj::with_type_info(datetime_info(), value))
    }

    /// An optional value.
    pub fn option(value: std::option::Option<Value>) -> Self {
        Self::any(AnyObj::new(Opt::new(value)))
    }

    /// An iterator over the given source.
    pub fn iter(source: Value) -> Self {
        Self::any(AnyObj::new(Iter::new(source)))
    }

    /// A type-erased shared value.
    #[inline]
    pub fn any(object: AnyObj) -> Self {
        Self {
            repr: Repr::Any(object),
        }
    }

    /// A type-erased shared value with explicit type information.
    pub fn with_type_info<T>(type_info: TypeInfo, value: T) -> Self
    where
        T: std::any::Any + Send + Sync + Dismantle,
    {
        Self::any(AnyObj::with_type_info(type_info, value))
    }

    /// The representation of the value.
    #[inline]
    pub const fn repr(&self) -> &Repr {
        &self.repr
    }

    /// The scalar representation, if this is a scalar.
    #[inline]
    pub const fn as_inline(&self) -> Option<Inline> {
        match self.repr {
            Repr::Inline(inline) => Some(inline),
            Repr::Any(..) => None,
        }
    }

    /// The type-erased value, if this is not a scalar.
    #[inline]
    pub fn as_any(&self) -> Option<&AnyObj> {
        match &self.repr {
            Repr::Any(object) => Some(object),
            Repr::Inline(..) => None,
        }
    }

    /// Test if the value is the never-written slot marker.
    #[inline]
    pub fn is_empty(&self) -> bool {
        matches!(self.repr, Repr::Inline(Inline::Empty))
    }

    /// Test if the value is unit.
    #[inline]
    pub fn is_unit(&self) -> bool {
        matches!(self.repr, Repr::Inline(Inline::Unit))
    }

    /// Test if the value is null.
    #[inline]
    pub fn is_null(&self) -> bool {
        matches!(self.repr, Repr::Inline(Inline::Null))
    }

    /// Test if the value is a boolean.
    #[inline]
    pub fn is_bool(&self) -> bool {
        matches!(self.repr, Repr::Inline(Inline::Bool(..)))
    }

    /// Test if the value is an integer.
    #[inline]
    pub fn is_integer(&self) -> bool {
        matches!(
            self.repr,
            Repr::Inline(Inline::Signed(..) | Inline::Unsigned(..))
        )
    }

    /// Test if the value is a float.
    #[inline]
    pub fn is_float(&self) -> bool {
        matches!(self.repr, Repr::Inline(Inline::Float(..)))
    }

    /// Test if the value is a `bigint`.
    pub fn is_bigint(&self) -> bool {
        self.as_any()
            .map(AnyObj::is::<BigIntValue>)
            .unwrap_or(false)
    }

    /// Test if the value is a `decimal`.
    pub fn is_decimal(&self) -> bool {
        self.as_any()
            .map(AnyObj::is::<DecimalValue>)
            .unwrap_or(false)
    }

    /// Test if the value is a number.
    ///
    /// `number` is the predicate over every numeric representation
    /// (`docs/hola/types.md` §9.1); `int` is still only the 64-bit one, which is
    /// why [`Value::is_integer`] is not extended here.
    #[inline]
    pub fn is_number(&self) -> bool {
        self.is_integer() || self.is_float() || self.is_bigint() || self.is_decimal()
    }

    /// Test if the value is a calendar date.
    pub fn is_date(&self) -> bool {
        self.as_any().map(AnyObj::is::<DateValue>).unwrap_or(false)
    }

    /// Test if the value is a UTC instant.
    pub fn is_datetime(&self) -> bool {
        self.as_any()
            .map(AnyObj::is::<DateTimeValue>)
            .unwrap_or(false)
    }

    /// Test if the value is a string.
    pub fn is_string(&self) -> bool {
        self.as_any().map(AnyObj::is::<String>).unwrap_or(false)
    }

    /// Test if the value is a list.
    pub fn is_vec(&self) -> bool {
        self.as_any().map(AnyObj::is::<Vec>).unwrap_or(false)
    }

    /// Test if the value is a tuple.
    pub fn is_tuple(&self) -> bool {
        self.as_any().map(AnyObj::is::<Tuple>).unwrap_or(false)
    }

    /// Test if the value is an object.
    pub fn is_object(&self) -> bool {
        self.as_any().map(AnyObj::is::<Object>).unwrap_or(false)
    }

    /// Test if the value is a range.
    pub fn is_range(&self) -> bool {
        self.as_any().map(AnyObj::is::<Range>).unwrap_or(false)
    }

    /// Test if the value is an optional.
    pub fn is_opt(&self) -> bool {
        self.as_any().map(AnyObj::is::<Opt>).unwrap_or(false)
    }

    /// Test if the value is an iterator.
    pub fn is_iter(&self) -> bool {
        self.as_any().map(AnyObj::is::<Iter>).unwrap_or(false)
    }

    /// Get the value as a boolean.
    #[inline]
    pub fn as_bool(&self) -> Option<bool> {
        match self.repr {
            Repr::Inline(Inline::Bool(value)) => Some(value),
            _ => None,
        }
    }

    /// Get the value as a character.
    #[inline]
    pub fn as_char(&self) -> Option<char> {
        match self.repr {
            Repr::Inline(Inline::Char(value)) => Some(value),
            _ => None,
        }
    }

    /// Get the value as a signed integer.
    #[inline]
    pub fn as_signed(&self) -> Option<i64> {
        match self.repr {
            Repr::Inline(Inline::Signed(value)) => Some(value),
            Repr::Inline(Inline::Unsigned(value)) => i64::try_from(value).ok(),
            _ => None,
        }
    }

    /// Get the value as an unsigned integer.
    #[inline]
    pub fn as_unsigned(&self) -> Option<u64> {
        match self.repr {
            Repr::Inline(Inline::Unsigned(value)) => Some(value),
            Repr::Inline(Inline::Signed(value)) => u64::try_from(value).ok(),
            _ => None,
        }
    }

    /// Get the value as a float.
    #[inline]
    pub fn as_float(&self) -> Option<f64> {
        match self.repr {
            Repr::Inline(Inline::Float(value)) => Some(value),
            Repr::Inline(Inline::Signed(value)) => Some(value as f64),
            Repr::Inline(Inline::Unsigned(value)) => Some(value as f64),
            _ => None,
        }
    }

    /// Borrow the value as a `bigint`, if it is one.
    pub fn as_bigint(&self) -> Option<Ref<'_, BigIntValue>> {
        self.as_any()?.borrow_ref::<BigIntValue>().ok()
    }

    /// Borrow the value as a `decimal`, if it is one.
    pub fn as_decimal(&self) -> Option<Ref<'_, DecimalValue>> {
        self.as_any()?.borrow_ref::<DecimalValue>().ok()
    }

    /// Borrow the value as a calendar date.
    pub fn as_date(&self) -> Option<Ref<'_, DateValue>> {
        self.as_any()?.borrow_ref::<DateValue>().ok()
    }

    /// Borrow the value as a UTC instant.
    pub fn as_datetime(&self) -> Option<Ref<'_, DateTimeValue>> {
        self.as_any()?.borrow_ref::<DateTimeValue>().ok()
    }

    /// Borrow the value as an interner string handle, if it is a string.
    pub fn as_string(&self) -> Option<Ref<'_, String>> {
        self.as_any()?.borrow_ref::<String>().ok()
    }

    /// Borrow the value as a list, if it is one.
    pub fn as_vec(&self) -> Option<Ref<'_, Vec>> {
        self.as_any()?.borrow_ref::<Vec>().ok()
    }

    /// Borrow the value as a list mutably, if it is one.
    pub fn as_vec_mut(&self) -> Option<Mut<'_, Vec>> {
        self.as_any()?.borrow_mut::<Vec>().ok()
    }

    /// Borrow the value as a tuple, if it is one.
    pub fn as_tuple(&self) -> Option<Ref<'_, Tuple>> {
        self.as_any()?.borrow_ref::<Tuple>().ok()
    }

    /// Borrow the value as an object, if it is one.
    pub fn as_object(&self) -> Option<Ref<'_, Object>> {
        self.as_any()?.borrow_ref::<Object>().ok()
    }

    /// Borrow the value as an object mutably, if it is one.
    pub fn as_object_mut(&self) -> Option<Mut<'_, Object>> {
        self.as_any()?.borrow_mut::<Object>().ok()
    }

    /// Copy out the value if it is a range.
    pub fn as_range(&self) -> Option<Range> {
        self.as_any()?
            .borrow_ref::<Range>()
            .ok()
            .map(|range| *range)
    }

    /// Borrow the value as an optional, if it is one.
    pub fn as_opt(&self) -> Option<Ref<'_, Opt>> {
        self.as_any()?.borrow_ref::<Opt>().ok()
    }

    /// Borrow the value as an iterator, if it is one.
    pub fn as_iter_mut(&self) -> Option<Mut<'_, Iter>> {
        self.as_any()?.borrow_mut::<Iter>().ok()
    }

    /// Borrow the value as a type-erased shared value of type `T`.
    pub fn borrow_ref<T: 'static>(&self) -> Result<Ref<'_, T>, crate::shared::AccessError> {
        let object = self
            .as_any()
            .ok_or_else(|| crate::shared::AccessError::type_mismatch("inline"))?;
        object.borrow_ref::<T>()
    }

    /// Borrow the value as a type-erased shared value of type `T` mutably.
    pub fn borrow_mut<T: 'static>(&self) -> Result<Mut<'_, T>, crate::shared::AccessError> {
        let object = self
            .as_any()
            .ok_or_else(|| crate::shared::AccessError::type_mismatch("inline"))?;
        object.borrow_mut::<T>()
    }

    /// The type information of the value.
    pub fn type_info(&self) -> TypeInfo {
        match &self.repr {
            Repr::Inline(inline) => inline.type_info(),
            Repr::Any(object) => object.type_info(),
        }
    }

    /// The type name of the value.
    #[inline]
    pub fn type_name(&self) -> &'static str {
        self.type_info().name
    }

    /// The hash of the type of the value.
    #[inline]
    pub fn type_hash(&self) -> Hash {
        self.type_info().hash
    }

    /// Take the value, leaving an empty slot behind.
    #[inline]
    pub fn take(&mut self) -> Value {
        std::mem::replace(self, Value::empty())
    }

    /// Test if two values are equal, comparing containers by content.
    ///
    /// Numbers compare numerically across representations (`1 == 1.0`) and
    /// floats follow IEEE 754 (`NaN != NaN`, `-0.0 == 0.0`), which is what
    /// Rust's `PartialEq` does.
    ///
    /// Fails when the two graphs nest deeper than [`depth::MAX_VALUE_DEPTH`]:
    /// recursing further would overflow the stack, which aborts the process
    /// instead of raising an error a program can catch.
    pub fn try_equal(&self, other: &Value) -> Result<bool, VmError> {
        self.try_equal_at(other, 0)
    }

    /// Test if two values are equal, carrying how deeply the walk has descended.
    ///
    /// The depth is an argument rather than a counter in a thread local (which
    /// is what rune uses) because the machine has no ambient state at all: see
    /// `docs/hola/vm-architecture.md` §0 and §5.1. Public entry points start at
    /// zero through [`Self::try_equal`].
    pub fn try_equal_at(&self, other: &Value, depth: usize) -> Result<bool, VmError> {
        match (&self.repr, &other.repr) {
            (Repr::Inline(a), Repr::Inline(b)) => Ok(a == b),
            (Repr::Any(a), Repr::Any(b)) => any_try_equal(a, b, depth),
            _ => Ok(false),
        }
    }

    /// Test if two values are equal, comparing containers by content.
    ///
    /// This is the total form of [`Self::try_equal`]: a graph nested deeper
    /// than the bound compares *unequal* rather than reporting the bound. The
    /// machine always compares through `try_equal`, so a program sees the error;
    /// this form exists for `PartialEq` and for hosts, which cannot fail.
    pub fn equal(&self, other: &Value) -> bool {
        self.try_equal(other).unwrap_or(false)
    }
}

fn any_try_equal(a: &AnyObj, b: &AnyObj, depth: usize) -> Result<bool, VmError> {
    if a.ptr_eq(b) {
        return Ok(true);
    }

    if a.type_hash() != b.type_hash() {
        return Ok(false);
    }

    if let (Ok(a), Ok(b)) = (a.borrow_ref::<String>(), b.borrow_ref::<String>()) {
        return Ok(*a == *b);
    }

    if let (Ok(a), Ok(b)) = (a.borrow_ref::<DateValue>(), b.borrow_ref::<DateValue>()) {
        return Ok(*a == *b);
    }

    if let (Ok(a), Ok(b)) = (
        a.borrow_ref::<DateTimeValue>(),
        b.borrow_ref::<DateTimeValue>(),
    ) {
        return Ok(*a == *b);
    }

    // Ranges are scalars, so comparing them does not descend into a graph and
    // does not need a level.
    if let (Ok(a), Ok(b)) = (a.borrow_ref::<Range>(), b.borrow_ref::<Range>()) {
        return Ok(*a == *b);
    }

    // `bigint` and `decimal` are scalars too; their `PartialEq` is numeric
    // (`1.0` and `1.00` compare equal) and does not descend.
    if let (Ok(a), Ok(b)) = (a.borrow_ref::<BigIntValue>(), b.borrow_ref::<BigIntValue>()) {
        return Ok(*a == *b);
    }

    if let (Ok(a), Ok(b)) = (
        a.borrow_ref::<DecimalValue>(),
        b.borrow_ref::<DecimalValue>(),
    ) {
        return Ok(*a == *b);
    }

    // Everything below holds values, so each level of the descent is counted
    // and the walk stops before it would overflow the stack.
    if depth >= depth::MAX_VALUE_DEPTH {
        return Err(VmError::new(crate::error::VmErrorKind::MaxValueDepth {
            max: depth::MAX_VALUE_DEPTH,
        }));
    }

    let depth = depth + 1;

    if let (Ok(a), Ok(b)) = (a.borrow_ref::<Vec>(), b.borrow_ref::<Vec>()) {
        return a.try_equal_at(&b, depth);
    }

    if let (Ok(a), Ok(b)) = (a.borrow_ref::<Tuple>(), b.borrow_ref::<Tuple>()) {
        return a.try_equal_at(&b, depth);
    }

    if let (Ok(a), Ok(b)) = (a.borrow_ref::<Object>(), b.borrow_ref::<Object>()) {
        return a.try_equal_at(&b, depth);
    }

    if let (Ok(a), Ok(b)) = (a.borrow_ref::<Opt>(), b.borrow_ref::<Opt>()) {
        return a.try_equal_at(&b, depth);
    }

    // A type the runtime does not know the contents of. Two distinct instances
    // are not equal: a host type which wants value equality implements
    // `Protocol::PARTIAL_EQ`, which the machine consults before reaching here.
    Ok(false)
}

impl PartialEq for Value {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.equal(other)
    }
}

impl Dismantle for Value {
    fn dismantle(&mut self, out: &mut Handover<'_>) {
        match &self.repr {
            Repr::Inline(..) => {}
            Repr::Any(object) => object.dismantle(out),
        }
    }
}

impl From<InstValue> for Value {
    fn from(value: InstValue) -> Self {
        match value {
            InstValue::Unit => Value::unit(),
            InstValue::Null => Value::null(),
            InstValue::Bool(value) => Value::bool(value),
            InstValue::Char(value) => Value::char(value),
            InstValue::Signed(value) => Value::integer(value),
            InstValue::Unsigned(value) => Value::unsigned(value),
            InstValue::Float(value) => Value::float(value),
            InstValue::Type(value) => Value::type_value(value),
            InstValue::Hash(value) => Value::hash(value),
        }
    }
}

impl From<&ConstValue> for Value {
    fn from(value: &ConstValue) -> Self {
        match value {
            ConstValue::Unit => Value::unit(),
            ConstValue::Null => Value::null(),
            ConstValue::Bool(value) => Value::bool(*value),
            ConstValue::Char(value) => Value::char(*value),
            ConstValue::Signed(value) => Value::integer(*value),
            ConstValue::Unsigned(value) => Value::unsigned(*value),
            ConstValue::Float(value) => Value::float(*value),
            ConstValue::Type(value) => Value::type_value(*value),
            ConstValue::Hash(value) => Value::hash(*value),
            ConstValue::String(value) => Value::string(value.as_str()),
            ConstValue::BigInt(value) => Value::bigint(value),
            ConstValue::Decimal(value) => Value::decimal(value),
            ConstValue::Vec(values) => {
                Value::vec(values.iter().map(Value::from).collect::<std::vec::Vec<_>>())
            }
            ConstValue::Tuple(values) => {
                Value::tuple(values.iter().map(Value::from).collect::<std::vec::Vec<_>>())
            }
            ConstValue::Object(values) => {
                let mut object = Object::with_capacity(values.len());

                for (key, value) in values {
                    object.insert(key.as_str(), Value::from(value));
                }

                Value::object(object)
            }
        }
    }
}

impl From<ConstValue> for Value {
    #[inline]
    fn from(value: ConstValue) -> Self {
        Value::from(&value)
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Displayer {
            value: self,
            depth: 0,
        }
        .fmt(f)
    }
}

/// Writes a value, carrying how deeply the walk into containers has descended.
///
/// `Display` has no room for an extra argument, so the depth travels in this
/// wrapper instead of a thread local (rune uses a counter in its environment).
/// A graph built at runtime can be arbitrarily deep and formatting cannot fail
/// with a `VmError`, so past the bound the value reads as `…`.
struct Displayer<'a> {
    value: &'a Value,
    depth: usize,
}

impl fmt::Display for Displayer<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.depth >= depth::MAX_VALUE_DEPTH {
            return write!(f, "…");
        }

        let child = self.depth + 1;
        let this = self.value;

        match &this.repr {
            Repr::Inline(Inline::Empty) => write!(f, "<empty>"),
            Repr::Inline(Inline::Unit) => write!(f, "()"),
            Repr::Inline(Inline::Null) => write!(f, "null"),
            Repr::Inline(Inline::Bool(value)) => value.fmt(f),
            Repr::Inline(Inline::Char(value)) => write!(f, "{value:?}"),
            Repr::Inline(Inline::Signed(value)) => value.fmt(f),
            Repr::Inline(Inline::Unsigned(value)) => value.fmt(f),
            Repr::Inline(Inline::Float(value)) => value.fmt(f),
            Repr::Inline(Inline::Type(value)) => value.fmt(f),
            Repr::Inline(Inline::Hash(value)) => write!(f, "{value:?}"),
            Repr::Any(..) => {
                if let Some(string) = this.as_string() {
                    return write!(f, "{string:?}");
                }

                if let Some(vec) = this.as_vec() {
                    write!(f, "[")?;

                    for (index, value) in vec.iter().enumerate() {
                        if index > 0 {
                            write!(f, ", ")?;
                        }

                        Displayer {
                            value,
                            depth: child,
                        }
                        .fmt(f)?;
                    }

                    return write!(f, "]");
                }

                if let Some(tuple) = this.as_tuple() {
                    write!(f, "(")?;

                    for (index, value) in tuple.iter().enumerate() {
                        if index > 0 {
                            write!(f, ", ")?;
                        }

                        Displayer {
                            value,
                            depth: child,
                        }
                        .fmt(f)?;
                    }

                    return write!(f, ")");
                }

                if let Some(object) = this.as_object() {
                    // Sorted, because the map's own order is a hash order: it
                    // differs between processes, which would make a program's
                    // output differ between runs of the same program.
                    let mut fields = object.iter().collect::<std::vec::Vec<_>>();
                    fields.sort_by(|a, b| a.0.cmp(b.0));

                    write!(f, "{{")?;

                    for (index, (key, value)) in fields.into_iter().enumerate() {
                        if index > 0 {
                            write!(f, ", ")?;
                        }

                        write!(
                            f,
                            "{key:?}: {}",
                            Displayer {
                                value,
                                depth: child
                            }
                        )?;
                    }

                    return write!(f, "}}");
                }

                if let Some(range) = this.as_range() {
                    return range.fmt(f);
                }

                if let Some(value) = this.as_bigint() {
                    return value.fmt(f);
                }

                if let Some(value) = this.as_decimal() {
                    return value.fmt(f);
                }

                if let Some(value) = this.as_date() {
                    return value.fmt(f);
                }

                if let Some(value) = this.as_datetime() {
                    return value.fmt(f);
                }

                if let Some(opt) = this.as_opt() {
                    return opt.fmt(f);
                }

                if let Some(iter) = this
                    .as_any()
                    .and_then(|object| object.borrow_ref::<Iter>().ok())
                {
                    return iter.fmt(f);
                }

                write!(f, "<{}>", this.type_name())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scalars() {
        assert!(Value::empty().is_empty());
        assert!(Value::unit().is_unit());
        assert!(Value::null().is_null());
        assert_eq!(Value::integer(1).as_signed(), Some(1));
        assert_eq!(Value::unsigned(1).as_unsigned(), Some(1));
        assert_eq!(Value::integer(1).as_float(), Some(1.0));
        assert_eq!(Value::float(1.5).as_float(), Some(1.5));
        assert_eq!(Value::bool(true).as_bool(), Some(true));
        assert_eq!(Value::char('x').as_char(), Some('x'));
        assert!(Value::integer(1).is_number());
        assert!(!Value::string("x").is_number());
    }

    #[test]
    fn containers_are_shared() {
        let a = Value::vec(vec![Value::integer(1)]);
        let b = a.clone();

        // Same allocation: mutating through one handle is visible through the
        // other, and no data was copied.
        a.as_vec_mut().unwrap().push(Value::integer(2));
        assert_eq!(b.as_vec().unwrap().len(), 2);

        let object = Value::object(Object::new());
        assert!(object.is_object());
        object
            .as_object_mut()
            .unwrap()
            .insert("a", Value::integer(1));
        assert_eq!(
            object.as_object().unwrap().get("a"),
            Some(&Value::integer(1))
        );
    }

    #[test]
    fn equality_compares_contents() {
        assert_eq!(Value::integer(1), Value::integer(1));
        assert_ne!(Value::integer(1), Value::float(1.0));
        assert_ne!(Value::integer(1), Value::string("1"));

        let a = Value::vec(vec![Value::integer(1), Value::integer(2)]);
        let b = Value::vec(vec![Value::integer(1), Value::integer(2)]);
        assert_ne!(a.as_any().unwrap(), b.as_any().unwrap());
        assert_eq!(a, b);

        let mut object = Object::new();
        object.insert("a", Value::integer(1));
        let mut same = Object::new();
        same.insert("a", Value::integer(1));
        assert_eq!(Value::object(object), Value::object(same));
    }

    #[test]
    fn type_information() {
        assert_eq!(Value::integer(1).type_name(), "int");
        assert_eq!(Value::null().type_name(), "null");
        // The container types are named the way HOLA names them, not after
        // their Rust path, which is what an error message shows.
        assert_eq!(Value::string("x").type_name(), "string");
        assert_eq!(Value::vec(vec![]).type_name(), "list");
        assert_eq!(Value::object(Object::new()).type_name(), "object");
        assert!(Value::string("x").is_string());
        assert!(Value::vec(vec![]).is_vec());
        assert!(Value::tuple(vec![]).is_tuple());
        assert!(Value::object(Object::new()).is_object());
        assert!(Value::range(Range::exclusive(0, 1)).is_range());
    }

    #[test]
    fn take_leaves_an_empty_slot() {
        let mut value = Value::integer(1);
        assert_eq!(value.take(), Value::integer(1));
        assert!(value.is_empty());
    }

    #[test]
    fn const_values_convert() {
        let value = Value::from(&ConstValue::Vec(vec![
            ConstValue::Signed(1),
            ConstValue::String("x".into()),
        ]));
        assert!(value.is_vec());
        assert_eq!(value.as_vec().unwrap().len(), 2);

        let object = Value::from(ConstValue::Object(std::collections::BTreeMap::from([(
            "a".to_owned(),
            ConstValue::Null,
        )])));
        assert_eq!(object.as_object().unwrap().get("a"), Some(&Value::null()));
    }

    #[test]
    fn display() {
        assert_eq!(Value::null().to_string(), "null");
        assert_eq!(Value::integer(1).to_string(), "1");
        assert_eq!(Value::string("x").to_string(), "\"x\"");
        assert_eq!(
            Value::vec(vec![Value::integer(1), Value::null()]).to_string(),
            "[1, null]"
        );
        assert_eq!(Value::range(Range::exclusive(1, 3)).to_string(), "1..3");
    }
}
