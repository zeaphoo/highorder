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

use std::fs;
use std::path::{Path, PathBuf};

use hola_bytecode::shared::Shared;
use hola_system::MemoryConsole;

use highorder_core::{run_file_with_console, RunOptions};

fn cases() -> Vec<PathBuf> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("semantics");

    let mut files = fs::read_dir(&directory)
        .unwrap_or_else(|error| panic!("{} should be readable: {error}", directory.display()))
        .map(|entry| entry.expect("a directory entry").path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "hola")
        })
        .collect::<Vec<_>>();

    files.sort();
    assert!(!files.is_empty(), "{} has no cases", directory.display());

    files
}

/// The expected output and the input a case feeds the console.
fn header(source: &str) -> (Vec<String>, Vec<String>) {
    let mut lines = source.lines();

    let first = lines.next().unwrap_or_default();
    assert!(
        first.trim() == "// output:",
        "a case must start with `// output:`, found `{first}`"
    );

    let mut output = Vec::new();
    let mut input = Vec::new();

    for line in lines {
        let Some(text) = line.trim().strip_prefix("//") else {
            break;
        };

        let text = text.strip_prefix(' ').unwrap_or(text);

        // `input:` switches the rest of the block to console input; `//` alone
        // is an empty line of output.
        if let Some(line) = text.strip_prefix("input:") {
            input.push(line.strip_prefix(' ').unwrap_or(line).to_owned());
        } else {
            output.push(text.to_owned());
        }
    }

    (output, input)
}

#[tokio::test]
async fn every_case_writes_what_it_says_it_writes() {
    let mut failures = Vec::new();
    let mut checked = 0;

    for path in cases() {
        let source = fs::read_to_string(&path).expect("a readable case");
        let (expected, input) = header(&source);
        let console = Shared::new(MemoryConsole::with_input(input));

        let name = path
            .file_name()
            .expect("a name")
            .to_string_lossy()
            .into_owned();

        // The file path in the error is the temporary one `run` writes; the
        // console output is what this test compares, so a failure names the
        // case rather than the process id.
        match run_file_with_console(
            RunOptions {
                file: &path,
                program: None,
            },
            console.clone(),
        )
        .await
        {
            Ok(_) => {}
            Err(error) => {
                failures.push(format!("{name}: did not run: {error}"));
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

        if actual != expected {
            failures.push(format!(
                "{name}:\n  expected: {expected:?}\n  actual:   {actual:?}"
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
    for path in cases() {
        let source = fs::read_to_string(&path).expect("a readable case");
        let name = path
            .file_name()
            .expect("a name")
            .to_string_lossy()
            .into_owned();

        assert!(
            !header(&source).0.is_empty(),
            "{name} expects no output at all"
        );
        assert!(source.contains("Program {"), "{name} is not a program");
    }
}
