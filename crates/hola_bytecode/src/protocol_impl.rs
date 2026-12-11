//! Built-in protocol implementations.
//!
//! Mirrors the implementations rune registers for its own types (`String`,
//! `Vec`, `Object`, `Range`, …): the operation lives behind the protocol hash,
//! not inside the VM, so a host type and a built-in type answer to the same
//! protocol lookup.
//!
//! This module is the *fallback*: the VM asks the [`RuntimeContext`] first, so a
//! host can override or extend any protocol for its own (or even a built-in)
//! type. See `hola_vm::protocol_caller`.
//!
//! [`RuntimeContext`]: crate::handler::RuntimeContext

use hola_core::Protocol;

use crate::error::{VmError, VmErrorKind};
use crate::value::{Iter, Value};

/// Dispatch a protocol to a built-in implementation.
///
/// `Ok(None)` means "no built-in implementation", which lets the caller report
/// an unsupported operation with the types involved.
pub fn call_builtin(
    protocol: &'static Protocol,
    target: &Value,
    args: &[Value],
) -> Result<Option<Value>, VmError> {
    if protocol == &Protocol::INTO_ITER {
        return Ok(into_iter(target));
    }

    if protocol == &Protocol::NEXT {
        return Ok(next(target));
    }

    if protocol == &Protocol::LEN {
        return Ok(len(target));
    }

    if protocol == &Protocol::ADD {
        return Ok(add(target, args.get(0)));
    }

    if protocol == &Protocol::EQ || protocol == &Protocol::PARTIAL_EQ {
        let Some(other) = args.first() else {
            return Ok(None);
        };

        // `try_equal` reports a graph nested past the depth bound instead of
        // overflowing the stack; a host handler for the protocol is consulted
        // before this builtin, so a type with its own equality never gets here.
        return Ok(Some(Value::bool(target.try_equal(other)?)));
    }

    if protocol == &Protocol::LT
        || protocol == &Protocol::LE
        || protocol == &Protocol::GT
        || protocol == &Protocol::GE
    {
        return Ok(compare(protocol, target, args.first()));
    }

    if protocol == &Protocol::INDEX_GET {
        return Ok(index_get(target, args.first()));
    }

    if protocol == &Protocol::INDEX_SET {
        return match index_set(target, args) {
            Some(result) => result.map(Some),
            None => Ok(None),
        };
    }

    Ok(None)
}

/// `value.add(other)` for strings and lists.
fn add(target: &Value, other: std::option::Option<&Value>) -> std::option::Option<Value> {
    let other = other?;

    if let (Some(a), Some(b)) = (target.as_string(), other.as_string()) {
        return Some(Value::string(format!("{}{}", &*a, &*b)));
    }

    if let (Some(a), Some(b)) = (target.as_vec(), other.as_vec()) {
        let mut values = a.as_slice().to_vec();
        values.extend(b.iter().cloned());
        return Some(Value::vec(values));
    }

    std::option::Option::None
}

/// `value < other` and friends for strings.
fn compare(
    protocol: &'static Protocol,
    target: &Value,
    other: std::option::Option<&Value>,
) -> std::option::Option<Value> {
    use crate::value::date::{DateTimeValue, DateValue};

    let other = other?;

    let ordering = if let (Some(a), Some(b)) = (target.as_date(), other.as_date()) {
        a.cmp(&b)
    } else if let (Some(a), Some(b)) = (target.as_datetime(), other.as_datetime()) {
        a.cmp(&b)
    } else if let (Some(a), Some(b)) = (target.as_string(), other.as_string()) {
        a.as_str().cmp(b.as_str())
    } else {
        // A mixed date/datetime (or date/string) comparison is not ordered.
        let _ = (
            DateValue::parse("2000-01-01"),
            DateTimeValue::parse("2000-01-01T00:00:00Z"),
        );
        return std::option::Option::None;
    };

    let result = if protocol == &Protocol::LT {
        ordering.is_lt()
    } else if protocol == &Protocol::LE {
        ordering.is_le()
    } else if protocol == &Protocol::GT {
        ordering.is_gt()
    } else {
        ordering.is_ge()
    };

    Some(Value::bool(result))
}

/// `value.len()`.
fn len(target: &Value) -> std::option::Option<Value> {
    if let Some(string) = target.as_string() {
        return Some(Value::integer(string.len() as i64));
    }

    if let Some(vec) = target.as_vec() {
        return Some(Value::integer(vec.len() as i64));
    }

    if let Some(tuple) = target.as_tuple() {
        return Some(Value::integer(tuple.len() as i64));
    }

    if let Some(object) = target.as_object() {
        return Some(Value::integer(object.len() as i64));
    }

    if let Some(range) = target.as_range() {
        return range.len().map(|len| Value::integer(len as i64));
    }

    std::option::Option::None
}

/// `value[index]`.
///
/// A missing index yields `null`, because HOLA propagates missing values as
/// `null` (`docs/hola/expressions.md` §5.5) rather than failing.
fn index_get(target: &Value, index: std::option::Option<&Value>) -> std::option::Option<Value> {
    let index = index?;

    if let Some(index) = index.as_signed() {
        if let Some(vec) = target.as_vec() {
            return Some(element(&vec, index));
        }

        if let Some(tuple) = target.as_tuple() {
            return Some(element(&tuple, index));
        }

        if let Some(string) = target.as_string() {
            let chars = string.as_str().chars().collect::<Vec<_>>();
            let index = normalise(index, chars.len() as i64);

            return Some(match index {
                Some(index) => chars
                    .get(index)
                    .map(|c| Value::string(c.to_string()))
                    .unwrap_or_else(Value::null),
                None => Value::null(),
            });
        }

        return std::option::Option::None;
    }

    if let Some(key) = index.as_string() {
        let object = target.as_object()?;

        return Some(
            object
                .get(key.as_str())
                .cloned()
                .unwrap_or_else(Value::null),
        );
    }

    std::option::Option::None
}

/// `value[index] = input`.
fn index_set(target: &Value, args: &[Value]) -> std::option::Option<Result<Value, VmError>> {
    let index = args.first()?;
    let input = args.get(1)?;

    if let Some(index) = index.as_signed() {
        let mut vec = target.as_vec_mut()?;
        let len = vec.len() as i64;

        let Some(index) = normalise(index, len) else {
            return Some(Err(VmError::new(VmErrorKind::IndexOutOfBounds {
                index,
                len: vec.len(),
            })));
        };

        let Some(slot) = vec.get_mut(index) else {
            return Some(Err(VmError::new(VmErrorKind::IndexOutOfBounds {
                index: index as i64,
                len: vec.len(),
            })));
        };

        *slot = input.clone();
        return Some(Ok(Value::unit()));
    }

    if let Some(key) = index.as_string() {
        let mut object = target.as_object_mut()?;
        object.insert(key.as_str(), input.clone());
        return Some(Ok(Value::unit()));
    }

    std::option::Option::None
}

/// `value.into_iter()`.
fn into_iter(target: &Value) -> std::option::Option<Value> {
    if target.is_vec() || target.is_tuple() || target.is_string() || target.is_range() {
        return Some(Value::iter(target.clone()));
    }

    std::option::Option::None
}

/// `iterator.next()`.
fn next(target: &Value) -> std::option::Option<Value> {
    let mut iter = target.as_iter_mut()?;
    Some(Value::option(iter.next()))
}

/// Normalise a possibly negative index against `len`.
fn normalise(index: i64, len: i64) -> std::option::Option<usize> {
    let index = if index < 0 {
        len.checked_add(index)?
    } else {
        index
    };

    if index < 0 || index >= len {
        return std::option::Option::None;
    }

    usize::try_from(index).ok()
}

fn element(values: &[Value], index: i64) -> Value {
    normalise(index, values.len() as i64)
        .and_then(|index| values.get(index).cloned())
        .unwrap_or_else(Value::null)
}

/// The iterator behind `Iter`, used by tests and diagnostics.
pub fn iterate(source: Value) -> Iter {
    Iter::new(source)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(values: &[i64]) -> Value {
        Value::vec(values.iter().copied().map(Value::integer).collect())
    }

    #[test]
    fn strings_add_compare_and_index() {
        let a = Value::string("a");
        let b = Value::string("b");

        assert_eq!(
            call_builtin(&Protocol::ADD, &a, &[b.clone()]).unwrap(),
            Some(Value::string("ab"))
        );
        assert_eq!(
            call_builtin(&Protocol::LT, &a, &[b]).unwrap(),
            Some(Value::bool(true))
        );
        assert_eq!(
            call_builtin(
                &Protocol::INDEX_GET,
                &Value::string("abc"),
                &[Value::integer(-1)]
            )
            .unwrap(),
            Some(Value::string("c"))
        );
        assert_eq!(
            call_builtin(&Protocol::LEN, &Value::string("héllo"), &[]).unwrap(),
            Some(Value::integer(5))
        );
    }

    #[test]
    fn lists_index_and_assign() {
        let value = list(&[1, 2]);

        assert_eq!(
            call_builtin(&Protocol::INDEX_GET, &value, &[Value::integer(1)]).unwrap(),
            Some(Value::integer(2))
        );
        assert_eq!(
            call_builtin(&Protocol::INDEX_GET, &value, &[Value::integer(9)]).unwrap(),
            Some(Value::null())
        );

        call_builtin(
            &Protocol::INDEX_SET,
            &value,
            &[Value::integer(0), Value::integer(7)],
        )
        .unwrap()
        .unwrap();

        assert_eq!(value.as_vec().unwrap().get(0), Some(&Value::integer(7)));
    }

    #[test]
    fn objects_are_indexed_by_key() {
        let mut object = crate::value::Object::new();
        object.insert("a", Value::integer(1));
        let value = Value::object(object);

        assert_eq!(
            call_builtin(&Protocol::INDEX_GET, &value, &[Value::string("a")]).unwrap(),
            Some(Value::integer(1))
        );
        assert_eq!(
            call_builtin(&Protocol::INDEX_GET, &value, &[Value::string("b")]).unwrap(),
            Some(Value::null())
        );
    }

    #[test]
    fn iteration_goes_through_into_iter_and_next() {
        let iter = call_builtin(&Protocol::INTO_ITER, &list(&[1, 2]), &[])
            .unwrap()
            .unwrap();

        assert!(iter.is_iter());

        let first = call_builtin(&Protocol::NEXT, &iter, &[]).unwrap().unwrap();
        let first = first.as_opt().unwrap();
        assert_eq!(first.as_ref(), Some(&Value::integer(1)));

        let second = call_builtin(&Protocol::NEXT, &iter, &[]).unwrap().unwrap();
        assert!(second.as_opt().unwrap().is_some());

        let third = call_builtin(&Protocol::NEXT, &iter, &[]).unwrap().unwrap();
        assert!(third.as_opt().unwrap().is_none());
    }

    #[test]
    fn unsupported_protocols_report_none() {
        assert_eq!(
            call_builtin(&Protocol::ADD, &Value::integer(1), &[Value::integer(2)]).unwrap(),
            None
        );
        assert_eq!(
            call_builtin(&Protocol::GET, &Value::null(), &[]).unwrap(),
            None
        );
    }
}
