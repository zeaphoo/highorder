//! Stable identifiers.
//!
//! Everything an instruction refers to by name — a function, a type, an
//! associated method, a static string — is referred to by a [`Hash`] instead of
//! a `String`. This is what makes [`Inst`](https://docs.rs/hola_bytecode)
//! `Copy`, and it keeps the per-instruction cost free of allocations.
//!
//! The derivation mirrors `rune-core` (same `XxHash64` hasher, same tag
//! constants), so a hash derived from the same textual path has the same value
//! in both implementations. That makes it trivial to cross-check behaviour
//! against the reference implementation — a deliberate goal of the port.

use std::collections::HashMap;
use std::fmt;
use std::hash::{BuildHasher, BuildHasherDefault, Hash as _, Hasher as _};

use twox_hash::XxHash64;

use crate::protocol::Protocol;

/// A map keyed by [`Hash`], using the same hasher the identifiers use.
pub type Map<K, V> = HashMap<K, V, BuildHasherDefault<XxHash64>>;

/// Component tag for a string path component. Mirrors rune's `item::internal`.
const TAG_STRING: u64 = 0b01;
/// Prefix mixed into every type hash. Mirrors rune's `hash::TYPE`.
const TYPE: u64 = 0x2fac10b63a6cc57c;
/// Prefix mixed into identifier hashes. Mirrors rune's `hash::IDENT`.
const IDENT: u64 = 0x1a095090689d4647;
/// Prefix mixed into associated function hashes. Mirrors rune's
/// `hash::ASSOCIATED_FUNCTION_HASH`.
const ASSOCIATED_FUNCTION_HASH: u64 = 0x5ea77ffbcdf5f302;

/// A stable 64-bit identifier.
///
/// `Hash::EMPTY` (zero) means "no hash"; it is never produced by
/// [`Hash::type_hash`], [`Hash::ident`] or [`Hash::associated_function`] for a
/// non-empty input path.
#[derive(
    Debug,
    Default,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(transparent)]
#[repr(transparent)]
pub struct Hash(u64);

impl Hash {
    /// The empty hash.
    pub const EMPTY: Hash = Hash(0);

    /// Construct a hash from a raw value.
    #[inline]
    pub const fn new(hash: u64) -> Self {
        Self(hash)
    }

    /// Get the raw value of the hash.
    #[inline]
    pub const fn as_u64(self) -> u64 {
        self.0
    }

    /// Test if the hash is empty.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Construct the hash of an identifier (a bare name).
    ///
    /// This is what [`IntoHash`] uses for `&str`, and therefore what
    /// [`Hash::associated_function`] uses when a method is named by string.
    pub fn ident(name: &str) -> Self {
        let mut hasher = Self::new_hasher();
        name.hash(&mut hasher);
        Self(IDENT ^ hasher.finish())
    }

    /// Construct the hash of a type path, such as `["ConsoleOut"]` or
    /// `["ConsoleOut", "write"]`.
    ///
    /// An empty path yields [`Hash::EMPTY`].
    pub fn type_hash(path: impl ToTypeHash) -> Self {
        path.to_type_hash()
    }

    /// Construct the hash of an associated function on a type, i.e. a method
    /// or a protocol implementation.
    pub fn associated_function(ty: impl IntoHash, name: impl IntoHash) -> Self {
        Self(ASSOCIATED_FUNCTION_HASH ^ (ty.into_hash().0 ^ name.into_hash().0))
    }

    /// Construct the hash of a field accessor on a type.
    pub fn field_function(ty: impl IntoHash, name: impl IntoHash, field: impl IntoHash) -> Self {
        Self(Hash::associated_function(ty, name).0 ^ field.into_hash().0)
    }

    #[inline]
    fn new_hasher() -> XxHash64 {
        BuildHasherDefault::<XxHash64>::default().build_hasher()
    }
}

impl fmt::Display for Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0 == 0 {
            write!(f, "empty")
        } else {
            write!(f, "{:016x}", self.0)
        }
    }
}

impl From<u64> for Hash {
    #[inline]
    fn from(value: u64) -> Self {
        Self(value)
    }
}

impl From<Hash> for u64 {
    #[inline]
    fn from(value: Hash) -> Self {
        value.0
    }
}

/// Types which can produce a type hash.
pub trait ToTypeHash {
    /// Generate the type hash.
    fn to_type_hash(&self) -> Hash;
}

impl ToTypeHash for Hash {
    #[inline]
    fn to_type_hash(&self) -> Hash {
        *self
    }
}

impl ToTypeHash for &Hash {
    #[inline]
    fn to_type_hash(&self) -> Hash {
        **self
    }
}

impl ToTypeHash for &Protocol {
    #[inline]
    fn to_type_hash(&self) -> Hash {
        self.hash
    }
}

impl ToTypeHash for &str {
    #[inline]
    fn to_type_hash(&self) -> Hash {
        hash_path(std::iter::once(*self))
    }
}

impl ToTypeHash for String {
    #[inline]
    fn to_type_hash(&self) -> Hash {
        hash_path(std::iter::once(self.as_str()))
    }
}

impl ToTypeHash for &String {
    #[inline]
    fn to_type_hash(&self) -> Hash {
        hash_path(std::iter::once(self.as_str()))
    }
}

impl<const N: usize> ToTypeHash for [&str; N] {
    #[inline]
    fn to_type_hash(&self) -> Hash {
        hash_path(self.iter().copied())
    }
}

impl<const N: usize> ToTypeHash for [String; N] {
    #[inline]
    fn to_type_hash(&self) -> Hash {
        hash_path(self.iter().map(String::as_str))
    }
}

impl ToTypeHash for &[&str] {
    #[inline]
    fn to_type_hash(&self) -> Hash {
        hash_path(self.iter().copied())
    }
}

impl ToTypeHash for &[String] {
    #[inline]
    fn to_type_hash(&self) -> Hash {
        hash_path(self.iter().map(String::as_str))
    }
}

impl ToTypeHash for Vec<&str> {
    #[inline]
    fn to_type_hash(&self) -> Hash {
        hash_path(self.iter().copied())
    }
}

impl ToTypeHash for Vec<String> {
    #[inline]
    fn to_type_hash(&self) -> Hash {
        hash_path(self.iter().map(String::as_str))
    }
}

fn hash_path<'a, I>(path: I) -> Hash
where
    I: IntoIterator<Item = &'a str>,
{
    let mut hasher = Hash::new_hasher();
    TYPE.hash(&mut hasher);

    let mut any = false;

    for component in path {
        any = true;
        TAG_STRING.hash(&mut hasher);
        component.hash(&mut hasher);
    }

    if !any {
        return Hash::EMPTY;
    }

    Hash::new(hasher.finish())
}

/// Types which can be converted into a [`Hash`] for use as a hash component.
pub trait IntoHash {
    /// Convert into a hash.
    fn into_hash(self) -> Hash;
}

impl IntoHash for Hash {
    #[inline]
    fn into_hash(self) -> Hash {
        self
    }
}

impl IntoHash for &Hash {
    #[inline]
    fn into_hash(self) -> Hash {
        *self
    }
}

impl IntoHash for &Protocol {
    #[inline]
    fn into_hash(self) -> Hash {
        self.hash
    }
}

impl IntoHash for &str {
    #[inline]
    fn into_hash(self) -> Hash {
        Hash::ident(self)
    }
}

impl IntoHash for String {
    #[inline]
    fn into_hash(self) -> Hash {
        Hash::ident(&self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_path_is_empty_hash() {
        let empty: [&str; 0] = [];
        assert_eq!(Hash::type_hash(empty), Hash::EMPTY);
        assert!(Hash::type_hash(["main"]).as_u64() != 0);
    }

    // Locked values, filled from `print_hashes`; they must never change since
    // they end up in serialized units and host registration tables.
    const HASH_CONSOLE_OUT: u64 = 0xda6110c57dcf26cd;
    const HASH_CONSOLE_OUT_WRITE: u64 = 0xc436cc68d6a2fd5a;

    #[test]
    fn type_hash_is_stable_and_ordered() {
        // Locked values: these must never change, since they end up in
        // serialized units and in host registration tables.
        assert_eq!(Hash::type_hash(["ConsoleOut"]).as_u64(), HASH_CONSOLE_OUT);
        assert_eq!(
            Hash::type_hash(["ConsoleOut", "write"]).as_u64(),
            HASH_CONSOLE_OUT_WRITE
        );
        assert_ne!(
            Hash::type_hash(["ConsoleOut", "write"]),
            Hash::type_hash(["write", "ConsoleOut"])
        );
    }

    #[test]
    fn ident_differs_from_type_hash() {
        assert_ne!(Hash::ident("main"), Hash::type_hash(["main"]));
    }

    #[test]
    fn associated_function_is_stable() {
        // NB: the mixing is symmetric (same as rune), so `ty`/`name` are not
        // interchangeable in practice — only one side is ever a type hash.
        let a = Hash::associated_function(Hash::type_hash(["object"]), &Protocol::INDEX_GET);
        assert_eq!(
            a,
            Hash::associated_function(Hash::type_hash(["object"]), &Protocol::INDEX_GET)
        );
        assert_ne!(a, Hash::type_hash(["object"]));
    }

    #[test]
    fn display() {
        assert_eq!(Hash::EMPTY.to_string(), "empty");
        assert_eq!(Hash::new(0xab).to_string(), "00000000000000ab");
    }

    #[test]
    fn print_hashes() {
        println!(
            "console_out = {:#018x}",
            Hash::type_hash(["ConsoleOut"]).as_u64()
        );
        println!(
            "console_out_write = {:#018x}",
            Hash::type_hash(["ConsoleOut", "write"]).as_u64()
        );
        println!("ident_main = {:#018x}", Hash::ident("main").as_u64());
    }
}

/// The runtime representation of a type: a hash naming it.
///
/// Mirrors rune's `Type`, which is what values and instructions carry when they
/// refer to a type rather than an instance of one.
#[derive(
    Debug,
    Default,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
)]
pub struct Type {
    hash: Hash,
}

impl Type {
    /// Construct a new type from the hash naming it.
    #[inline]
    pub const fn new(hash: Hash) -> Self {
        Self { hash }
    }

    /// Get the hash naming this type.
    ///
    /// NB: not named `hash` so that it does not shadow `std::hash::Hash::hash`
    /// on the derived implementation.
    #[inline]
    pub const fn type_hash(self) -> Hash {
        self.hash
    }
}

impl ToTypeHash for Type {
    #[inline]
    fn to_type_hash(&self) -> Hash {
        self.hash
    }
}

impl IntoHash for Type {
    #[inline]
    fn into_hash(self) -> Hash {
        self.hash
    }
}

impl From<Type> for Hash {
    #[inline]
    fn from(value: Type) -> Self {
        value.hash
    }
}

impl From<Hash> for Type {
    #[inline]
    fn from(hash: Hash) -> Self {
        Self { hash }
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "type({:?})", self.hash)
    }
}

/// Hasher used to derive [`Hash`]es and content hashes.
///
/// A thin wrapper over `XxHash64` with a fixed seed, so that the result is
/// stable across processes, platforms and runs — which is what makes it usable
/// as an on-disk identifier.
#[derive(Debug, Clone, Default)]
pub struct Hasher(XxHash64);

impl Hasher {
    /// Construct a new hasher.
    #[inline]
    pub fn new() -> Self {
        Self(XxHash64::with_seed(0))
    }

    /// Finish the hash, never returning [`Hash::EMPTY`].
    #[inline]
    pub fn finish(self) -> Hash {
        Hash::new(self.0.finish().max(1))
    }
}

impl std::hash::Hasher for Hasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0.finish()
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        self.0.write(bytes);
    }
}
