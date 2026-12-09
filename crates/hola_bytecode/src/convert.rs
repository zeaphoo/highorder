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

/// Every type name `is` and `as` accept.
///
/// One list, because three things ask the same question: the `is` operator
/// (does this value have that type?), the `as` operator and the builtin
/// conversions (what does that name convert to?), and the compiler (is that a
/// type name at all, or a typo?). Aliases are included so `is integer` and
/// `is int` cannot disagree.
pub const TYPE_NAMES: &[&str] = &[
    "null", "bool", "boolean", "int", "integer", "uint", "float", "number", "char", "string",
    "str", "list", "array", "tuple", "object", "range", "function", "iterator",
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
        // `number` is deliberately absent: it is the *predicate* "is numeric",
        // and a conversion has to pick between int and float.
        "float" => value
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
}
