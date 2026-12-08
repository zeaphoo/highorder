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
use hola_bytecode::error::{VmError, VmErrorKind};
use hola_bytecode::inst::{InstArithmeticOp, InstBitwiseOp, InstOp, InstShiftOp};
use hola_bytecode::value::Value;
use hola_core::Protocol;

use crate::function::Function;
use crate::protocol_caller::ProtocolCaller;

/// HOLA truthiness (`docs/hola/expressions.md` §5.1).
///
/// This is intentionally not rune's rule (rune requires a `bool`): `null`,
/// `false`, zero, the empty string, the empty list and the empty object are
/// false, everything else is true.
pub(crate) fn is_truthy(value: &Value) -> bool {
    match value {
        _ if value.is_empty() => false,
        _ if value.is_null() || value.is_unit() => false,
        _ if let Some(value) = value.as_bool() => value,
        _ if let Some(value) = value.as_signed() => value != 0,
        _ if let Some(value) = value.as_unsigned() => value != 0,
        _ if let Some(value) = value.as_float() => value != 0.0,
        _ if let Some(value) = value.as_string() => !value.is_empty(),
        _ if let Some(value) = value.as_vec() => !value.is_empty(),
        _ if let Some(value) = value.as_object() => !value.is_empty(),
        _ => true,
    }
}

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

    if op == InstArithmeticOp::Pow {
        return pow(a, b);
    }

    if a.is_number() && b.is_number() {
        // HOLA: dividing by zero is an error for floats too
        // (`docs/hola/expressions.md` §5.4); rune follows IEEE and yields inf.
        if matches!(op, InstArithmeticOp::Div | InstArithmeticOp::Rem) && b.as_float() == Some(0.0)
        {
            return Err(VmError::new(VmErrorKind::DivideByZero));
        }

        if a.is_integer() && b.is_integer() {
            if let (Some(a), Some(b)) = (a.as_signed(), b.as_signed()) {
                return integer_arithmetic(op, a, b);
            }
        }

        let a = a.as_float().unwrap_or_default();
        let b = b.as_float().unwrap_or_default();

        return Ok(Value::float(float_arithmetic(op, a, b)));
    }

    let lhs = a.type_info();
    let rhs = b.type_info();

    match caller.call(arithmetic_protocol(op), a, &[b])? {
        Some(value) => Ok(value),
        None => Err(unsupported(op.name(), lhs, rhs)),
    }
}

/// `a ** b`: an integer power when both are integers and the exponent is not
/// negative, a float power otherwise.
fn pow(a: Value, b: Value) -> Result<Value, VmError> {
    if !(a.is_number() && b.is_number()) {
        return Err(unsupported("pow", a.type_info(), b.type_info()));
    }

    if let (Some(base), Some(exponent)) = (a.as_signed(), b.as_signed()) {
        if exponent >= 0 {
            let exponent = u32::try_from(exponent).map_err(|_| overflow())?;

            return base
                .checked_pow(exponent)
                .map(Value::integer)
                .ok_or_else(overflow);
        }
    }

    Ok(Value::float(
        a.as_float()
            .unwrap_or_default()
            .powf(b.as_float().unwrap_or_default()),
    ))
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
    // Numbers compare across representations (`1 == 1.0`), as HOLA requires.
    if a.is_number() && b.is_number() {
        return Ok(Value::bool((a.as_float() == b.as_float()) != negate));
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
        let (Some(a), Some(b)) = (a.as_float(), b.as_float()) else {
            return Err(unsupported(op.name(), a.type_info(), b.type_info()));
        };

        let ordering = a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal);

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

    match name.as_str() {
        "int" | "integer" => {
            if let Some(value) = value.as_signed() {
                return Ok(Value::integer(value));
            }

            if let Some(value) = value.as_float() {
                return Ok(Value::integer(value as i64));
            }

            if let Some(text) = value.as_string() {
                if let Ok(value) = text.trim().parse::<i64>() {
                    return Ok(Value::integer(value));
                }
            }

            Err(VmError::new(VmErrorKind::ExpectedType {
                expected: "int",
                actual: value.type_info(),
            }))
        }
        "float" | "number" => value.as_float().map(Value::float).ok_or_else(|| {
            VmError::new(VmErrorKind::ExpectedType {
                expected: "float",
                actual: value.type_info(),
            })
        }),
        "string" | "str" => Ok(Value::string(display_string(&value))),
        "bool" | "boolean" => Ok(Value::bool(is_truthy(&value))),
        other => Err(VmError::new(VmErrorKind::ExpectedType {
            expected: "known type name",
            actual: TypeInfo::new(hola_core::Hash::type_hash([other]), "type name"),
        })),
    }
}

fn is_type(value: &Value, target: &Value) -> Result<bool, VmError> {
    if let Some(name) = target.as_string() {
        const NAMES: &[&str] = &[
            "null", "bool", "boolean", "int", "integer", "uint", "float", "number", "char",
            "string", "str", "list", "array", "tuple", "object", "range", "function", "iterator",
        ];

        let name = name.as_str();

        if !NAMES.contains(&name) {
            return Ok(false);
        }

        return Ok(match name {
            "null" => value.is_null(),
            "bool" | "boolean" => value.is_bool(),
            "int" | "integer" => value.is_integer(),
            "uint" => value.as_unsigned().is_some(),
            "float" => value.is_float(),
            "number" => value.is_number(),
            "char" => value.as_char().is_some(),
            "string" | "str" => value.is_string(),
            "list" | "array" => value.is_vec(),
            "tuple" => value.is_tuple(),
            "object" => value.is_object(),
            "range" => value.is_range(),
            "iterator" => value.is_iter(),
            "function" => value
                .as_any()
                .map(|object| object.is::<Function>())
                .unwrap_or(false),
            _ => false,
        });
    }

    Err(VmError::new(VmErrorKind::ExpectedType {
        expected: "type name",
        actual: target.type_info(),
    }))
}

/// Numeric negation.
pub(crate) fn neg(caller: &mut dyn ProtocolCaller, value: Value) -> Result<Value, VmError> {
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
pub(crate) fn display_string(value: &Value) -> String {
    if let Some(value) = value.as_string() {
        return value.as_str().to_owned();
    }

    if value.is_unit() {
        return std::string::String::new();
    }

    value.to_string()
}

/// Format a value with a spec such as `{}` or `{:.2}`.
pub(crate) fn format_value(value: &Value, spec: &str) -> Result<String, VmError> {
    let precision = spec
        .strip_prefix("{:.")
        .and_then(|rest| rest.strip_suffix('}'))
        .and_then(|digits| digits.parse::<usize>().ok());

    match precision {
        Some(precision) => match value.as_float() {
            Some(value) => Ok(format!("{value:.precision$}")),
            None => Err(VmError::new(VmErrorKind::ExpectedType {
                expected: "number",
                actual: value.type_info(),
            })),
        },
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
            Value::integer(3)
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
        assert!(matches!(
            arithmetic(
                &mut caller,
                InstArithmeticOp::Div,
                Value::integer(i64::MIN),
                Value::integer(-1)
            )
            .unwrap_err()
            .into_kind(),
            VmErrorKind::Overflow
        ));
    }

    #[test]
    fn mixed_numbers_are_floats() {
        let mut caller = NoVm;

        assert_eq!(
            arithmetic(
                &mut caller,
                InstArithmeticOp::Mul,
                Value::integer(2),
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
