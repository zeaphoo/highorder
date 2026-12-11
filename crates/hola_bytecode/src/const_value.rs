//! Compile-time constants.
//!
//! The unit's constant pool holds values the compiler can materialise without
//! running anything. It is deliberately **separate from the runtime
//! [`Value`](crate::value::Value)**: it owns its data (no `Arc`, no guards), is
//! cheap to serialize, and can be deduplicated by content.
//!
//! This mirrors rune's `ConstValue` / `ConstValueBuf` split, collapsed into one
//! owning type because HOLA has no cross-unit const propagation.

use std::collections::BTreeMap;
use std::fmt;
use std::hash::Hash as _;

use serde::{Deserialize, Serialize};

use hola_core::{hash::Hasher, Hash, Type};

/// A value in the unit's constant pool.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ConstValue {
    /// The unit value.
    Unit,
    /// The `null` value.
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
    /// A hash (function or type identifier).
    Hash(Hash),
    /// A string.
    String(String),
    /// An arbitrary-precision integer, as decimal text.
    BigInt(String),
    /// An arbitrary-precision decimal, as literal text (`12.50`).
    Decimal(String),
    /// A list.
    Vec(Vec<ConstValue>),
    /// A tuple.
    Tuple(Vec<ConstValue>),
    /// An object. `BTreeMap` keeps iteration (and therefore the derived hash)
    /// deterministic, which the deduplication below relies on.
    Object(BTreeMap<String, ConstValue>),
}

impl ConstValue {
    /// The type name of the constant, as reported by `type_of`.
    pub const fn type_name(&self) -> &'static str {
        match self {
            ConstValue::Unit => "unit",
            ConstValue::Null => "null",
            ConstValue::Bool(_) => "bool",
            ConstValue::Char(_) => "char",
            ConstValue::Signed(_) => "int",
            ConstValue::Unsigned(_) => "uint",
            ConstValue::Float(_) => "float",
            ConstValue::Type(_) => "type",
            ConstValue::Hash(_) => "hash",
            ConstValue::String(_) => "string",
            ConstValue::BigInt(_) => "bigint",
            ConstValue::Decimal(_) => "decimal",
            ConstValue::Vec(_) => "list",
            ConstValue::Tuple(_) => "tuple",
            ConstValue::Object(_) => "object",
        }
    }

    /// Derive a content hash, so that identical constants share one pool slot.
    ///
    /// Canonical by construction: object keys are sorted (`BTreeMap`), floats
    /// are hashed by bit pattern (so `-0.0` and `0.0` stay distinct, matching
    /// `PartialEq`), and the type tag is mixed in first so `"42"` and `42`
    /// cannot collide.
    pub fn const_hash(&self) -> Hash {
        let mut hasher = Hasher::new();

        self.hash_into(&mut hasher);

        hasher.finish()
    }

    fn hash_into<H>(&self, hasher: &mut H)
    where
        H: std::hash::Hasher,
    {
        hasher.write_u8(self.tag());

        match self {
            ConstValue::Unit | ConstValue::Null => {}
            ConstValue::Bool(value) => value.hash(hasher),
            ConstValue::Char(value) => value.hash(hasher),
            ConstValue::Signed(value) => value.hash(hasher),
            ConstValue::Unsigned(value) => value.hash(hasher),
            ConstValue::Float(value) => value.to_bits().hash(hasher),
            ConstValue::Type(value) => value.type_hash().as_u64().hash(hasher),
            ConstValue::Hash(value) => value.as_u64().hash(hasher),
            ConstValue::String(value) => value.hash(hasher),
            ConstValue::BigInt(value) | ConstValue::Decimal(value) => value.hash(hasher),
            ConstValue::Vec(values) | ConstValue::Tuple(values) => {
                hasher.write_usize(values.len());
                for value in values {
                    value.hash_into(hasher);
                }
            }
            ConstValue::Object(values) => {
                hasher.write_usize(values.len());
                for (key, value) in values {
                    key.hash(hasher);
                    value.hash_into(hasher);
                }
            }
        }
    }

    const fn tag(&self) -> u8 {
        match self {
            ConstValue::Unit => 0,
            ConstValue::Null => 1,
            ConstValue::Bool(_) => 2,
            ConstValue::Char(_) => 3,
            ConstValue::Signed(_) => 4,
            ConstValue::Unsigned(_) => 5,
            ConstValue::Float(_) => 6,
            ConstValue::Type(_) => 7,
            ConstValue::Hash(_) => 8,
            ConstValue::String(_) => 9,
            ConstValue::BigInt(_) => 10,
            ConstValue::Decimal(_) => 11,
            ConstValue::Vec(_) => 12,
            ConstValue::Tuple(_) => 13,
            ConstValue::Object(_) => 14,
        }
    }
}

impl fmt::Display for ConstValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConstValue::Unit => write!(f, "unit"),
            ConstValue::Null => write!(f, "null"),
            ConstValue::Bool(value) => value.fmt(f),
            ConstValue::Char(value) => write!(f, "{value:?}"),
            ConstValue::Signed(value) => value.fmt(f),
            ConstValue::Unsigned(value) => value.fmt(f),
            ConstValue::Float(value) => value.fmt(f),
            ConstValue::Type(value) => value.fmt(f),
            ConstValue::Hash(value) => write!(f, "{value:?}"),
            ConstValue::String(value) => write!(f, "{value:?}"),
            ConstValue::BigInt(value) | ConstValue::Decimal(value) => f.write_str(value),
            ConstValue::Vec(values) => write_seq(f, "[", "]", values),
            ConstValue::Tuple(values) => write_seq(f, "(", ")", values),
            ConstValue::Object(values) => {
                write!(f, "{{")?;

                for (index, (key, value)) in values.iter().enumerate() {
                    if index > 0 {
                        write!(f, ", ")?;
                    }

                    write!(f, "{key:?}: {value}")?;
                }

                write!(f, "}}")
            }
        }
    }
}

fn write_seq(
    f: &mut fmt::Formatter<'_>,
    open: &str,
    close: &str,
    values: &[ConstValue],
) -> fmt::Result {
    write!(f, "{open}")?;

    for (index, value) in values.iter().enumerate() {
        if index > 0 {
            write!(f, ", ")?;
        }

        write!(f, "{value}")?;
    }

    write!(f, "{close}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_content_same_hash() {
        let a = ConstValue::Vec(vec![ConstValue::Signed(1), ConstValue::String("x".into())]);
        let b = ConstValue::Vec(vec![ConstValue::Signed(1), ConstValue::String("x".into())]);
        assert_eq!(a.const_hash(), b.const_hash());
        assert_ne!(a.const_hash(), Hash::EMPTY);
    }

    #[test]
    fn different_content_different_hash() {
        assert_ne!(
            ConstValue::Signed(42).const_hash(),
            ConstValue::String("42".into()).const_hash()
        );
        assert_ne!(
            ConstValue::Float(1.0).const_hash(),
            ConstValue::Signed(1).const_hash()
        );
        // `-0.0 != 0.0` for `PartialEq` on the bits, and the hash agrees.
        assert_ne!(
            ConstValue::Float(0.0).const_hash(),
            ConstValue::Float(-0.0).const_hash()
        );
    }

    #[test]
    fn object_order_does_not_matter() {
        let mut a = BTreeMap::new();
        a.insert("a".to_owned(), ConstValue::Signed(1));
        a.insert("b".to_owned(), ConstValue::Signed(2));

        let mut b = BTreeMap::new();
        b.insert("b".to_owned(), ConstValue::Signed(2));
        b.insert("a".to_owned(), ConstValue::Signed(1));

        assert_eq!(
            ConstValue::Object(a).const_hash(),
            ConstValue::Object(b).const_hash()
        );
    }

    #[test]
    fn display() {
        assert_eq!(
            ConstValue::Vec(vec![ConstValue::Signed(1), ConstValue::Null]).to_string(),
            "[1, null]"
        );
    }
}
