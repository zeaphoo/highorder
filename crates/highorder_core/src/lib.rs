//! HighOrder core runtime.
//!
//! Real functionality lives here: the application router, the HTTP server and
//! the `run` pipeline. Command line front-ends (see the `highorder` crate) are
//! thin wrappers around this crate.

pub mod app;
pub mod artifact;
pub mod config;
pub mod execute;
pub mod failure;
pub mod functions;
pub mod migration;
pub mod router;
pub mod run;
pub mod server;
pub mod source;
pub mod state;
pub mod store;

pub use app::{App, AppError};
pub use artifact::{build as build_artifact, load_compiled, ArtifactReport, LoadedInput};
pub use config::ServerConfig;
pub use execute::{
    execute, execute_with_data, execute_with_data_status, execute_with_effects_status,
    execute_with_event_status, ExecError, Limits,
};
pub use failure::{execution_error, FailureLocation, FailureReport};
pub use functions::standard;
pub use migration::{
    render as render_migrations, run_migrations, run_migrations_compiled, MigrationReport,
};
pub use router::router;
pub use run::{
    load_snapshot, run_file, run_file_with_console, save_snapshot, RunError, RunErrorKind,
    RunOptions,
};
pub use server::{serve, shutdown_signal};
pub use source::load_input;
pub use state::AppState;
pub use state::{ModalApp, PageApp, PageEventApp, ServiceApp};
pub use store::{JsonStore, MemoryStore, StoreBackend, StoreError, StoreLock};
