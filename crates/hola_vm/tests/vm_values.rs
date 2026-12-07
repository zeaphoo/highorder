//! Value semantics: how equality, formatting and membership behave, and the
//! bounds which keep a graph built at runtime from overflowing the stack.
//!
//! The rules being checked are the ones in `docs/hola/expressions.md` §5 and
//! `docs/hola/vm-architecture.md` §5: containers compare by content, floats
//! follow IEEE 754, and a descent which would nest too deep reports a bound
//! instead of aborting the process.

mod common;

use common::*;
use hola_bytecode::depth;

use std::cell::RefCell;

/// A list nested `levels` deep, with an integer at the bottom.
fn nested_list(levels: usize) -> Value {
    let mut value = Value::integer(1);

    for _ in 0..levels {
        value = Value::vec(vec![value]);
    }

    value
}

#[test]
fn containers_compare_by_content() {
    let a = Value::vec(vec![Value::integer(1), Value::string("x")]);
    let b = Value::vec(vec![Value::integer(1), Value::string("x")]);
    let c = Value::vec(vec![Value::integer(2)]);

    assert!(a.try_equal(&b).unwrap());
    assert!(!a.try_equal(&c).unwrap());
    assert!(Value::tuple(vec![a.clone()])
        .try_equal(&Value::tuple(vec![b]))
        .unwrap());

    // A shared allocation is equal to itself without descending.
    assert!(a.try_equal(&a).unwrap());
}

#[test]
fn objects_compare_by_key_and_value_whatever_the_order() {
    let mut a = Object::new();
    a.insert("one", Value::integer(1));
    a.insert("two", Value::integer(2));

    let mut b = Object::new();
    b.insert("two", Value::integer(2));
    b.insert("one", Value::integer(1));

    let a = Value::object(a);
    let b = Value::object(b);

    assert!(a.try_equal(&b).unwrap());

    let mut c = Object::new();
    c.insert("one", Value::integer(1));

    assert!(!a.try_equal(&Value::object(c)).unwrap(), "an extra key");
}

#[test]
fn floats_follow_ieee_754() {
    // Rust's `PartialEq` for `f64`, which is what a value compares like.
    let nan = Value::float(f64::NAN);
    assert!(!nan.try_equal(&nan).unwrap(), "NaN is not equal to itself");
    assert!(Value::float(-0.0).try_equal(&Value::float(0.0)).unwrap());
    assert!(!Value::float(0.1)
        .try_equal(&Value::float(0.1 + 0.2 - 0.2))
        .unwrap());

    // Integers and floats are different values even when they are the same
    // number; the machine widens them before comparing, `Value` does not.
    assert!(!Value::integer(1).try_equal(&Value::float(1.0)).unwrap());
}

#[test]
fn the_machine_compares_numbers_across_representations() {
    let mut asm = Asm::new();
    let main = asm.function("main", 2, Call::Immediate);

    asm.allocate(3);
    asm.op(InstOp::Eq, 0, 1, 2);
    asm.ret(2);
    asm.entry_named("main", main);

    let result = run(asm.finish(), vec![Value::integer(1), Value::float(1.0)]).unwrap();

    assert_eq!(result, Value::bool(true));
}

#[test]
fn a_deeply_nested_value_reports_the_depth_bound() {
    let a = nested_list(depth::MAX_VALUE_DEPTH + 8);
    let b = nested_list(depth::MAX_VALUE_DEPTH + 8);

    let error = a.try_equal(&b).unwrap_err();

    assert!(matches!(
        error.kind(),
        VmErrorKind::MaxValueDepth { max } if *max == depth::MAX_VALUE_DEPTH
    ));

    // The total form cannot fail, so it answers "not equal" instead.
    assert!(!a.equal(&b));

    // Every level was left again, including the one which failed.
    assert_eq!(depth::value_depth(), 0);
}

#[test]
fn the_machine_reports_the_depth_bound_when_comparing() {
    let mut asm = Asm::new();
    let main = asm.function("main", 2, Call::Immediate);

    asm.allocate(3);
    asm.op(InstOp::Eq, 0, 1, 2);
    asm.ret(2);
    asm.entry_named("main", main);

    let deep = nested_list(depth::MAX_VALUE_DEPTH + 8);

    // Two allocations: the same handle would compare equal by pointer without
    // descending at all.
    let error = error_of(run(
        asm.finish(),
        vec![deep, nested_list(depth::MAX_VALUE_DEPTH + 8)],
    ));

    // `Op{Eq}` goes through `Protocol::PARTIAL_EQ`, so the bound reaches the
    // program as an error rather than as a quietly wrong `false`.
    assert!(matches!(
        error.kind(),
        VmErrorKind::MaxValueDepth { max } if *max == depth::MAX_VALUE_DEPTH
    ));
}

#[test]
fn formatting_a_deeply_nested_value_stops_at_the_bound() {
    let text = nested_list(depth::MAX_VALUE_DEPTH + 8).to_string();

    // Formatting cannot fail with a `VmError`, so the descent stops at the
    // bound with an ellipsis and the enclosing brackets still close.
    assert!(text.contains('…'), "text: {text}");
    assert!(text.ends_with(']'), "text: {text}");
    assert_eq!(depth::value_depth(), 0);
}

#[test]
fn formatting_nested_values_reads_like_the_source() {
    let mut object = Object::new();
    object.insert("one", Value::integer(1));

    let value = Value::vec(vec![
        Value::integer(2),
        Value::string("x"),
        Value::object(object),
        Value::option(Some(Value::integer(3))),
    ]);

    assert_eq!(value.to_string(), r#"[2, "x", {"one": 1}, some(3)]"#);
}

#[test]
fn membership_uses_the_machine_equality() {
    // A host which answers `PARTIAL_EQ` for strings itself: membership has to
    // ask it rather than compare structurally.
    let mut context = RuntimeContext::new();
    let hash = Hash::associated_function(Value::string("x").type_hash(), Protocol::PARTIAL_EQ.hash);

    context.install(
        hash,
        FunctionHandler::new("always_equal", 2, |stack, addr, _, out| {
            let _ = stack.at(addr);
            let _ = stack.at(Address::new(addr.offset() + 1));
            stack.store(out, Value::bool(true))?;
            Ok(())
        }),
    );

    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(5);
    asm.store_string("needle", 0);
    asm.store_string("haystack", 1);
    asm.vec(1, 1, 2);
    asm.op(InstOp::In, 0, 2, 3);
    asm.ret(3);
    asm.entry_named("main", main);

    let result = run_in(context, asm.finish(), "main", vec![]).unwrap();

    assert_eq!(result, Value::bool(true));
}

#[test]
fn membership_still_compares_structurally_without_a_handler() {
    let mut asm = Asm::new();
    let main = asm.function("main", 0, Call::Immediate);

    asm.allocate(5);
    asm.store_string("needle", 0);
    asm.store_string("haystack", 1);
    asm.vec(1, 1, 2);
    asm.op(InstOp::In, 0, 2, 3);
    asm.ret(3);
    asm.entry_named("main", main);

    let result = run(asm.finish(), vec![]).unwrap();

    assert_eq!(result, Value::bool(false));
}

#[test]
fn nested_host_calls_report_the_execution_bound() {
    // A host function which calls itself through `Function::call`: the nesting
    // is what a callback-heavy program does, and it has to be bounded because
    // each level costs native frames.
    // The function has to reach itself and a stateful handler holds its state
    // borrowed for the length of the call, which a nested call cannot take
    // again. A thread local is the same scope the bound is counted in, and the
    // stored function is cloned out before recursing.
    thread_local! {
        static RECURSE: RefCell<Option<Function>> = const { RefCell::new(None) };
    }

    let handler = FunctionHandler::new("recurse", 0, |stack, _, _, out| {
        let function = RECURSE
            .with(|slot| slot.borrow().clone())
            .expect("installed");
        let value = function.call(std::iter::empty())?;
        stack.store(out, value)?;
        Ok(())
    });

    let function = Function::from_handler(handler, Hash::type_hash(["recurse"]));
    RECURSE.with(|slot| *slot.borrow_mut() = Some(function.clone()));

    let error = function.call(std::iter::empty()).unwrap_err();

    assert!(matches!(
        error.kind(),
        VmErrorKind::MaxExecutionDepth { max } if *max == depth::MAX_EXECUTION_DEPTH
    ));

    // Every level was left again as the error propagated.
    assert_eq!(depth::execution_depth(), 0);
}

#[test]
fn a_host_call_leaves_the_depth_where_it_was() {
    let function = Function::from_handler(
        FunctionHandler::new("ident", 1, |stack, addr, _, out| {
            let value = stack.at(addr).clone();
            stack.store(out, value)?;
            Ok(())
        }),
        Hash::type_hash(["ident"]),
    );

    assert_eq!(depth::execution_depth(), 0);

    let value = function.call([Value::integer(7)]).unwrap();

    assert_eq!(value, Value::integer(7));
    assert_eq!(depth::execution_depth(), 0);
}
