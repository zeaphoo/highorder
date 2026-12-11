//! HighOrder command line tool.
//!
//! This binary only handles argument parsing and logging. Everything else is
//! implemented in `highorder_core`.
//!
//! There is one positional input and one explicit mode switch:
//!
//! ```text
//! highorder app.hola                 # only a Program: console; otherwise: server
//! highorder app.hola --program main  # name a Program: console, even inside an app
//! highorder app.hola --serve         # force the server even for a Program-only input
//! highorder app.hola --watch         # re-run or restart when an input changes
//! highorder shop/                    # same rule for every file in the directory
//! highorder                          # serve, but load no application
//! highorder build app.hola            # validate and write app.hob
//! highorder migrate app.hola --store data.json
//! ```
//!
//! `run` and `serve` are not subcommands: the input decides, `--program`
//! selects a console entry, and `--serve` forces the server. An application
//! wins over a console Program when a tree declares both and no Program is
//! named.

use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::{Parser, Subcommand};
use highorder_core::{RunOptions, ServerConfig};
use tracing_subscriber::EnvFilter;

/// HighOrder command line tool.
#[derive(Debug, Clone, Parser)]
#[command(name = "highorder", version, about = "HighOrder command line tool")]
struct Cli {
    /// Compilation input: a `.hola` file or a directory of them.
    #[arg(value_name = "INPUT")]
    input: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Command>,

    /// Start the HTTP server even when the input has only a Program.
    #[arg(long)]
    serve: bool,

    /// Re-run a Program or restart the server when an input changes.
    #[arg(long)]
    watch: bool,

    /// Program name when the input has multiple top-level Programs.
    #[arg(long, value_name = "NAME")]
    program: Option<String>,

    /// JSON file for the cross-execution session snapshot.
    #[arg(long, value_name = "PATH")]
    session: Option<PathBuf>,

    /// JSON file backing the Store (console runs and the HTTP server).
    #[arg(long, value_name = "PATH")]
    store: Option<PathBuf>,

    /// JSON file backing the HTTP server's session table.
    #[arg(long, value_name = "PATH")]
    session_store: Option<PathBuf>,

    /// Host to bind the HTTP server to (IP address or host name).
    #[arg(long, value_name = "HOST", default_value = "127.0.0.1")]
    host: String,

    /// Port to bind the HTTP server to.
    #[arg(short, long, value_name = "PORT", default_value_t = 8080)]
    port: u16,

    /// Log filter, e.g. "info", "debug" or "highorder_core=trace".
    #[arg(long, value_name = "FILTER", default_value = "info")]
    log: String,

    /// Directory of the built web client, served on `/`.
    #[arg(long, value_name = "DIR")]
    assets: Option<PathBuf>,

    /// Maximum request body in bytes (server).
    #[arg(long, value_name = "BYTES", default_value_t = 1024 * 1024)]
    max_body: usize,

    /// Maximum summed request header bytes (server).
    #[arg(long, value_name = "BYTES", default_value_t = 32 * 1024)]
    max_header: usize,

    /// Maximum number of request headers (server).
    #[arg(long, value_name = "COUNT", default_value_t = 100)]
    max_headers: usize,

    /// Mark session cookies Secure (use when serving over HTTPS).
    #[arg(long)]
    cookie_secure: bool,

    /// Allow API calls from this origin (repeatable; same-origin is always allowed).
    #[arg(long, value_name = "ORIGIN")]
    allow_origin: Vec<String>,

    /// Shared secret required in `X-HighOrder-Auth` before identity headers are trusted.
    #[arg(long, value_name = "TOKEN")]
    auth_token: Option<String>,
}

#[derive(Debug, Clone, Subcommand)]
enum Command {
    /// Compile an input and write a single-file build artifact.
    Build {
        /// Path to a `.hola` file or a directory of them.
        input: PathBuf,

        /// Output path; defaults to the input with a `.hob` extension.
        #[arg(short, long, value_name = "PATH")]
        output: Option<PathBuf>,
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
        .with_env_filter(EnvFilter::new(cli.log.clone()))
        .init();

    if cli.watch && cli.command.is_some() {
        anyhow::bail!("--watch only applies to running an INPUT; build and migrate are one-shot");
    }

    match cli.command {
        Some(Command::Build { input, output }) => {
            let output = output.unwrap_or_else(|| highorder_core::artifact::default_path(&input));
            let report =
                highorder_core::build_artifact(&input, &output).map_err(anyhow::Error::msg)?;
            println!(
                "{}",
                highorder_core::artifact::render_report(&input, &output, &report)
            );
            return Ok(());
        }
        Some(Command::Migrate { file, store }) => {
            let loaded = highorder_core::load_compiled(&file, &highorder_core::standard())
                .map_err(anyhow::Error::msg)?;
            let _store_lock = highorder_core::StoreLock::acquire(&store)
                .map_err(|error| anyhow::anyhow!(error.to_string()))?;
            let backend = highorder_core::backend_for(&store)
                .map_err(|error| anyhow::anyhow!(error.to_string()))?;
            let mut snapshot = backend
                .load()
                .map_err(|error| anyhow::anyhow!(error.to_string()))?;

            let reports = highorder_core::run_migrations_compiled(&loaded.compiled, &mut snapshot)
                .await
                .map_err(anyhow::Error::msg)?;
            print!("{}", highorder_core::render_migrations(&reports));

            backend
                .save(&snapshot)
                .map_err(|error| anyhow::anyhow!(error.to_string()))?;
            return Ok(());
        }
        None => {}
    }

    if cli.input.is_none() && cli.program.is_some() {
        anyhow::bail!("--program needs an INPUT file or directory");
    }
    if cli.serve && cli.program.is_some() {
        anyhow::bail!("--program only selects a console Program; do not combine it with --serve");
    }
    if cli.serve && cli.session.is_some() {
        anyhow::bail!("--session only applies to console runs; do not combine it with --serve");
    }

    if cli.watch {
        if cli.input.is_none() {
            anyhow::bail!("--watch needs an INPUT file or directory");
        }
        return watch(&cli).await;
    }

    let Some(input) = cli.input.as_deref() else {
        return serve(&cli).await;
    };

    if cli.serve {
        return serve(&cli).await;
    }

    let options = RunOptions {
        file: input,
        program: cli.program.as_deref(),
        session: cli.session.as_deref(),
        store: cli.store.as_deref(),
    };

    match highorder_core::run_file(options).await {
        Ok(0) => Ok(()),
        Ok(code) => std::process::exit(code),
        // Page/Service/Serve inputs are applications. Serving them is the
        // default even when they also declare a Program.
        Err(error) if error.needs_server() => serve(&cli).await,
        Err(error) => {
            eprintln!("error: {}", error.message);
            std::process::exit(error.code);
        }
    }
}

/// Poll an input until its content fingerprint changes.
async fn wait_for_change(input: &Path, previous: u64) -> u64 {
    loop {
        tokio::time::sleep(Duration::from_millis(250)).await;

        // A half-written file, a deleted directory or an editor's rename must
        // not stop the watcher: the next poll sees the settled state.
        match highorder_core::source::fingerprint(input) {
            Ok(next) if next != previous => return next,
            Ok(_) => {}
            Err(_) => {}
        }
    }
}

/// Run a server until the input changes; `None` means the server shut down.
async fn serve_until_change(cli: &Cli, input: &Path, stamp: u64) -> anyhow::Result<Option<u64>> {
    let server = serve(cli);
    tokio::pin!(server);

    tokio::select! {
        result = &mut server => {
            result?;
            Ok(None)
        }
        next = wait_for_change(input, stamp) => {
            eprintln!("change detected; restarting");
            Ok(Some(next))
        }
    }
}

/// Watch an input: console runs repeat, a server restarts, errors keep watching.
async fn watch(cli: &Cli) -> anyhow::Result<()> {
    let Some(input) = cli.input.as_deref() else {
        anyhow::bail!("--watch needs an INPUT file or directory");
    };

    let mut stamp = highorder_core::source::fingerprint(input).map_err(anyhow::Error::msg)?;

    loop {
        if cli.serve {
            match serve_until_change(cli, input, stamp).await? {
                Some(next) => stamp = next,
                None => return Ok(()),
            }
            continue;
        }

        let options = RunOptions {
            file: input,
            program: cli.program.as_deref(),
            session: cli.session.as_deref(),
            store: cli.store.as_deref(),
        };

        match highorder_core::run_file(options).await {
            Ok(0) => {}
            Ok(code) => eprintln!("program exited with status {code}; watching for changes"),
            Err(error) if error.needs_server() => {
                match serve_until_change(cli, input, stamp).await? {
                    Some(next) => stamp = next,
                    None => return Ok(()),
                }
                continue;
            }
            Err(error) => eprintln!("error: {}; watching for changes", error.message),
        }

        stamp = wait_for_change(input, stamp).await;
        eprintln!("change detected; re-running");
    }
}

/// Start the HTTP server with the input, Store and assets from the CLI.
async fn serve(cli: &Cli) -> anyhow::Result<()> {
    if cli.program.is_some() {
        anyhow::bail!("--program only selects a console Program; do not combine it with serving");
    }
    if cli.session.is_some() {
        anyhow::bail!("--session only applies to console runs; do not combine it with serving");
    }

    let mut config = ServerConfig::new(cli.host.clone(), cli.port)
        .with_max_body_bytes(cli.max_body)
        .with_max_header_bytes(cli.max_header)
        .with_max_headers(cli.max_headers)
        .with_cookie_secure(cli.cookie_secure);

    if let Some(token) = &cli.auth_token {
        config = config.with_auth_token(token);
    }
    if let Some(path) = &cli.session_store {
        config = config.with_session_store(path);
    }

    for origin in &cli.allow_origin {
        config = config.with_allowed_origin(origin);
    }

    if let Some(input) = cli.input.as_deref() {
        config = config.with_program(input);
    }
    if let Some(assets) = cli.assets.as_deref() {
        config = config.with_assets(assets);
    }
    if let Some(store) = cli.store.as_deref() {
        config = config.with_store(store);
    }

    highorder_core::serve(config).await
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
    fn defaults_are_loopback_8080_and_no_input() {
        let cli = Cli::try_parse_from(["highorder"]).expect("args should parse");
        assert!(cli.command.is_none());
        assert!(cli.input.is_none());
        assert!(!cli.serve);
        assert_eq!(cli.host, "127.0.0.1");
        assert_eq!(cli.port, 8080);
        assert_eq!(cli.log, "info");
    }

    #[test]
    fn the_input_is_positional() {
        let cli = Cli::try_parse_from(["highorder", "examples/hello.hola"])
            .expect("the positional input should parse");

        assert_eq!(cli.input, Some(PathBuf::from("examples/hello.hola")));
        assert!(cli.command.is_none());
    }

    #[test]
    fn program_selects_a_program_by_name() {
        let cli = Cli::try_parse_from(["highorder", "examples/multi.hola", "--program", "hello"])
            .expect("the flag should parse");

        assert_eq!(cli.input, Some(PathBuf::from("examples/multi.hola")));
        assert_eq!(cli.program.as_deref(), Some("hello"));
    }

    #[test]
    fn serve_forces_the_http_mode() {
        let cli = Cli::try_parse_from(["highorder", "examples/hello.hola", "--serve"])
            .expect("the flag should parse");

        assert_eq!(cli.input, Some(PathBuf::from("examples/hello.hola")));
        assert!(cli.serve);
    }

    #[test]
    fn watch_is_a_flag() {
        let cli = Cli::try_parse_from(["highorder", "app.hola", "--watch"])
            .expect("the watch flag should parse");

        assert_eq!(cli.input, Some(PathBuf::from("app.hola")));
        assert!(cli.watch);
    }

    #[test]
    fn a_server_session_store_is_a_flag() {
        let cli = Cli::try_parse_from([
            "highorder",
            "app.hola",
            "--serve",
            "--session-store",
            "sessions.json",
        ])
        .expect("the session-store flag should parse");
        assert_eq!(cli.session_store, Some(PathBuf::from("sessions.json")));
    }

    #[test]
    fn session_and_store_snapshots_are_flags() {
        let cli = Cli::try_parse_from([
            "highorder",
            "examples/session.hola",
            "--session",
            "session.json",
            "--store",
            "store.json",
        ])
        .expect("the flags should parse");

        assert_eq!(cli.session, Some(PathBuf::from("session.json")));
        assert_eq!(cli.store, Some(PathBuf::from("store.json")));
    }

    #[test]
    fn http_security_flags_parse() {
        let cli = Cli::try_parse_from([
            "highorder",
            "app.hola",
            "--max-body",
            "2048",
            "--max-header",
            "1024",
            "--max-headers",
            "20",
            "--cookie-secure",
            "--allow-origin",
            "https://app.example",
            "--auth-token",
            "secret",
        ])
        .expect("the security flags should parse");

        assert_eq!(cli.max_body, 2048);
        assert_eq!(cli.max_header, 1024);
        assert_eq!(cli.max_headers, 20);
        assert!(cli.cookie_secure);
        assert_eq!(cli.allow_origin, ["https://app.example"]);
        assert_eq!(cli.auth_token.as_deref(), Some("secret"));
    }

    #[test]
    fn build_has_an_input_and_optional_output() {
        let cli = Cli::try_parse_from(["highorder", "build", "app.hola"])
            .expect("the subcommand should parse");

        match cli.command {
            Some(Command::Build { input, output }) => {
                assert_eq!(input, PathBuf::from("app.hola"));
                assert!(output.is_none());
            }
            other => panic!("expected build subcommand, got {other:?}"),
        }

        let cli = Cli::try_parse_from(["highorder", "build", "shop/", "--output", "dist/shop.hob"])
            .expect("the output flag should parse");

        match cli.command {
            Some(Command::Build { input, output }) => {
                assert_eq!(input, PathBuf::from("shop/"));
                assert_eq!(output, Some(PathBuf::from("dist/shop.hob")));
            }
            other => panic!("expected build subcommand, got {other:?}"),
        }
    }

    #[test]
    fn migrate_is_still_a_subcommand() {
        let cli =
            Cli::try_parse_from(["highorder", "migrate", "app.hola", "--store", "store.json"])
                .expect("the subcommand should parse");

        match cli.command {
            Some(Command::Migrate { file, store }) => {
                assert_eq!(file, PathBuf::from("app.hola"));
                assert_eq!(store, PathBuf::from("store.json"));
            }
            other => panic!("expected migrate subcommand, got {other:?}"),
        }
    }
}
