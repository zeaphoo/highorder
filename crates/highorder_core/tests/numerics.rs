//! Numeric semantics after `bigint` and `decimal` (`docs/hola/types.md` §9).
//!
//! Every row is an expression; the expected value is the console line
//! `str(expression)` writes. Errors are matched as substrings of the VM
//! message, like the `runtime_errors` corpus.

mod common;

struct Case {
    locals: &'static str,
    expression: &'static str,
    result: Result<&'static str, &'static str>,
}

macro_rules! ok {
    ($expression:literal, $expected:literal) => {
        Case {
            locals: "",
            expression: $expression,
            result: Ok($expected),
        }
    };
}

const CASES: &[Case] = &[
    // -- literals and display -------------------------------------------
    ok!("99999999999999999999", "99999999999999999999"),
    ok!("00099999999999999999", "99999999999999999"),
    ok!("12.50", "12.50"),
    ok!("012.50", "12.50"),
    ok!("3.0", "3.0"),
    ok!("0.1 + 0.2", "0.3"),
    ok!("1.5 + 1.5", "3.0"),
    ok!("1 + 1.5", "2.5"),
    ok!("1.5 * 1.5", "2.25"),
    ok!("1.50 * 2", "3.00"),
    // -- division --------------------------------------------------------
    ok!("7 / 2", "3.5"),
    ok!("6 / 3", "2"),
    ok!("1 / 8", "0.125"),
    ok!("7.5 % 2", "1.5"),
    ok!("10 % 3", "1"),
    ok!("len(str(1 / 3))", "36"),
    ok!(r#"starts_with(str(1 / 3), "0.3333")"#, "true"),
    ok!(
        "(99999999999999999999 as bigint) / 2",
        "49999999999999999999.5"
    ),
    // -- exact promotion -------------------------------------------------
    ok!("(9223372036854775807 as bigint) + 1", "9223372036854775808"),
    ok!(
        "(99999999999999999999 as bigint) - 1",
        "99999999999999999998"
    ),
    ok!(
        "(99999999999999999999 as bigint) * 2",
        "199999999999999999998"
    ),
    ok!("1 as bigint", "1"),
    ok!("1 as decimal", "1"),
    ok!("1.5 as int", "1"),
    ok!("1.9 as int", "1"),
    // -- comparison and `is` --------------------------------------------
    ok!("1.0 == 1", "true"),
    ok!("1.0 == 1.00", "true"),
    ok!("(1 as bigint) == 1", "true"),
    ok!("1.5 == 1.50", "true"),
    ok!("99999999999999999999 > 1", "true"),
    ok!("1 is number", "true"),
    ok!("1.0 is decimal", "true"),
    ok!("1.0 is int", "false"),
    ok!("99999999999999999999 is bigint", "true"),
    ok!("(1 as bigint) is int", "false"),
    // -- builtins --------------------------------------------------------
    ok!("abs(0 - 99999999999999999999)", "99999999999999999999"),
    ok!("abs(0 - 1.5)", "1.5"),
    ok!("round_to(1.25, 1)", "1.2"),
    ok!("round_to(1.75, 1)", "1.8"),
    ok!("round_to(12.5, 0)", "12"),
    ok!("format_number(12.345, 2)", "12.34"),
    ok!("format_number(12.355, 2)", "12.36"),
    ok!("clamp(1.5, 1, 2)", "1.5"),
    ok!("clamp(99999999999999999999, 1, 2)", "2"),
    ok!("clamp(0.5, 1, 2)", "1"),
    ok!("sum([99999999999999999999, 1])", "100000000000000000000"),
    ok!("sum([1.5, 2.5])", "4.0"),
    ok!("sum([1, 2.5])", "3.5"),
    ok!("avg([1, 2])", "1.5"),
    ok!("avg([1.5, 2.5])", "2"),
    ok!("min([1.5, 1.25])", "1.25"),
    ok!("max([99999999999999999999, 2])", "99999999999999999999"),
    ok!(
        "sort([99999999999999999999, 2])",
        "[2, 99999999999999999999]"
    ),
    ok!("sort([1.5, 1.25])", "[1.25, 1.5]"),
    ok!("unique([1, 1.0, 1.00])", "[1]"),
    // -- float stays separate -------------------------------------------
    ok!("(1 as float) + (1.5 as float)", "2.5"),
    ok!("sum([1 as float, 2.5 as float])", "3.5"),
    // -- failures --------------------------------------------------------
    Case {
        locals: "",
        expression: "9223372036854775807 + 1",
        result: Err("overflow"),
    },
    Case {
        locals: "",
        expression: "1 + (1.5 as float)",
        result: Err("add"),
    },
    Case {
        locals: "",
        expression: "(1.5 as float) + 1",
        result: Err("add"),
    },
    Case {
        locals: "",
        expression: "1.5 / 0",
        result: Err("divide by zero"),
    },
    Case {
        locals: "",
        expression: "sum([1, 2.5 as float])",
        result: Err("cannot mix float"),
    },
    Case {
        locals: "",
        expression: "avg([1, 2.5 as float])",
        result: Err("cannot mix float"),
    },
    Case {
        locals: "",
        expression: "(99999999999999999999 as bigint) as int",
        result: Err("int"),
    },
];

#[tokio::test]
async fn every_numeric_row_behaves_as_documented() {
    let mut failures = Vec::new();

    for case in CASES {
        match (
            common::run_expression(case.locals, case.expression).await,
            case.result,
        ) {
            (Ok(actual), Ok(expected)) if actual == expected => {}
            (Err(actual), Err(expected)) if actual.contains(expected) => {}
            (actual, expected) => failures.push(format!(
                "{}: expected {expected:?}, got {actual:?}",
                case.expression
            )),
        }
    }

    assert!(
        failures.is_empty(),
        "{} of {} numeric cases disagreed:\n{}",
        failures.len(),
        CASES.len(),
        failures.join("\n")
    );

    assert!(CASES.len() >= 40, "the numeric table is suspiciously small");
}
