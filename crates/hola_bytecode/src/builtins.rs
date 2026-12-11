//! The pure functions a program may call: the value layer of
//! `docs/hola/values.md` — strings, collections, number display, plus the
//! original conversions (`len`, `str`, `int`, `float`, `bool`, `abs`,
//! `is_empty`, `join`, `clamp`, `round_to`, `coalesce`).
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
//!
//! `map`/`filter`/`reduce`/`any`/`all` are also absent: their second argument
//! is the name of an application `Function`, which needs the call entry point
//! from P1. Regex (`matches`) and dates are later value-layer phases.

use crate::error::{VmError, VmErrorKind};
use crate::handler::{Arity, FunctionHandler, RuntimeContext};
use crate::value::Value;

use crate::convert::{cast, exact_decimal, is_truthy, length, numeric_cmp, CastError};
use crate::value::bigint::BigIntValue;
use crate::value::decimal::DecimalValue;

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
        names: &["format_date", "fn.format_date"],
        arity: Arity::Exact(2),
        body: format_date,
    },
    Builtin {
        names: &["format_datetime", "fn.format_datetime"],
        arity: Arity::Exact(2),
        body: format_datetime,
    },
    Builtin {
        names: &["divide", "fn.divide"],
        arity: Arity::Between { min: 2, max: 4 },
        body: divide,
    },
    // -- strings (`values.md` §2) --------------------------------------
    Builtin {
        names: &["trim", "fn.trim"],
        arity: Arity::Exact(1),
        body: trim,
    },
    Builtin {
        names: &["upper", "fn.upper"],
        arity: Arity::Exact(1),
        body: upper,
    },
    Builtin {
        names: &["lower", "fn.lower"],
        arity: Arity::Exact(1),
        body: lower,
    },
    Builtin {
        names: &["split", "fn.split"],
        arity: Arity::Exact(2),
        body: split,
    },
    Builtin {
        names: &["replace", "fn.replace"],
        arity: Arity::Exact(3),
        body: replace,
    },
    Builtin {
        names: &["starts_with", "fn.starts_with"],
        arity: Arity::Exact(2),
        body: starts_with,
    },
    Builtin {
        names: &["ends_with", "fn.ends_with"],
        arity: Arity::Exact(2),
        body: ends_with,
    },
    Builtin {
        names: &["index_of", "fn.index_of"],
        arity: Arity::Exact(2),
        body: index_of,
    },
    Builtin {
        names: &["matches", "fn.matches"],
        arity: Arity::Exact(2),
        body: matches,
    },
    Builtin {
        names: &["pad_start", "fn.pad_start"],
        arity: Arity::Exact(3),
        body: pad_start,
    },
    Builtin {
        names: &["pad_end", "fn.pad_end"],
        arity: Arity::Exact(3),
        body: pad_end,
    },
    // -- collections (`values.md` §3) -----------------------------------
    Builtin {
        names: &["lookup", "fn.lookup"],
        arity: Arity::Between { min: 2, max: 3 },
        body: lookup,
    },
    Builtin {
        names: &["sort", "fn.sort"],
        arity: Arity::between(1, 2),
        body: sort,
    },
    Builtin {
        names: &["unique", "fn.unique"],
        arity: Arity::Exact(1),
        body: unique,
    },
    Builtin {
        names: &["reverse", "fn.reverse"],
        arity: Arity::Exact(1),
        body: reverse,
    },
    Builtin {
        names: &["flatten", "fn.flatten"],
        arity: Arity::Exact(1),
        body: flatten,
    },
    Builtin {
        names: &["sum", "fn.sum"],
        arity: Arity::Exact(1),
        body: sum,
    },
    Builtin {
        names: &["avg", "fn.avg"],
        arity: Arity::Exact(1),
        body: avg,
    },
    Builtin {
        names: &["min", "fn.min"],
        arity: Arity::Exact(1),
        body: min,
    },
    Builtin {
        names: &["max", "fn.max"],
        arity: Arity::Exact(1),
        body: max,
    },
    Builtin {
        names: &["take", "fn.take"],
        arity: Arity::Exact(2),
        body: take,
    },
    Builtin {
        names: &["skip", "fn.skip"],
        arity: Arity::Exact(2),
        body: skip,
    },
    // -- number display (`values.md` §5) --------------------------------
    Builtin {
        names: &["format_number", "fn.format_number"],
        arity: Arity::Exact(2),
        body: format_number,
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

    if let Some(value) = value.as_bigint() {
        return Ok(Value::from_bigint(value.abs()));
    }

    if let Some(value) = value.as_decimal() {
        return Ok(Value::from_decimal(value.abs()));
    }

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
    for value in args {
        if !value.is_number() {
            return Err(VmError::new(VmErrorKind::ExpectedType {
                expected: "number",
                actual: value.type_info(),
            }));
        }
    }

    let Some(above_max) = numeric_cmp(&args[0], &args[2]) else {
        return Err(VmError::host("clamp: NaN is not ordered"));
    };
    let Some(below_min) = numeric_cmp(&args[0], &args[1]) else {
        return Err(VmError::host("clamp: NaN is not ordered"));
    };
    let Some(min_above_max) = numeric_cmp(&args[1], &args[2]) else {
        return Err(VmError::host("clamp: NaN is not ordered"));
    };

    if min_above_max.is_gt() {
        return Err(VmError::host("clamp(min, max) with min above max"));
    }

    if below_min.is_lt() {
        return Ok(args[1].clone());
    }

    if above_max.is_gt() {
        return Ok(args[2].clone());
    }

    Ok(args[0].clone())
}

/// `round_to(value, decimals)`: rounded to that many decimals.
fn round_to(args: &[Value]) -> Result<Value, VmError> {
    let Some(decimals) = args[1].as_signed() else {
        return Err(expected_int(&args[1]));
    };

    if let Some(value) = args[0].as_decimal() {
        if decimals <= 0 {
            let value = value
                .round_to(0)
                .ok_or_else(|| VmError::new(VmErrorKind::Overflow))?;
            return match value.to_i64() {
                Some(value) => Ok(Value::integer(value)),
                None => Ok(Value::from_decimal(value)),
            };
        }

        let decimals = u32::try_from(decimals).map_err(|_| VmError::new(VmErrorKind::Overflow))?;
        return value
            .round_to(decimals)
            .map(Value::from_decimal)
            .ok_or_else(|| VmError::new(VmErrorKind::Overflow));
    }

    if let Some(value) = args[0].as_bigint() {
        if decimals <= 0 {
            return Ok(Value::from_bigint(value.clone()));
        }

        let decimal = DecimalValue::new(value.as_inner().clone(), 0);
        let decimals = u32::try_from(decimals).map_err(|_| VmError::new(VmErrorKind::Overflow))?;
        return decimal
            .round_to(decimals)
            .map(Value::from_decimal)
            .ok_or_else(|| VmError::new(VmErrorKind::Overflow));
    }

    let Some(value) = args[0].as_float() else {
        return Err(VmError::new(VmErrorKind::ExpectedType {
            expected: "number",
            actual: args[0].type_info(),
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

/// `divide(a, b, precision?, mode?)`: true decimal division with an explicit
/// rounding policy. The default is the language's 34 significant digits,
/// half-even; a smaller `precision` is decimal *places*, not significant
/// digits, because that is what a report/rounding caller means.
fn divide(args: &[Value]) -> Result<Value, VmError> {
    let a = exact_decimal(&args[0]).ok_or_else(|| {
        VmError::new(VmErrorKind::ExpectedType {
            expected: "number",
            actual: args[0].type_info(),
        })
    })?;
    let b = exact_decimal(&args[1]).ok_or_else(|| {
        VmError::new(VmErrorKind::ExpectedType {
            expected: "number",
            actual: args[1].type_info(),
        })
    })?;

    let mut result = a
        .div(&b)
        .ok_or_else(|| VmError::new(VmErrorKind::DivideByZero))?;

    if let Some(precision) = args.get(2) {
        let Some(precision) = precision.as_signed() else {
            return Err(VmError::new(VmErrorKind::ExpectedType {
                expected: "int precision",
                actual: precision.type_info(),
            }));
        };
        if precision < 0 {
            return Err(VmError::new(VmErrorKind::OutOfRange {
                value: precision,
                min: 0,
                max: i64::from(u32::MAX),
            }));
        }
        let mode = match args.get(3) {
            None => "half_even".to_owned(),
            Some(value) => value
                .as_string()
                .map(|value| value.as_str().to_owned())
                .ok_or_else(|| {
                    VmError::new(VmErrorKind::ExpectedType {
                        expected: "string rounding mode",
                        actual: value.type_info(),
                    })
                })?,
        };
        result = result
            .round_to_mode(u32::try_from(precision).unwrap_or(u32::MAX), &mode)
            .ok_or_else(|| VmError::new(VmErrorKind::Overflow))?;
    }

    Ok(Value::from_decimal(result))
}

fn format_date(args: &[Value]) -> Result<Value, VmError> {
    let Some(date) = args[0].as_date() else {
        return Err(VmError::new(VmErrorKind::ExpectedType {
            expected: "date",
            actual: args[0].type_info(),
        }));
    };
    let Some(format) = args[1].as_string() else {
        return Err(VmError::new(VmErrorKind::ExpectedType {
            expected: "string format",
            actual: args[1].type_info(),
        }));
    };
    Ok(Value::string(crate::value::date::format_temporal(
        date.as_str(),
        format.as_str(),
    )))
}

fn format_datetime(args: &[Value]) -> Result<Value, VmError> {
    let Some(instant) = args[0].as_datetime() else {
        return Err(VmError::new(VmErrorKind::ExpectedType {
            expected: "datetime",
            actual: args[0].type_info(),
        }));
    };
    let Some(format) = args[1].as_string() else {
        return Err(VmError::new(VmErrorKind::ExpectedType {
            expected: "string format",
            actual: args[1].type_info(),
        }));
    };
    Ok(Value::string(crate::value::date::format_temporal(
        instant.as_str(),
        format.as_str(),
    )))
}

/// The text of an argument, or the type error the caller should see.
fn text_arg(value: &Value) -> Result<std::string::String, VmError> {
    value
        .as_string()
        .map(|text| text.as_str().to_owned())
        .ok_or_else(|| {
            VmError::new(VmErrorKind::ExpectedType {
                expected: "string",
                actual: value.type_info(),
            })
        })
}

/// The items of a list, copied so the function returns a new list and never
/// mutates its argument (`values.md` §3).
fn list_arg(value: &Value) -> Result<std::vec::Vec<Value>, VmError> {
    value
        .as_vec()
        .map(|list| list.as_slice().to_vec())
        .ok_or_else(|| {
            VmError::new(VmErrorKind::ExpectedType {
                expected: "list",
                actual: value.type_info(),
            })
        })
}

fn expected_int(value: &Value) -> VmError {
    VmError::new(VmErrorKind::ExpectedType {
        expected: "int",
        actual: value.type_info(),
    })
}

/// `trim(s)`: remove leading and trailing Unicode White_Space.
fn trim(args: &[Value]) -> Result<Value, VmError> {
    if args[0].is_null() {
        return Ok(Value::null());
    }

    let text = text_arg(&args[0])?;
    Ok(Value::string(text.trim()))
}

/// Unicode **simple** case mapping: a character whose mapping would expand
/// (`ß` → `SS`) stays as it is, so the length never changes.
fn case_map(value: &Value, upper: bool) -> Result<Value, VmError> {
    if value.is_null() {
        return Ok(Value::null());
    }

    let text = text_arg(value)?;
    let mapped = text
        .chars()
        .map(|character| {
            let mapped = if upper {
                character.to_uppercase().collect::<std::vec::Vec<_>>()
            } else {
                character.to_lowercase().collect::<std::vec::Vec<_>>()
            };

            match mapped.as_slice() {
                [single] => *single,
                _ => character,
            }
        })
        .collect::<std::string::String>();

    Ok(Value::string(mapped))
}

fn upper(args: &[Value]) -> Result<Value, VmError> {
    case_map(&args[0], true)
}

fn lower(args: &[Value]) -> Result<Value, VmError> {
    case_map(&args[0], false)
}

/// `split(s, sep)`: literal separator; `""` splits by character; an empty
/// input is an empty list.
fn split(args: &[Value]) -> Result<Value, VmError> {
    if args[0].is_null() {
        return Ok(Value::null());
    }

    let text = text_arg(&args[0])?;
    let separator = text_arg(&args[1])?;

    if text.is_empty() {
        return Ok(Value::vec(std::vec::Vec::new()));
    }

    let parts = if separator.is_empty() {
        text.chars()
            .map(|character| Value::string(character.to_string()))
            .collect::<std::vec::Vec<_>>()
    } else {
        text.split(&separator)
            .map(|part| Value::string(part.to_owned()))
            .collect::<std::vec::Vec<_>>()
    };

    Ok(Value::vec(parts))
}

/// `replace(s, from, to)`: every literal occurrence; an empty `from` is an
/// error rather than "insert between every character".
fn replace(args: &[Value]) -> Result<Value, VmError> {
    if args[0].is_null() {
        return Ok(Value::null());
    }

    let text = text_arg(&args[0])?;
    let from = text_arg(&args[1])?;
    let to = text_arg(&args[2])?;

    if from.is_empty() {
        return Err(VmError::host("replace: `from` must not be empty"));
    }

    Ok(Value::string(text.replace(&from, &to)))
}

fn starts_with(args: &[Value]) -> Result<Value, VmError> {
    if args[0].is_null() {
        return Ok(Value::null());
    }

    let text = text_arg(&args[0])?;
    let prefix = text_arg(&args[1])?;
    Ok(Value::bool(text.starts_with(&prefix)))
}

fn ends_with(args: &[Value]) -> Result<Value, VmError> {
    if args[0].is_null() {
        return Ok(Value::null());
    }

    let text = text_arg(&args[0])?;
    let suffix = text_arg(&args[1])?;
    Ok(Value::bool(text.ends_with(&suffix)))
}

/// `index_of(s, p)`: 0-based **character** index, or `null` when absent.
fn index_of(args: &[Value]) -> Result<Value, VmError> {
    if args[0].is_null() {
        return Ok(Value::null());
    }

    let text = text_arg(&args[0])?;
    let needle = text_arg(&args[1])?;

    if needle.is_empty() {
        return Ok(Value::integer(0));
    }

    Ok(match text.find(&needle) {
        Some(byte) => Value::integer(text[..byte].chars().count() as i64),
        None => Value::null(),
    })
}

/// `matches(s, pattern)`: a search, not a whole-string match. A literal
/// pattern is validated at compile time; a dynamic one here, reporting the
/// stable `pattern_syntax` code rather than the engine's message.
fn matches(args: &[Value]) -> Result<Value, VmError> {
    if args[0].is_null() {
        return Ok(Value::null());
    }

    let text = text_arg(&args[0])?;
    let pattern = text_arg(&args[1])?;

    crate::regex::is_match(&pattern, &text)
        .map(Value::bool)
        .map_err(|error| VmError::host(error.code()))
}

fn pad(args: &[Value], start: bool) -> Result<Value, VmError> {
    if args[0].is_null() {
        return Ok(Value::null());
    }

    let text = text_arg(&args[0])?;
    let Some(target) = args[1].as_signed() else {
        return Err(expected_int(&args[1]));
    };
    let fill = text_arg(&args[2])?;

    let mut characters = fill.chars();
    let Some(fill) = characters.next() else {
        return Err(VmError::host("pad: `fill` must be exactly one character"));
    };
    if characters.next().is_some() {
        return Err(VmError::host("pad: `fill` must be exactly one character"));
    }

    let length = text.chars().count();
    let target = usize::try_from(target).unwrap_or(0);

    if target <= length {
        return Ok(Value::string(text));
    }

    let padding = std::iter::repeat_n(fill, target - length).collect::<std::string::String>();

    Ok(Value::string(if start {
        padding + &text
    } else {
        text + &padding
    }))
}

fn pad_start(args: &[Value]) -> Result<Value, VmError> {
    pad(args, true)
}

fn pad_end(args: &[Value]) -> Result<Value, VmError> {
    pad(args, false)
}

/// The sort key of an item: itself, or one field of an object.
fn sort_key(item: &Value, field: Option<&str>) -> Result<Value, VmError> {
    let Some(field) = field else {
        return Ok(item.clone());
    };

    let Some(object) = item.as_object() else {
        return Err(VmError::new(VmErrorKind::ExpectedType {
            expected: "object",
            actual: item.type_info(),
        }));
    };

    Ok(object.get(field).cloned().unwrap_or_else(Value::null))
}

/// Reject a list whose keys cannot be ordered, before sorting touches them.
fn validate_keys(keys: &[Value]) -> Result<(), VmError> {
    let mut kind: Option<&'static str> = None;

    for key in keys {
        if key.is_null() {
            continue;
        }

        let current = if key.is_number() {
            if key.as_float().is_some_and(f64::is_nan) {
                return Err(VmError::host("sort: cannot compare NaN"));
            }
            "number"
        } else if key.is_string() {
            "string"
        } else if key.is_bool() {
            "bool"
        } else {
            return Err(VmError::host(format!(
                "sort: cannot compare a {}",
                key.type_info().name
            )));
        };

        match kind {
            Some(previous) if previous != current => {
                return Err(VmError::host(format!(
                    "sort: a list cannot mix {previous} and {current}"
                )));
            }
            Some(_) => {}
            None => kind = Some(current),
        }
    }

    Ok(())
}

fn compare_keys(a: &Value, b: &Value, descending: bool) -> std::cmp::Ordering {
    use std::cmp::Ordering;

    // `null` (including a missing field) is first regardless of direction,
    // which is the rule `order_by` uses (`values.md` §3).
    let ordering = if a.is_null() || b.is_null() {
        match (a.is_null(), b.is_null()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => Ordering::Equal,
        }
    } else if a.is_number() && b.is_number() {
        numeric_cmp(a, b).unwrap_or(Ordering::Equal)
    } else if let (Some(a), Some(b)) = (a.as_string(), b.as_string()) {
        a.as_str().as_bytes().cmp(b.as_str().as_bytes())
    } else {
        match (a.as_bool(), b.as_bool()) {
            (Some(a), Some(b)) => a.cmp(&b),
            _ => Ordering::Equal,
        }
    };

    if a.is_null() || b.is_null() || !descending {
        ordering
    } else {
        ordering.reverse()
    }
}

/// `sort(list)` / `sort(list, "-field")`: stable; a missing field is `null`
/// and sorts first.
/// `lookup(rows, key)` finds a row by `_id`; `lookup(rows, field, value)`
/// finds the first row whose field equals `value`. A missing table or match is
/// `null`, consistent with indexing and `index_of`.
fn lookup(args: &[Value]) -> Result<Value, VmError> {
    if args[0].is_null() {
        return Ok(Value::null());
    }
    let rows = args[0].as_vec().ok_or_else(|| {
        VmError::new(VmErrorKind::ExpectedType {
            expected: "list",
            actual: args[0].type_info(),
        })
    })?;

    let (field, needle) = match args.len() {
        2 => (None, args[1].clone()),
        _ => {
            let Some(field) = args[1].as_string() else {
                return Err(VmError::new(VmErrorKind::ExpectedType {
                    expected: "string field name",
                    actual: args[1].type_info(),
                }));
            };
            (Some(field.as_str().to_owned()), args[2].clone())
        }
    };

    for row in rows.iter() {
        let Some(object) = row.as_object() else {
            continue;
        };
        let value = match &field {
            Some(field) => object.get(field),
            None => object.get("_id"),
        };
        if value.is_some_and(|value| value.equal(&needle)) {
            return Ok(row.clone());
        }
    }

    Ok(Value::null())
}

fn sort(args: &[Value]) -> Result<Value, VmError> {
    if args[0].is_null() {
        return Ok(Value::null());
    }

    let items = list_arg(&args[0])?;

    let (field, descending) = match args.get(1) {
        None => (None, false),
        Some(value) => {
            let text = text_arg(value)?;
            match text.strip_prefix('-') {
                Some(rest) => (Some(rest.to_owned()), true),
                None => (Some(text), false),
            }
        }
    };

    let mut entries = items
        .into_iter()
        .map(|item| {
            let key = sort_key(&item, field.as_deref())?;
            Ok((item, key))
        })
        .collect::<Result<std::vec::Vec<_>, VmError>>()?;

    validate_keys(
        &entries
            .iter()
            .map(|(_, key)| key.clone())
            .collect::<std::vec::Vec<_>>(),
    )?;

    entries.sort_by(|(_, a), (_, b)| compare_keys(a, b, descending));

    Ok(Value::vec(
        entries.into_iter().map(|(item, _)| item).collect(),
    ))
}

/// `unique(list)`: preserve the first occurrence, comparing deeply.
fn unique(args: &[Value]) -> Result<Value, VmError> {
    if args[0].is_null() {
        return Ok(Value::null());
    }

    let items = list_arg(&args[0])?;
    let mut unique: std::vec::Vec<Value> = std::vec::Vec::new();

    for item in items {
        let mut duplicate = false;

        for existing in &unique {
            // Deep equality, plus the numeric equality `==` uses: `1`, `1.0`
            // and `1.00` are one value even though their representations
            // differ.
            let numeric = existing.is_number()
                && item.is_number()
                && crate::convert::numeric_eq(existing, &item);

            if existing.try_equal(&item)? || numeric {
                duplicate = true;
                break;
            }
        }

        if !duplicate {
            unique.push(item);
        }
    }

    Ok(Value::vec(unique))
}

fn reverse(args: &[Value]) -> Result<Value, VmError> {
    if args[0].is_null() {
        return Ok(Value::null());
    }

    let mut items = list_arg(&args[0])?;
    items.reverse();
    Ok(Value::vec(items))
}

/// `flatten(list)`: one level only; nested lists become their items.
fn flatten(args: &[Value]) -> Result<Value, VmError> {
    if args[0].is_null() {
        return Ok(Value::null());
    }

    let items = list_arg(&args[0])?;
    let mut flattened = std::vec::Vec::new();

    for item in items {
        let inner = item.as_vec().map(|inner| inner.as_slice().to_vec());

        match inner {
            Some(inner) => flattened.extend(inner),
            None => flattened.push(item),
        }
    }

    Ok(Value::vec(flattened))
}

/// `sum(list)`: `0` for an empty list; the result follows the `+` rules.
///
/// `float` only sums with `float`; mixing it with `int`/`bigint`/`decimal` is
/// the same error `+` reports. Exact inputs stay exact.
fn sum(args: &[Value]) -> Result<Value, VmError> {
    if args[0].is_null() {
        return Ok(Value::null());
    }

    let items = list_arg(&args[0])?;

    if items.is_empty() {
        return Ok(Value::integer(0));
    }

    for item in &items {
        if !item.is_number() {
            return Err(VmError::new(VmErrorKind::ExpectedType {
                expected: "number",
                actual: item.type_info(),
            }));
        }
    }

    let has_float = items.iter().any(Value::is_float);
    let has_decimal = items.iter().any(Value::is_decimal);
    // A `uint` which does not fit `i64` needs the bigint path too.
    let has_bigint = items.iter().any(|item| {
        item.is_bigint() || (item.as_unsigned().is_some() && item.as_signed().is_none())
    });

    if has_float && items.iter().any(|item| !item.is_float()) {
        return Err(VmError::host("sum: cannot mix float with an exact number"));
    }

    if has_float {
        let mut total = 0f64;
        for item in &items {
            total += item.as_float().expect("a float");
        }
        return Ok(Value::float(total));
    }

    if has_decimal || has_bigint {
        let mut total = DecimalValue::from_i64(0);
        for item in &items {
            let Some(value) = exact_decimal(item) else {
                return Err(VmError::new(VmErrorKind::ExpectedType {
                    expected: "number",
                    actual: item.type_info(),
                }));
            };
            total = total
                .add(&value)
                .ok_or_else(|| VmError::new(VmErrorKind::Overflow))?;
        }

        if has_decimal {
            return Ok(Value::from_decimal(total));
        }

        // A bigint list whose sum is still integral stays a bigint.
        return Ok(Value::from_bigint(BigIntValue::from_inner(
            total.coefficient().clone(),
        )));
    }

    let mut total = 0i64;
    for item in &items {
        let Some(value) = item.as_signed() else {
            return Err(VmError::new(VmErrorKind::ExpectedType {
                expected: "int",
                actual: item.type_info(),
            }));
        };
        total = total
            .checked_add(value)
            .ok_or_else(|| VmError::new(VmErrorKind::Overflow))?;
    }

    Ok(Value::integer(total))
}

/// `avg(list)`: `null` for an empty list; exact inputs average as a decimal.
fn avg(args: &[Value]) -> Result<Value, VmError> {
    if args[0].is_null() {
        return Ok(Value::null());
    }

    let items = list_arg(&args[0])?;

    if items.is_empty() {
        return Ok(Value::null());
    }

    for item in &items {
        if !item.is_number() {
            return Err(VmError::new(VmErrorKind::ExpectedType {
                expected: "number",
                actual: item.type_info(),
            }));
        }
    }

    let has_float = items.iter().any(Value::is_float);

    if has_float && items.iter().any(|item| !item.is_float()) {
        return Err(VmError::host("avg: cannot mix float with an exact number"));
    }

    if has_float {
        let mut total = 0f64;
        for item in &items {
            total += item.as_float().expect("a float");
        }
        return Ok(number_value(total / items.len() as f64));
    }

    let mut total = DecimalValue::from_i64(0);
    for item in &items {
        let Some(value) = exact_decimal(item) else {
            return Err(VmError::new(VmErrorKind::ExpectedType {
                expected: "number",
                actual: item.type_info(),
            }));
        };
        total = total
            .add(&value)
            .ok_or_else(|| VmError::new(VmErrorKind::Overflow))?;
    }

    let divisor = DecimalValue::from_i64(items.len() as i64);
    total
        .div(&divisor)
        .map(Value::from_decimal)
        .ok_or_else(|| VmError::new(VmErrorKind::DivideByZero))
}

fn extreme(args: &[Value], want_max: bool) -> Result<Value, VmError> {
    if args[0].is_null() {
        return Ok(Value::null());
    }

    let items = list_arg(&args[0])?;
    let mut best: Option<Value> = None;

    for item in items {
        if !item.is_number() {
            return Err(VmError::new(VmErrorKind::ExpectedType {
                expected: "number",
                actual: item.type_info(),
            }));
        }

        let replace = match &best {
            None => true,
            Some(current) => match numeric_cmp(&item, current) {
                Some(ordering) => {
                    if want_max {
                        ordering.is_gt()
                    } else {
                        ordering.is_lt()
                    }
                }
                None => return Err(VmError::host("min/max: cannot compare NaN")),
            },
        };

        if replace {
            best = Some(item);
        }
    }

    Ok(best.unwrap_or_else(Value::null))
}

fn min(args: &[Value]) -> Result<Value, VmError> {
    extreme(args, false)
}

fn max(args: &[Value]) -> Result<Value, VmError> {
    extreme(args, true)
}

/// `take(list, n)`: the first `n`; a negative `n` takes from the end.
fn take(args: &[Value]) -> Result<Value, VmError> {
    if args[0].is_null() {
        return Ok(Value::null());
    }

    let items = list_arg(&args[0])?;
    let Some(count) = args[1].as_signed() else {
        return Err(expected_int(&args[1]));
    };

    let count = count.unsigned_abs().min(items.len() as u64) as usize;

    Ok(Value::vec(if count == 0 {
        std::vec::Vec::new()
    } else if args[1].as_signed().expect("checked above") >= 0 {
        items[..count].to_vec()
    } else {
        items[items.len() - count..].to_vec()
    }))
}

/// `skip(list, n)`: drop the first `n`; a negative `n` drops from the end.
fn skip(args: &[Value]) -> Result<Value, VmError> {
    if args[0].is_null() {
        return Ok(Value::null());
    }

    let items = list_arg(&args[0])?;
    let Some(count) = args[1].as_signed() else {
        return Err(expected_int(&args[1]));
    };

    let count = count.unsigned_abs().min(items.len() as u64) as usize;

    Ok(Value::vec(if count == 0 {
        items
    } else if args[1].as_signed().expect("checked above") >= 0 {
        items[count..].to_vec()
    } else {
        items[..items.len() - count].to_vec()
    }))
}

/// `format_number(v, decimals)`: fixed decimal places, half-even.
///
/// Before `decimal` exists this formats through `f64`; when it does, the same
/// function formats the decimal value exactly (`types.md` §9.4).
fn format_number(args: &[Value]) -> Result<Value, VmError> {
    if args[0].is_null() {
        return Ok(Value::null());
    }

    let Some(decimals) = args[1].as_signed() else {
        return Err(expected_int(&args[1]));
    };

    let decimals = u32::try_from(decimals)
        .map_err(|_| VmError::host("format_number: decimals must not be negative"))?;
    let precision = decimals as usize;

    if args[0].is_number() && !args[0].is_float() {
        let Some(value) = exact_decimal(&args[0]) else {
            return Err(VmError::new(VmErrorKind::ExpectedType {
                expected: "number",
                actual: args[0].type_info(),
            }));
        };

        return value
            .round_to(decimals)
            .map(|value| Value::string(value.to_string()))
            .ok_or_else(|| VmError::new(VmErrorKind::Overflow));
    }

    let Some(value) = args[0].as_float() else {
        return Err(VmError::new(VmErrorKind::ExpectedType {
            expected: "number",
            actual: args[0].type_info(),
        }));
    };

    Ok(Value::string(format!("{value:.precision$}")))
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
            call(&["round_to"], &[Value::float(3.125), Value::integer(2)]).unwrap(),
            Value::float(3.13)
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
