//! The operation tables.
//!
//! Mirrors rune's `vm/ops.rs`: numbers stay on a checked fast path, and
//! everything else — strings, lists, objects, host types — goes through
//! [`ProtocolCaller`], exactly as rune's `ArithmeticOps` fall back to a
//! protocol. Keeping the table here (rather than in the run loop) is what makes
//! the run loop a dispatch and nothing else.
//!
//! HOLA differences from rune are marked `HOLA:`; they are the language's, not
//! the VM's: truthiness instead of requiring a `bool`, `null` propagation, and
//! `str(x)` conversions.

use hola_bytecode::any_obj::TypeInfo;
use hola_bytecode::convert::{exact_decimal, numeric_cmp, numeric_eq, CastError};
use hola_bytecode::error::{VmError, VmErrorKind};
use hola_bytecode::inst::{InstArithmeticOp, InstBitwiseOp, InstOp, InstShiftOp};
use hola_bytecode::value::bigint::BigIntValue;
use hola_bytecode::value::decimal::DecimalValue;
use hola_bytecode::value::Value;
use hola_core::Protocol;

use crate::function::Function;
use crate::protocol_caller::ProtocolCaller;

/// HOLA truthiness (`docs/hola/expressions.md` §5.1).
///
/// This is intentionally not rune's rule (rune requires a `bool`): `null`,
/// `false`, zero, the empty string, the empty list and the empty object are
/// false, everything else is true.
pub(crate) use hola_bytecode::convert::is_truthy;

fn unsupported(op: &'static str, lhs: TypeInfo, rhs: TypeInfo) -> VmError {
    VmError::new(VmErrorKind::UnsupportedOperation { op, lhs, rhs })
}

fn unsupported_unary(op: &'static str, value: TypeInfo) -> VmError {
    VmError::new(VmErrorKind::UnsupportedUnaryOperation { op, value })
}

fn divide_error(rhs: i64) -> VmError {
    if rhs == 0 {
        VmError::new(VmErrorKind::DivideByZero)
    } else {
        VmError::new(VmErrorKind::Overflow)
    }
}

fn arithmetic_protocol(op: InstArithmeticOp) -> &'static Protocol {
    match op {
        InstArithmeticOp::Add => &Protocol::ADD,
        InstArithmeticOp::Sub => &Protocol::SUB,
        InstArithmeticOp::Mul => &Protocol::MUL,
        InstArithmeticOp::Div => &Protocol::DIV,
        InstArithmeticOp::Rem => &Protocol::REM,
        // There is no `POW` protocol yet; `pow` handles numbers before the
        // protocol fallback and rejects everything else.
        InstArithmeticOp::Pow => &Protocol::MUL,
    }
}

fn bitwise_protocol(op: InstBitwiseOp) -> &'static Protocol {
    match op {
        InstBitwiseOp::BitAnd => &Protocol::BIT_AND,
        InstBitwiseOp::BitXor => &Protocol::BIT_XOR,
        InstBitwiseOp::BitOr => &Protocol::BIT_OR,
        InstBitwiseOp::BitNot => &Protocol::BIT_NOT,
    }
}

fn shift_protocol(op: InstShiftOp) -> &'static Protocol {
    match op {
        InstShiftOp::Shl => &Protocol::SHL,
        InstShiftOp::Shr => &Protocol::SHR,
    }
}

fn comparison_protocol(op: InstOp) -> &'static Protocol {
    match op {
        InstOp::Lt => &Protocol::LT,
        InstOp::Le => &Protocol::LE,
        InstOp::Gt => &Protocol::GT,
        _ => &Protocol::GE,
    }
}

/// Apply an arithmetic operation.
pub(crate) fn arithmetic(
    caller: &mut dyn ProtocolCaller,
    op: InstArithmeticOp,
    a: Value,
    b: Value,
) -> Result<Value, VmError> {
    // HOLA propagates a missing operand as `null` instead of failing
    // (`docs/hola/expressions.md` §5.2): `{{ user.age + 1 }}` on an object
    // without `age` is `null`, not an error. `==`/`!=` are the exception and
    // never get here (they go through `equality`).
    if a.is_null() || b.is_null() {
        return Ok(Value::null());
    }

    if let (Some(date), Some(days)) = (a.as_date(), b.as_signed()) {
        return match op {
            InstArithmeticOp::Add => date
                .clone()
                .add_days(days)
                .map(Value::date_value)
                .ok_or_else(overflow),
            InstArithmeticOp::Sub => date
                .clone()
                .add_days(-days)
                .map(Value::date_value)
                .ok_or_else(overflow),
            _ => Err(unsupported(op.name(), a.type_info(), b.type_info())),
        };
    }
    if let (Some(days), Some(date)) = (a.as_signed(), b.as_date()) {
        if op == InstArithmeticOp::Add {
            return date
                .clone()
                .add_days(days)
                .map(Value::date_value)
                .ok_or_else(overflow);
        }
    }
    if let (Some(left), Some(right)) = (a.as_date(), b.as_date()) {
        if op == InstArithmeticOp::Sub {
            return Ok(Value::integer(left.days_since(&right)));
        }
    }
    if let (Some(instant), Some(seconds)) = (a.as_datetime(), b.as_signed()) {
        return match op {
            InstArithmeticOp::Add => instant
                .clone()
                .add_seconds(seconds)
                .map(Value::datetime_value)
                .ok_or_else(overflow),
            InstArithmeticOp::Sub => instant
                .clone()
                .add_seconds(-seconds)
                .map(Value::datetime_value)
                .ok_or_else(overflow),
            _ => Err(unsupported(op.name(), a.type_info(), b.type_info())),
        };
    }
    if let (Some(left), Some(right)) = (a.as_datetime(), b.as_datetime()) {
        if op == InstArithmeticOp::Sub {
            return Ok(Value::integer(left.seconds_since(&right)));
        }
    }

    if op == InstArithmeticOp::Pow {
        return pow(a, b);
    }

    if a.is_number() && b.is_number() {
        return numeric_arithmetic(op, a, b);
    }

    let lhs = a.type_info();
    let rhs = b.type_info();

    match caller.call(arithmetic_protocol(op), a, &[b])? {
        Some(value) => Ok(value),
        None => Err(unsupported(op.name(), lhs, rhs)),
    }
}

/// The numeric part of arithmetic, with the promotion rules of
/// `docs/hola/types.md` §9.2:
///
/// - `float` only combines with `float`; mixing it with an exact number is an
///   error rather than a silent lossy conversion;
/// - `int → bigint → decimal` is exact promotion;
/// - `/` of exact numbers is a decimal (true division), and `%` keeps the
///   representation of its operands.
fn numeric_arithmetic(op: InstArithmeticOp, a: Value, b: Value) -> Result<Value, VmError> {
    if a.is_float() || b.is_float() {
        if !(a.is_float() && b.is_float()) {
            return Err(unsupported(op.name(), a.type_info(), b.type_info()));
        }

        let (Some(a), Some(b)) = (a.as_float(), b.as_float()) else {
            return Err(unsupported(op.name(), a.type_info(), b.type_info()));
        };

        // HOLA: dividing by zero is an error for floats too
        // (`docs/hola/expressions.md` §5.4); rune follows IEEE and yields inf.
        if matches!(op, InstArithmeticOp::Div | InstArithmeticOp::Rem) && b == 0.0 {
            return Err(VmError::new(VmErrorKind::DivideByZero));
        }

        return Ok(Value::float(float_arithmetic(op, a, b)));
    }

    // True division of exact numbers is a decimal, even for two `int`s:
    // `7 / 2 == 3.5`, and `1 / 3` is rounded to 34 digits (§9.4).
    if op == InstArithmeticOp::Div {
        let (Some(a), Some(b)) = (exact_decimal(&a), exact_decimal(&b)) else {
            return Err(unsupported(op.name(), a.type_info(), b.type_info()));
        };

        if b.is_zero() {
            return Err(VmError::new(VmErrorKind::DivideByZero));
        }

        return a.div(&b).map(Value::from_decimal).ok_or_else(overflow);
    }

    if op == InstArithmeticOp::Rem {
        if a.is_decimal() || b.is_decimal() {
            let (Some(a), Some(b)) = (exact_decimal(&a), exact_decimal(&b)) else {
                return Err(unsupported(op.name(), a.type_info(), b.type_info()));
            };

            if b.is_zero() {
                return Err(VmError::new(VmErrorKind::DivideByZero));
            }

            return a.rem(&b).map(Value::from_decimal).ok_or_else(overflow);
        }

        if a.is_bigint() || b.is_bigint() {
            let (Some(a), Some(b)) = (bigint_of(&a), bigint_of(&b)) else {
                return Err(unsupported(op.name(), a.type_info(), b.type_info()));
            };

            if b.is_zero() {
                return Err(VmError::new(VmErrorKind::DivideByZero));
            }

            return Ok(Value::from_bigint(a.rem(&b)));
        }
    }

    if a.is_decimal() || b.is_decimal() {
        let (Some(a), Some(b)) = (exact_decimal(&a), exact_decimal(&b)) else {
            return Err(unsupported(op.name(), a.type_info(), b.type_info()));
        };

        let result = match op {
            InstArithmeticOp::Add => a.add(&b),
            InstArithmeticOp::Sub => a.sub(&b),
            InstArithmeticOp::Mul => a.mul(&b),
            _ => None,
        };

        return result.map(Value::from_decimal).ok_or_else(overflow);
    }

    if a.is_bigint() || b.is_bigint() {
        let (Some(a), Some(b)) = (bigint_of(&a), bigint_of(&b)) else {
            return Err(unsupported(op.name(), a.type_info(), b.type_info()));
        };

        let result = match op {
            InstArithmeticOp::Add => Some(a.add(&b)),
            InstArithmeticOp::Sub => Some(a.sub(&b)),
            InstArithmeticOp::Mul => Some(a.mul(&b)),
            _ => None,
        };

        return result.map(Value::from_bigint).ok_or_else(overflow);
    }

    // A `u64` which does not fit `i64` is not representable as `int`; promote
    // it to `bigint` rather than losing the top bit.
    let (Some(a), Some(b)) = (a.as_signed(), b.as_signed()) else {
        let (Some(a), Some(b)) = (bigint_of(&a), bigint_of(&b)) else {
            return Err(unsupported(op.name(), a.type_info(), b.type_info()));
        };

        let result = match op {
            InstArithmeticOp::Add => Some(a.add(&b)),
            InstArithmeticOp::Sub => Some(a.sub(&b)),
            InstArithmeticOp::Mul => Some(a.mul(&b)),
            _ => None,
        };

        return result.map(Value::from_bigint).ok_or_else(overflow);
    };

    integer_arithmetic(op, a, b)
}

/// The exact integer a numeric value means, when it has one.
fn bigint_of(value: &Value) -> Option<BigIntValue> {
    if let Some(value) = value.as_bigint() {
        return Some(value.clone());
    }

    if let Some(value) = value.as_signed() {
        return Some(BigIntValue::from_i64(value));
    }

    value.as_unsigned().map(BigIntValue::from_u64)
}

/// `a ** b`: exact for `int`/`bigint`/`decimal` with an integer exponent, and
/// `f64` only when both operands are floats.
fn pow(a: Value, b: Value) -> Result<Value, VmError> {
    if !(a.is_number() && b.is_number()) {
        return Err(unsupported("pow", a.type_info(), b.type_info()));
    }

    if a.is_float() || b.is_float() {
        if !(a.is_float() && b.is_float()) {
            return Err(unsupported("pow", a.type_info(), b.type_info()));
        }

        return Ok(Value::float(
            a.as_float()
                .unwrap_or_default()
                .powf(b.as_float().unwrap_or_default()),
        ));
    }

    let Some(exponent) = b.as_signed() else {
        // A `bigint` exponent is not representable as a `u32` exponent for a
        // practical power; report overflow rather than truncating it.
        return Err(overflow());
    };

    let negative = exponent < 0;
    let magnitude = u32::try_from(exponent.unsigned_abs()).map_err(|_| overflow())?;

    let result = if let Some(value) = a.as_decimal() {
        value.pow(magnitude).map(Value::from_decimal)
    } else if let Some(value) = a.as_bigint() {
        Some(Value::from_bigint(value.pow(magnitude)))
    } else if let Some(value) = a.as_signed() {
        value
            .checked_pow(magnitude)
            .map(Value::integer)
            .ok_or_else(overflow)?
            .into()
    } else if let Some(value) = a.as_unsigned() {
        Some(Value::from_bigint(
            BigIntValue::from_u64(value).pow(magnitude),
        ))
    } else {
        None
    };

    let Some(result) = result else {
        return Err(unsupported("pow", a.type_info(), b.type_info()));
    };

    if !negative {
        return Ok(result);
    }

    // A negative exponent is a reciprocal; with exact operands it is a decimal
    // division rather than an implicit float conversion.
    let Some(value) = exact_decimal(&result) else {
        return Err(overflow());
    };

    DecimalValue::from_i64(1)
        .div(&value)
        .map(Value::from_decimal)
        .ok_or_else(|| VmError::new(VmErrorKind::DivideByZero))
}

fn integer_arithmetic(op: InstArithmeticOp, a: i64, b: i64) -> Result<Value, VmError> {
    let result = match op {
        InstArithmeticOp::Add => a.checked_add(b).ok_or_else(overflow)?,
        InstArithmeticOp::Sub => a.checked_sub(b).ok_or_else(underflow)?,
        InstArithmeticOp::Mul => a.checked_mul(b).ok_or_else(overflow)?,
        InstArithmeticOp::Div => a.checked_div(b).ok_or_else(|| divide_error(b))?,
        InstArithmeticOp::Rem => a.checked_rem(b).ok_or_else(|| divide_error(b))?,
        // Handled as a float by `arithmetic` before it reaches here.
        InstArithmeticOp::Pow => return Err(overflow()),
    };

    Ok(Value::integer(result))
}

fn float_arithmetic(op: InstArithmeticOp, a: f64, b: f64) -> f64 {
    match op {
        InstArithmeticOp::Add => a + b,
        InstArithmeticOp::Sub => a - b,
        InstArithmeticOp::Mul => a * b,
        InstArithmeticOp::Div => a / b,
        InstArithmeticOp::Rem => a % b,
        InstArithmeticOp::Pow => a.powf(b),
    }
}

fn overflow() -> VmError {
    VmError::new(VmErrorKind::Overflow)
}

fn underflow() -> VmError {
    VmError::new(VmErrorKind::Underflow)
}

/// Apply a bitwise operation.
pub(crate) fn bitwise(
    caller: &mut dyn ProtocolCaller,
    op: InstBitwiseOp,
    a: Value,
    b: Value,
) -> Result<Value, VmError> {
    if let (Some(x), Some(y)) = (a.as_bool(), b.as_bool()) {
        let result = match op {
            InstBitwiseOp::BitAnd => Some(x & y),
            InstBitwiseOp::BitXor => Some(x ^ y),
            InstBitwiseOp::BitOr => Some(x | y),
            InstBitwiseOp::BitNot => None,
        };

        if let Some(result) = result {
            return Ok(Value::bool(result));
        }
    }

    if let (Some(x), Some(y)) = (a.as_signed(), b.as_signed()) {
        let result = match op {
            InstBitwiseOp::BitAnd => x & y,
            InstBitwiseOp::BitXor => x ^ y,
            InstBitwiseOp::BitOr => x | y,
            InstBitwiseOp::BitNot => !x,
        };

        return Ok(Value::integer(result));
    }

    if let (Some(x), Some(y)) = (a.as_unsigned(), b.as_unsigned()) {
        let result = match op {
            InstBitwiseOp::BitAnd => x & y,
            InstBitwiseOp::BitXor => x ^ y,
            InstBitwiseOp::BitOr => x | y,
            InstBitwiseOp::BitNot => !x,
        };

        return Ok(Value::unsigned(result));
    }

    let lhs = a.type_info();
    let rhs = b.type_info();

    match caller.call(bitwise_protocol(op), a, &[b])? {
        Some(value) => Ok(value),
        None => Err(unsupported(op.name(), lhs, rhs)),
    }
}

/// Apply a shift operation.
pub(crate) fn shift(
    caller: &mut dyn ProtocolCaller,
    op: InstShiftOp,
    a: Value,
    b: Value,
) -> Result<Value, VmError> {
    if let Some(amount) = b.as_signed() {
        let amount = u32::try_from(amount).map_err(|_| out_of_range(amount))?;

        if amount >= 64 {
            return Err(out_of_range(i64::from(amount)));
        }

        if let Some(x) = a.as_signed() {
            let result = match op {
                InstShiftOp::Shl => x.checked_shl(amount).ok_or_else(overflow)?,
                InstShiftOp::Shr => x.checked_shr(amount).ok_or_else(underflow)?,
            };

            return Ok(Value::integer(result));
        }

        if let Some(x) = a.as_unsigned() {
            let result = match op {
                InstShiftOp::Shl => x.checked_shl(amount).ok_or_else(overflow)?,
                InstShiftOp::Shr => x.checked_shr(amount).ok_or_else(underflow)?,
            };

            return Ok(Value::unsigned(result));
        }
    }

    let lhs = a.type_info();
    let rhs = b.type_info();

    match caller.call(shift_protocol(op), a, &[b])? {
        Some(value) => Ok(value),
        None => Err(unsupported(op.name(), lhs, rhs)),
    }
}

fn out_of_range(value: i64) -> VmError {
    VmError::new(VmErrorKind::OutOfRange {
        value,
        min: 0,
        max: 63,
    })
}

/// Apply a protocol-dispatched binary operation.
pub(crate) fn binary(
    caller: &mut dyn ProtocolCaller,
    op: InstOp,
    a: Value,
    b: Value,
) -> Result<Value, VmError> {
    match op {
        InstOp::Eq => equality(caller, a, b, false),
        InstOp::Neq => equality(caller, a, b, true),
        InstOp::Lt | InstOp::Le | InstOp::Gt | InstOp::Ge => ordering(caller, op, a, b),
        InstOp::And => Ok(Value::bool(is_truthy(&a) && is_truthy(&b))),
        InstOp::Or => Ok(Value::bool(is_truthy(&a) || is_truthy(&b))),
        InstOp::As => cast(a, b),
        InstOp::Is => Ok(Value::bool(is_type(&a, &b)?)),
        InstOp::IsNot => Ok(Value::bool(!is_type(&a, &b)?)),
        InstOp::In => membership(caller, a, b),
    }
}

/// `a in b`: list membership, object key, or substring.
///
/// `null` is never a member (`expressions.md` §5.4), which is what makes
/// `{{ value in it.tags }}` behave on a missing list.
///
/// Membership compares with the machine's equality rather than structurally, so
/// a type which implements `PARTIAL_EQ` is a member when it says it is, and a
/// graph nested past the depth bound reports the bound instead of comparing
/// quietly unequal.
fn membership(
    caller: &mut dyn ProtocolCaller,
    needle: Value,
    haystack: Value,
) -> Result<Value, VmError> {
    if haystack.is_null() {
        return Ok(Value::bool(false));
    }

    if let Some(list) = haystack.as_vec() {
        return contains(caller, &needle, list.iter());
    }

    if let Some(tuple) = haystack.as_tuple() {
        return contains(caller, &needle, tuple.iter());
    }

    if let Some(object) = haystack.as_object() {
        let found = match needle.as_string() {
            Some(key) => object.contains_key(key.as_str()),
            None => false,
        };

        return Ok(Value::bool(found));
    }

    if let (Some(needle), Some(haystack)) = (needle.as_string(), haystack.as_string()) {
        return Ok(Value::bool(haystack.as_str().contains(needle.as_str())));
    }

    Err(VmError::new(VmErrorKind::UnsupportedBinaryOperation {
        op: InstOp::In,
        lhs: needle.type_info(),
        rhs: haystack.type_info(),
    }))
}

/// Test whether any of `items` equals `needle`, using machine equality.
fn contains<'a>(
    caller: &mut dyn ProtocolCaller,
    needle: &Value,
    items: impl Iterator<Item = &'a Value>,
) -> Result<Value, VmError> {
    for item in items {
        if equality(caller, needle.clone(), item.clone(), false)?.as_bool() == Some(true) {
            return Ok(Value::bool(true));
        }
    }

    Ok(Value::bool(false))
}

fn equality(
    caller: &mut dyn ProtocolCaller,
    a: Value,
    b: Value,
    negate: bool,
) -> Result<Value, VmError> {
    // Numbers compare across representations (`1 == 1.0`, `1 == 1n`), as HOLA
    // requires; exact values stay exact and do not go through `f64`.
    if a.is_number() && b.is_number() {
        return Ok(Value::bool(numeric_eq(&a, &b) != negate));
    }

    let lhs = a.type_info();
    let rhs = b.type_info();

    let value = match caller.call(&Protocol::PARTIAL_EQ, a, &[b])? {
        Some(value) => value,
        None => return Err(unsupported("eq", lhs, rhs)),
    };

    let equal = value.as_bool().unwrap_or(false);

    Ok(Value::bool(equal != negate))
}

fn ordering(
    caller: &mut dyn ProtocolCaller,
    op: InstOp,
    a: Value,
    b: Value,
) -> Result<Value, VmError> {
    // Same missing-value rule as `arithmetic` (§5.2): an ordering against
    // `null` is `null`, which is falsy, so `{{ a > 0 }}` on a missing `a`
    // takes the `else` branch instead of failing.
    if a.is_null() || b.is_null() {
        return Ok(Value::null());
    }

    if a.is_number() && b.is_number() {
        let Some(ordering) = numeric_cmp(&a, &b) else {
            // `NaN` is not ordered: every ordering comparison is false.
            return Ok(Value::bool(false));
        };

        return Ok(Value::bool(match op {
            InstOp::Lt => ordering.is_lt(),
            InstOp::Le => ordering.is_le(),
            InstOp::Gt => ordering.is_gt(),
            _ => ordering.is_ge(),
        }));
    }

    let lhs = a.type_info();
    let rhs = b.type_info();

    match caller.call(comparison_protocol(op), a, &[b])? {
        Some(value) => Ok(value),
        None => Err(VmError::new(VmErrorKind::UnsupportedBinaryOperation {
            op,
            lhs,
            rhs,
        })),
    }
}

fn cast(value: Value, target: Value) -> Result<Value, VmError> {
    let Some(name) = target.as_string() else {
        return Err(VmError::new(VmErrorKind::ExpectedType {
            expected: "type name",
            actual: target.type_info(),
        }));
    };

    // The conversion itself is shared with `int(x)`/`str(x)`/`len(x)` and lives
    // with the values; this only spells its failures as VM errors.
    hola_bytecode::convert::cast(&value, name.as_str()).map_err(|error| match error {
        CastError::UnknownTarget(hash) => VmError::new(VmErrorKind::ExpectedType {
            expected: "known type name",
            actual: TypeInfo::new(hash, "type name"),
        }),
        CastError::NotConvertible { expected, actual } => {
            VmError::new(VmErrorKind::ExpectedType { expected, actual })
        }
    })
}

fn is_type(value: &Value, target: &Value) -> Result<bool, VmError> {
    let Some(name) = target.as_string() else {
        return Err(VmError::new(VmErrorKind::ExpectedType {
            expected: "type name",
            actual: target.type_info(),
        }));
    };

    // The list of names and every other answer live with the values
    // (`hola_bytecode::convert`), so `is` and `as` cannot disagree. A function
    // value is this crate's type, so it is the one case answered here.
    if name.as_str() == "function" {
        return Ok(value
            .as_any()
            .map(|object| object.is::<Function>())
            .unwrap_or(false));
    }

    Ok(hola_bytecode::convert::is_type(value, name.as_str()))
}

/// Numeric negation.
pub(crate) fn neg(caller: &mut dyn ProtocolCaller, value: Value) -> Result<Value, VmError> {
    if let Some(value) = value.as_bigint() {
        return Ok(Value::from_bigint(value.clone().negate()));
    }

    if let Some(value) = value.as_decimal() {
        return Ok(Value::from_decimal(value.clone().negate()));
    }

    if let Some(value) = value.as_signed() {
        return value.checked_neg().map(Value::integer).ok_or_else(overflow);
    }

    if let Some(value) = value.as_float() {
        return Ok(Value::float(-value));
    }

    let actual = value.type_info();

    match caller.call(&Protocol::NEG, value, &[])? {
        Some(value) => Ok(value),
        None => Err(unsupported_unary("neg", actual)),
    }
}

/// The string used by `str(x)`, string concatenation and `Format`.
pub(crate) use hola_bytecode::convert::display_string;

/// Format a value with a spec such as `{}` or `{:.2}`.
pub(crate) fn format_value(value: &Value, spec: &str) -> Result<String, VmError> {
    let precision = spec
        .strip_prefix("{:.")
        .and_then(|rest| rest.strip_suffix('}'))
        .and_then(|digits| digits.parse::<usize>().ok());

    match precision {
        Some(precision) => {
            if let Some(value) = value.as_decimal() {
                return value
                    .round_to(u32::try_from(precision).map_err(|_| overflow())?)
                    .map(|value| value.to_string())
                    .ok_or_else(overflow);
            }

            if value.is_number() && !value.is_float() {
                if let Some(value) = exact_decimal(value) {
                    return value
                        .round_to(u32::try_from(precision).map_err(|_| overflow())?)
                        .map(|value| value.to_string())
                        .ok_or_else(overflow);
                }
            }

            match value.as_float() {
                Some(value) => Ok(format!("{value:.precision$}")),
                None => Err(VmError::new(VmErrorKind::ExpectedType {
                    expected: "number",
                    actual: value.type_info(),
                })),
            }
        }
        None => Ok(display_string(value)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol_caller::NoVm;

    #[test]
    fn truthiness() {
        assert!(!is_truthy(&Value::null()));
        assert!(!is_truthy(&Value::bool(false)));
        assert!(!is_truthy(&Value::integer(0)));
        assert!(!is_truthy(&Value::float(0.0)));
        assert!(!is_truthy(&Value::string("")));
        assert!(!is_truthy(&Value::vec(vec![])));
        assert!(!is_truthy(&Value::object(Default::default())));

        assert!(is_truthy(&Value::bool(true)));
        assert!(is_truthy(&Value::integer(1)));
        assert!(is_truthy(&Value::string("x")));
        assert!(is_truthy(&Value::vec(vec![Value::null()])));
    }

    #[test]
    fn integer_arithmetic_is_checked() {
        let mut caller = NoVm;

        assert_eq!(
            arithmetic(
                &mut caller,
                InstArithmeticOp::Add,
                Value::integer(2),
                Value::integer(3)
            )
            .unwrap(),
            Value::integer(5)
        );
        assert_eq!(
            arithmetic(
                &mut caller,
                InstArithmeticOp::Div,
                Value::integer(7),
                Value::integer(2)
            )
            .unwrap(),
            Value::decimal("3.5")
        );
        assert!(matches!(
            arithmetic(
                &mut caller,
                InstArithmeticOp::Div,
                Value::integer(1),
                Value::integer(0)
            )
            .unwrap_err()
            .into_kind(),
            VmErrorKind::DivideByZero
        ));
        assert!(matches!(
            arithmetic(
                &mut caller,
                InstArithmeticOp::Add,
                Value::integer(i64::MAX),
                Value::integer(1)
            )
            .unwrap_err()
            .into_kind(),
            VmErrorKind::Overflow
        ));
        // `/` is true division, so `MIN / -1` is a decimal rather than an
        // `int` overflow: the result is representable.
        assert_eq!(
            arithmetic(
                &mut caller,
                InstArithmeticOp::Div,
                Value::integer(i64::MIN),
                Value::integer(-1)
            )
            .unwrap()
            .to_string(),
            "9223372036854775808"
        );
    }

    #[test]
    fn mixing_float_with_an_exact_number_is_an_error() {
        let mut caller = NoVm;

        assert!(matches!(
            arithmetic(
                &mut caller,
                InstArithmeticOp::Mul,
                Value::integer(2),
                Value::float(1.5)
            )
            .unwrap_err()
            .into_kind(),
            VmErrorKind::UnsupportedOperation { .. }
        ));

        assert_eq!(
            arithmetic(
                &mut caller,
                InstArithmeticOp::Mul,
                Value::float(2.0),
                Value::float(1.5)
            )
            .unwrap(),
            Value::float(3.0)
        );
    }

    #[test]
    fn strings_go_through_the_protocol() {
        let mut caller = NoVm;

        assert_eq!(
            arithmetic(
                &mut caller,
                InstArithmeticOp::Add,
                Value::string("a"),
                Value::string("b")
            )
            .unwrap(),
            Value::string("ab")
        );

        assert!(binary(
            &mut caller,
            InstOp::Lt,
            Value::string("a"),
            Value::string("b")
        )
        .unwrap()
        .as_bool()
        .unwrap());
    }

    #[test]
    fn lists_go_through_the_protocol() {
        let mut caller = NoVm;

        let list = arithmetic(
            &mut caller,
            InstArithmeticOp::Add,
            Value::vec(vec![Value::integer(1)]),
            Value::vec(vec![Value::integer(2)]),
        )
        .unwrap();

        assert_eq!(list.as_vec().unwrap().len(), 2);
    }

    #[test]
    fn bitwise_and_shifts() {
        let mut caller = NoVm;

        assert_eq!(
            bitwise(
                &mut caller,
                InstBitwiseOp::BitAnd,
                Value::integer(0b1100),
                Value::integer(0b1010)
            )
            .unwrap(),
            Value::integer(0b1000)
        );
        assert_eq!(
            bitwise(
                &mut caller,
                InstBitwiseOp::BitNot,
                Value::integer(0),
                Value::integer(0)
            )
            .unwrap(),
            Value::integer(-1)
        );
        assert_eq!(
            shift(
                &mut caller,
                InstShiftOp::Shl,
                Value::integer(1),
                Value::integer(3)
            )
            .unwrap(),
            Value::integer(8)
        );
        assert!(shift(
            &mut caller,
            InstShiftOp::Shl,
            Value::integer(1),
            Value::integer(64)
        )
        .is_err());
    }

    #[test]
    fn comparisons() {
        let mut caller = NoVm;

        assert!(binary(
            &mut caller,
            InstOp::Eq,
            Value::integer(1),
            Value::float(1.0)
        )
        .unwrap()
        .as_bool()
        .unwrap());
        assert!(binary(
            &mut caller,
            InstOp::Ge,
            Value::integer(2),
            Value::integer(2)
        )
        .unwrap()
        .as_bool()
        .unwrap());
        // A missing operand propagates as `null` rather than failing
        // (`docs/hola/expressions.md` §5.2); `null` is falsy, so a comparison
        // used as a condition takes the `else` branch.
        assert_eq!(
            binary(&mut caller, InstOp::Lt, Value::null(), Value::integer(2)).unwrap(),
            Value::null()
        );
    }

    #[test]
    fn arithmetic_and_ordering_with_null_propagate() {
        let mut caller = NoVm;

        for op in [
            InstArithmeticOp::Add,
            InstArithmeticOp::Sub,
            InstArithmeticOp::Mul,
            InstArithmeticOp::Div,
            InstArithmeticOp::Rem,
            InstArithmeticOp::Pow,
        ] {
            assert_eq!(
                arithmetic(&mut caller, op, Value::null(), Value::integer(1)).unwrap(),
                Value::null(),
                "null on the left of {op:?}"
            );
            assert_eq!(
                arithmetic(&mut caller, op, Value::integer(1), Value::null()).unwrap(),
                Value::null(),
                "null on the right of {op:?}"
            );
        }

        // `null / 0` is `null`, not a division by zero: the propagation is
        // checked before the divisor.
        assert_eq!(
            arithmetic(
                &mut caller,
                InstArithmeticOp::Div,
                Value::integer(1),
                Value::null()
            )
            .unwrap(),
            Value::null()
        );

        // `==`/`!=` are the documented exception: they answer, they do not
        // propagate.
        assert_eq!(
            binary(&mut caller, InstOp::Eq, Value::null(), Value::integer(1)).unwrap(),
            Value::bool(false)
        );
        assert_eq!(
            binary(&mut caller, InstOp::Neq, Value::null(), Value::integer(1)).unwrap(),
            Value::bool(true)
        );
    }

    #[test]
    fn casts_and_type_tests() {
        let mut caller = NoVm;

        assert_eq!(
            binary(
                &mut caller,
                InstOp::As,
                Value::float(2.9),
                Value::string("int")
            )
            .unwrap(),
            Value::integer(2)
        );
        assert!(binary(
            &mut caller,
            InstOp::Is,
            Value::integer(1),
            Value::string("int")
        )
        .unwrap()
        .as_bool()
        .unwrap());
    }

    #[test]
    fn formatting() {
        assert_eq!(display_string(&Value::string("x")), "x");
        assert_eq!(display_string(&Value::integer(1)), "1");
        assert_eq!(display_string(&Value::null()), "null");
        assert_eq!(display_string(&Value::unit()), "");
        assert_eq!(
            format_value(&Value::float(1.2345), "{:.2}").unwrap(),
            "1.23".to_owned()
        );
    }
}
