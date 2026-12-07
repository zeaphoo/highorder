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
pub mod cancel;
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

pub use budget::Budget;
pub use cancel::CancelFlag;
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

/// The machine, and everything a request task holds, has to be `Send`: an
/// execution is driven inside a `tokio` task, and the driver may resume it on
/// another worker thread (see `docs/hola/vm-architecture.md` §0). These fail
/// the build if a field stops being `Send`/`Sync`.
const _: () = {
    const fn assert_send<T: Send>() {}
    const fn assert_send_sync<T: Send + Sync>() {}

    assert_send::<Vm>();
    assert_send::<VmExecution<Vm>>();
    assert_send::<crate::awaited::Awaited>();
    assert_send::<Function>();
    assert_send::<Future>();
    assert_send::<Stream>();
    assert_send::<Generator>();
    assert_send::<Select>();
    assert_send_sync::<Globals>();
    assert_send_sync::<hola_bytecode::handler::RuntimeContext>();
    assert_send_sync::<hola_bytecode::value::Value>();
};
