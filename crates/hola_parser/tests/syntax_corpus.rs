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

        if let Err(error) = Parser::new(&source).parse() {
            failures.push(format!("{}: {}", name(path), error.message));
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
            Err(error) if error.message.contains(&expected) => {}
            Err(error) => failures.push(format!(
                "{}: expected a message containing `{expected}`, got `{}`",
                name(&path),
                error.message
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

#[test]
fn an_error_points_at_the_token_it_is_about() {
    // A span is what makes a diagnostic say *where*; without it the best a
    // message can do is name the object it happened in.
    let source = "Program {\n    a: 1e3\n}\n";
    let error = Parser::new(source)
        .parse()
        .expect_err("1e3 is not a number");

    let offsets = hola_parser::position::LineOffsets::new(source);

    assert_eq!(offsets.line(error.span.start), 2, "{}", error.message);
    assert_eq!(offsets.column(error.span.start), 8, "{}", error.message);
    assert_eq!(offsets.line(error.span.end), 2);
    assert_eq!(offsets.column(error.span.end), 11);
}

#[test]
fn every_node_covers_the_text_it_came_from() {
    // The editor builds its tree from these spans, so a node which does not
    // cover its own text would highlight the wrong thing.
    let source = "Program {\n    name: \"x\"\n    Child { value: 1 }\n}\n";
    let root = Parser::new(source)
        .parse()
        .expect("the source should parse");

    let program = &root.objects[0];
    assert_eq!(
        &source[program.span.start.0 as usize..program.span.end.0 as usize],
        source.trim_end()
    );
    let name_span = program.name_span.expect("a named object has a name span");
    assert_eq!(
        &source[name_span.start.0 as usize..name_span.end.0 as usize],
        "Program"
    );

    let name = program.properties.get_property("name").unwrap();
    assert_eq!(
        &source[name.key_span.start.0 as usize..name.key_span.end.0 as usize],
        "name"
    );

    let value = &name.value;
    assert_eq!(
        &source[value.span.start.0 as usize..value.span.end.0 as usize],
        "\"x\""
    );

    let child = &program.children[0];
    assert_eq!(
        &source[child.span.start.0 as usize..child.span.end.0 as usize],
        "Child { value: 1 }"
    );

    let value = child.properties.get("value").unwrap();
    assert_eq!(
        &source[value.span.start.0 as usize..value.span.end.0 as usize],
        "1"
    );
}

#[test]
fn an_expression_keeps_a_span_which_covers_its_tokens() {
    let source = "Program { a: {{ 1 + 2 * 3 }} }\n";
    let root = Parser::new(source)
        .parse()
        .expect("the source should parse");

    let value = root.objects[0].properties.get("a").unwrap();
    let hola_parser::ast::PropertyValueKind::Expression(expression) = &value.kind else {
        panic!("expected an expression, got {:?}", value.kind);
    };

    assert_eq!(
        &source[expression.span.start.0 as usize..expression.span.end.0 as usize],
        "1 + 2 * 3"
    );
}
