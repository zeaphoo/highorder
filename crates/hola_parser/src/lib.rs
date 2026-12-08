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
//! The editor (CodeMirror) has a grammar of its own in
//! `packages/codemirror-hola`; it exists for highlighting, is not the
//! authority for what a program means, and is expected to drift only in ways
//! which do not change how a program runs.


pub mod ast;
pub mod tokenizer;
pub mod parser;
pub mod expression_parser;
pub mod position;
pub mod token_stream;
pub mod error;
pub mod name_transform;
