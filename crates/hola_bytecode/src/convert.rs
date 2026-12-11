//! Conversions between values: truthiness, the textual form, and `as`.
//!
//! These are operations on a [`Value`], not on a machine: they take no
//! `HostCtx`, need no stack and cannot fail in a way a host has to intervene
//! in. They live here because both the VM (`as int`, `if` conditions) and the
//! builtin functions (`int(x)`, `str(x)`, `len(x)`) need them, and the builtin
//! functions are what a unit calls — `hola_vm` is downstream of this crate, so
//! the shared body has to be no further up than this.

use hola_core::Hash;

use crate::any_obj::TypeInfo;
use crate::value::bigint::BigIntValue;
use crate::value::decimal::DecimalValue;
use crate::value::{Object, Value};

/// Whether a value is true in a condition (`docs/hola/expressions.md` §5.1).
pub fn is_truthy(value: &Value) -> bool {
    match value {
        _ if value.is_empty() => false,
        _ if value.is_null() || value.is_unit() => false,
        _ if let Some(value) = value.as_bool() => value,
        _ if let Some(value) = value.as_signed() => value != 0,
        _ if let Some(value) = value.as_unsigned() => value != 0,
        _ if let Some(value) = value.as_float() => value != 0.0,
        _ if let Some(value) = value.as_bigint() => !value.is_zero(),
        _ if let Some(value) = value.as_decimal() => !value.is_zero(),
        _ if let Some(value) = value.as_string() => !value.is_empty(),
        _ if let Some(value) = value.as_vec() => !value.is_empty(),
        _ if let Some(value) = value.as_object() => !value.is_empty(),
        _ => true,
    }
}

/// The string a value shows as: `str(x)`, string concatenation, `Format`.
///
/// A string is itself (no quotes), a unit is empty, everything else uses its
/// `Display`, which bounds how deep it walks a value graph instead of
/// overflowing the stack.
pub fn display_string(value: &Value) -> String {
    if let Some(value) = value.as_string() {
        return value.as_str().to_owned();
    }

    if value.is_unit() {
        return std::string::String::new();
    }

    value.to_string()
}

/// The length of a sized value, in **characters** for a string
/// (`docs/hola/vm-migration.md` R8).
///
/// `None` means the value has no length at all, which the caller reports as a
/// type error rather than answering `0`.
pub fn length(value: &Value) -> Option<usize> {
    if let Some(string) = value.as_string() {
        return Some(string.len());
    }

    if let Some(vec) = value.as_vec() {
        return Some(vec.len());
    }

    if let Some(tuple) = value.as_tuple() {
        return Some(tuple.len());
    }

    if let Some(object) = value.as_object() {
        return Some(object.len());
    }

    if let Some(range) = value.as_range() {
        return range.len();
    }

    None
}

/// Every type name `is` and `as` accept.
///
/// One list, because three things ask the same question: the `is` operator
/// (does this value have that type?), the `as` operator and the builtin
/// conversions (what does that name convert to?), and the compiler (is that a
/// type name at all, or a typo?). Aliases are included so `is integer` and
/// `is int` cannot disagree.
pub const TYPE_NAMES: &[&str] = &[
    "null", "bool", "boolean", "int", "integer", "uint", "float", "bigint", "decimal", "number",
    "char", "string", "str", "list", "array", "tuple", "object", "range", "function", "iterator",
    "date", "datetime",
];

/// Whether `name` is a type name `is`/`as` accept.
pub fn is_type_name(name: &str) -> bool {
    TYPE_NAMES.contains(&name)
}

/// Whether a value is of the named type (`docs/hola/types.md`).
///
/// An unknown name is `false` rather than an error: the compiler rejects one
/// before a program runs, so a name reaching here is a host-provided string.
pub fn is_type(value: &Value, name: &str) -> bool {
    if !is_type_name(name) {
        return false;
    }

    match name {
        "null" => value.is_null(),
        "bool" | "boolean" => value.is_bool(),
        "int" | "integer" => value.is_integer(),
        "uint" => value.as_unsigned().is_some(),
        "float" => value.is_float(),
        "bigint" => value.is_bigint(),
        "decimal" => value.is_decimal(),
        "date" => value.is_date(),
        "datetime" => value.is_datetime(),
        "number" => value.is_number(),
        "char" => value.as_char().is_some(),
        "string" | "str" => value.is_string(),
        "list" | "array" => value.is_vec(),
        "tuple" => value.is_tuple(),
        "object" => value.is_object(),
        "range" => value.is_range(),
        "iterator" => value.is_iter(),
        // A function value is `hola_vm`'s type, which this crate cannot name;
        // `Vm` answers this one itself (`ops::is_type`).
        "function" => false,
        _ => false,
    }
}

/// A value which cannot be sliced.
#[derive(Debug, Clone, Copy)]
pub struct NotSliceable {
    /// The type which has no notion of a range of items.
    pub actual: TypeInfo,
}

/// `value[start:end]`, a slice (`docs/hola/expressions.md` §5.5).
///
/// Both bounds are optional, negative bounds count from the end, and a bound
/// outside the value clamps rather than failing — `[0:999]` is the whole thing.
/// A string slices by **characters**, so `"héllo"[1:3]` is two characters and
/// not three bytes.
///
/// `null` slices to `null`: a missing value propagates instead of failing
/// (§5.2), which is what makes `{{ user.tags[0:2] }}` safe on an object without
/// `tags`.
pub fn slice(value: &Value, start: Option<i64>, end: Option<i64>) -> Result<Value, NotSliceable> {
    if value.is_null() {
        return Ok(Value::null());
    }

    let not_sliceable = NotSliceable {
        actual: value.type_info(),
    };

    if let Some(string) = value.as_string() {
        let chars = string.as_str().chars().collect::<std::vec::Vec<_>>();
        let (from, to) = bounds(chars.len(), start, end);

        return Ok(Value::string(
            chars[from..to].iter().collect::<std::string::String>(),
        ));
    }

    if let Some(values) = value.as_vec() {
        let (from, to) = bounds(values.len(), start, end);

        return Ok(Value::vec(values.as_slice()[from..to].to_vec()));
    }

    if let Some(values) = value.as_tuple() {
        let (from, to) = bounds(values.len(), start, end);

        return Ok(Value::tuple(values.as_slice()[from..to].to_vec()));
    }

    Err(not_sliceable)
}

/// Resolve the two bounds of a slice against a length.
///
/// `start` defaults to the beginning, `end` to the length, negatives count from
/// the end, anything outside clamps, and a reversed pair is empty.
fn bounds(len: usize, start: Option<i64>, end: Option<i64>) -> (usize, usize) {
    let len = i64::try_from(len).unwrap_or(i64::MAX);
    let resolve = |bound: i64| {
        let bound = if bound < 0 { len + bound } else { bound };
        bound.clamp(0, len)
    };

    let from = start.map(resolve).unwrap_or(0);
    let to = end.map(resolve).unwrap_or(len);

    let from = usize::try_from(from).unwrap_or(0);
    let to = usize::try_from(to).unwrap_or(0);

    if from > to {
        (to, to)
    } else {
        (from, to)
    }
}

/// Compare two numeric values, keeping exact representations exact.
///
/// `int`, `bigint` and `decimal` are compared through a common decimal; a pair
/// which involves `float` is compared as `f64` (which is what IEEE 754 means).
/// `None` means "not comparable", which is how `NaN` behaves.
pub fn numeric_cmp(a: &Value, b: &Value) -> Option<std::cmp::Ordering> {
    if !(a.is_number() && b.is_number()) {
        return None;
    }

    if a.is_float() || b.is_float() {
        return numeric_to_f64(a)?.partial_cmp(&numeric_to_f64(b)?);
    }

    Some(exact_decimal(a)?.compare(&exact_decimal(b)?))
}

/// Equality for numbers across representations (`1 == 1.0`, `1 == 1n`).
pub fn numeric_eq(a: &Value, b: &Value) -> bool {
    numeric_cmp(a, b) == Some(std::cmp::Ordering::Equal)
}

/// The `f64` a numeric value means, when the request explicitly asks for one.
pub fn numeric_to_f64(value: &Value) -> Option<f64> {
    if let Some(value) = value.as_float() {
        return Some(value);
    }

    if let Some(value) = value.as_signed() {
        return Some(value as f64);
    }

    if let Some(value) = value.as_unsigned() {
        return Some(value as f64);
    }

    if let Some(value) = value.as_bigint() {
        return value.to_f64();
    }

    value.as_decimal()?.to_f64()
}

/// The exact decimal a numeric value means, when it has one.
pub fn exact_decimal(value: &Value) -> Option<DecimalValue> {
    if let Some(value) = value.as_decimal() {
        return Some(value.clone());
    }

    if let Some(value) = value.as_bigint() {
        return Some(DecimalValue::new(value.as_inner().clone(), 0));
    }

    if let Some(value) = value.as_signed() {
        return Some(DecimalValue::from_i64(value));
    }

    value
        .as_unsigned()
        .map(|value| DecimalValue::new(num_bigint::BigInt::from(value), 0))
}

/// Whether a numeric value is zero. Non-numbers are not zero.
pub fn numeric_is_zero(value: &Value) -> bool {
    if let Some(value) = value.as_bigint() {
        return value.is_zero();
    }

    if let Some(value) = value.as_decimal() {
        return value.is_zero();
    }

    value.as_float().map(|value| value == 0.0).unwrap_or(false)
}

/// A failed conversion.
#[derive(Debug, Clone, Copy)]
pub enum CastError {
    /// The target name is not a type this machine knows.
    UnknownTarget(Hash),
    /// The value cannot become the requested type.
    NotConvertible {
        expected: &'static str,
        actual: TypeInfo,
    },
}

/// Convert a value to `target`, which is the name used by `as` and by
/// `int(x)` / `float(x)` / `str(x)` / `bool(x)`.
pub fn cast(value: &Value, target: &str) -> Result<Value, CastError> {
    match target {
        "int" | "integer" => {
            if let Some(value) = value.as_signed() {
                return Ok(Value::integer(value));
            }

            if let Some(value) = value.as_float() {
                return Ok(Value::integer(value as i64));
            }

            if let Some(value) = value.as_bigint() {
                if let Some(value) = value.to_i64() {
                    return Ok(Value::integer(value));
                }
            }

            if let Some(value) = value.as_decimal() {
                if let Some(value) = value.to_i64() {
                    return Ok(Value::integer(value));
                }
            }

            if let Some(text) = value.as_string() {
                if let Ok(value) = text.trim().parse::<i64>() {
                    return Ok(Value::integer(value));
                }
            }

            Err(CastError::NotConvertible {
                expected: "int",
                actual: value.type_info(),
            })
        }
        "bigint" => {
            if let Some(value) = value.as_bigint() {
                return Ok(Value::from_bigint(value.clone()));
            }

            if let Some(value) = value.as_signed() {
                return Ok(Value::from_bigint(BigIntValue::from_i64(value)));
            }

            if let Some(value) = value.as_unsigned() {
                return Ok(Value::from_bigint(BigIntValue::from_u64(value)));
            }

            if let Some(text) = value.as_string() {
                if let Some(value) = BigIntValue::parse(text.trim()) {
                    return Ok(Value::from_bigint(value));
                }
            }

            Err(CastError::NotConvertible {
                expected: "bigint",
                actual: value.type_info(),
            })
        }
        "decimal" => {
            if let Some(value) = value.as_decimal() {
                return Ok(Value::from_decimal(value.clone()));
            }

            if let Some(value) = value.as_bigint() {
                return Ok(Value::from_decimal(DecimalValue::new(
                    value.as_inner().clone(),
                    0,
                )));
            }

            if let Some(value) = value.as_signed() {
                return Ok(Value::from_decimal(DecimalValue::from_i64(value)));
            }

            if let Some(value) = value.as_unsigned() {
                return Ok(Value::from_decimal(DecimalValue::new(
                    num_bigint::BigInt::from(value),
                    0,
                )));
            }

            if let Some(value) = value.as_float() {
                if let Some(value) = DecimalValue::from_f64(value) {
                    return Ok(Value::from_decimal(value));
                }
            }

            if let Some(text) = value.as_string() {
                if let Some(value) = DecimalValue::parse(text.trim()) {
                    return Ok(Value::from_decimal(value));
                }
            }

            Err(CastError::NotConvertible {
                expected: "decimal",
                actual: value.type_info(),
            })
        }
        // `number` is deliberately absent: it is the *predicate* "is numeric",
        // and a conversion has to pick between int and float.
        "float" => {
            if let Some(value) = value.as_float() {
                return Ok(Value::float(value));
            }

            if let Some(value) = value.as_bigint() {
                if let Some(value) = value.to_f64() {
                    return Ok(Value::float(value));
                }
            }

            if let Some(value) = value.as_decimal() {
                if let Some(value) = value.to_f64() {
                    return Ok(Value::float(value));
                }
            }

            // A numeric string is not accepted: `"1" as float` is a conversion
            // from text, which `as decimal`/`as int` own; the float branch is
            // explicitly for numeric values (§9.2 decision 1).
            Err(CastError::NotConvertible {
                expected: "float",
                actual: value.type_info(),
            })
        }
        "date" => {
            if value.is_date() {
                return Ok(value.clone());
            }
            if let Some(text) = value.as_string() {
                if let Some(date) = crate::value::date::DateValue::parse(text.as_str()) {
                    return Ok(Value::date_value(date));
                }
            }
            Err(CastError::NotConvertible {
                expected: "date",
                actual: value.type_info(),
            })
        }
        "datetime" => {
            if value.is_datetime() {
                return Ok(value.clone());
            }
            if let Some(text) = value.as_string() {
                if let Some(instant) = crate::value::date::DateTimeValue::parse(text.as_str()) {
                    return Ok(Value::datetime_value(instant));
                }
            }
            Err(CastError::NotConvertible {
                expected: "datetime",
                actual: value.type_info(),
            })
        }
        "string" | "str" => Ok(Value::string(display_string(value))),
        "bool" | "boolean" => Ok(Value::bool(is_truthy(value))),
        other => Err(CastError::UnknownTarget(Hash::type_hash([other]))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn length_counts_characters() {
        assert_eq!(length(&Value::string("héllo")), Some(5));
        assert_eq!(length(&Value::vec(vec![Value::integer(1)])), Some(1));
        assert_eq!(length(&Value::null()), None);
    }

    #[test]
    fn slices_count_characters_and_clamp() {
        let string = Value::string("héllo");

        assert_eq!(slice(&string, None, Some(2)).unwrap(), Value::string("hé"));
        assert_eq!(
            slice(&string, Some(1), Some(3)).unwrap(),
            Value::string("él")
        );
        assert_eq!(slice(&string, Some(2), None).unwrap(), Value::string("llo"));
        assert_eq!(slice(&string, Some(-2), None).unwrap(), Value::string("lo"));
        // Out of range clamps, and a reversed pair is empty rather than an
        // error.
        assert_eq!(
            slice(&string, Some(0), Some(99)).unwrap(),
            Value::string("héllo")
        );
        assert_eq!(slice(&string, Some(3), Some(1)).unwrap(), Value::string(""));
        // A missing value propagates.
        assert_eq!(slice(&Value::null(), None, Some(2)).unwrap(), Value::null());

        let list = Value::vec(vec![
            Value::integer(1),
            Value::integer(2),
            Value::integer(3),
        ]);
        assert_eq!(
            slice(&list, Some(1), None).unwrap(),
            Value::vec(vec![Value::integer(2), Value::integer(3)])
        );
        assert!(slice(&Value::integer(1), None, None).is_err());
    }

    #[test]
    fn casts_by_name() {
        assert_eq!(cast(&Value::float(2.9), "int").unwrap(), Value::integer(2));
        assert_eq!(
            cast(&Value::string(" 42 "), "int").unwrap(),
            Value::integer(42)
        );
        assert_eq!(
            cast(&Value::integer(2), "float").unwrap(),
            Value::float(2.0)
        );
        assert_eq!(
            cast(&Value::null(), "string").unwrap(),
            Value::string("null")
        );
        assert_eq!(
            cast(&Value::integer(0), "bool").unwrap(),
            Value::bool(false)
        );
        assert!(matches!(
            cast(&Value::string("nope"), "int"),
            Err(CastError::NotConvertible {
                expected: "int",
                ..
            })
        ));
        assert!(matches!(
            cast(&Value::integer(1), "wat"),
            Err(CastError::UnknownTarget(_))
        ));
    }

    #[test]
    fn dates_and_datetimes_cast_and_stay_distinct() {
        let date = cast(&Value::string("2024-05-06"), "date").unwrap();
        assert!(date.is_date());
        assert_eq!(date.to_string(), "2024-05-06");
        assert!(cast(&Value::string("2024-13-06"), "date").is_err());

        let instant = cast(&Value::string("2024-05-06T07:08:09Z"), "datetime").unwrap();
        assert!(instant.is_datetime());
        assert_eq!(instant.to_string(), "2024-05-06T07:08:09Z");
        assert!(!instant.is_date());
        assert_eq!(cast(&date, "string").unwrap(), Value::string("2024-05-06"));
    }

    #[test]
    fn numbers_compare_across_representations() {
        let int = Value::integer(1);
        let big = Value::bigint("1");
        let decimal = Value::decimal("1.00");
        let float = Value::float(1.0);

        for left in [&int, &big, &decimal] {
            for right in [&int, &big, &decimal] {
                assert!(numeric_eq(left, right), "{left} == {right}");
            }
            assert!(numeric_eq(left, &float), "{left} == 1.0");
        }

        assert!(numeric_eq(&Value::integer(1), &Value::float(1.0)));
        assert!(!numeric_eq(&Value::integer(1), &Value::float(1.5)));
        assert!(!numeric_eq(
            &Value::float(f64::NAN),
            &Value::float(f64::NAN)
        ));
    }

    #[test]
    fn bigint_and_decimal_cast_without_losing_precision() {
        let big = cast(&Value::integer(5), "bigint").unwrap();
        assert!(big.is_bigint());
        assert_eq!(big.to_string(), "5");

        let decimal = cast(&big, "decimal").unwrap();
        assert!(decimal.is_decimal());
        assert_eq!(decimal.to_string(), "5");

        assert_eq!(
            cast(&Value::decimal("12.75"), "int").unwrap(),
            Value::integer(12)
        );
        assert!(matches!(
            cast(&Value::bigint("99999999999999999999"), "int"),
            Err(CastError::NotConvertible {
                expected: "int",
                ..
            })
        ));
        // `as float` is explicit; `"1" as float` is still not accepted.
        assert!(cast(&Value::bigint("1"), "float").unwrap().is_float());
        assert!(matches!(
            cast(&Value::string("1"), "float"),
            Err(CastError::NotConvertible {
                expected: "float",
                ..
            })
        ));
    }
}

/// Merge `update` into `target` (`docs/hola/data-objects.md` §3.2).
///
/// Objects merge recursively; every other value replaces the old one. The
/// result is a new value, so a caller never sees a half-written object.
pub fn patch(target: &Value, update: &Value) -> Value {
    let Some(update) = update.as_object() else {
        return update.clone();
    };

    let mut result = Object::new();

    if let Some(target) = target.as_object() {
        for (key, value) in target.iter() {
            result.insert(key.to_string(), value.clone());
        }
    }

    for (key, value) in update.iter() {
        let merged = match result.get(key) {
            Some(old) => patch(old, value),
            None => value.clone(),
        };

        result.insert(key.to_string(), merged);
    }

    Value::object(result)
}

/// Remove the dotted `paths` from an object (`docs/hola/data-objects.md` §3.2).
pub fn unset(target: &Value, paths: &[String]) -> Value {
    let Some(object) = target.as_object() else {
        return target.clone();
    };

    let mut result = Object::new();

    for (key, value) in object.iter() {
        result.insert(key.to_string(), value.clone());
    }

    for path in paths {
        remove_path(&mut result, path);
    }

    Value::object(result)
}

fn remove_path(object: &mut Object, path: &str) {
    let (head, tail) = match path.split_once('.') {
        Some((head, tail)) => (head, Some(tail)),
        None => (path, None),
    };

    match tail {
        None => {
            object.remove(head);
        }
        Some(tail) => {
            let Some(value) = object.get(head).cloned() else {
                return;
            };

            let nested = unset(&value, &[tail.to_owned()]);
            object.insert(head, nested);
        }
    }
}

#[cfg(test)]
mod patch_tests {
    use super::*;
    use crate::value::Object;

    fn object(fields: &[(&str, Value)]) -> Value {
        let mut object = Object::new();
        for (key, value) in fields {
            object.insert(*key, value.clone());
        }
        Value::object(object)
    }

    #[test]
    fn patch_merges_objects_and_replaces_scalars() {
        let target = object(&[
            ("a", Value::integer(1)),
            ("nested", object(&[("x", Value::integer(1))])),
        ]);
        let update = object(&[
            ("nested", object(&[("y", Value::integer(2))])),
            ("b", Value::integer(2)),
        ]);

        let result = patch(&target, &update);
        let result = result.as_object().unwrap();
        assert_eq!(result.get("a"), Some(&Value::integer(1)));
        assert_eq!(result.get("b"), Some(&Value::integer(2)));

        let nested = result.get("nested").unwrap().as_object().unwrap();
        assert_eq!(nested.get("x"), Some(&Value::integer(1)));
        assert_eq!(nested.get("y"), Some(&Value::integer(2)));
    }

    #[test]
    fn unset_removes_dotted_paths() {
        let target = object(&[
            ("a", Value::integer(1)),
            (
                "nested",
                object(&[("x", Value::integer(1)), ("y", Value::integer(2))]),
            ),
        ]);

        let result = unset(&target, &["nested.x".to_owned(), "a".to_owned()]);
        let result = result.as_object().unwrap();
        assert!(result.get("a").is_none());

        let nested = result.get("nested").unwrap().as_object().unwrap();
        assert!(nested.get("x").is_none());
        assert_eq!(nested.get("y"), Some(&Value::integer(2)));
    }
}
