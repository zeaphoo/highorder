//! Hola core contracts.
//!
//! This crate holds the pieces which the compiler, the bytecode format, the VM
//! and the system host all need to agree on, and which must not depend on any
//! of them:
//!
//! - [`Hash`]: stable 64-bit identifiers for types, functions and items.
//! - [`Protocol`]: the operator/index/iterator/… hook names a type can
//!   implement (mirrors rune's `rune-core::protocol`).
//! - [`Span`]: source locations attached to bytecode for diagnostics.
//!
//! ```text
//! hola_core  ◀──  hola_bytecode  ◀──  hola_compiler / hola_vm / hola_system
//! ```

pub mod hash;
pub mod protocol;
pub mod span;

pub use self::hash::{Hash, Hasher, IntoHash, Map, ToTypeHash, Type};
pub use self::protocol::Protocol;
pub use self::span::Span;
