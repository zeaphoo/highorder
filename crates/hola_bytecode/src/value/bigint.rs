//! Arbitrary-precision integers.
//!
//! A `bigint` is the value an integer literal becomes when it does not fit in
//! `i64` (`docs/hola/types.md` §9.1). It is a heap value rather than an
//! `Inline`, because its size is not known at compile time. Arithmetic is
//! exact; only an explicit `as int` narrows it back.

use std::fmt;

use num_bigint::BigInt;
use num_traits::{Signed, ToPrimitive};

use crate::dismantle::{Dismantle, Handover};

/// An arbitrary-precision integer.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BigIntValue {
    inner: BigInt,
}

impl BigIntValue {
    /// Parse a decimal integer literal.
    pub fn parse(text: &str) -> Option<Self> {
        text.parse::<BigInt>().ok().map(Self::from_inner)
    }

    /// Construct from a `num-bigint` value.
    #[inline]
    pub fn from_inner(inner: BigInt) -> Self {
        Self { inner }
    }

    /// Construct from an `i64`.
    #[inline]
    pub fn from_i64(value: i64) -> Self {
        Self {
            inner: BigInt::from(value),
        }
    }

    /// Construct from a `u64`.
    #[inline]
    pub fn from_u64(value: u64) -> Self {
        Self {
            inner: BigInt::from(value),
        }
    }

    /// The underlying integer.
    #[inline]
    pub fn as_inner(&self) -> &BigInt {
        &self.inner
    }

    /// Convert into the underlying integer.
    #[inline]
    pub fn into_inner(self) -> BigInt {
        self.inner
    }

    /// Whether this is zero.
    #[inline]
    pub fn is_zero(&self) -> bool {
        use num_traits::Zero;
        self.inner.is_zero()
    }

    /// The value as an `i64`, when it fits.
    #[inline]
    pub fn to_i64(&self) -> Option<i64> {
        self.inner.to_i64()
    }

    /// The value as an `f64`, lossily. Used only where a float is explicitly
    /// requested or a comparison already involves a float.
    #[inline]
    pub fn to_f64(&self) -> Option<f64> {
        self.inner.to_f64()
    }

    /// Negate.
    #[inline]
    pub fn negate(self) -> Self {
        Self { inner: -self.inner }
    }

    /// Absolute value.
    #[inline]
    pub fn abs(&self) -> Self {
        Self {
            inner: self.inner.abs(),
        }
    }

    /// Exact addition.
    #[inline]
    pub fn add(&self, other: &Self) -> Self {
        Self::from_inner(&self.inner + &other.inner)
    }

    /// Exact subtraction.
    #[inline]
    pub fn sub(&self, other: &Self) -> Self {
        Self::from_inner(&self.inner - &other.inner)
    }

    /// Exact multiplication.
    #[inline]
    pub fn mul(&self, other: &Self) -> Self {
        Self::from_inner(&self.inner * &other.inner)
    }

    /// Truncated remainder.
    #[inline]
    pub fn rem(&self, other: &Self) -> Self {
        Self::from_inner(&self.inner % &other.inner)
    }

    /// Integer power.
    #[inline]
    pub fn pow(&self, exponent: u32) -> Self {
        Self::from_inner(num_traits::Pow::pow(self.inner.clone(), exponent))
    }
}

impl fmt::Display for BigIntValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.inner.fmt(f)
    }
}

impl Dismantle for BigIntValue {
    #[inline]
    fn dismantle(&mut self, _: &mut Handover<'_>) {
        // An integer is made of digits, not values.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_formats() {
        let value = BigIntValue::parse("123456789012345678901234567890").unwrap();
        assert_eq!(value.to_string(), "123456789012345678901234567890");
        assert_eq!(value.to_i64(), None);
    }

    #[test]
    fn arithmetic_is_exact() {
        let a = BigIntValue::parse("99999999999999999999").unwrap();
        let b = BigIntValue::from_i64(1);
        let sum = BigIntValue::from_inner(a.as_inner() + b.as_inner());
        assert_eq!(sum.to_string(), "100000000000000000000");
    }
}
