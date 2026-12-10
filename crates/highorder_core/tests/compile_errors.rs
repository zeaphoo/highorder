//! The compile-error corpus: what the compiler refuses, and where.
//!
//! ```text
//! // spec: flow.md §2.3
//! // tags: compile flow branch
//! // error: `Branch` is specified but not implemented yet (flow.md §2.3)
//! // at: 1:13
//! Program { Branch { } }
//! ```
//!
//! The `error:` value is the message `CompileError::render` produces after the
//! `line:column` prefix, so a change in wording is a visible corpus change. The
//! `at:` value is the position the error points at, relative to the first
//! source line (line 1 is the line after the comment header).

mod common;

use hola_compiler::{compile_source_named_with, CompileError};

use common::{assert_spec, corpus, header, name, read};

fn compile(source: &str) -> Result<hola_compiler::CompiledFile, CompileError> {
    compile_source_named_with(source, "<case>", &highorder_core::functions::standard())
}

#[test]
fn every_case_fails_with_the_message_it_names() {
    let mut failures = Vec::new();

    for path in corpus("compile_errors") {
        let source = read(&path);
        let case = header(&source);
        let case_name = name(&path);

        assert_spec(&path, &case);

        let expected = case
            .error
            .as_deref()
            .unwrap_or_else(|| panic!("{case_name} has no `// error:` line"));
        // A few whole-file errors have no single position (two unnamed
        // Programs, for example); those omit `at:` and compare the message.
        // `at:` is relative to the source, not to the comment header, so
        // adding a `// tags:` line does not renumber every case.
        let wanted = match case.at {
            Some((line, column)) => {
                let line = line + case.source_line - 1;
                format!("{line}:{column}: {expected}")
            }
            None => expected.to_owned(),
        };

        match compile(&source) {
            Ok(_) => failures.push(format!("{case_name}: compiled, expected `{expected}`")),
            Err(error) => {
                let rendered = error.render(&source);

                if rendered != wanted {
                    failures.push(format!(
                        "{case_name}:\n  expected: {wanted:?}\n  actual:   {rendered:?}"
                    ));
                }
            }
        }
    }

    assert!(
        failures.is_empty(),
        "{} compile-error cases disagreed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
