//! Shared Hola bytecode format.
//!
//! This crate defines the contract between the compiler, the VM and the system
//! host. It contains no execution logic — the execution loop, call frames,
//! futures and diagnostics all live in `hola_vm`.
//!
//! ```text
//! hola_compiler ──▶ hola_bytecode ◀── hola_vm
//!                          ▲
//!                    hola_system
//! ```
//!
//! # Layout (mirrors rune's `runtime`)
//!
//! | module | contents |
//! |---|---|
//! | [`inst`] | `Inst`/`Kind`/`InstValue`/`Address`/`Output` (replaces `opcode.rs`) |
//! | [`unit`] | `Unit`/`Logic`/`UnitFn`/`Call`/`ArrayUnit` (replaces `module.rs`) |
//! | [`const_value`] | the unit's constant pool |
//! | [`panic`] | statically known panic reasons |
//! | [`value`] | `Value`/`Inline`/`AnyObj` and the shared containers |
//! | [`stack`] | the value stack, partitioned into call frames |
//! | [`error`] | `VmError`/`VmErrorKind` |
//! | [`registry`] | every documented object: category, status and spec anchor |
//! | [`regex`] | the linear-time pattern subset and its cache |
//! | [`handler`] | native functions + `RuntimeContext` |
//! | [`host`] | `HostCtx`, the capabilities a native function is given |
//! | [`shared`] | shared ownership with checked borrowing |
//! | [`dismantle`] | taking a graph of values apart without recursing |
//! | [`depth`] | bounds on how deeply values and executions may nest |

pub mod any_obj;
pub mod builtins;
pub mod const_value;
pub mod convert;
pub mod depth;
pub mod dismantle;
pub mod error;
pub mod handler;
pub mod host;
pub mod inst;
pub mod panic;
pub mod protocol_impl;
pub mod regex;
pub mod registry;
pub mod shared;
pub mod stack;
pub mod unit;
pub mod value;

pub use hola_core::{Hash, Hasher, Map, Protocol, Span, Type};
