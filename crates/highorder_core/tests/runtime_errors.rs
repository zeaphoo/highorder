//! The runtime-error corpus: what a program fails with, and where.
//!
//! ```text
//! // spec: types.md §3.3
//! // tags: runtime numbers division
//! // error: divide by zero
//! // at: 1:33
//! Program { ConsoleOut { text: {{ 1 / 0 }} } }
//! ```
//!
//! `error:` is a substring of the VM message (the structured `VmErrorKind`
//! display); `at:` is the resolved `file:line:column` of the instruction which
//! failed, relative to the first source line. Together they are what
//! `failure.md` §10 will turn into a report.

mod common;

use std::sync::Arc;

use hola_bytecode::shared::Shared;
use hola_compiler::compile_source_named_with;
use hola_system::{ConsoleHost, MemoryConsole};
use hola_vm::CancelFlag;

use common::{assert_spec, corpus, header, name, read};
use highorder_core::execute::{execute, ExecError, Limits};

#[tokio::test]
async fn every_case_fails_where_it_says_it_does() {
    let mut failures = Vec::new();

    for path in corpus("runtime_errors") {
        let source = read(&path);
        let case = header(&source);
        let case_name = name(&path);

        assert_spec(&path, &case);

        let expected = case
            .error
            .as_deref()
            .unwrap_or_else(|| panic!("{case_name} has no `// error:` line"));
        let (line, column) = case
            .at
            .unwrap_or_else(|| panic!("{case_name} has no `// at: line:column` line"));
        // `at:` is relative to the source, not to the comment header.
        let line = line + case.source_line - 1;

        let compiled = match compile_source_named_with(
            &source,
            &case_name,
            &highorder_core::functions::standard(),
        ) {
            Ok(compiled) => compiled,
            Err(error) => {
                failures.push(format!(
                    "{case_name}: did not compile: {}",
                    error.render(&source)
                ));
                continue;
            }
        };

        let app = highorder_core::App::from_file(compiled, None, |context| {
            ConsoleHost::new(Shared::new(MemoryConsole::new())).install(context);
            hola_http::install(context);
        })
        .expect("the case should assemble");

        let error = match execute(Arc::new(app), CancelFlag::default(), Limits::unlimited()).await {
            Err(ExecError::Vm(error)) => error,
            Err(other) => {
                failures.push(format!("{case_name}: not a VM error: {other}"));
                continue;
            }
            Ok(value) => {
                failures.push(format!(
                    "{case_name}: ran to completion with {}",
                    value.type_info().name
                ));
                continue;
            }
        };

        let message = error.to_string();

        if !message.contains(expected) {
            failures.push(format!(
                "{case_name}: message {message:?} does not contain {expected:?}"
            ));
            continue;
        }

        match error.source() {
            Some(source) => {
                if (source.line, source.column) != (line, column) {
                    failures.push(format!(
                        "{case_name}: at {}:{}:{}, expected {line}:{column}",
                        source.name, source.line, source.column
                    ));
                }
            }
            None => failures.push(format!(
                "{case_name}: error has no source position: {message}"
            )),
        }
    }

    assert!(
        failures.is_empty(),
        "{} runtime-error cases disagreed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
