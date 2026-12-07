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

use std::fmt;

use hola_bytecode::unit::Unit;
use hola_parser::ast::AstRoot;
use hola_parser::parser::Parser;

pub use compiler::compile;

/// One compiled `Program` object.
#[derive(Debug)]
pub struct CompiledProgram {
    pub name: Option<String>,
    pub unit: Unit,
}

impl CompiledProgram {
    /// The name the unit's entry is registered under.
    pub fn entry(&self) -> &str {
        self.name.as_deref().unwrap_or("main")
    }
}

/// Result of compiling a Hola file.
#[derive(Debug)]
pub struct CompiledFile {
    pub programs: Vec<CompiledProgram>,
    pub warnings: Vec<String>,
}

/// Compile a source string into a [`CompiledFile`].
pub fn compile_source(source: &str) -> Result<CompiledFile, CompileError> {
    let mut parser = Parser::new(source);
    let root = parser.parse().map_err(CompileError::new)?;
    compile(&root)
}

/// Compile an already parsed [`AstRoot`].
pub fn compile_root(root: &AstRoot) -> Result<CompiledFile, CompileError> {
    compile(root)
}

impl CompiledFile {
    /// Select the program to run. `requested` is `--program`, if provided.
    pub fn select(&self, requested: Option<&str>) -> Result<&CompiledProgram, CompileError> {
        if self.programs.is_empty() {
            return Err(CompileError::new(
                "no Program entry found; use `highorder serve` for Page-based apps",
            ));
        }

        if self.programs.len() == 1 {
            let program = &self.programs[0];

            return match (requested, program.name.as_deref()) {
                (Some(requested), Some(name)) if requested == name => Ok(program),
                (Some(requested), Some(name)) => {
                    Err(CompileError::new(format!(
                        "program `{requested}` not found; available: {name}"
                    )))
                }
                (Some(requested), None) => Err(CompileError::new(format!(
                    "this file has a single unnamed Program; run without `--program` (requested `{requested}`)"
                ))),
                (None, _) => Ok(program),
            };
        }

        let available = self
            .programs
            .iter()
            .filter_map(|program| program.name.as_deref())
            .collect::<Vec<_>>()
            .join(", ");

        let Some(requested) = requested else {
            return Err(CompileError::new(format!(
                "multiple programs; use --program <name>. available: {available}"
            )));
        };

        self.programs
            .iter()
            .find(|program| program.name.as_deref() == Some(requested))
            .ok_or_else(|| {
                CompileError::new(format!(
                    "program `{requested}` not found; available: {available}"
                ))
            })
    }
}

/// Compile-time error.
#[derive(Debug, Clone)]
pub struct CompileError {
    pub message: String,
}

impl CompileError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for CompileError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for CompileError {}
