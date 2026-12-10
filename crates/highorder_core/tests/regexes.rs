//! `matches()` and the regex subset (`docs/hola/values.md` §7).
//!
//! Literal patterns are checked by the compiler; a table row which expects a
//! compile-time failure would therefore not reach this runner. Those live in
//! `compile_errors/`. This file covers the accepted subset and the runtime
//! path (a pattern held in `locals`).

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

macro_rules! runtime_error {
    ($locals:literal, $expression:literal, $expected:literal) => {
        Case {
            locals: $locals,
            expression: $expression,
            result: Err($expected),
        }
    };
}

const CASES: &[Case] = &[
    ok!(r#"matches("abc", "b")"#, "true"),
    ok!(r#"matches("abc", "^abc$")"#, "true"),
    ok!(r#"matches("abc", "^abd$")"#, "false"),
    ok!(r#"matches("héllo", "\\p{L}+")"#, "true"),
    ok!(r#"matches("123", "\\d+")"#, "true"),
    ok!(r#"matches("ABC", "(?i)abc")"#, "true"),
    ok!(r#"matches("a\nb", "(?m)^b$")"#, "true"),
    ok!(r#"matches("ß", "(?i)ß")"#, "true"),
    ok!("matches(null, \"a\")", "null"),
    runtime_error!(
        r#"{ pattern: "(?=a)" }"#,
        r#"matches("abc", locals.pattern)"#,
        "pattern_syntax"
    ),
    runtime_error!(
        r#"{ pattern: "[[:alpha:]]" }"#,
        r#"matches("abc", locals.pattern)"#,
        "pattern_syntax"
    ),
];

#[tokio::test]
async fn every_regex_row_behaves_as_documented() {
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
        "{} of {} regex cases disagreed:\n{}",
        failures.len(),
        CASES.len(),
        failures.join("\n")
    );
}
