//! HighOrder core runtime.
//!
//! Real functionality lives here: the application router, the HTTP server and
//! the `run` pipeline. Command line front-ends (see the `highorder` crate) are
//! thin wrappers around this crate.

pub mod app;
pub mod config;
pub mod execute;
pub mod functions;
pub mod router;
pub mod run;
pub mod server;
pub mod source;
pub mod state;

pub use app::{App, AppError};
pub use config::ServerConfig;
pub use execute::{execute, execute_with_data, execute_with_data_status, ExecError, Limits};
pub use functions::standard;
pub use router::router;
pub use run::{run_file, run_file_with_console, RunError, RunOptions};
pub use server::{serve, shutdown_signal};
pub use source::load_input;
pub use state::AppState;
