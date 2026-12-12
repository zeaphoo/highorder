//! HighOrder core runtime.
//!
//! Real functionality lives here: the application router, the HTTP server and
//! the `run` pipeline. Command line front-ends (see the `highorder` crate) are
//! thin wrappers around this crate.

pub mod app;
pub mod artifact;
pub mod auth;
pub mod config;
pub mod describe;
pub mod execute;
pub mod failure;
pub mod functions;
pub mod migration;
pub mod router;
pub mod run;
pub mod server;
pub mod sessions;
pub mod source;
pub mod state;
pub mod store;

pub use app::{App, AppError};
pub use artifact::{build as build_artifact, load_compiled, ArtifactReport, LoadedInput};
pub use auth::Identity;
pub use config::ServerConfig;
pub use describe::{
    describe, InputMode, InputSummary, PageSummary, ProgramSummary, ServeSummary, ServiceSummary,
};
pub use execute::{
    execute, execute_with_data, execute_with_data_status, execute_with_data_status_user,
    execute_with_effects_status, execute_with_effects_status_user, execute_with_event_status,
    execute_with_event_status_user, ExecError, Limits,
};
pub use failure::{execution_error, execution_error_public, FailureLocation, FailureReport};
pub use functions::standard;
/// The VM's cancellation flag, re-exported so a host can stop a console run
/// without depending on `hola_vm` directly.
pub use hola_vm::CancelFlag;
pub use migration::{
    render as render_migrations, run_migrations, run_migrations_compiled, MigrationReport,
};
pub use router::router;
pub use run::{
    load_snapshot, run_file, run_file_with_console, run_file_with_console_and_cancel,
    save_snapshot, RunError, RunErrorKind, RunOptions,
};
pub use server::{serve, serve_with, shutdown_signal, ServeHandle};
pub use sessions::{
    backend_for as session_backend_for, JsonSessionBackend, SessionBackend, SessionRecord,
    SqliteSessionBackend,
};
pub use source::load_input;
pub use state::AppState;
pub use state::{ModalApp, PageApp, PageEventApp, ServiceApp};
pub use store::{
    backend_for, JsonStore, MemoryStore, SqliteStore, StoreBackend, StoreError, StoreLock,
};
