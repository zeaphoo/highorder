//! The Hola virtual machine.
//!
//! A machine is an instruction pointer, a stack partitioned into call frames,
//! the unit it is executing, the native functions it can call and the global
//! slots it can read. The design mirrors rune's runtime; the deliberate
//! differences are listed in `docs/hola/vm-architecture.md` §6.
//!
//! ```text
//! hola_compiler ──▶ hola_bytecode ◀── hola_vm
//!                          ▲              │
//!                    hola_system ─────────┘  (installs handlers)
//! ```
//!
//! Migration phases: P1 (call frames, functions, control flow) and P2 (panic
//! values, unwinding, diagnostics) are in place; P3 adds protocol dispatch, P4
//! closures, P5 the async family. See `docs/hola/vm-migration.md`.

pub mod awaited;
pub mod budget;
pub mod format;
pub mod function;
pub mod future;
pub mod generator;
pub mod globals;
pub mod isolated;
pub mod protocol_caller;
pub mod select;
pub mod stream;
pub mod vm;
pub mod vm_diagnostics;
pub mod vm_execution;
pub mod vm_halt;

pub use function::Function;
pub use future::Future;
pub use generator::Generator;
pub use globals::Globals;
pub use hola_bytecode::error::{TraceFrame, VmError, VmErrorKind};
pub use hola_bytecode::panic::{Panic, PanicReason};
pub use isolated::Isolated;
pub use protocol_caller::{NoVm, ProtocolCaller};
pub use select::Select;
pub use stream::Stream;
pub use vm::{CallFrame, Vm, VmHalt};
pub use vm_diagnostics::VmDiagnostics;
pub use vm_execution::{ExecutionState, GeneratorState, VmExecution, VmOutcome, VmResume};
