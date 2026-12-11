//! Hola compiler: AST → `hola_bytecode` modules.
//!
//! The compiler owns the language-to-bytecode lowering and the entry table.
//! It lowers every command object into a `CallHost` instruction; the VM executes
//! the bytecode and `hola_system` provides the system object implementations.
//!
//! ```text
//! AstRoot ──compile──▶ CompiledFile { CompiledProgram { name, Unit } }
//!                                              │
//!                                              ▼
//!                                        hola_vm::Vm
//!                                              │ Call { hash }
//!                                              ▼
//!                                     hola_system::ConsoleHost
//! ```
//!
//! Dependency direction: this crate depends on `hola_parser` and
//! `hola_bytecode`, never on `hola_vm`. The VM and `hola_system` share the
//! bytecode contract without depending on each other.

mod compiler;
pub mod schema;
pub mod semantic;

use std::fmt;

use serde::{Deserialize, Serialize};

use hola_bytecode::unit::Unit;
use hola_parser::ast::{AstRoot, Span};
use hola_parser::error::SyntaxError;
use hola_parser::parser::Parser;
use hola_parser::position::LineOffsets;

pub use compiler::{compile, line_starts};

/// Which container a data declaration lives in (`docs/hola/data-model.md` §1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DataContainer {
    Memory,
    Session,
    Store,
}

/// One data declaration and the global slot it was compiled into.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DataDecl {
    pub address: String,
    pub container: DataContainer,
    pub slot: usize,
}

/// One compiled `Program` object.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompiledProgram {
    pub name: Option<String>,
    pub unit: Unit,
    pub data: Vec<DataDecl>,
}

impl CompiledProgram {
    /// The name the unit's entry is registered under.
    pub fn entry(&self) -> &str {
        self.name.as_deref().unwrap_or("main")
    }

    /// Whether this program was synthesized by the compiler (Page, Service,
    /// Modal, event handler or migration) rather than declared by the user.
    ///
    /// Synthetic programs are implementation detail: an input with only Pages
    /// is an application to serve, not a console `Program` to run.
    pub fn is_synthetic(&self) -> bool {
        self.name
            .as_deref()
            .is_some_and(|name| name.starts_with("__"))
    }
}

/// One declared `Page`, exposed as a synthetic render `Program`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageDecl {
    pub name: String,
    pub route: String,
    pub program: String,
    pub events: Vec<PageEventDecl>,
    /// `valid:` fields and their accepted values.
    pub valid: Vec<(String, Vec<String>)>,
    /// `refresh.interval` in seconds.
    pub refresh: Option<i64>,
    /// Input names declared by the page tree, used to filter event `values`.
    pub inputs: Vec<String>,
}

/// One `name`/`event` handler on a Page, exposed as a synthetic Program.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageEventDecl {
    pub name: String,
    pub event: String,
    pub program: String,
}

/// A `Serve.website` / `Serve.static` directory.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServeDirectory {
    pub at: String,
    pub from: Option<String>,
    pub path: Option<String>,
    pub fallback: bool,
    pub cache: Option<String>,
}

/// The single top-level `Serve` declaration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServeDecl {
    pub website: Option<ServeDirectory>,
    pub static_dir: Option<ServeDirectory>,
    pub websocket: bool,
}

/// One declared `Service` endpoint, exposed as a synthetic `Program`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceDecl {
    pub method: String,
    pub path: String,
    pub auth: String,
    pub program: String,
}

/// One declared `Modal`, exposed as a synthetic render `Program`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModalDecl {
    pub name: String,
    pub program: String,
}

/// One declared `Migration`, exposed as a synthetic batch `Program`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MigrationDecl {
    pub name: String,
    pub pause_ms: u64,
    pub program: String,
    /// The table `pending.from` reads; used for the empty-store baseline.
    pub table: String,
}

/// Result of compiling a Hola file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompiledFile {
    pub programs: Vec<CompiledProgram>,
    pub pages: Vec<PageDecl>,
    pub modals: Vec<ModalDecl>,
    pub services: Vec<ServiceDecl>,
    pub serve: Option<ServeDecl>,
    pub migrations: Vec<MigrationDecl>,
    pub warnings: Vec<String>,
}

impl CompiledFile {
    /// Whether the input declares a user-facing `Program`.
    ///
    /// `programs` also holds the synthetic Programs the compiler builds for
    /// pages, services, modals, events and migrations. A file which only has
    /// those is an application to serve, not something to run on the console.
    pub fn has_user_program(&self) -> bool {
        self.programs.iter().any(|program| !program.is_synthetic())
    }

    /// Whether the input describes something a server can serve.
    ///
    /// A migration-only input compiles (it has synthetic Programs) but is not an
    /// application; the CLI must tell the author to run `highorder migrate`.
    pub fn has_application(&self) -> bool {
        !self.pages.is_empty()
            || !self.modals.is_empty()
            || !self.services.is_empty()
            || self.serve.is_some()
    }
}

/// Everything a program is allowed to call.
///
/// A call site is checked against this list while compiling, so a command or
/// function nobody implements is an error where it is written rather than a
/// failure the first time that line runs. The list is built from the same
/// declarations the host installs from ([`hola_system::NAMES`],
/// [`hola_http::NAMES`], [`hola_bytecode::builtins::names`]), which is what
/// keeps the check and the installation from disagreeing.
///
/// This crate cannot build it: it must not depend on the host modules. The
/// caller which assembles an app does (`highorder_core::functions`).
#[derive(Debug, Clone, Default)]
pub struct FunctionRegistry {
    names: std::collections::BTreeSet<String>,
    /// Whether the check is switched off (`FunctionRegistry::unchecked`).
    permissive: bool,
}

impl FunctionRegistry {
    /// An empty registry: a program may call nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a name, dotted if it is namespaced (`fn.now`).
    pub fn allow(mut self, name: &str) -> Self {
        self.names.insert(name.to_owned());
        self
    }

    /// Add every name in `names`.
    pub fn allow_all<'a>(mut self, names: impl IntoIterator<Item = &'a str>) -> Self {
        for name in names {
            self.names.insert(name.to_owned());
        }

        self
    }

    /// Whether a program may call `name`.
    pub fn allows(&self, name: &str) -> bool {
        self.permissive || self.names.contains(name)
    }

    /// The names, sorted — for a message which lists what does exist.
    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.names.iter().map(String::as_str)
    }

    /// A registry which checks nothing.
    ///
    /// For tests of lowering, where the call targets are not the subject. Every
    /// real entry point (the CLI, the server) uses a built registry, so this is
    /// never the path a program takes.
    pub fn unchecked() -> Self {
        Self {
            permissive: true,
            ..Self::default()
        }
    }
}

/// Compile a source string into a [`CompiledFile`], without checking call
/// sites.
///
/// Used by tests of the lowering itself. A program which is going to run goes
/// through [`compile_source_with`], which is what rejects a call to a function
/// nothing implements.
pub fn compile_source(source: &str) -> Result<CompiledFile, CompileError> {
    compile_source_with(source, &FunctionRegistry::unchecked())
}

/// Compile a source string, checking every call site against `registry`.
pub fn compile_source_with(
    source: &str,
    registry: &FunctionRegistry,
) -> Result<CompiledFile, CompileError> {
    compile_source_named_with(source, "<source>", registry)
}

/// Compile a source string, recording `name` as the file a runtime error
/// should point at.
///
/// `run` and `serve` use this so a failure says `app.hola:12:5` rather than
/// `input.hola:12:5`; the `compile_source_with` form is for tests and callers
/// which genuinely have no file name.
pub fn compile_source_named_with(
    source: &str,
    name: &str,
    registry: &FunctionRegistry,
) -> Result<CompiledFile, CompileError> {
    let mut parser = Parser::new(source);
    let root = parser.parse().map_err(CompileError::from)?;
    let starts = compiler::line_starts(source);
    compiler::compile_with_source(&root, registry, name, starts)
}

/// Compile an already parsed [`AstRoot`], without checking call sites.
pub fn compile_root(root: &AstRoot) -> Result<CompiledFile, CompileError> {
    compile(root)
}

/// Compile an already parsed [`AstRoot`], checking every call site.
pub fn compile_checked(
    root: &AstRoot,
    registry: &FunctionRegistry,
) -> Result<CompiledFile, CompileError> {
    compiler::compile_with(root, registry)
}

/// Compile a set of `(file name, source)` inputs as one application.
///
/// The input order is irrelevant: declarations are collected from the merged
/// root before anything is lowered (`docs/hola/modules.md` §2). Each object
/// carries the file id it came from, which is what a runtime error names.
pub fn compile_sources(
    sources: &[(String, String)],
    registry: &FunctionRegistry,
) -> Result<CompiledFile, CompileError> {
    let mut root = AstRoot {
        objects: Vec::new(),
    };
    let mut files = Vec::with_capacity(sources.len());

    for (index, (name, source)) in sources.iter().enumerate() {
        let mut parser = Parser::new(source);
        let parsed = parser.parse().map_err(|error| {
            let error = CompileError::from(error);
            CompileError::new(format!("{name}:{}", error.render(source))).with_file(index as u32)
        })?;

        for mut object in parsed.objects {
            object.set_file(index as u32);
            root.objects.push(object);
        }

        files.push((name.clone(), compiler::line_starts(source)));
    }

    compiler::compile_with_sources(&root, registry, files)
}

impl CompiledFile {
    /// Select the program to run. `requested` is `--program`, if provided.
    pub fn select(&self, requested: Option<&str>) -> Result<&CompiledProgram, CompileError> {
        let index = self.select_index(requested)?;
        Ok(&self.programs[index])
    }

    /// Select the program to run, taking ownership of it.
    ///
    /// Used when an app is assembled once and every execution borrows it
    /// (`highorder_core::App`), so the bytecode is moved rather than copied.
    pub fn into_selected(
        mut self,
        requested: Option<&str>,
    ) -> Result<CompiledProgram, CompileError> {
        let index = self.select_index(requested)?;
        Ok(self.programs.remove(index))
    }

    /// The index the selection rules pick, which both selectors share so the
    /// borrowed and the owned form can never disagree.
    fn select_index(&self, requested: Option<&str>) -> Result<usize, CompileError> {
        // Synthetic programs exist for Pages, Services, Modals, events and
        // migrations. They are selectable by their internal name, but an
        // unrequested selection means "the user's Program" and must ignore them.
        let user = self
            .programs
            .iter()
            .enumerate()
            .filter_map(|(index, program)| (!program.is_synthetic()).then_some(index))
            .collect::<Vec<_>>();

        let available = user
            .iter()
            .filter_map(|&index| self.programs[index].name.as_deref())
            .collect::<Vec<_>>()
            .join(", ");

        let Some(requested) = requested else {
            return match user.as_slice() {
                [] => Err(CompileError::new(
                    "no Program entry found; serve the application instead",
                )),
                [index] => Ok(*index),
                _ => Err(CompileError::new(format!(
                    "multiple programs; use --program <name>. available: {available}"
                ))),
            };
        };

        if let Some(index) = self
            .programs
            .iter()
            .position(|program| program.name.as_deref() == Some(requested))
        {
            return Ok(index);
        }

        if user.is_empty() {
            return Err(CompileError::new(
                "no Program entry found; serve the application instead",
            ));
        }

        if let [index] = user.as_slice() {
            if self.programs[*index].name.is_none() {
                return Err(CompileError::new(format!(
                    "this file has a single unnamed Program; run without `--program` (requested `{requested}`)"
                )));
            }
        }

        Err(CompileError::new(format!(
            "program `{requested}` not found; available: {available}"
        )))
    }
}

/// Compile-time error.
#[derive(Debug, Clone)]
pub struct CompileError {
    pub message: String,
    /// Where in the source the problem is, when the parser or the lowering
    /// knows. A byte range, as `hola_parser` records it.
    pub span: Option<Span>,
    /// The input file the span belongs to, for multi-file compilation.
    pub file: Option<u32>,
}

impl CompileError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            span: None,
            file: None,
        }
    }

    /// Attach the source range the problem is about.
    ///
    /// When the range is empty — a problem with a whole object rather than with
    /// a token — `fallback` is used, so a message still points somewhere.
    pub fn at(mut self, span: Span, fallback: Span) -> Self {
        let span = if span.is_empty() { fallback } else { span };
        self.span = Some(span);
        self
    }

    /// Attach the input file the span belongs to.
    pub fn with_file(mut self, file: u32) -> Self {
        if self.file.is_none() {
            self.file = Some(file);
        }

        self
    }

    /// Render with a list of `(name, source)` pairs, choosing the file the
    /// error names.
    pub fn render_sources(&self, sources: &[(String, String)]) -> String {
        let Some(span) = self.span else {
            return self.message.clone();
        };

        let name = self
            .file
            .and_then(|file| sources.get(file as usize))
            .map(|(name, _)| name.as_str())
            .unwrap_or("<source>");

        let source = self
            .file
            .and_then(|file| sources.get(file as usize))
            .map(|(_, source)| source.as_str())
            .unwrap_or("");

        let offsets = LineOffsets::new(source);

        format!(
            "{}:{}:{}: {}",
            name,
            offsets.line(span.start),
            offsets.column(span.start),
            self.message
        )
    }

    /// The message with `line:column`, when the span is known.
    pub fn render(&self, source: &str) -> String {
        let Some(span) = self.span else {
            return self.message.clone();
        };

        let offsets = LineOffsets::new(source);

        format!(
            "{}:{}: {}",
            offsets.line(span.start),
            offsets.column(span.start),
            self.message
        )
    }
}

impl From<SyntaxError> for CompileError {
    fn from(error: SyntaxError) -> Self {
        Self {
            message: error.message,
            span: Some(error.span),
            file: None,
        }
    }
}

impl fmt::Display for CompileError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for CompileError {}

#[cfg(test)]
mod tests {
    use super::*;
    use hola_bytecode::unit::Unit;

    /// A file with one empty unit per name; selection only reads the names.
    fn file(names: &[Option<&str>]) -> CompiledFile {
        CompiledFile {
            programs: names
                .iter()
                .map(|name| CompiledProgram {
                    name: name.map(str::to_owned),
                    unit: Unit::new(),
                    data: Vec::new(),
                })
                .collect(),
            pages: Vec::new(),
            modals: Vec::new(),
            services: Vec::new(),
            serve: None,
            migrations: Vec::new(),
            warnings: Vec::new(),
        }
    }

    #[test]
    fn the_owned_selector_picks_the_same_program_as_the_borrowed_one() {
        let borrowed = file(&[Some("hello"), Some("bye")])
            .select(Some("bye"))
            .expect("select")
            .name
            .clone();

        let owned = file(&[Some("hello"), Some("bye")])
            .into_selected(Some("bye"))
            .expect("into_selected")
            .name;

        assert_eq!(borrowed, owned);
        assert_eq!(owned.as_deref(), Some("bye"));
    }

    #[test]
    fn the_owned_selector_reports_the_same_errors() {
        let borrowed = file(&[Some("hello"), Some("bye")])
            .select(Some("nope"))
            .expect_err("unknown program")
            .message;

        let owned = file(&[Some("hello"), Some("bye")])
            .into_selected(Some("nope"))
            .expect_err("unknown program")
            .message;

        assert_eq!(borrowed, owned);
    }

    #[test]
    fn an_unrequested_selection_ignores_synthetic_programs() {
        let mixed = file(&[Some("__page__home"), Some("main")]);
        let selected = mixed
            .select(None)
            .expect("the user Program should be selected");

        assert_eq!(selected.name.as_deref(), Some("main"));

        let error = file(&[Some("__page__home")])
            .select(None)
            .expect_err("a synthetic Program is not a console entry");
        assert!(
            error.message.contains("no Program entry"),
            "{}",
            error.message
        );
    }

    #[test]
    fn the_owned_selector_keeps_the_single_unnamed_rules() {
        assert!(file(&[None]).into_selected(None).is_ok());

        let error = file(&[None])
            .into_selected(Some("hello"))
            .expect_err("a single unnamed program cannot be selected by name");

        assert!(error.message.contains("unnamed"), "{}", error.message);
    }
}
