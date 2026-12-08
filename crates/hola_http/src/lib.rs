//! Hola system objects which reach the network.
//!
//! This crate is deliberately separate from `hola_system`: that one is the
//! console and the CLI links it unconditionally, while a network client brings a
//! transport (`hyper`) and a runtime (`tokio`). An app which does not need the
//! network should not link it.
//!
//! ```text
//! hola_bytecode ◀── hola_http ──▶ hyper / tokio
//! ```
//!
//! The objects here follow the same contract as every other system object: they
//! are handed the stack and a `HostCtx`, they do their work off the machine's
//! thread when it can block, and they hand back **one** value which the machine
//! waits for (`docs/hola/vm-architecture.md` §2.5).

mod client;
mod fetch;
pub mod json;

pub use client::{ClientError, HttpClient, RequestSpec, Response};
pub use fetch::{install, install_with, DEFAULT_TIMEOUT, FETCH, NAMES};
