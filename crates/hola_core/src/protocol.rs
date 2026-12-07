//! Protocol identifiers.
//!
//! A protocol names an operation a value can implement: addition, indexing,
//! iteration, `try`, display, … Mirrors `rune-core::protocol`, including the
//! pre-computed hash values, so a HOLA type implementing `ADD` answers to the
//! same key a rune type would.
//!
//! HOLA-specific protocols (`BIT_NOT`, `TRUTHY`) use values outside the range
//! rune occupies and are marked as such.

use std::fmt;
use std::hash::Hasher;

use crate::hash::Hash;

/// A pre-defined protocol function.
#[derive(Debug)]
#[non_exhaustive]
pub struct Protocol {
    /// The name of the protocol, e.g. `"ADD"`.
    pub name: &'static str,
    /// If this protocol defines an associated method, this is the name used to
    /// look the implementation up on a value.
    pub method: Option<&'static str>,
    /// The hash of the protocol, used as the associated-function name.
    pub hash: Hash,
}

impl Protocol {
    /// Look up a protocol by its hash.
    pub fn from_hash(hash: Hash) -> Option<&'static Protocol> {
        Self::ALL
            .iter()
            .copied()
            .find(|protocol| protocol.hash == hash)
    }

    /// Iterate over every known protocol.
    pub fn all() -> impl Iterator<Item = &'static Protocol> {
        Self::ALL.iter().copied()
    }
}

impl fmt::Display for Protocol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name)
    }
}

impl PartialEq for Protocol {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.hash == other.hash
    }
}

impl Eq for Protocol {}

impl std::hash::Hash for Protocol {
    #[inline]
    fn hash<H>(&self, state: &mut H)
    where
        H: Hasher,
    {
        state.write_u64(self.hash.as_u64());
    }
}

macro_rules! define {
    (
        $(
            $(#[doc = $doc:literal])*
            pub const $ident:ident: Protocol = Protocol {
                $(method: $method:literal,)?
                hash: $hash:expr $(,)?
            };
        )*
    ) => {
        impl Protocol {
            $(
                $(#[doc = $doc])*
                pub const $ident: Protocol = Protocol {
                    name: stringify!($ident),
                    method: maybe!($($method)?),
                    hash: Hash::new($hash),
                };
            )*

            /// Every protocol, in declaration order.
            pub const ALL: &'static [&'static Protocol] = &[
                $( &Protocol::$ident, )*
            ];
        }
    };
}

macro_rules! maybe {
    ($tt:literal) => {
        Some($tt)
    };
    () => {
        None
    };
}

define! {
    /// Access a named field: `$value.field`.
    pub const GET: Protocol = Protocol { method: "get_field", hash: 0x504007af1a8485a4 };
    /// Set a named field: `$value.field = $input`.
    pub const SET: Protocol = Protocol { method: "set_field", hash: 0x7d13d47fd8efef5a };
    /// Get by index: `$value[index]`.
    pub const INDEX_GET: Protocol = Protocol { method: "index_get", hash: 0xadb5b27e2a4d2dec };
    /// Set by index: `$value[index] = $input`.
    pub const INDEX_SET: Protocol = Protocol { method: "index_set", hash: 0x162943f7bd03ad36 };
    /// Compare for partial equality: `$value == $other`.
    pub const PARTIAL_EQ: Protocol = Protocol { method: "eq", hash: 0x4b6bc4701445e318 };
    /// Compare for equality.
    pub const EQ: Protocol = Protocol { method: "eq", hash: 0x418f5becbf885806 };
    /// Partial comparison.
    pub const PARTIAL_CMP: Protocol = Protocol { method: "partial_cmp", hash: 0x8d4430991253343c };
    /// Greater than.
    pub const GT: Protocol = Protocol { method: "gt", hash: 0x29d9486ee6aa98dd };
    /// Greater than or equal.
    pub const GE: Protocol = Protocol { method: "ge", hash: 0x02bb35b8f086340b };
    /// Less than.
    pub const LT: Protocol = Protocol { method: "lt", hash: 0x82cb74423db0a3b6 };
    /// Less than or equal.
    pub const LE: Protocol = Protocol { method: "le", hash: 0xcba7d52a7ca8c617 };
    /// Negate: `-$value`.
    pub const NEG: Protocol = Protocol { method: "neg", hash: 0x9ffb490461f68150 };
    /// Logical not: `!$value`.
    pub const NOT: Protocol = Protocol { method: "not", hash: 0xea93fbfca4da3b36 };
    /// Add: `$value + $other`.
    pub const ADD: Protocol = Protocol { method: "add", hash: 0xe4ecf51fa0bf1076 };
    /// Add and assign: `$value += $other`.
    pub const ADD_ASSIGN: Protocol = Protocol { method: "add_assign", hash: 0x42451ccb0a2071a9 };
    /// Subtract: `$value - $other`.
    pub const SUB: Protocol = Protocol { method: "sub", hash: 0x6fa86a5f18d0bf71 };
    /// Subtract and assign.
    pub const SUB_ASSIGN: Protocol = Protocol { method: "sub_assign", hash: 0x5939bb56a1415284 };
    /// Multiply.
    pub const MUL: Protocol = Protocol { method: "mul", hash: 0xb09e99dc94091d1c };
    /// Multiply and assign.
    pub const MUL_ASSIGN: Protocol = Protocol { method: "mul_assign", hash: 0x29a54b727f980ebf };
    /// Divide.
    pub const DIV: Protocol = Protocol { method: "div", hash: 0xf26d6eea1afca6e8 };
    /// Divide and assign.
    pub const DIV_ASSIGN: Protocol = Protocol { method: "div_assign", hash: 0x4dd087a8281c04e6 };
    /// Remainder.
    pub const REM: Protocol = Protocol { method: "rem", hash: 0x5c6293639c74e671 };
    /// Remainder and assign.
    pub const REM_ASSIGN: Protocol = Protocol { method: "rem_assign", hash: 0x3a8695980e77baf4 };
    /// Bitwise and.
    pub const BIT_AND: Protocol = Protocol { method: "bit_and", hash: 0x0e11f20d940eebe8 };
    /// Bitwise and and assign.
    pub const BIT_AND_ASSIGN: Protocol = Protocol { method: "bit_and_assign", hash: 0x95cb1ba235dfb5ec };
    /// Bitwise xor.
    pub const BIT_XOR: Protocol = Protocol { method: "bit_xor", hash: 0xa3099c54e1de4cbf };
    /// Bitwise xor and assign.
    pub const BIT_XOR_ASSIGN: Protocol = Protocol { method: "bit_xor_assign", hash: 0x01fa9706738f9867 };
    /// Bitwise or.
    pub const BIT_OR: Protocol = Protocol { method: "bit_or", hash: 0x05010afceb4a03d0 };
    /// Bitwise or and assign.
    pub const BIT_OR_ASSIGN: Protocol = Protocol { method: "bit_or_assign", hash: 0x606d79ff1750a7ec };
    /// Bitwise not (HOLA addition, `~$value`).
    pub const BIT_NOT: Protocol = Protocol { method: "bit_not", hash: 0x1f0b98b0e0f0a3d5 };
    /// Shift left.
    pub const SHL: Protocol = Protocol { method: "shl", hash: 0x6845f7d0cc9e002d };
    /// Shift left and assign.
    pub const SHL_ASSIGN: Protocol = Protocol { method: "shl_assign", hash: 0xdc4702d0307ba27b };
    /// Shift right.
    pub const SHR: Protocol = Protocol { method: "shr", hash: 0x6b485e8e6e58fbc8 };
    /// Shift right and assign.
    pub const SHR_ASSIGN: Protocol = Protocol { method: "shr_assign", hash: 0x61ff7c46ff00e74a };
    /// Format for display.
    pub const DISPLAY_FMT: Protocol = Protocol { method: "display_fmt", hash: 0x811b62957ea9d9f9 };
    /// Format for debug.
    pub const DEBUG_FMT: Protocol = Protocol { method: "debug_fmt", hash: 0x4064e3867aaa0717 };
    /// Convert into an iterator.
    pub const INTO_ITER: Protocol = Protocol { method: "into_iter", hash: 0x15a85c8d774b4065 };
    /// Advance an iterator: `iterator.next()`.
    pub const NEXT: Protocol = Protocol { method: "next", hash: 0xc3cde069de2ba320 };
    /// Length of a value.
    pub const LEN: Protocol = Protocol { method: "len", hash: 0x52dd3b9489d39c42 };
    /// `try` an operation: `value?`.
    pub const TRY: Protocol = Protocol { method: "try", hash: 0x5da1a80787003354 };
    /// The name of a type.
    pub const INTO_TYPE_NAME: Protocol = Protocol { method: "into_type_name", hash: 0xbffd08b816c24682 };
    /// Truthiness (HOLA addition, used by `JumpIf` fallbacks).
    pub const TRUTHY: Protocol = Protocol { method: "truthy", hash: 0x7a1e5c4d3b2f9087 };
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn hashes_are_unique() {
        let set = Protocol::all()
            .map(|protocol| protocol.hash)
            .collect::<HashSet<_>>();
        assert_eq!(set.len(), Protocol::ALL.len());
    }

    #[test]
    fn lookup_roundtrip() {
        for protocol in Protocol::all() {
            assert_eq!(Protocol::from_hash(protocol.hash), Some(protocol));
        }

        assert!(Protocol::from_hash(Hash::new(0x1234)).is_none());
    }

    #[test]
    fn hashes_match_rune() {
        // Values copied from rune-core; changing them silently would break any
        // unit serialized before the change.
        assert_eq!(Protocol::ADD.hash.as_u64(), 0xe4ecf51fa0bf1076);
        assert_eq!(Protocol::INDEX_GET.hash.as_u64(), 0xadb5b27e2a4d2dec);
        assert_eq!(Protocol::NEXT.hash.as_u64(), 0xc3cde069de2ba320);
    }
}
