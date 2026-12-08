//! The syntax corpus: what the language accepts, and why it refuses the rest.
//!
//! `docs/hola/grammar.ebnf` is the prose; this directory is the same thing
//! made executable. A grammar file cannot fail a build, which is why the
//! documented one drifted three syntax generations behind the parser without
//! anyone noticing — every case here is a file a build runs.
//!
//! Layout:
//!
//! ```text
//! tests/syntax/accept/*.hola   must parse
//! tests/syntax/reject/*.hola   must fail, first line `// expect: <text>`
//! ```
//!
//! # Adding syntax
//!
//! A new construct needs three things: the parser, a section in
//! `grammar.ebnf`, and a file here. The file is what keeps the other two
//! honest, and it is also what the editor's WASM build runs later — one
//! corpus, two implementations, so "the editor disagrees with the runtime"
//! becomes a failing test rather than a bug report.

use std::fs;
use std::path::{Path, PathBuf};

use hola_parser::parser::Parser;

fn corpus(kind: &str) -> Vec<PathBuf> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("syntax")
        .join(kind);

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

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn name(path: &Path) -> String {
    path.file_name()
        .expect("a file name")
        .to_string_lossy()
        .into_owned()
}

#[test]
fn every_accepted_case_parses() {
    let files = corpus("accept");
    let mut failures = Vec::new();

    for path in &files {
        let source = read(path);

        if let Err(message) = Parser::new(&source).parse() {
            failures.push(format!("{}: {message}", name(path)));
        }
    }

    assert!(
        failures.is_empty(),
        "{} of {} accepted cases did not parse:\n{}",
        failures.len(),
        files.len(),
        failures.join("\n")
    );
}

#[test]
fn every_rejected_case_fails_for_the_stated_reason() {
    let mut failures = Vec::new();

    for path in corpus("reject") {
        let source = read(&path);
        let expected = source
            .lines()
            .next()
            .and_then(|line| line.trim().strip_prefix("// expect:"))
            .unwrap_or_else(|| panic!("{} has no `// expect:` line", name(&path)))
            .trim()
            .to_owned();

        match Parser::new(&source).parse() {
            Ok(_) => failures.push(format!("{}: parsed, but should fail", name(&path))),
            Err(message) if message.contains(&expected) => {}
            Err(message) => failures.push(format!(
                "{}: expected a message containing `{expected}`, got `{message}`",
                name(&path)
            )),
        }
    }

    assert!(
        failures.is_empty(),
        "{} rejected cases did not match:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn every_case_is_a_whole_document() {
    // A case which is only a fragment would test the expression parser rather
    // than the document around it, and the two have different rules about
    // whitespace and separators.
    for path in corpus("accept").into_iter().chain(corpus("reject")) {
        let source = read(&path);

        assert!(
            source.contains('{'),
            "{} should hold a whole document",
            name(&path)
        );

        if path
            .parent()
            .is_some_and(|parent| parent.ends_with("reject"))
        {
            assert!(
                source.starts_with("// expect:"),
                "{} should start with its expected message",
                name(&path)
            );
        }
    }
}
