//! The behaviour corpus: what the types mean, as programs which run.
//!
//! `docs/hola/types.md` is the prose; this directory is the same thing made
//! executable, in the same spirit as `hola_parser/tests/syntax` for the grammar.
//! A document about types which nothing checks is a document which will be
//! wrong — the grammar one was, for three syntax generations.
//!
//! Each case is a whole program beginning with its expected output:
//!
//! ```text
//! // spec: types.md §3
//! // tags: numbers arithmetic
//! // output:
//! // 3.5
//! // true
//! Program { ... }
//! ```
//!
//! Every line the program writes to the console must match, in order. A case
//! which reads the console adds its input after the output block:
//!
//! ```text
//! // output:
//! // line=typed
//! // input: typed
//! Program { ConsoleInput { into: "line" } ... }
//! ```

mod common;

use hola_bytecode::shared::Shared;
use hola_system::MemoryConsole;

use common::{assert_spec, corpus, header, name, read};
use highorder_core::{run_file_with_console, RunOptions};

#[tokio::test]
async fn every_case_writes_what_it_says_it_writes() {
    let mut failures = Vec::new();
    let mut checked = 0;

    for path in corpus("semantics") {
        let source = read(&path);
        let case = header(&source);

        assert_spec(&path, &case);

        let console = Shared::new(MemoryConsole::with_input(case.input.clone()));
        let case_name = name(&path);

        match run_file_with_console(
            RunOptions {
                file: &path,
                program: None,
                session: None,
                store: None,
            },
            console.clone(),
        )
        .await
        {
            Ok(_) => {}
            Err(error) => {
                failures.push(format!("{case_name}: did not run: {error}"));
                continue;
            }
        }

        let actual = console
            .borrow()
            .expect("the console is not borrowed elsewhere")
            .output()
            .lines()
            .map(ToOwned::to_owned)
            .collect::<Vec<_>>();

        if actual != case.output {
            failures.push(format!(
                "{case_name}:\n  expected: {:?}\n  actual:   {actual:?}",
                case.output
            ));
        }

        checked += 1;
    }

    assert!(
        failures.is_empty(),
        "{} of {checked} cases wrote something else:\n{}",
        failures.len(),
        failures.join("\n")
    );

    assert!(checked >= 5, "only {checked} cases were found");
}

#[test]
fn every_case_has_an_expectation_and_a_program() {
    for path in corpus("semantics") {
        let source = read(&path);
        let case = header(&source);
        let case_name = name(&path);

        assert_spec(&path, &case);
        assert!(
            !case.output.is_empty(),
            "{case_name} expects no output at all"
        );
        assert!(source.contains("Program {"), "{case_name} is not a program");
    }
}
