//! Shared helpers for the executable corpora.
//!
//! Six directories use the same shape:
//!
//! ```text
//! tests/semantics/*.hola        // output: ...            what a program writes
//! tests/compile_errors/*.hola   // error: ... at: 1:2    why it does not compile
//! tests/runtime_errors/*.hola   // error: ... at: 1:2    why it fails while running
//! tests/pages/*.hola            // output: <JSON tree>   what a Page renders
//! tests/http/*.hola             // request/status/output HTTP exchange
//! tests/services/*.hola         // same shape, Service endpoints
//! tests/serve/*.hola            // same shape, Serve assets/static
//! ```
//!
//! Every case starts with a comment block. `// spec:` names the section it
//! checks; it is not decoration: `scripts/spec-coverage.sh` reads it, and the
//! corpus tests refuse a case without one. That is what keeps "the document
//! says X" and "a build executes X" from drifting apart.

#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

/// The comment block at the top of a case.
#[derive(Debug, Default)]
pub struct Header {
    /// `docs/hola/<file>.md §n`, e.g. `types.md §3`.
    pub spec: Option<String>,
    pub tags: Vec<String>,
    pub output: Vec<String>,
    pub input: Vec<String>,
    /// The expected error message, or a substring of it.
    pub error: Option<String>,
    /// `(line, column)`, both 1-based, relative to the first source line
    /// (the first line which is not a `//` comment).
    pub at: Option<(usize, usize)>,
    /// The file line the source starts on, 1-based.
    pub source_line: usize,
    /// `// request: GET /path` for HTTP cases.
    pub request: Option<(String, String)>,
    /// `// status: 200` for HTTP cases.
    pub status: Option<u16>,
    /// `// header: name=value` for HTTP cases.
    pub headers: Vec<(String, String)>,
    /// `// assets: web` names a directory under `tests/fixtures`.
    pub assets: Option<String>,
    /// `// fallback: false` for the web client's SPA fallback.
    pub fallback: Option<bool>,
    /// `// static: at=/media dir=static cache=immutable`.
    pub static_dirs: Vec<(String, String, Option<String>)>,
    /// `// response-header: name=value` to assert on the response.
    pub response_headers: Vec<(String, String)>,
    /// `// output-type: text` when the body is not JSON.
    pub output_type: Option<String>,
}

pub fn corpus(kind: &str) -> Vec<PathBuf> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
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

pub fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

pub fn name(path: &Path) -> String {
    path.file_name()
        .expect("a file name")
        .to_string_lossy()
        .into_owned()
}

pub fn header(source: &str) -> Header {
    let mut header = Header::default();
    let mut output = false;
    header.source_line = source.lines().count() + 1;

    for (index, line) in source.lines().enumerate() {
        let Some(comment) = line.strip_prefix("//") else {
            header.source_line = index + 1;
            break;
        };

        let text = comment.strip_prefix(' ').unwrap_or(comment);

        if let Some(spec) = text.strip_prefix("spec:") {
            header.spec = Some(spec.trim().to_owned());
            output = false;
        } else if let Some(tags) = text.strip_prefix("tags:") {
            header.tags = tags.split_whitespace().map(ToOwned::to_owned).collect();
            output = false;
        } else if text == "output:" {
            output = true;
        } else if let Some(error) = text.strip_prefix("error:") {
            header.error = Some(error.trim().to_owned());
            output = false;
        } else if let Some(at) = text.strip_prefix("at:") {
            let at = at.trim();
            let (line, column) = at
                .split_once(':')
                .unwrap_or_else(|| panic!("`at:` must be `line:column`, found `{at}`"));
            header.at = Some((
                line.parse().expect("a line number"),
                column.parse().expect("a column number"),
            ));
            output = false;
        } else if let Some(input) = text.strip_prefix("input:") {
            header
                .input
                .push(input.strip_prefix(' ').unwrap_or(input).to_owned());
            output = false;
        } else if let Some(request) = text.strip_prefix("request:") {
            let request = request.trim();
            let (method, path) = request
                .split_once(' ')
                .unwrap_or_else(|| panic!("`request:` must be `METHOD /path`, found `{request}`"));
            header.request = Some((method.to_owned(), path.to_owned()));
            output = false;
        } else if let Some(status) = text.strip_prefix("status:") {
            header.status = Some(status.trim().parse().expect("an HTTP status"));
            output = false;
        } else if let Some(header_line) = text.strip_prefix("header:") {
            let header_line = header_line.trim();
            let (key, value) = header_line
                .split_once('=')
                .unwrap_or_else(|| panic!("`header:` must be `name=value`, found `{header_line}`"));
            header.headers.push((key.to_owned(), value.to_owned()));
            output = false;
        } else if let Some(assets) = text.strip_prefix("assets:") {
            header.assets = Some(assets.trim().to_owned());
            output = false;
        } else if let Some(fallback) = text.strip_prefix("fallback:") {
            header.fallback = Some(fallback.trim().parse().expect("a boolean"));
            output = false;
        } else if let Some(spec) = text.strip_prefix("static:") {
            let mut at = None;
            let mut dir = None;
            let mut cache = None;
            for part in spec.split_whitespace() {
                let (key, value) = part
                    .split_once('=')
                    .unwrap_or_else(|| panic!("`static:` part must be key=value, found `{part}`"));
                match key {
                    "at" => at = Some(value.to_owned()),
                    "dir" => dir = Some(value.to_owned()),
                    "cache" => cache = Some(value.to_owned()),
                    _ => panic!("unknown static key `{key}`"),
                }
            }
            header
                .static_dirs
                .push((at.expect("static.at"), dir.expect("static.dir"), cache));
            output = false;
        } else if let Some(header_line) = text.strip_prefix("response-header:") {
            let header_line = header_line.trim();
            let (key, value) = header_line
                .split_once('=')
                .unwrap_or_else(|| panic!("`response-header:` must be `name=value`"));
            header
                .response_headers
                .push((key.to_owned(), value.to_owned()));
            output = false;
        } else if let Some(output_type) = text.strip_prefix("output-type:") {
            header.output_type = Some(output_type.trim().to_owned());
            output = false;
        } else if output {
            header.output.push(text.to_owned());
        }
    }

    header
}

/// A case must say which part of the specification it checks.
pub fn assert_spec(path: &Path, header: &Header) {
    assert!(
        header.spec.is_some(),
        "{} has no `// spec:` line; every corpus case names the section it checks",
        name(path)
    );
}

/// Assert a `(line, column)` from a source offset.
pub fn line_column(source: &str, offset: usize) -> (usize, usize) {
    let mut line = 1;
    let mut column = 1;

    for (index, character) in source.char_indices() {
        if index >= offset {
            break;
        }
        if character == '\n' {
            line += 1;
            column = 1;
        } else {
            column += 1;
        }
    }

    (line, column)
}

/// Compile and run one expression as a program, returning the single console
/// line it writes or the VM error text.
pub async fn run_expression(locals: &str, expression: &str) -> Result<String, String> {
    use std::sync::Arc;

    use hola_bytecode::shared::Shared;
    use hola_compiler::compile_source_named_with;
    use hola_system::{ConsoleHost, MemoryConsole};
    use hola_vm::CancelFlag;

    use highorder_core::execute::{execute, ExecError, Limits};

    let locals = if locals.is_empty() {
        String::new()
    } else {
        format!("locals: {locals}")
    };

    let source =
        format!("Program {{ {locals} ConsoleOut {{ text: {{{{ str({expression}) }}}} }} }}");

    let compiled =
        compile_source_named_with(&source, "case.hola", &highorder_core::functions::standard())
            .map_err(|error| format!("compile: {}", error.render(&source)))?;

    let console = Shared::new(MemoryConsole::new());
    let app = highorder_core::App::from_file(compiled, None, |context| {
        ConsoleHost::new(console.clone()).install(context);
        hola_http::install(context);
    })
    .map_err(|error| format!("assemble: {error}"))?;

    match execute(Arc::new(app), CancelFlag::default(), Limits::unlimited()).await {
        Ok(_) => Ok(console
            .borrow()
            .expect("the console is not borrowed elsewhere")
            .output()
            .trim_end_matches('\n')
            .to_owned()),
        Err(ExecError::Vm(error)) => Err(error.to_string()),
        Err(other) => Err(other.to_string()),
    }
}
