//! The value layer, as a table.
//!
//! `docs/hola/values.md` §2 (strings), §3 (collections) and §5 (number
//! display) are lists of small, total functions. Writing one `.hola` file per
//! row would bury the table in noise, so this test generates the program from
//! the row and checks the one console line it writes.
//!
//! A case is either a value (`Ok`) or a failure (`Err`). The failure form is a
//! substring of the VM message, matching the `runtime_errors` corpus.

mod common;

struct Case {
    locals: &'static str,
    expression: &'static str,
    result: Result<&'static str, &'static str>,
}

const CASES: &[Case] = &[
    // -- strings (`values.md` §2) ---------------------------------------
    Case {
        locals: "",
        expression: r#"trim("  héllo \n")"#,
        result: Ok("héllo"),
    },
    Case {
        locals: "",
        expression: r#"trim("   ")"#,
        result: Ok(""),
    },
    Case {
        locals: "",
        expression: "trim(null)",
        result: Ok("null"),
    },
    Case {
        locals: "",
        expression: r#"upper("héllo")"#,
        result: Ok("HÉLLO"),
    },
    // Simple case mapping: `ß` has no single-character uppercase form, so it
    // stays itself rather than expanding to `SS`.
    Case {
        locals: "",
        expression: r#"upper("ß")"#,
        result: Ok("ß"),
    },
    Case {
        locals: "",
        expression: r#"lower("HÉLLO")"#,
        result: Ok("héllo"),
    },
    Case {
        locals: "",
        expression: r#"split("a,b,", ",")"#,
        result: Ok(r#"["a", "b", ""]"#),
    },
    Case {
        locals: "",
        expression: r#"split("abc", "")"#,
        result: Ok(r#"["a", "b", "c"]"#),
    },
    Case {
        locals: "",
        expression: r#"split("", ",")"#,
        result: Ok("[]"),
    },
    Case {
        locals: "",
        expression: r#"split("abc", "x")"#,
        result: Ok(r#"["abc"]"#),
    },
    Case {
        locals: "",
        expression: r#"replace("a-b-a", "a", "x")"#,
        result: Ok("x-b-x"),
    },
    Case {
        locals: "",
        expression: r#"replace("abc", "", "x")"#,
        result: Err("must not be empty"),
    },
    Case {
        locals: "",
        expression: r#"starts_with("hello", "he")"#,
        result: Ok("true"),
    },
    Case {
        locals: "",
        expression: r#"starts_with("hello", "")"#,
        result: Ok("true"),
    },
    Case {
        locals: "",
        expression: r#"ends_with("hello", "lo")"#,
        result: Ok("true"),
    },
    Case {
        locals: "",
        expression: r#"ends_with("hello", "he")"#,
        result: Ok("false"),
    },
    Case {
        locals: "",
        expression: r#"index_of("héllo", "l")"#,
        result: Ok("2"),
    },
    Case {
        locals: "",
        expression: r#"index_of("aé", "é")"#,
        result: Ok("1"),
    },
    Case {
        locals: "",
        expression: r#"index_of("abc", "")"#,
        result: Ok("0"),
    },
    Case {
        locals: "",
        expression: r#"index_of("abc", "z")"#,
        result: Ok("null"),
    },
    Case {
        locals: "",
        expression: r#"pad_start("7", 3, "0")"#,
        result: Ok("007"),
    },
    Case {
        locals: "",
        expression: r#"pad_start("hello", 3, "0")"#,
        result: Ok("hello"),
    },
    Case {
        locals: "",
        expression: r#"pad_end("7", 3, "0")"#,
        result: Ok("700"),
    },
    Case {
        locals: "",
        expression: r#"pad_end("é", 2, "x")"#,
        result: Ok("éx"),
    },
    Case {
        locals: "",
        expression: r#"pad_start("x", 3, "ab")"#,
        result: Err("exactly one character"),
    },
    // -- collections (`values.md` §3) -----------------------------------
    Case {
        locals: "",
        expression: "sort([3, 1, 2])",
        result: Ok("[1, 2, 3]"),
    },
    Case {
        locals: "",
        expression: r#"sort(["b", "a", "c"])"#,
        result: Ok(r#"["a", "b", "c"]"#),
    },
    Case {
        locals: "",
        expression: "sort([2, null, 1])",
        result: Ok("[null, 1, 2]"),
    },
    Case {
        locals: r#"{ rows: [{ k: 1, v: "a" }, { k: 1, v: "b" }] }"#,
        expression: r#"sort(locals.rows, "k")"#,
        result: Ok(r#"[{"k": 1, "v": "a"}, {"k": 1, "v": "b"}]"#),
    },
    Case {
        locals: r#"{ rows: [{ k: 1 }, { k: 3 }, { k: 2 }] }"#,
        expression: r#"sort(locals.rows, "-k")"#,
        result: Ok(r#"[{"k": 3}, {"k": 2}, {"k": 1}]"#),
    },
    Case {
        locals: "",
        expression: r#"sort([1, "a"])"#,
        result: Err("cannot mix number and string"),
    },
    Case {
        locals: "",
        expression: r#"sort([1], "k")"#,
        result: Err("object"),
    },
    Case {
        locals: "",
        expression: r#"unique([1, 2, 1, "a", "a"])"#,
        result: Ok(r#"[1, 2, "a"]"#),
    },
    Case {
        locals: "",
        expression: "reverse([1, 2, 3])",
        result: Ok("[3, 2, 1]"),
    },
    Case {
        locals: "",
        expression: "flatten([[1, 2], [3], 4])",
        result: Ok("[1, 2, 3, 4]"),
    },
    Case {
        locals: "",
        expression: "flatten([[[1]]])",
        result: Ok("[[1]]"),
    },
    Case {
        locals: "",
        expression: "sum([])",
        result: Ok("0"),
    },
    Case {
        locals: "",
        expression: "sum([1, 2, 3])",
        result: Ok("6"),
    },
    Case {
        locals: "",
        expression: "sum([1, 2.5])",
        result: Ok("3.5"),
    },
    Case {
        locals: "",
        expression: "sum([1, \"a\"])",
        result: Err("number"),
    },
    Case {
        locals: "",
        expression: "avg([])",
        result: Ok("null"),
    },
    Case {
        locals: "",
        expression: "avg([1, 2, 3])",
        result: Ok("2"),
    },
    Case {
        locals: "",
        expression: "avg([1, 2])",
        result: Ok("1.5"),
    },
    Case {
        locals: "",
        expression: "min([])",
        result: Ok("null"),
    },
    Case {
        locals: "",
        expression: "max([3, 1, 2])",
        result: Ok("3"),
    },
    Case {
        locals: "",
        expression: "min([3.5, 1.25])",
        result: Ok("1.25"),
    },
    Case {
        locals: "",
        expression: "max([3.5, 1.25])",
        result: Ok("3.5"),
    },
    Case {
        locals: "",
        expression: "take([1, 2, 3], 2)",
        result: Ok("[1, 2]"),
    },
    Case {
        locals: "",
        expression: "take([1, 2, 3], -2)",
        result: Ok("[2, 3]"),
    },
    Case {
        locals: "",
        expression: "take([1, 2], 9)",
        result: Ok("[1, 2]"),
    },
    Case {
        locals: "",
        expression: "take([1, 2], 0)",
        result: Ok("[]"),
    },
    Case {
        locals: "",
        expression: "skip([1, 2, 3], 1)",
        result: Ok("[2, 3]"),
    },
    Case {
        locals: "",
        expression: "skip([1, 2, 3], -1)",
        result: Ok("[1, 2]"),
    },
    Case {
        locals: "",
        expression: "skip([1, 2], 9)",
        result: Ok("[]"),
    },
    Case {
        locals: "",
        expression: "skip([1, 2], 0)",
        result: Ok("[1, 2]"),
    },
    // -- number display (`values.md` §5) --------------------------------
    Case {
        locals: "",
        expression: "format_number(3.14159, 2)",
        result: Ok("3.14"),
    },
    Case {
        locals: "",
        expression: "format_number(1.25, 1)",
        result: Ok("1.2"),
    },
    Case {
        locals: "",
        expression: "format_number(1.75, 1)",
        result: Ok("1.8"),
    },
    Case {
        locals: "",
        expression: "format_number(1, 2)",
        result: Ok("1.00"),
    },
    Case {
        locals: "",
        expression: "format_number(null, 2)",
        result: Ok("null"),
    },
    Case {
        locals: "",
        expression: "format_number(1.2, -1)",
        result: Err("negative"),
    },
];

async fn run(case: &Case) -> Result<String, String> {
    common::run_expression(case.locals, case.expression).await
}

#[tokio::test]
async fn every_row_of_the_value_layer_behaves_as_documented() {
    let mut failures = Vec::new();

    for case in CASES {
        match (run(case).await, case.result) {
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
        "{} of {} value cases disagreed:\n{}",
        failures.len(),
        CASES.len(),
        failures.join("\n")
    );

    assert!(CASES.len() >= 50, "the value table is suspiciously small");
}
