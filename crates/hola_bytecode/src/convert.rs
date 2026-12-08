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
use crate::value::Value;

/// Whether a value is true in a condition (`docs/hola/expressions.md` §5.1).
pub fn is_truthy(value: &Value) -> bool {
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
        "float" | "number" => value
            .as_float()
            .map(Value::float)
            .ok_or(CastError::NotConvertible {
                expected: "float",
                actual: value.type_info(),
            }),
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
}
