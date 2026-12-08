//! The pure functions a program may call: `len`, `str`, `int`, `float`,
//! `bool`, `abs`, `is_empty`, `join`, `clamp`, `round_to`, `coalesce`.
//!
//! # Why they live here
//!
//! A pure function is a function of its arguments only: no console, no clock,
//! no network, no state. The compiler emits an ordinary `Call` for it, keyed
//! by the hash of its dotted name, exactly like a command — so the VM does not
//! know these names either. What differs from a system command is only that
//! they need no `HostCtx` capability, which is why they can be installed by
//! default: `App::new` installs them into every context, so a program may use
//! `len(...)` without any host opting in.
//!
//! A function with side effects (a console, a clock, a network) is *not* here;
//! it belongs to `hola_system` / `hola_http`, which the host installs.
//!
//! # Spellings
//!
//! `docs/hola/builtin-objects.md` lists both `len(items)` (the old, bare form)
//! and `fn.len(value)` (the namespaced form). Both are registered, pointing at
//! the same body: the name is a hash, so a second spelling costs one map entry
//! and no dispatch branch.
//!
//! # Not yet
//!
//! `builtin-objects.md` lists more. Everything that reads the world is a
//! capability and goes to `hola_system`, not here: `fn.now`/`fn.today` read a
//! clock, `fn.random` needs a source of randomness, `fn.format_datetime` needs
//! a timezone. None of those is implemented.

use crate::error::{VmError, VmErrorKind};
use crate::handler::{Arity, FunctionHandler, RuntimeContext};
use crate::value::Value;

use crate::convert::{cast, is_truthy, length, CastError};

/// The body of a builtin, called with exactly its arity of arguments.
type Body = fn(&[Value]) -> Result<Value, VmError>;

/// One builtin and the names it answers to.
struct Builtin {
    /// Dotted names, e.g. `&["len", "fn.len"]`. Each is hashed into a path.
    names: &'static [&'static str],
    arity: Arity,
    body: Body,
}

const BUILTINS: &[Builtin] = &[
    Builtin {
        names: &["len", "fn.len"],
        arity: Arity::Exact(1),
        body: len,
    },
    Builtin {
        names: &["str", "fn.str"],
        arity: Arity::Exact(1),
        body: str_,
    },
    Builtin {
        names: &["int", "fn.int"],
        arity: Arity::Exact(1),
        body: int,
    },
    Builtin {
        names: &["float", "fn.float"],
        arity: Arity::Exact(1),
        body: float,
    },
    Builtin {
        names: &["bool", "fn.bool"],
        arity: Arity::Exact(1),
        body: bool_,
    },
    Builtin {
        names: &["abs", "fn.abs"],
        arity: Arity::Exact(1),
        body: abs,
    },
    Builtin {
        names: &["is_empty", "fn.is_empty"],
        arity: Arity::Exact(1),
        body: is_empty,
    },
    Builtin {
        names: &["join", "fn.join"],
        arity: Arity::Exact(2),
        body: join,
    },
    Builtin {
        names: &["clamp", "fn.clamp"],
        arity: Arity::Exact(3),
        body: clamp,
    },
    Builtin {
        names: &["round_to", "fn.round_to"],
        arity: Arity::Exact(2),
        body: round_to,
    },
    Builtin {
        // `fn.coalesce(...)`: the first argument which is not `null`.
        names: &["coalesce", "fn.coalesce"],
        arity: Arity::at_least(1),
        body: coalesce,
    },
];

/// Install the builtin functions into a context.
///
/// Existing handlers are replaced, so a host which wants to shadow `len` may
/// install its own afterwards.
pub fn install(context: &mut RuntimeContext) {
    for builtin in BUILTINS {
        for name in builtin.names {
            let path = name.split('.').collect::<Vec<_>>();
            let arity = builtin.arity;
            let body = builtin.body;

            context.function(
                path,
                FunctionHandler::with_shared(name, arity, move |stack, addr, args, out, _host| {
                    let value = body(stack.slice_at(addr, args)?)?;
                    stack.store(out, value)?;
                    Ok(())
                }),
            );
        }
    }
}

/// The names a program may call, as the compiler and the docs list them.
pub fn names() -> impl Iterator<Item = &'static str> {
    BUILTINS
        .iter()
        .flat_map(|builtin| builtin.names.iter().copied())
}

/// The first argument, for the many builtins which take exactly one.
///
/// The handler already rejected a call with the wrong count, so this is only a
/// way to say "one" without indexing a slice that could be empty.
fn argument(args: &[Value]) -> &Value {
    &args[0]
}

fn sized(value: &Value) -> Result<usize, VmError> {
    length(value).ok_or_else(|| {
        VmError::new(VmErrorKind::ExpectedType {
            expected: "string, list, tuple, object or range",
            actual: value.type_info(),
        })
    })
}

fn convert(value: &Value, target: &'static str) -> Result<Value, VmError> {
    cast(value, target).map_err(|error| match error {
        CastError::UnknownTarget(hash) => VmError::new(VmErrorKind::ExpectedType {
            expected: "known type name",
            actual: crate::any_obj::TypeInfo::new(hash, "type name"),
        }),
        CastError::NotConvertible { expected, actual } => {
            VmError::new(VmErrorKind::ExpectedType { expected, actual })
        }
    })
}

/// `len(value)`: characters for a string, items for a container.
///
/// A missing value has no length and propagates as `null`
/// (`docs/hola/expressions.md` §5.2), so `len(user.tags)` on an object without
/// `tags` is `null` rather than an error.
fn len(args: &[Value]) -> Result<Value, VmError> {
    let value = argument(args);

    if value.is_null() {
        return Ok(Value::null());
    }

    Ok(Value::integer(sized(value)? as i64))
}

fn str_(args: &[Value]) -> Result<Value, VmError> {
    convert(argument(args), "string")
}

fn int(args: &[Value]) -> Result<Value, VmError> {
    convert(argument(args), "int")
}

fn float(args: &[Value]) -> Result<Value, VmError> {
    convert(argument(args), "float")
}

fn bool_(args: &[Value]) -> Result<Value, VmError> {
    convert(argument(args), "bool")
}

fn abs(args: &[Value]) -> Result<Value, VmError> {
    let value = argument(args);

    if let Some(value) = value.as_signed() {
        return match value.checked_abs() {
            Some(value) => Ok(Value::integer(value)),
            None => Err(VmError::new(VmErrorKind::Overflow)),
        };
    }

    if let Some(value) = value.as_float() {
        return Ok(Value::float(value.abs()));
    }

    Err(VmError::new(VmErrorKind::ExpectedType {
        expected: "number",
        actual: value.type_info(),
    }))
}

/// `is_empty(value)`: the same set of values a condition calls false, minus the
/// ones which are not containers at all.
fn is_empty(args: &[Value]) -> Result<Value, VmError> {
    let value = argument(args);

    if value.is_null() {
        return Ok(Value::bool(true));
    }

    Ok(Value::bool(sized(value)? == 0 && !is_truthy(value)))
}

/// `join(list, separator)`: the string forms of the items, joined.
fn join(args: &[Value]) -> Result<Value, VmError> {
    let (list, separator) = (&args[0], &args[1]);

    let Some(separator) = separator.as_string() else {
        return Err(VmError::new(VmErrorKind::ExpectedType {
            expected: "string",
            actual: separator.type_info(),
        }));
    };

    if list.is_null() {
        return Ok(Value::null());
    }

    let mut joined = String::new();

    if let Some(values) = list.as_vec() {
        for (index, value) in values.iter().enumerate() {
            if index > 0 {
                joined.push_str(separator.as_str());
            }

            joined.push_str(&crate::convert::display_string(value));
        }

        return Ok(Value::string(joined));
    }

    if let Some(values) = list.as_tuple() {
        for (index, value) in values.iter().enumerate() {
            if index > 0 {
                joined.push_str(separator.as_str());
            }

            joined.push_str(&crate::convert::display_string(value));
        }

        return Ok(Value::string(joined));
    }

    Err(VmError::new(VmErrorKind::ExpectedType {
        expected: "list or tuple",
        actual: list.type_info(),
    }))
}

/// `clamp(value, min, max)`: `min` if below, `max` if above, else the value.
fn clamp(args: &[Value]) -> Result<Value, VmError> {
    let value = number(&args[0])?;
    let min = number(&args[1])?;
    let max = number(&args[2])?;

    if min > max {
        return Err(VmError::new(VmErrorKind::Host {
            message: format!("clamp(min, max) with min {min} above max {max}"),
        }));
    }

    Ok(number_value(value.clamp(min, max)))
}

/// `round_to(value, decimals)`: rounded to that many decimals.
fn round_to(args: &[Value]) -> Result<Value, VmError> {
    let value = number(&args[0])?;

    let Some(decimals) = args[1].as_signed() else {
        return Err(VmError::new(VmErrorKind::ExpectedType {
            expected: "int",
            actual: args[1].type_info(),
        }));
    };

    // 0 decimals rounds to an integer, which is what a caller counting things
    // wants; more decimals stay a float.
    if decimals <= 0 {
        return Ok(Value::integer(value.round() as i64));
    }

    let factor = 10f64.powi(i32::try_from(decimals).unwrap_or(i32::MAX));
    Ok(Value::float((value * factor).round() / factor))
}

/// `coalesce(...)`: the first argument which is not `null`.
///
/// The last argument's value is the answer when every candidate is `null`,
/// which keeps the result a value rather than an error.
fn coalesce(args: &[Value]) -> Result<Value, VmError> {
    Ok(args
        .iter()
        .find(|value| !value.is_null())
        .cloned()
        .unwrap_or_else(Value::null))
}

fn number(value: &Value) -> Result<f64, VmError> {
    value.as_float().ok_or_else(|| {
        VmError::new(VmErrorKind::ExpectedType {
            expected: "number",
            actual: value.type_info(),
        })
    })
}

fn number_value(value: f64) -> Value {
    if value.fract() == 0.0 && value.abs() < i64::MAX as f64 {
        Value::integer(value as i64)
    } else {
        Value::float(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::DetachedHost;
    use crate::inst::{Address, Output};
    use crate::stack::Stack;
    use hola_core::Hash;

    fn call(name: &[&str], args: &[Value]) -> Result<Value, VmError> {
        let mut context = RuntimeContext::new();
        install(&mut context);
        let hash = Hash::type_hash(name);
        let handler = context.get(&hash).expect("builtin should be installed");

        let mut stack = Stack::new();
        let start = stack.len();

        for value in args {
            stack.push(value.clone());
        }

        let out = Output::keep(Address::new(0));
        handler.call(
            &mut stack,
            Address::new(start),
            args.len(),
            out,
            &DetachedHost,
        )?;

        Ok(stack.at(Address::new(0)).clone())
    }

    #[test]
    fn the_declared_names_are_what_install_registers() {
        // `names()` is what the compiler checks call sites against.
        let mut context = RuntimeContext::new();
        install(&mut context);

        assert_eq!(context.len(), names().count());

        for name in names() {
            let path = name.split('.').collect::<Vec<_>>();
            assert!(context.get(&Hash::type_hash(path)).is_some(), "`{name}`");
        }
    }

    #[test]
    fn both_spellings_are_installed() {
        let mut context = RuntimeContext::new();
        install(&mut context);

        for name in names() {
            let path = name.split('.').collect::<Vec<_>>();
            assert!(
                context.get(&Hash::type_hash(path)).is_some(),
                "`{name}` should be callable"
            );
        }
    }

    #[test]
    fn lengths() {
        assert_eq!(
            call(&["len"], &[Value::string("héllo")]).unwrap(),
            Value::integer(5)
        );
        assert_eq!(
            call(&["fn", "len"], &[Value::vec(vec![Value::integer(1)])]).unwrap(),
            Value::integer(1)
        );
        // A missing value propagates instead of failing.
        assert_eq!(call(&["len"], &[Value::null()]).unwrap(), Value::null());
        assert!(call(&["len"], &[Value::integer(1)]).is_err());
    }

    #[test]
    fn conversions() {
        assert_eq!(
            call(&["str"], &[Value::integer(7)]).unwrap(),
            Value::string("7")
        );
        assert_eq!(
            call(&["int"], &[Value::string("42")]).unwrap(),
            Value::integer(42)
        );
        assert_eq!(
            call(&["float"], &[Value::integer(2)]).unwrap(),
            Value::float(2.0)
        );
        assert_eq!(
            call(&["bool"], &[Value::integer(0)]).unwrap(),
            Value::bool(false)
        );
        assert_eq!(
            call(&["abs"], &[Value::integer(-3)]).unwrap(),
            Value::integer(3)
        );
        assert_eq!(
            call(&["is_empty"], &[Value::string("")]).unwrap(),
            Value::bool(true)
        );
        assert_eq!(
            call(&["is_empty"], &[Value::vec(vec![Value::integer(1)])]).unwrap(),
            Value::bool(false)
        );
    }

    #[test]
    fn variadic_functions_take_any_count() {
        // `coalesce` is the reason `Arity` is a range and not a number.
        assert_eq!(
            call(
                &["coalesce"],
                &[Value::null(), Value::integer(2), Value::integer(3)]
            )
            .unwrap(),
            Value::integer(2)
        );
        assert_eq!(
            call(&["coalesce"], &[Value::null(), Value::null()]).unwrap(),
            Value::null()
        );
        assert_eq!(
            call(&["coalesce"], &[Value::integer(1)]).unwrap(),
            Value::integer(1)
        );
        // Zero arguments is below the minimum, so the handler refuses it.
        assert!(call(&["coalesce"], &[]).is_err());
    }

    #[test]
    fn joining_and_clamping() {
        let list = Value::vec(vec![Value::integer(1), Value::integer(2)]);

        assert_eq!(
            call(&["join"], &[list.clone(), Value::string("-")]).unwrap(),
            Value::string("1-2")
        );
        assert_eq!(
            call(&["join"], &[Value::null(), Value::string("-")]).unwrap(),
            Value::null()
        );
        assert_eq!(
            call(
                &["clamp"],
                &[Value::integer(9), Value::integer(0), Value::integer(5)]
            )
            .unwrap(),
            Value::integer(5)
        );
        assert_eq!(
            call(&["round_to"], &[Value::float(3.14159), Value::integer(2)]).unwrap(),
            Value::float(3.14)
        );
        assert_eq!(
            call(&["round_to"], &[Value::float(3.6), Value::integer(0)]).unwrap(),
            Value::integer(4)
        );
    }

    #[test]
    fn the_arity_is_enforced() {
        let mut context = RuntimeContext::new();
        install(&mut context);
        let handler = context.get(&Hash::type_hash(["len"])).unwrap();

        let mut stack = Stack::new();
        let error = handler
            .call(
                &mut stack,
                Address::ZERO,
                0,
                Output::keep(Address::ZERO),
                &DetachedHost,
            )
            .unwrap_err();

        assert!(matches!(
            error.kind(),
            VmErrorKind::BadArgumentCount {
                expected: crate::handler::Arity::Exact(1),
                actual: 0
            }
        ));
    }
}
