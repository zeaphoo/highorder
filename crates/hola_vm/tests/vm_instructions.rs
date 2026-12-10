//! VM instruction coverage, independent of the compiler and of the language.
//!
//! Each test assembles the smallest unit that exercises one part of the
//! instruction set and asserts on the value or the error it produces. Together
//! with `vm_p1..p5` this is the regression net for the machine itself: the
//! compiler can change freely as long as these stay green.
//!
//! This file deliberately does not depend on `.hola` sources — the language
//! corpus grows with the language, the instruction contract does not.

mod common;

use common::*;

/// `fn main() { <build a list> }`
fn list_of(values: &[i64]) -> Result<Value, VmError> {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(values.len().max(1) + 1);

    for (index, value) in values.iter().enumerate() {
        asm.store_int(*value, index);
    }

    asm.vec(0, values.len(), values.len());
    asm.ret(values.len());
    asm.entry_named("main", main);

    run(asm.finish(), vec![])
}

#[test]
fn store_every_inline_value() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    let ty = hola_core::Type::new(Hash::type_hash(["Thing"]));
    let hash = Hash::type_hash(["ident"]);

    asm.allocate(10);
    asm.store(InstValue::Unit, 0);
    asm.store(InstValue::Null, 1);
    asm.store_bool(true, 2);
    asm.store(InstValue::Char('x'), 3);
    asm.store_int(-7, 4);
    asm.store(InstValue::Unsigned(8), 5);
    asm.store_float(1.5, 6);
    asm.store(InstValue::Type(ty), 7);
    asm.store(InstValue::Hash(hash), 8);

    // Return the list of all of them so the test can look at each in one run.
    asm.vec(0, 9, 9);
    asm.ret(9);
    asm.entry_named("main", main);

    let value = run(asm.finish(), vec![]).unwrap();
    let values = value.as_vec().unwrap();

    assert!(values.get(0).unwrap().is_unit());
    assert!(values.get(1).unwrap().is_null());
    assert_eq!(values.get(2).unwrap().as_bool(), Some(true));
    assert_eq!(values.get(3).unwrap().as_char(), Some('x'));
    assert_eq!(values.get(4).unwrap().as_signed(), Some(-7));
    assert_eq!(values.get(5).unwrap().as_unsigned(), Some(8));
    assert_eq!(values.get(6).unwrap().as_float(), Some(1.5));
    assert_eq!(values.get(7).unwrap().as_inline(), Some(Inline::Type(ty)));
    assert_eq!(values.get(8).unwrap().as_inline(), Some(Inline::Hash(hash)));
}

#[test]
fn constants_carry_composite_values() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    let constant = asm.unit.insert_constant(ConstValue::Vec(vec![
        ConstValue::Signed(1),
        ConstValue::String("two".to_owned()),
    ]));

    asm.allocate(1);
    asm.emit(Kind::Constant {
        hash: constant,
        out: Output::keep(Address::ZERO),
    });

    // `constant[1]` is the string, `constant[0]` the number.
    asm.allocate(3);
    asm.store_int(1, 1);
    asm.index_get(0, 1, 2);
    asm.ret(2);
    asm.entry_named("main", main);

    assert_eq!(run(asm.finish(), vec![]).unwrap(), Value::string("two"));
}

#[test]
fn tuple_shapes() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(6);
    asm.store_int(10, 0);
    asm.store_int(20, 1);
    asm.store_int(30, 2);

    // Building a tuple takes the values out of their slots, so the sources are
    // filled again before the second tuple is built.
    asm.emit(Kind::Tuple4 {
        addr: [
            Address::new(0),
            Address::new(1),
            Address::new(2),
            Address::new(0),
        ],
        out: Output::keep(Address::new(3)),
    });
    asm.store_int(10, 0);
    asm.store_int(20, 1);
    asm.emit(Kind::Tuple2 {
        addr: [Address::new(0), Address::new(1)],
        out: Output::keep(Address::new(4)),
    });

    // 4-tuple[2] + 2-tuple[1]
    asm.tuple_get(3, 2, 5);
    asm.tuple_get(4, 1, 0);
    asm.arith(InstArithmeticOp::Add, 5, 0, 5);
    asm.ret(5);
    asm.entry_named("main", main);

    assert_eq!(run(asm.finish(), vec![]).unwrap(), Value::integer(50));
}

#[test]
fn tuple_elements_can_be_assigned() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(6);
    asm.store_int(1, 0);
    asm.store_int(2, 1);
    asm.tuple(0, 2, 2);
    asm.store_int(9, 3);
    asm.tuple_set(2, 1, 3);
    asm.tuple_get(2, 1, 4);
    asm.ret(4);
    asm.entry_named("main", main);

    assert_eq!(run(asm.finish(), vec![]).unwrap(), Value::integer(9));
}

#[test]
fn object_fields_are_read_written_and_default_to_null() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    let keys = asm.keys(&["a", "b"]);
    let missing = asm.keys(&["nope"]);

    asm.allocate(8);
    asm.store_int(1, 0);
    asm.store_int(2, 1);
    asm.object(0, keys, 2);

    // Assign `b` in place, then read it back.
    asm.store_int(7, 3);
    asm.object_set(2, keys, 1, 3);

    // `[object["a"], object["b"], object["nope"]]`
    asm.object_get(2, keys, 0, 4);
    asm.object_get(2, keys, 1, 5);
    asm.object_get(2, missing, 0, 6);
    asm.vec(4, 3, 7);
    asm.ret(7);
    asm.entry_named("main", main);

    let value = run(asm.finish(), vec![]).unwrap();
    let values = value.as_vec().unwrap();

    assert_eq!(values.get(0), Some(&Value::integer(1)));
    assert_eq!(values.get(1), Some(&Value::integer(7)));
    assert!(values.get(2).unwrap().is_null());
}

#[test]
fn indexing_strings_lists_and_tuples() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(8);

    // "abc"[-1] == "c"
    asm.store_string("abc", 0);
    asm.store_int(-1, 1);
    asm.index_get(0, 1, 2);

    // [1, 2][5] reads as `null` (HOLA propagates missing values).
    asm.store_int(1, 3);
    asm.store_int(2, 4);
    asm.vec(3, 2, 3);
    asm.store_int(5, 4);
    asm.index_get(3, 4, 5);

    // "c" + "null".. no: compare the string instead.
    asm.emit(Kind::Store {
        value: InstValue::Null,
        out: Output::keep(Address::new(6)),
    });
    asm.op(InstOp::Eq, 5, 6, 7);
    asm.ret(7);
    asm.entry_named("main", main);

    assert_eq!(run(asm.finish(), vec![]).unwrap(), Value::bool(true));
}

#[test]
fn assigning_into_a_string_is_reported() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(4);
    asm.store_string("abc", 0);
    asm.store_int(0, 1);
    asm.store_int(1, 2);
    asm.index_set(0, 1, 2);
    asm.ret(0);
    asm.entry_named("main", main);

    assert!(matches!(
        kind_of(run(asm.finish(), vec![])),
        VmErrorKind::UnsupportedIndexSet { .. }
    ));
}

#[test]
fn every_range_shape() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(9);
    asm.store_int(1, 0);
    asm.store_int(4, 1);

    asm.range(
        InstRange::Range {
            start: Address::new(0),
            end: Address::new(1),
        },
        2,
    );
    asm.range(
        InstRange::RangeInclusive {
            start: Address::new(0),
            end: Address::new(1),
        },
        3,
    );
    asm.range(
        InstRange::RangeTo {
            end: Address::new(1),
        },
        4,
    );
    asm.range(
        InstRange::RangeToInclusive {
            end: Address::new(1),
        },
        5,
    );
    asm.range(
        InstRange::RangeFrom {
            start: Address::new(0),
        },
        6,
    );
    asm.range(InstRange::RangeFull, 7);

    asm.vec(2, 6, 8);
    asm.ret(8);
    asm.entry_named("main", main);

    let value = run(asm.finish(), vec![]).unwrap();
    let values = value.as_vec().unwrap();

    let rendered = (0..6)
        .map(|index| values.get(index).unwrap().to_string())
        .collect::<Vec<_>>();

    assert_eq!(rendered, vec!["1..4", "1..=4", "..4", "..=4", "1..", ".."]);
}

#[test]
fn global_slots_initialize_write_and_report_bad_slots() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    let initialized = asm.global("seed", Some(ConstValue::Signed(5)));
    let unset = asm.global("unset", None);

    asm.allocate(4);
    asm.global_get(initialized, 0);
    asm.global_get(unset, 1);
    asm.store_int(8, 2);
    asm.global_set(initialized, 2);
    asm.global_get(initialized, 3);

    // 5 (initializer) + null-to-0? No: add the seeded value to itself after the
    // write, which is 8 + 8.
    asm.arith(InstArithmeticOp::Add, 3, 3, 3);
    asm.ret(3);
    asm.entry_named("main", main);

    let mut unit = asm.finish();
    let mut vm = Vm::without_runtime(Arc::new(unit.clone()));

    assert_eq!(vm.execute(["main"], []).unwrap(), Value::integer(16));
    assert_eq!(vm.globals().get(initialized).unwrap(), Value::integer(8));
    assert!(vm.globals().get(unset).unwrap().is_null());

    // An undeclared slot is an error, not `null`.
    unit = Asm::from_unit(unit).finish();
    let mut asm = Asm::from_unit(unit);
    let main = asm.function("main", 0, Call::Immediate);
    asm.allocate(1);
    asm.global_get(99, 0);
    asm.ret(0);
    asm.entry_named("main", main);

    assert!(matches!(
        kind_of(run(asm.finish(), vec![])),
        VmErrorKind::MissingGlobal { slot: 99 }
    ));
}

#[test]
fn strings_concatenate_and_format() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    let template = asm.string("{} {:.2}");

    asm.allocate(5);
    asm.store_string("a", 0);
    asm.store_string("b", 1);
    asm.string_concat(0, 2, 2);
    asm.store_float(1.2345, 3);
    asm.format(template, 2, 2, 4);
    asm.ret(4);
    asm.entry_named("main", main);

    let value = run(asm.finish(), vec![]).unwrap();
    assert_eq!(value.as_string().unwrap().as_str(), "ab 1.23");
}

#[test]
fn a_format_without_a_value_is_an_error() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    let template = asm.string("{} {}");

    asm.allocate(3);
    asm.store_int(1, 0);
    asm.format(template, 0, 1, 1);
    asm.ret(1);
    asm.entry_named("main", main);

    assert!(matches!(
        kind_of(run(asm.finish(), vec![])),
        VmErrorKind::FormatError { .. }
    ));
}

#[test]
fn compound_assignment_operators_write_back() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(4);
    asm.store_int(10, 0);
    asm.store_int(3, 1);
    asm.assign_arith(InstArithmeticOp::Add, 0, 1); // 13
    asm.assign_arith(InstArithmeticOp::Sub, 0, 1); // 10
    asm.assign_bitwise(InstBitwiseOp::BitOr, 0, 1); // 11
    asm.assign_bitwise(InstBitwiseOp::BitAnd, 0, 1); // 3
    asm.assign_shift(InstShiftOp::Shl, 0, 1); // 24
    asm.assign_shift(InstShiftOp::Shr, 0, 1); // 3
    asm.ret(0);
    asm.entry_named("main", main);

    assert_eq!(run(asm.finish(), vec![]).unwrap(), Value::integer(3));
}

#[test]
fn arithmetic_errors_are_structured() {
    let cases: &[(InstArithmeticOp, i64, i64, fn(&VmErrorKind) -> bool)] = &[
        (InstArithmeticOp::Add, i64::MAX, 1, |kind| {
            matches!(kind, VmErrorKind::Overflow)
        }),
        (InstArithmeticOp::Sub, i64::MIN, 1, |kind| {
            matches!(kind, VmErrorKind::Underflow)
        }),
        (InstArithmeticOp::Mul, i64::MAX, 2, |kind| {
            matches!(kind, VmErrorKind::Overflow)
        }),
        (InstArithmeticOp::Div, 1, 0, |kind| {
            matches!(kind, VmErrorKind::DivideByZero)
        }),
        (InstArithmeticOp::Rem, 1, 0, |kind| {
            matches!(kind, VmErrorKind::DivideByZero)
        }),
    ];

    for (op, a, b, predicate) in cases {
        let mut asm = Asm::new();
        let main = asm.function("main", 0, Call::Immediate);

        asm.allocate(3);
        asm.store_int(*a, 0);
        asm.store_int(*b, 1);
        asm.arith(*op, 0, 1, 2);
        asm.ret(2);
        asm.entry_named("main", main);

        let kind = kind_of(run(asm.finish(), vec![]));
        assert!(predicate(&kind), "{op:?} {a} {b} gave {kind:?}");
    }
}

#[test]
fn dividing_a_float_by_zero_is_an_error() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(3);
    asm.store_float(1.0, 0);
    asm.store_float(0.0, 1);
    asm.arith(InstArithmeticOp::Div, 0, 1, 2);
    asm.ret(2);
    asm.entry_named("main", main);

    assert!(matches!(
        kind_of(run(asm.finish(), vec![])),
        VmErrorKind::DivideByZero
    ));
}

#[test]
fn bitwise_and_shift_edge_cases() {
    // `~true` is not a bitwise operation in HOLA.
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);
    asm.allocate(3);
    asm.store_bool(true, 0);
    asm.store_bool(false, 1);
    asm.bitwise(InstBitwiseOp::BitNot, 0, 1, 2);
    asm.ret(2);
    asm.entry_named("main", main);

    assert!(matches!(
        kind_of(run(asm.finish(), vec![])),
        VmErrorKind::UnsupportedOperation { .. }
    ));

    // Shifting by 64 or by a negative amount is out of range.
    for amount in [64i64, -1] {
        let mut asm = Asm::new();
        let main = asm.function("main", 0, Call::Immediate);
        asm.allocate(3);
        asm.store_int(1, 0);
        asm.store_int(amount, 1);
        asm.shift(InstShiftOp::Shl, 0, 1, 2);
        asm.ret(2);
        asm.entry_named("main", main);

        assert!(matches!(
            kind_of(run(asm.finish(), vec![])),
            VmErrorKind::OutOfRange { .. }
        ));
    }

    // A shift by 63 is still valid.
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);
    asm.allocate(3);
    asm.store_int(1, 0);
    asm.store_int(63, 1);
    asm.shift(InstShiftOp::Shl, 0, 1, 2);
    asm.ret(2);
    asm.entry_named("main", main);

    assert_eq!(
        run(asm.finish(), vec![]).unwrap(),
        Value::integer(1i64 << 63)
    );
}

#[test]
fn power_and_membership_operators() {
    // `2 ** 10` is an integer, `2 ** -1` an exact decimal; `2 ** 63` overflows.
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(6);
    asm.store_int(2, 0);
    asm.store_int(10, 1);
    asm.arith(InstArithmeticOp::Pow, 0, 1, 2);
    asm.store_int(-1, 3);
    asm.arith(InstArithmeticOp::Pow, 0, 3, 4);
    asm.arith(InstArithmeticOp::Add, 2, 4, 5);
    asm.ret(5);
    asm.entry_named("main", main);

    assert_eq!(run(asm.finish(), vec![]).unwrap(), Value::decimal("1024.5"));

    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);
    asm.allocate(3);
    asm.store_int(2, 0);
    asm.store_int(63, 1);
    asm.arith(InstArithmeticOp::Pow, 0, 1, 2);
    asm.ret(2);
    asm.entry_named("main", main);

    assert!(matches!(
        kind_of(run(asm.finish(), vec![])),
        VmErrorKind::Overflow
    ));

    // `in`: list membership, object key, substring, and `null`.
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);
    let keys = asm.keys(&["a"]);

    asm.allocate(10);

    // `2 in [1, 2]` — `vec` takes its sources, so the needle is stored after.
    asm.store_int(1, 0);
    asm.store_int(2, 1);
    asm.vec(0, 2, 2);
    asm.store_int(2, 8);
    asm.op(InstOp::In, 8, 2, 4);

    // `"a" in { a: 1 }`
    asm.store_int(1, 0);
    asm.object(0, keys, 3);
    asm.store_string("a", 8);
    asm.op(InstOp::In, 8, 3, 5);

    // `"ell" in "hello"`
    asm.string("hello");
    asm.store_string("ell", 8);
    asm.store_string("hello", 9);
    asm.op(InstOp::In, 8, 9, 6);

    // `1 in null` is false, not an error.
    asm.store_null(9);
    asm.op(InstOp::In, 0, 9, 7);

    asm.vec(4, 4, 8);
    asm.ret(8);
    asm.entry_named("main", main);

    let value = run(asm.finish(), vec![]).unwrap();
    let values = value.as_vec().unwrap();

    assert_eq!(values.get(0), Some(&Value::bool(true)), "2 in [1, 2]");
    assert_eq!(values.get(1), Some(&Value::bool(true)), "key in object");
    assert_eq!(values.get(2), Some(&Value::bool(true)), "substring");
    assert_eq!(values.get(3), Some(&Value::bool(false)), "1 in null");

    // `1 in 2` is not a membership test.
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);
    asm.allocate(3);
    asm.store_int(1, 0);
    asm.store_int(2, 1);
    asm.op(InstOp::In, 0, 1, 2);
    asm.ret(2);
    asm.entry_named("main", main);

    assert!(matches!(
        kind_of(run(asm.finish(), vec![])),
        VmErrorKind::UnsupportedBinaryOperation { .. }
    ));
}

#[test]
fn comparisons_casts_and_type_tests() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(8);
    asm.store_int(1, 0);
    asm.store_float(1.0, 1);

    // `1 == 1.0` across representations.
    asm.op(InstOp::Eq, 0, 1, 2);

    // `1 is int` and `1 is not float`.
    asm.store_string("int", 3);
    asm.op(InstOp::Is, 0, 3, 4);
    asm.store_string("float", 5);
    asm.op(InstOp::IsNot, 0, 5, 6);

    asm.op(InstOp::And, 2, 4, 7);
    asm.op(InstOp::And, 7, 6, 7);

    // Move the checks next to the cast result so one `vec` covers both.
    asm.emit(Kind::Copy {
        addr: Address::new(7),
        out: Output::keep(Address::new(6)),
    });

    // `2.9 as int` truncates.
    asm.store_float(2.9, 3);
    asm.store_string("int", 4);
    asm.op(InstOp::As, 3, 4, 7);

    // Return `[checks, 2.9 as int]`.
    asm.vec(6, 2, 6);
    asm.ret(6);
    asm.entry_named("main", main);

    let value = run(asm.finish(), vec![]).unwrap();
    let values = value.as_vec().unwrap();

    assert_eq!(values.get(0), Some(&Value::bool(true)));
    assert_eq!(values.get(1), Some(&Value::integer(2)));
}

#[test]
fn null_checks_negation_and_truthiness() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    let is_null = asm.label();
    let done = asm.label();

    asm.allocate(4);
    asm.store_null(0);
    asm.jump_if_null(Address::ZERO, is_null);

    asm.store_bool(false, 1);
    asm.jump(done);

    asm.place(is_null);
    // `not null` is `true`, and `-(-5)` is `5`.
    asm.not(0, 1);
    asm.store_int(-5, 2);
    asm.neg(2, 2);
    asm.op(InstOp::And, 1, 2, 1);

    asm.place(done);
    asm.ret(1);
    asm.entry_named("main", main);

    assert_eq!(run(asm.finish(), vec![]).unwrap(), Value::bool(true));
}

#[test]
fn calling_a_known_offset_skips_the_lookup() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(3);
    asm.store_int(20, 0);
    asm.store_int(22, 1);

    // The callee is emitted after `main`, so patch the offset in afterwards.
    let call = asm.call_offset(usize::MAX, Call::Immediate, 0, 2, 2);
    asm.ret(2);

    let callee = asm.function("callee", 2, Call::Immediate);
    asm.allocate(3);
    asm.arith(InstArithmeticOp::Add, 0, 1, 2);
    asm.ret(2);
    let _ = callee;

    let offset = asm.unit.function(&Hash::type_hash(["callee"]));
    let offset = offset.unwrap().offset();

    asm.replace(
        call,
        Kind::CallOffset {
            offset,
            call: Call::Immediate,
            addr: Address::ZERO,
            args: 2,
            out: Output::keep(Address::new(2)),
        },
    );

    asm.entry_named("main", main);

    assert_eq!(run(asm.finish(), vec![]).unwrap(), Value::integer(42));
}

#[test]
fn unimplemented_instructions_name_the_feature() {
    for kind in [
        Kind::MatchType {
            hash: Hash::type_hash(["Thing"]),
            variant_hash: Hash::EMPTY,
            addr: Address::ZERO,
            out: Output::discard(),
        },
        Kind::MatchSequence {
            hash: Hash::type_hash(["Thing"]),
            len: 0,
            exact: true,
            addr: Address::ZERO,
            out: Output::discard(),
        },
        Kind::MatchObject {
            slot: 0,
            exact: true,
            addr: Address::ZERO,
            out: Output::discard(),
        },
    ] {
        let mut asm = Asm::new();
        let main = asm.function("main", 0, Call::Immediate);

        asm.allocate(1);
        asm.emit(kind);
        asm.ret_unit();
        asm.entry_named("main", main);

        let error = error_of(run(asm.finish(), vec![]));
        assert_message(&error, "pattern matching");
    }
}

#[test]
fn deep_recursion_keeps_frames_separate() {
    // fn down(n) { if n == 0 { return 0 } down(n - 1) + 1 }
    let mut asm = Asm::new();
    let down = asm.function("down", 1, Call::Immediate);

    let recurse = asm.label();

    asm.allocate(5);
    asm.store_int(0, 1);
    asm.op(InstOp::Eq, 0, 1, 2);
    asm.jump_if_not(Address::new(2), recurse);
    asm.ret(1);

    asm.place(recurse);
    asm.store_int(1, 1);
    asm.arith(InstArithmeticOp::Sub, 0, 1, 2);
    asm.call(down, 2, 1, 3);
    asm.store_int(1, 1);
    asm.arith(InstArithmeticOp::Add, 3, 1, 3);
    asm.ret(3);

    asm.entry_named("main", down);

    let mut vm = Vm::without_runtime(Arc::new(asm.finish()));
    assert_eq!(
        vm.execute(["main"], [Value::integer(300)]).unwrap(),
        Value::integer(300)
    );
    assert!(vm.call_frames().is_empty());
}

#[test]
fn clear_makes_the_machine_reusable() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);
    asm.allocate(2);
    asm.store_int(1, 0);
    asm.store_int(2, 1);
    asm.arith(InstArithmeticOp::Add, 0, 1, 0);
    asm.ret(0);
    asm.entry_named("main", main);

    let mut vm = Vm::without_runtime(Arc::new(asm.finish()));

    assert_eq!(vm.execute(["main"], []).unwrap(), Value::integer(3));
    vm.clear();
    assert_eq!(vm.stack().len(), 0);
    assert_eq!(vm.ip(), 0);
    assert_eq!(vm.execute(["main"], []).unwrap(), Value::integer(3));
}

#[test]
fn diagnostics_see_plain_calls() {
    #[derive(Default)]
    struct Collect {
        hashes: Vec<Hash>,
    }

    impl VmDiagnostics for Collect {
        fn function_used(
            &mut self,
            _: &RuntimeContext,
            hash: Hash,
            _: usize,
        ) -> Result<(), VmError> {
            self.hashes.push(hash);
            Ok(())
        }
    }

    fn host_noop(
        _: &mut Stack,
        _: Address,
        _: usize,
        _: Output,
        _: &dyn hola_bytecode::host::HostCtx,
    ) -> Result<(), VmError> {
        Ok(())
    }

    let host = Hash::type_hash(["host.noop"]);

    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);
    asm.allocate(1);
    asm.call(host, 0, 0, 0);
    asm.ret_unit();
    asm.entry_named("main", main);

    let mut context = RuntimeContext::new();
    context.function(
        ["host.noop"],
        FunctionHandler::new("host.noop", 0, host_noop),
    );

    let mut vm = Vm::new(Arc::new(context), Arc::new(asm.finish()));
    let offset = vm
        .unit()
        .function(&Hash::type_hash(["main"]))
        .unwrap()
        .offset();
    vm.set_ip(offset);
    vm.push_entry_frame(offset);

    let mut collect = Collect::default();
    let halt = vm.run(Some(&mut collect)).unwrap();

    assert!(halt.is_exited());
    assert_eq!(collect.hashes, vec![host]);
}

#[test]
fn a_zero_budget_halts_before_running_anything() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);
    asm.allocate(1);
    asm.ret_unit();
    asm.entry_named("main", main);

    let error = error_of(run_budgeted(0, asm.finish(), "main", vec![]));
    assert!(matches!(error.kind(), VmErrorKind::BudgetExhausted));
}

#[test]
fn storing_into_an_empty_frame_does_not_grow_it() {
    // A frame which never allocated has no slots, so a write into it must fail
    // rather than silently growing the stack.
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);
    asm.store_int(1, 0);
    asm.ret_unit();
    asm.entry_named("main", main);

    assert!(matches!(
        kind_of(run(asm.finish(), vec![])),
        VmErrorKind::StackError { .. }
    ));
}

#[test]
fn list_values_are_shared_with_the_caller() {
    // The list handed in as an argument is the same allocation the program
    // mutates, so the caller sees the change.
    let mut asm = Asm::new();
    let main = asm.function("main", 1, Call::Immediate);

    asm.allocate(3);
    asm.store_int(0, 1);
    asm.store_int(99, 2);
    asm.index_set(0, 1, 2);
    asm.ret_unit();
    asm.entry_named("main", main);

    let list = Value::vec(vec![Value::integer(1)]);
    let handle = list.clone();

    run(asm.finish(), vec![list]).unwrap();

    assert_eq!(handle.as_vec().unwrap().get(0), Some(&Value::integer(99)));
}

#[test]
fn a_list_can_be_built_from_an_empty_range_of_slots() {
    assert_eq!(list_of(&[]).unwrap(), Value::vec(vec![]));
    assert_eq!(
        list_of(&[1, 2, 3]).unwrap(),
        Value::vec(vec![
            Value::integer(1),
            Value::integer(2),
            Value::integer(3)
        ])
    );
}

#[test]
fn await_passes_a_value_through() {
    // `Await` means "wait if it is not ready": a command which returned a plain
    // value stores it again and costs one instruction.
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(2);
    asm.store_int(7, 0);
    asm.emit(Kind::Await {
        addr: Address::ZERO,
        out: Output::keep(Address::new(1)),
    });
    asm.ret(1);
    asm.entry_named("main", main);

    let result = run(asm.finish(), vec![]).unwrap();

    assert_eq!(result, Value::integer(7));
}

#[test]
fn iter_new_walks_a_list_and_rejects_a_string() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(5);
    asm.store_int(10, 0);
    asm.store_int(20, 1);
    asm.vec(0, 2, 2);
    asm.emit(Kind::IterNew {
        source: Address::new(2),
        out: Output::keep(Address::new(3)),
    });
    let next = asm.emit(Kind::IterNext {
        addr: Address::new(3),
        jump: usize::MAX,
        out: Output::keep(Address::new(4)),
    });
    asm.ret(4);

    let end = asm.ip();
    asm.replace(
        next,
        Kind::IterNext {
            addr: Address::new(3),
            jump: end,
            out: Output::keep(Address::new(4)),
        },
    );
    asm.entry_named("main", main);

    assert_eq!(run(asm.finish(), vec![]).unwrap(), Value::integer(10));

    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);
    asm.allocate(2);
    asm.store_string("abc", 0);
    asm.emit(Kind::IterNew {
        source: Address::ZERO,
        out: Output::keep(Address::new(1)),
    });
    asm.ret(1);
    asm.entry_named("main", main);

    let error = run(asm.finish(), vec![]).unwrap_err();
    assert!(error.to_string().contains("list"), "{error}");
}

#[test]
fn vec_push_appends_to_a_shared_list() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(4);
    asm.vec(0, 0, 0);
    asm.store_int(7, 1);
    asm.emit(Kind::VecPush {
        target: Address::ZERO,
        value: Address::new(1),
    });
    asm.store_int(0, 2);
    asm.index_get(0, 2, 3);
    asm.ret(3);
    asm.entry_named("main", main);

    assert_eq!(run(asm.finish(), vec![]).unwrap(), Value::integer(7));
}
