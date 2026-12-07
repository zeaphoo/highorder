//! Property tests: the machine against a plain Rust reference.
//!
//! rune does this with Hegel (`hegel_tests/`); HOLA keeps it dependency-free:
//! a deterministic xorshift generator drives a few hundred cases per property,
//! and each case compares what the VM computes with what a Rust function says
//! it should. The point is not coverage of the language (that is the corpus) but
//! that the *semantics* the VM implements — checked arithmetic, index
//! normalisation, truthiness — match the specification.
//!
//! A failure here names the seed and the case, so it is reproducible.

mod common;

use common::*;

/// Deterministic xorshift64* — a failure prints its seed and can be re-run.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A signed value, biased towards the interesting edges.
    fn i64(&mut self) -> i64 {
        match self.next_u64() % 8 {
            0 => 0,
            1 => 1,
            2 => -1,
            3 => i64::MIN,
            4 => i64::MAX,
            5 => self.next_u64() as i64 >> 40,
            _ => self.next_u64() as i64,
        }
    }

    fn below(&mut self, limit: u64) -> u64 {
        self.next_u64() % limit
    }
}

/// Build a unit whose `main(a, b)` applies `op`.
fn binary_unit(op: InstArithmeticOp) -> Unit {
    let mut asm = Asm::new();
    let main = asm.function("main", 2, Call::Immediate);

    asm.allocate(3);
    asm.arith(op, 0, 1, 2);
    asm.ret(2);
    asm.entry_named("main", main);
    asm.finish()
}

#[derive(Debug, PartialEq, Eq)]
enum Reference {
    Value(i64),
    Overflow,
    Underflow,
    DivideByZero,
}

fn reference(op: InstArithmeticOp, a: i64, b: i64) -> Reference {
    match op {
        InstArithmeticOp::Add => match a.checked_add(b) {
            Some(value) => Reference::Value(value),
            None => Reference::Overflow,
        },
        InstArithmeticOp::Sub => match a.checked_sub(b) {
            Some(value) => Reference::Value(value),
            None => Reference::Underflow,
        },
        InstArithmeticOp::Mul => match a.checked_mul(b) {
            Some(value) => Reference::Value(value),
            None => Reference::Overflow,
        },
        InstArithmeticOp::Div => {
            if b == 0 {
                Reference::DivideByZero
            } else {
                match a.checked_div(b) {
                    Some(value) => Reference::Value(value),
                    None => Reference::Overflow,
                }
            }
        }
        InstArithmeticOp::Rem => {
            if b == 0 {
                Reference::DivideByZero
            } else {
                match a.checked_rem(b) {
                    Some(value) => Reference::Value(value),
                    None => Reference::Overflow,
                }
            }
        }
        // Powers are floats when the exponent is negative, so they have their
        // own property below rather than a checked-i64 reference.
        InstArithmeticOp::Pow => unimplemented!("covered by pow_property"),
    }
}

fn classify(result: Result<Value, VmError>) -> Reference {
    match result {
        Ok(value) => Reference::Value(value.as_signed().expect("an integer result")),
        Err(error) => match error.kind() {
            VmErrorKind::Overflow => Reference::Overflow,
            VmErrorKind::Underflow => Reference::Underflow,
            VmErrorKind::DivideByZero => Reference::DivideByZero,
            other => panic!("unexpected error kind: {other:?}"),
        },
    }
}

fn run_binary(unit: &Unit, a: i64, b: i64) -> Reference {
    let mut vm = Vm::without_runtime(Arc::new(unit.clone()));
    classify(vm.execute(["main"], [Value::integer(a), Value::integer(b)]))
}

#[test]
fn integer_arithmetic_matches_checked_i64() {
    let operations = [
        InstArithmeticOp::Add,
        InstArithmeticOp::Sub,
        InstArithmeticOp::Mul,
        InstArithmeticOp::Div,
        InstArithmeticOp::Rem,
    ];

    let units = operations.map(binary_unit);
    let mut rng = Rng::new(0x5EED_1234_5678_9ABC);

    for case in 0..600 {
        let op = operations[case % operations.len()];
        let unit = &units[case % operations.len()];

        let a = rng.i64();
        let b = rng.i64();

        let expected = reference(op, a, b);
        let actual = run_binary(unit, a, b);

        assert_eq!(actual, expected, "case {case}: {a:?} {op:?} {b:?}");
    }
}

#[test]
fn powers_match_the_rust_operations() {
    let mut rng = Rng::new(0x90_DEFACED);
    let unit = binary_unit(InstArithmeticOp::Pow);

    for case in 0..300 {
        // Small bases and exponents so negative exponents and zero are common
        // without overflow dominating.
        let base = rng.i64() % 20;
        let exponent = rng.i64() % 12;

        let expected = if exponent >= 0 {
            match base.checked_pow(exponent as u32) {
                Some(value) => Reference::Value(value),
                None => Reference::Overflow,
            }
        } else {
            Reference::Value((base as f64).powf(exponent as f64).round() as i64)
        };

        let mut vm = Vm::without_runtime(Arc::new(unit.clone()));
        let result = vm.execute(["main"], [Value::integer(base), Value::integer(exponent)]);

        // A negative exponent produces a float.
        let actual = match result {
            Ok(value) if value.is_float() => {
                Reference::Value(value.as_float().unwrap().round() as i64)
            }
            other => classify(other),
        };

        assert_eq!(actual, expected, "case {case}: {base} ** {exponent}");
    }
}

/// `fn main(list, index) { list[index] }`
fn index_unit() -> Unit {
    let mut asm = Asm::new();
    let main = asm.function("main", 2, Call::Immediate);

    asm.allocate(3);
    asm.index_get(0, 1, 2);
    asm.ret(2);
    asm.entry_named("main", main);
    asm.finish()
}

#[test]
fn list_indexing_matches_rust_slicing() {
    let unit = index_unit();
    let mut rng = Rng::new(0x1DEA_0F_1DEA);

    for case in 0..300 {
        let len = rng.below(6) as usize;
        let values = (0..len).map(|value| value as i64 * 10).collect::<Vec<_>>();

        // Indices from well inside to well outside the list.
        let index = rng.i64() % (len as i64 + 3);

        let expected = {
            let normalised = if index < 0 { len as i64 + index } else { index };

            if normalised < 0 || normalised as usize >= len {
                Value::null()
            } else {
                Value::integer(values[normalised as usize])
            }
        };

        let mut vm = Vm::without_runtime(Arc::new(unit.clone()));

        let actual = vm
            .execute(
                ["main"],
                [
                    Value::vec(values.iter().copied().map(Value::integer).collect()),
                    Value::integer(index),
                ],
            )
            .unwrap();

        assert_eq!(
            actual, expected,
            "case {case}: values {values:?} at index {index}"
        );
    }
}

#[test]
fn truthiness_matches_the_specification() {
    // `docs/hola/expressions.md` §5.1.
    let cases: &[(Value, bool)] = &[
        (Value::null(), false),
        (Value::bool(false), false),
        (Value::bool(true), true),
        (Value::integer(0), false),
        (Value::integer(-1), true),
        (Value::float(0.0), false),
        (Value::float(0.5), true),
        (Value::string(""), false),
        (Value::string("x"), true),
        (Value::vec(vec![]), false),
        (Value::vec(vec![Value::null()]), true),
        (Value::object(Object::new()), false),
    ];

    for (index, (value, expected)) in cases.iter().enumerate() {
        let mut asm = Asm::new();
        let main = asm.function("main", 1, Call::Immediate);

        let true_branch = asm.label();
        let done = asm.label();

        asm.allocate(2);
        asm.jump_if(Address::ZERO, true_branch);
        asm.store_bool(false, 1);
        asm.jump(done);
        asm.place(true_branch);
        asm.store_bool(true, 1);
        asm.place(done);
        asm.ret(1);
        asm.entry_named("main", main);

        let actual = run(asm.finish(), vec![value.clone()]).unwrap();
        assert_eq!(
            actual,
            Value::bool(*expected),
            "case {index}: {value} is not {expected}"
        );
    }
}

#[test]
fn equality_is_reflexive_and_symmetric() {
    let mut rng = Rng::new(0xE9_00_11);

    for case in 0..200 {
        let base = match rng.below(5) {
            0 => Value::integer(rng.i64()),
            1 => Value::float(rng.i64() as f64),
            2 => Value::string(format!("s{}", rng.below(10))),
            3 => Value::bool(rng.below(2) == 0),
            _ => Value::null(),
        };

        assert!(base.equal(&base), "case {case}: {base} != itself");

        let other = base.clone();
        assert_eq!(base.equal(&other), other.equal(&base));
    }
}

#[test]
fn string_concatenation_is_the_sum_of_its_parts() {
    let mut rng = Rng::new(0x5747_1A_101);

    for case in 0..200 {
        let left_len = rng.below(6) as usize;
        let right_len = rng.below(6) as usize;

        let left = "a".repeat(left_len);
        let right = "b".repeat(right_len);

        let mut asm = Asm::new();
        let main = asm.function("main", 0, Call::Immediate);

        asm.allocate(3);
        asm.store_string(&left, 0);
        asm.store_string(&right, 1);
        asm.string_concat(0, 2, 2);
        asm.ret(2);
        asm.entry_named("main", main);

        let value = run(asm.finish(), vec![]).unwrap();
        let string = value.as_string().unwrap();

        assert_eq!(string.as_str(), format!("{left}{right}"), "case {case}");
        assert_eq!(string.len(), left_len + right_len, "case {case}");
    }
}

#[test]
fn object_fields_round_trip() {
    let mut rng = Rng::new(0x0B1EC7);

    for case in 0..100 {
        let key = format!("k{}", rng.below(4));
        let number = rng.i64();

        let mut asm = Asm::new();
        let main = asm.function("main", 0, Call::Immediate);

        asm.allocate(5);

        // `object = {}` in slot 0, then `object[key] = number`.
        let empty = asm.keys(&[]);
        asm.object(0, empty, 0);
        asm.store_string(&key, 1);
        asm.store_int(number, 2);
        asm.index_set(0, 1, 2);

        // Read it back through a static key set.
        let keys = asm.keys(&[key.as_str()]);
        asm.object_get(0, keys, 0, 3);
        asm.ret(3);
        asm.entry_named("main", main);

        let actual = run(asm.finish(), vec![]).unwrap();
        assert_eq!(actual, Value::integer(number), "case {case}: key {key}");
    }
}

/// A list nested `levels` deep, with an integer at the bottom.
fn nested_list(levels: usize) -> Value {
    let mut value = Value::integer(1);

    for _ in 0..levels {
        value = Value::vec(vec![value]);
    }

    value
}

/// Nesting is bounded exactly where the documentation says: the bound itself
/// compares, one level past it reports the bound rather than overflowing the
/// stack.
#[test]
fn nesting_is_bounded_exactly_at_the_documented_depth() {
    for levels in 0..=hola_bytecode::depth::MAX_VALUE_DEPTH {
        let a = nested_list(levels);
        let b = nested_list(levels);
        assert!(
            a.try_equal(&b).is_ok_and(|equal| equal),
            "nesting {levels} levels compares equal"
        );
        assert_eq!(
            hola_bytecode::depth::value_depth(),
            0,
            "balanced at {levels}"
        );
    }

    let past = hola_bytecode::depth::MAX_VALUE_DEPTH + 1;
    let a = nested_list(past);
    let b = nested_list(past);
    assert!(
        a.try_equal(&b).is_err(),
        "one level past the bound reports the bound"
    );
    assert_eq!(
        hola_bytecode::depth::value_depth(),
        0,
        "balanced after failing"
    );
}
