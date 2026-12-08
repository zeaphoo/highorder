//! Hola parser: source -> `AstRoot`.
//!
//! This crate is the front end of the one compiler chain:
//!
//! ```text
//! source ──tokenizer──▶ tokens ──parser──▶ AstRoot ──hola_compiler──▶ Unit
//! ```
//!
//! It stops at the syntax tree. Lowering a tree into bytecode belongs to
//! `hola_compiler`, and nothing here knows about values, objects or the
//! machine.
//!
//! # Spans
//!
//! Every node in the tree carries a byte range ([`ast::Span`]), for two
//! consumers: a diagnostic which says *where*, and the editor, whose syntax
//! tree must cover the text it came from. Errors carry one too
//! ([`error::SyntaxError`]).
//!
//! # One implementation, two consumers
//!
//! The editor (`packages/codemirror-hola`) is meant to run *this* parser,
//! compiled to WebAssembly, rather than a grammar of its own — the grammar it
//! had drifted three syntax generations before it was retired. Both sides are
//! checked against the corpus in `tests/syntax/`, so "the editor disagrees with
//! the runtime" is a failing test.

pub mod ast;
pub mod error;
pub mod expression_parser;
pub mod name_transform;
pub mod parser;
pub mod position;
pub mod token_stream;
pub mod tokenizer;
