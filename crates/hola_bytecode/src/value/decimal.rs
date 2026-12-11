//! Arbitrary-precision decimals.
//!
//! A `decimal` is a sign, an integer coefficient and a scale: `12.50` is
//! coefficient `1250`, scale `2`. The scale is part of the value, which is why
//! `str(3.0)` is `"3.0"` and not `"3"` (`docs/hola/types.md` §9.1–§9.4).
//!
//! The scale is not a fixed limit; it is a `u32` because that is the widest
//! index any realistic value needs, and an overflow is reported rather than
//! wrapped. Division is the one operation which cannot be exact in general:
//! `docs/hola/types.md` §9.4 fixes the default to 34 significant digits,
//! half-even, and that is what [`DecimalValue::div`] does.

use std::cmp::Ordering;
use std::fmt;

use num_bigint::BigInt;
use num_traits::{One, Signed, ToPrimitive, Zero};

use crate::dismantle::{Dismantle, Handover};

/// The number of significant digits a non-terminating division is rounded to.
pub const DIVISION_PRECISION: u32 = 34;

/// An arbitrary-precision decimal.
#[derive(Debug, Clone)]
pub struct DecimalValue {
    coefficient: BigInt,
    scale: u32,
}

impl DecimalValue {
    /// Construct from a coefficient and a scale.
    #[inline]
    pub fn new(coefficient: BigInt, scale: u32) -> Self {
        Self { coefficient, scale }
    }

    /// Construct from an `i64` (`123` is coefficient `123`, scale `0`).
    #[inline]
    pub fn from_i64(value: i64) -> Self {
        Self::new(BigInt::from(value), 0)
    }

    /// Parse a decimal literal. Accepts `-`, digits, an optional fraction and
    /// an optional `e`/`E` exponent; JSON uses the exponent form.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (negative, body) = match text.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, text.strip_prefix('+').unwrap_or(text)),
        };

        let (mantissa, exponent) = match body.find(['e', 'E']) {
            Some(index) => {
                let exponent = body[index + 1..].parse::<i64>().ok()?;
                (&body[..index], exponent)
            }
            None => (body, 0),
        };

        let (digits, fraction) = match mantissa.split_once('.') {
            Some((whole, fraction)) => (format!("{whole}{fraction}"), fraction.len()),
            None => (mantissa.to_owned(), 0),
        };

        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }

        let mut coefficient = digits.parse::<BigInt>().ok()?;
        let mut scale = i64::try_from(fraction).ok()?.checked_sub(exponent)?;

        if scale < 0 {
            let factor = pow10(u32::try_from(-scale).ok()?)?;
            coefficient *= factor;
            scale = 0;
        }

        if negative {
            coefficient = -coefficient;
        }

        Some(Self::new(coefficient, u32::try_from(scale).ok()?))
    }

    /// The coefficient.
    #[inline]
    pub fn coefficient(&self) -> &BigInt {
        &self.coefficient
    }

    /// The number of fractional digits.
    #[inline]
    pub fn scale(&self) -> u32 {
        self.scale
    }

    /// Whether this is zero.
    #[inline]
    pub fn is_zero(&self) -> bool {
        self.coefficient.is_zero()
    }

    /// Whether the value is negative.
    #[inline]
    pub fn is_negative(&self) -> bool {
        self.coefficient.is_negative()
    }

    /// Whether the value has no fractional part.
    pub fn is_integer(&self) -> bool {
        if self.scale == 0 {
            return true;
        }

        match pow10(self.scale) {
            Some(factor) => (&self.coefficient % factor).is_zero(),
            None => false,
        }
    }

    /// The value as an `f64`, lossily.
    pub fn to_f64(&self) -> Option<f64> {
        self.to_string().parse::<f64>().ok()
    }

    /// The value as an `f64` from a finite float, keeping the shortest decimal
    /// form that round-trips. Used by an explicit `as decimal`.
    pub fn from_f64(value: f64) -> Option<Self> {
        if !value.is_finite() {
            return None;
        }

        Self::parse(&format!("{value}"))
    }

    /// Truncate toward zero and return an `i64`, when it fits.
    pub fn to_i64(&self) -> Option<i64> {
        let factor = pow10(self.scale)?;
        (self.coefficient.clone() / factor).to_i64()
    }

    /// Truncate toward zero.
    pub fn trunc(&self) -> Self {
        match pow10(self.scale) {
            Some(factor) => Self::new(self.coefficient.clone() / factor, 0),
            None => self.clone(),
        }
    }

    /// Negate.
    pub fn negate(mut self) -> Self {
        self.coefficient = -self.coefficient;
        self
    }

    /// Absolute value.
    pub fn abs(&self) -> Self {
        Self::new(self.coefficient.abs(), self.scale)
    }

    /// Numeric comparison: `1.0` and `1.00` are equal.
    pub fn compare(&self, other: &Self) -> Ordering {
        let (a, b, _) = aligned(self, other);
        a.cmp(&b)
    }

    /// Exact addition/subtraction; the result keeps the larger scale.
    pub fn add(&self, other: &Self) -> Option<Self> {
        let (a, b, scale) = aligned(self, other);
        Some(Self::new(a + b, scale))
    }

    /// Exact subtraction; the result keeps the larger scale.
    pub fn sub(&self, other: &Self) -> Option<Self> {
        let (a, b, scale) = aligned(self, other);
        Some(Self::new(a - b, scale))
    }

    /// Exact multiplication; scales add.
    pub fn mul(&self, other: &Self) -> Option<Self> {
        let scale = self.scale.checked_add(other.scale)?;
        Some(Self::new(&self.coefficient * &other.coefficient, scale))
    }

    /// Truncated remainder after aligning scales. `7.5 % 2` is `1.5`.
    pub fn rem(&self, other: &Self) -> Option<Self> {
        let (a, b, scale) = aligned(self, other);

        if b.is_zero() {
            return None;
        }

        let quotient = &a / &b;
        Some(Self::new(a - quotient * b, scale))
    }

    /// Integer power. A negative exponent is not a decimal value and is
    /// rejected; the caller decides whether a float is the right answer.
    pub fn pow(&self, exponent: u32) -> Option<Self> {
        let scale = self.scale.checked_mul(exponent)?;
        Some(Self::new(
            num_traits::Pow::pow(self.coefficient.clone(), exponent),
            scale,
        ))
    }

    /// Division rounded to [`DIVISION_PRECISION`] significant digits,
    /// half-even, when the result does not terminate.
    pub fn div(&self, other: &Self) -> Option<Self> {
        if other.is_zero() {
            return None;
        }

        let negative = self.is_negative() ^ other.is_negative();
        let numerator = self.coefficient.abs();
        let denominator = other.coefficient.abs();

        // `self / other` = `numerator / denominator * 10^(other.scale - self.scale)`.
        let exponent = i64::from(other.scale) - i64::from(self.scale);
        let (mut numerator, mut denominator) = if exponent >= 0 {
            (
                numerator * pow10(u32::try_from(exponent).ok()?)?,
                denominator,
            )
        } else {
            (
                numerator,
                denominator * pow10(u32::try_from(-exponent).ok()?)?,
            )
        };

        // Reduce first: it both makes the terminating test correct and keeps
        // the rounded path's numbers smaller.
        let common = gcd(&numerator, &denominator);
        if !common.is_one() {
            numerator /= &common;
            denominator /= &common;
        }

        // A terminating decimal has a denominator of only 2s and 5s.
        let mut rest = denominator.clone();
        let mut twos = 0u32;
        let mut fives = 0u32;

        while (&rest % 2u8).is_zero() {
            rest /= 2u8;
            twos += 1;
        }
        while (&rest % 5u8).is_zero() {
            rest /= 5u8;
            fives += 1;
        }

        let value = if rest.is_one() {
            // Exact: `numerator / denominator` with `scale = max(twos, fives)`.
            let scale = twos.max(fives);
            let coefficient = numerator * pow10(scale)? / denominator;
            Self::new(coefficient, scale)
        } else {
            // Rounded: find `e` with `10^e <= numerator/denominator < 10^(e+1)`,
            // then keep `DIVISION_PRECISION` significant digits.
            let mut e = digit_count(&numerator) as i64 - digit_count(&denominator) as i64;

            let (left, right) = if e >= 0 {
                (
                    numerator.clone(),
                    &denominator * pow10(u32::try_from(e).ok()?)?,
                )
            } else {
                (
                    &numerator * pow10(u32::try_from(-e).ok()?)?,
                    denominator.clone(),
                )
            };

            if left < right {
                e -= 1;
            }

            let shift = i64::from(DIVISION_PRECISION) - 1 - e;

            let (scaled_numerator, scaled_denominator, scale) = if shift >= 0 {
                let shift = u32::try_from(shift).ok()?;
                (numerator * pow10(shift)?, denominator.clone(), shift)
            } else {
                let shift = u32::try_from(-shift).ok()?;
                (numerator.clone(), denominator * pow10(shift)?, 0)
            };

            let quotient = &scaled_numerator / &scaled_denominator;
            let remainder = &scaled_numerator % &scaled_denominator;
            let mut coefficient = round_half_even(quotient, remainder, scaled_denominator);

            if shift < 0 {
                let factor = pow10(u32::try_from(-shift).ok()?)?;
                coefficient *= factor;
            }

            Self::new(coefficient, scale)
        };

        Some(if negative { value.negate() } else { value })
    }

    /// Round to `scale` decimal places with an explicit mode.
    ///
    /// Modes are `half_even`, `half_up`, `down` (toward zero), `up` (away
    /// from zero), `floor` and `ceiling`.
    pub fn round_to_mode(&self, scale: u32, mode: &str) -> Option<Self> {
        if scale >= self.scale {
            let factor = pow10(scale - self.scale)?;
            return Some(Self::new(&self.coefficient * factor, scale));
        }

        let factor = pow10(self.scale - scale)?;
        let negative = self.coefficient.is_negative();
        let magnitude = self.coefficient.abs();
        let mut quotient = &magnitude / &factor;
        let remainder = &magnitude % &factor;
        let twice = &remainder * BigInt::from(2u8);

        let bump = match mode {
            "down" | "trunc" => false,
            "up" => !remainder.is_zero(),
            "half_up" => twice >= factor,
            "floor" => negative && !remainder.is_zero(),
            "ceiling" => !negative && !remainder.is_zero(),
            // The default and every unrecognised spelling: bankers' rounding.
            _ => match twice.cmp(&factor) {
                Ordering::Greater => true,
                Ordering::Equal => !(&quotient % 2u8).is_zero(),
                Ordering::Less => false,
            },
        };

        if bump {
            quotient += 1;
        }
        if negative {
            quotient = -quotient;
        }
        Some(Self::new(quotient, scale))
    }

    /// Round to `scale` decimal places, half-even.
    pub fn round_to(&self, scale: u32) -> Option<Self> {
        if scale >= self.scale {
            let factor = pow10(scale - self.scale)?;
            return Some(Self::new(&self.coefficient * factor, scale));
        }

        let factor = pow10(self.scale - scale)?;
        let quotient = &self.coefficient / &factor;
        let remainder = &self.coefficient % &factor;
        let quotient = round_half_even(quotient, remainder.abs(), factor);

        Some(Self::new(quotient, scale))
    }
}

impl fmt::Display for DecimalValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let negative = self.coefficient.is_negative();
        let digits = self.coefficient.abs().to_string();
        let scale = self.scale as usize;

        if negative {
            f.write_str("-")?;
        }

        if scale == 0 {
            return f.write_str(&digits);
        }

        if digits.len() <= scale {
            f.write_str("0.")?;
            for _ in 0..scale - digits.len() {
                f.write_str("0")?;
            }
            return f.write_str(&digits);
        }

        let split = digits.len() - scale;
        f.write_str(&digits[..split])?;
        f.write_str(".")?;
        f.write_str(&digits[split..])
    }
}

impl PartialEq for DecimalValue {
    fn eq(&self, other: &Self) -> bool {
        self.compare(other) == Ordering::Equal
    }
}

impl Eq for DecimalValue {}

impl Dismantle for DecimalValue {
    #[inline]
    fn dismantle(&mut self, _: &mut Handover<'_>) {
        // A decimal is made of digits, not values.
    }
}

/// The common coefficient scale of two decimals.
fn aligned(a: &DecimalValue, b: &DecimalValue) -> (BigInt, BigInt, u32) {
    if a.scale == b.scale {
        return (a.coefficient.clone(), b.coefficient.clone(), a.scale);
    }

    let scale = a.scale.max(b.scale);
    let a_factor = pow10(scale - a.scale).unwrap_or_else(ten);
    let b_factor = pow10(scale - b.scale).unwrap_or_else(ten);

    (&a.coefficient * a_factor, &b.coefficient * b_factor, scale)
}

fn pow10(exponent: u32) -> Option<BigInt> {
    if exponent == 0 {
        return Some(BigInt::from(1));
    }

    Some(num_traits::Pow::pow(BigInt::from(10u8), exponent))
}

fn ten() -> BigInt {
    BigInt::from(10u8)
}

fn gcd(a: &BigInt, b: &BigInt) -> BigInt {
    let mut a = a.abs();
    let mut b = b.abs();

    while !b.is_zero() {
        let remainder = &a % &b;
        a = b;
        b = remainder;
    }

    a
}

fn digit_count(value: &BigInt) -> usize {
    value.abs().to_string().len()
}

/// Round `quotient + remainder/denominator` to the nearest integer, ties to
/// even.
fn round_half_even(mut quotient: BigInt, remainder: BigInt, denominator: BigInt) -> BigInt {
    let twice = &remainder * BigInt::from(2u8);

    match twice.cmp(&denominator) {
        Ordering::Greater => quotient += 1,
        Ordering::Equal => {
            if (&quotient % 2u8).is_zero() {
                // already even
            } else {
                quotient += 1;
            }
        }
        Ordering::Less => {}
    }

    quotient
}

impl std::ops::Add for DecimalValue {
    type Output = DecimalValue;

    fn add(self, other: Self) -> Self::Output {
        DecimalValue::add(&self, &other).expect("scale overflow")
    }
}

impl std::ops::Sub for DecimalValue {
    type Output = DecimalValue;

    fn sub(self, other: Self) -> Self::Output {
        DecimalValue::sub(&self, &other).expect("scale overflow")
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn dec(text: &str) -> DecimalValue {
        DecimalValue::parse(text).unwrap()
    }

    #[test]
    fn scale_is_part_of_the_text() {
        assert_eq!(dec("3.0").to_string(), "3.0");
        assert_eq!(dec("12.50").to_string(), "12.50");
        assert_eq!(dec("0.001").to_string(), "0.001");
    }

    #[test]
    fn addition_is_exact() {
        assert_eq!((dec("0.1") + dec("0.2")).to_string(), "0.3");
        assert_eq!((dec("1.5") + dec("1.50")).to_string(), "3.00");
    }

    #[test]
    fn division_terminates_or_rounds_to_34_digits() {
        assert_eq!(dec("7").div(&dec("2")).unwrap().to_string(), "3.5");
        assert_eq!(dec("1").div(&dec("8")).unwrap().to_string(), "0.125");

        let third = dec("1").div(&dec("3")).unwrap().to_string();
        assert_eq!(third.len(), 2 + DIVISION_PRECISION as usize);
        assert!(third.starts_with("0.333333"));
    }

    #[test]
    fn rounding_is_half_even() {
        assert_eq!(dec("1.25").round_to(1).unwrap().to_string(), "1.2");
        assert_eq!(dec("1.75").round_to(1).unwrap().to_string(), "1.8");
        assert_eq!(dec("2.5").round_to(0).unwrap().to_string(), "2");
        assert_eq!(dec("3.5").round_to(0).unwrap().to_string(), "4");
    }

    #[test]
    fn exponent_forms_parse() {
        assert_eq!(dec("1e3").to_string(), "1000");
        assert_eq!(dec("1.5e-2").to_string(), "0.015");
    }
}
