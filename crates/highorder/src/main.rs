//! HighOrder command line tool.
//!
//! This binary only handles argument parsing and logging. Everything else is
//! implemented in `highorder_core`.

use std::path::PathBuf;

use clap::{Parser, Subcommand};
use highorder_core::{RunOptions, ServerConfig};
use tracing_subscriber::EnvFilter;

/// HighOrder command line tool.
#[derive(Debug, Clone, Parser)]
#[command(name = "highorder", version, about = "HighOrder command line tool")]
struct Cli {
    /// Run a Hola file instead of starting the HTTP server.
    #[command(subcommand)]
    command: Option<Command>,

    /// Host to bind the HTTP server to (IP address or host name).
    #[arg(long, value_name = "HOST", default_value = "127.0.0.1")]
    host: String,

    /// Port to bind the HTTP server to.
    #[arg(short, long, value_name = "PORT", default_value_t = 8080)]
    port: u16,

    /// Log filter, e.g. "info", "debug" or "highorder_core=trace".
    #[arg(long, value_name = "FILTER", default_value = "info")]
    log: String,

    /// Hola file or directory served by `POST /run`.
    #[arg(long, value_name = "PATH")]
    program: Option<PathBuf>,

    /// Directory of the built web client, served on `/`.
    #[arg(long, value_name = "DIR")]
    assets: Option<PathBuf>,

    /// JSON file backing the Store for the HTTP server.
    #[arg(long, value_name = "PATH")]
    store: Option<PathBuf>,
}

#[derive(Debug, Clone, Subcommand)]
enum Command {
    /// Read, parse, select and execute a Hola file.
    Run {
        /// Path to a `.hola` file or a directory of them.
        file: PathBuf,

        /// Program name when the file has multiple top-level Programs.
        #[arg(long, value_name = "NAME")]
        program: Option<String>,

        /// JSON file for the cross-execution session snapshot.
        #[arg(long, value_name = "PATH")]
        session: Option<PathBuf>,

        /// JSON file for the cross-execution store snapshot.
        #[arg(long, value_name = "PATH")]
        store: Option<PathBuf>,
    },

    /// Run declared migrations against a JSON store snapshot.
    Migrate {
        /// Path to a `.hola` file or a directory of them.
        file: PathBuf,

        /// JSON file holding the store snapshot.
        #[arg(long, value_name = "PATH")]
        store: PathBuf,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();

    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::new(cli.log))
        .init();

    match cli.command {
        Some(Command::Run {
            file,
            program,
            session,
            store,
        }) => {
            let options = RunOptions {
                file: &file,
                program: program.as_deref(),
                session: session.as_deref(),
                store: store.as_deref(),
            };

            match highorder_core::run_file(options).await {
                Ok(0) => Ok(()),
                Ok(code) => std::process::exit(code),
                Err(error) => {
                    eprintln!("error: {}", error.message);
                    std::process::exit(error.code);
                }
            }
        }
        Some(Command::Migrate { file, store }) => {
            let inputs = highorder_core::load_input(&file).map_err(anyhow::Error::msg)?;
            let mut snapshot = highorder_core::load_snapshot(Some(&store))
                .map_err(|error| anyhow::anyhow!(error.message))?;

            let reports = highorder_core::run_migrations(&inputs, &mut snapshot)
                .await
                .map_err(anyhow::Error::msg)?;
            print!("{}", highorder_core::render_migrations(&reports));

            highorder_core::save_snapshot(Some(&store), &snapshot)
                .map_err(|error| anyhow::anyhow!(error.message))?;
            Ok(())
        }
        None => {
            let config = ServerConfig::new(cli.host, cli.port);

            let config = match cli.program {
                Some(program) => config.with_program(program),
                None => config,
            };

            let config = match cli.assets {
                Some(assets) => config.with_assets(assets),
                None => config,
            };

            let config = match cli.store {
                Some(store) => config.with_store(store),
                None => config,
            };

            highorder_core::serve(config).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn host_and_port_are_parsed_from_flags() {
        let cli = Cli::try_parse_from(["highorder", "--host", "0.0.0.0", "--port", "9000"])
            .expect("args should parse");
        assert_eq!(cli.host, "0.0.0.0");
        assert_eq!(cli.port, 9000);
    }

    #[test]
    fn assets_flag_is_optional() {
        let cli = Cli::try_parse_from(["highorder"]).expect("args should parse");
        assert!(cli.assets.is_none());

        let cli = Cli::try_parse_from(["highorder", "--assets", "apps/webapp/dist"])
            .expect("args should parse");
        assert_eq!(
            cli.assets.as_deref(),
            Some(std::path::Path::new("apps/webapp/dist"))
        );
    }

    #[test]
    fn defaults_are_loopback_8080() {
        let cli = Cli::try_parse_from(["highorder"]).expect("args should parse");
        assert!(cli.command.is_none());
        assert_eq!(cli.host, "127.0.0.1");
        assert_eq!(cli.port, 8080);
        assert_eq!(cli.log, "info");
    }

    #[test]
    fn the_served_program_is_a_flag() {
        let cli = Cli::try_parse_from(["highorder", "--program", "examples/hello.hola"])
            .expect("the flag should parse");

        assert_eq!(cli.program, Some(PathBuf::from("examples/hello.hola")));

        // The `run` subcommand keeps its own `--program <NAME>`; the two must
        // not be confused, which is why one is a flag and the other belongs to
        // the subcommand.
        let cli = Cli::try_parse_from([
            "highorder",
            "run",
            "examples/multi.hola",
            "--program",
            "bye",
        ])
        .expect("the subcommand flag should parse");

        assert!(cli.program.is_none());
    }

    #[test]
    fn run_subcommand_parses_file_and_program() {
        let cli = Cli::try_parse_from([
            "highorder",
            "run",
            "examples/multi.hola",
            "--program",
            "hello",
        ])
        .expect("args should parse");

        match cli.command {
            Some(Command::Run {
                file,
                program,
                session,
                store,
            }) => {
                assert_eq!(file, PathBuf::from("examples/multi.hola"));
                assert_eq!(program.as_deref(), Some("hello"));
                assert!(session.is_none());
                assert!(store.is_none());
            }
            other => panic!("expected run subcommand, got {other:?}"),
        }
    }
}
