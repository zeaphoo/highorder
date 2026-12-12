//! The argument surface shared by `highorder` and `highorder-desktop`.
//!
//! `docs/desktop.md` §2: the desktop shell takes **the same arguments** as the
//! CLI, and the difference is only where the output goes. That promise cannot be
//! kept by copying the `clap` definition — the copies drift, and then
//! `--program` means two things. So the definition, the usage rules and the
//! mapping onto [`highorder_core`] live here, and both binaries are thin
//! dispatchers.
//!
//! ```text
//! argv ──clap──▶ Cli ──decide──▶ Mode ──▶ run / serve / build / migrate
//!                   │
//!                   └──run_options / server_config──▶ highorder_core
//! ```
//!
//! What is *not* here: watching (`--watch` loops belong to each host, because a
//! window restarts differently from a terminal) and anything that touches the
//! process environment.

use std::path::{Path, PathBuf};

use clap::{CommandFactory, FromArgMatches};
// Re-exported so a host parses with *this* `clap`, not a second copy that could
// resolve differently: `Cli::parse()` is the same call in both binaries.
pub use clap::{Parser, Subcommand};
use highorder_core::{RunOptions, ServerConfig};

/// HighOrder command line tool.
#[derive(Debug, Clone, Parser)]
#[command(name = "highorder", version, about = "HighOrder command line tool")]
pub struct Cli {
    /// Compilation input: a `.hola` file or a directory of them.
    #[arg(value_name = "INPUT")]
    pub input: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Option<Command>,

    /// Start the HTTP server even when the input has only a Program.
    #[arg(long)]
    pub serve: bool,

    /// Re-run a Program or restart the server when an input changes.
    #[arg(long)]
    pub watch: bool,

    /// Program name when the input has multiple top-level Programs.
    #[arg(long, value_name = "NAME")]
    pub program: Option<String>,

    /// JSON file for the cross-execution session snapshot.
    #[arg(long, value_name = "PATH")]
    pub session: Option<PathBuf>,

    /// JSON file backing the Store (console runs and the HTTP server).
    /// `.sqlite` / `.sqlite3` / `.db` selects the SQLite backend instead.
    #[arg(long, value_name = "PATH")]
    pub store: Option<PathBuf>,

    /// File backing the HTTP server's session table; the extension picks JSON or SQLite.
    #[arg(long, value_name = "PATH")]
    pub session_store: Option<PathBuf>,

    /// Host to bind the HTTP server to (IP address or host name).
    #[arg(long, value_name = "HOST", default_value = "127.0.0.1")]
    pub host: String,

    /// Port to bind the HTTP server to.
    #[arg(short, long, value_name = "PORT", default_value_t = 8080)]
    pub port: u16,

    /// Log filter, e.g. "info", "debug" or "highorder_core=trace".
    #[arg(long, value_name = "FILTER", default_value = "info")]
    pub log: String,

    /// Directory of the built web client, served on `/`.
    #[arg(long, value_name = "DIR")]
    pub assets: Option<PathBuf>,

    /// Maximum request body in bytes (server).
    #[arg(long, value_name = "BYTES", default_value_t = 1024 * 1024)]
    pub max_body: usize,

    /// Maximum summed request header bytes (server).
    #[arg(long, value_name = "BYTES", default_value_t = 32 * 1024)]
    pub max_header: usize,

    /// Maximum number of request headers (server).
    #[arg(long, value_name = "COUNT", default_value_t = 100)]
    pub max_headers: usize,

    /// Mark session cookies Secure (use when serving over HTTPS).
    #[arg(long)]
    pub cookie_secure: bool,

    /// Allow API calls from this origin (repeatable; same-origin is always allowed).
    #[arg(long, value_name = "ORIGIN")]
    pub allow_origin: Vec<String>,

    /// Shared secret required in `X-HighOrder-Auth` before identity headers are trusted.
    #[arg(long, value_name = "TOKEN")]
    pub auth_token: Option<String>,
}

#[derive(Debug, Clone, Subcommand)]
pub enum Command {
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

impl Cli {
    /// Parse argv under a different program name and port default.
    ///
    /// The desktop binary is `highorder-desktop` but takes the identical flags;
    /// its port default is `0` because the operating system should pick a free
    /// port for a window, where the CLI's 8080 is a promise a script can rely on.
    ///
    /// `port_default` is only a default: an explicit `--port` always wins, so
    /// `highorder-desktop app.hola --port 8080` binds 8080 exactly like the CLI.
    pub fn parse_argv(name: &'static str, port_default: u16) -> Self {
        Self::try_parse_argv_from(name, port_default, std::env::args_os())
            .unwrap_or_else(|error| error.exit())
    }

    /// The testable half of [`Cli::parse_argv`]: same definition, given argv.
    pub fn try_parse_argv_from<I, T>(
        name: &'static str,
        port_default: u16,
        args: I,
    ) -> Result<Self, clap::Error>
    where
        I: IntoIterator<Item = T>,
        T: Into<std::ffi::OsString> + Clone,
    {
        let mut command = Self::command().name(name);

        let mut matches = command.try_get_matches_from_mut(args)?;
        // `--port` is declared with the CLI's default (8080). A host that wants
        // a different default tells us here instead of patching the definition:
        // `ValueSource` is what distinguishes "absent" from "explicitly 8080",
        // so `--port 8080` keeps meaning 8080 on the desktop too.
        let port_was_default =
            matches.value_source("port") == Some(clap::parser::ValueSource::DefaultValue);

        let mut cli = Self::from_arg_matches_mut(&mut matches)?;
        if port_was_default {
            cli.port = port_default;
        }
        Ok(cli)
    }
}

/// What one invocation asks for, once the usage rules are applied.
///
/// The CLI and the desktop share this because it is the only place the rules
/// live: `--program` selects a console entry, `--serve` forces the server, an
/// input with no switch is *run* until execution proves it is an application
/// (the caller falls back to [`Mode::Serve`] on `RunErrorKind::Application`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode<'a> {
    /// Run a console `Program` (`--program` selects one when several exist).
    Run {
        input: &'a Path,
        program: Option<&'a str>,
        watch: bool,
    },
    /// Serve an input. `input: None` is the CLI's "serve, load nothing" — the
    /// desktop shows its Launcher for the same invocation.
    Serve {
        input: Option<&'a Path>,
        watch: bool,
    },
    Build {
        input: &'a Path,
        output: Option<&'a Path>,
    },
    Migrate {
        file: &'a Path,
        store: &'a Path,
    },
}

/// Apply the usage rules: which switches may be combined, and what the input means.
///
/// Errors are the CLI's own message strings, so a window and a terminal say the
/// same thing for the same argv.
pub fn decide(cli: &Cli) -> Result<Mode<'_>, String> {
    if let Some(command) = &cli.command {
        if cli.watch {
            return Err(
                "--watch only applies to running an INPUT; build and migrate are one-shot".into(),
            );
        }
        return Ok(match command {
            Command::Build { input, output } => Mode::Build {
                input,
                output: output.as_deref(),
            },
            Command::Migrate { file, store } => Mode::Migrate { file, store },
        });
    }

    if cli.input.is_none() && cli.program.is_some() {
        return Err("--program needs an INPUT file or directory".into());
    }
    if cli.serve && cli.program.is_some() {
        return Err(
            "--program only selects a console Program; do not combine it with --serve".into(),
        );
    }
    if cli.serve && cli.session.is_some() {
        return Err(
            "--session only applies to console runs; do not combine it with --serve".into(),
        );
    }
    if cli.watch && cli.input.is_none() {
        return Err("--watch needs an INPUT file or directory".into());
    }

    Ok(match (cli.input.as_deref(), cli.serve) {
        (None, _) => Mode::Serve {
            input: None,
            watch: false,
        },
        (Some(input), true) => Mode::Serve {
            input: Some(input),
            watch: cli.watch,
        },
        (Some(input), false) => Mode::Run {
            input,
            program: cli.program.as_deref(),
            watch: cli.watch,
        },
    })
}

/// Console-run options for an invocation that [`decide`] put in [`Mode::Run`].
///
/// `None` when there is no input, so a caller cannot build a run out of a
/// serve-only invocation by accident.
pub fn run_options(cli: &Cli) -> Option<RunOptions<'_>> {
    let file = cli.input.as_deref()?;
    Some(RunOptions {
        file,
        program: cli.program.as_deref(),
        session: cli.session.as_deref(),
        store: cli.store.as_deref(),
    })
}

/// Server configuration for an invocation that [`decide`] put in [`Mode::Serve`].
///
/// Every switch maps here and nowhere else: a desktop Serve window and
/// `highorder --serve` must not disagree about `--cookie-secure` either.
pub fn server_config(cli: &Cli) -> ServerConfig {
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

    config
}

/// Run a `build` subcommand and return the report the CLI prints.
///
/// The desktop shows the same text in a task window, so the two hosts cannot
/// disagree about what was built or where it went.
pub fn build(input: &Path, output: Option<&Path>) -> Result<String, String> {
    let output = output
        .map(Path::to_path_buf)
        .unwrap_or_else(|| highorder_core::artifact::default_path(input));

    let report = highorder_core::build_artifact(input, &output)?;
    Ok(highorder_core::artifact::render_report(
        input, &output, &report,
    ))
}

/// Run a `migrate` subcommand and return the report the CLI prints.
pub async fn migrate(file: &Path, store: &Path) -> Result<String, String> {
    let loaded = highorder_core::load_compiled(file, &highorder_core::standard())?;

    // One writer per Store file, exactly like the server.
    let _store_lock =
        highorder_core::StoreLock::acquire(store).map_err(|error| error.to_string())?;
    let backend = highorder_core::backend_for(store).map_err(|error| error.to_string())?;
    let mut snapshot = backend.load().map_err(|error| error.to_string())?;

    let reports = highorder_core::run_migrations_compiled(&loaded.compiled, &mut snapshot).await?;
    backend.save(&snapshot).map_err(|error| error.to_string())?;

    Ok(highorder_core::render_migrations(&reports))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Cli {
        Cli::try_parse_from(args).expect("args should parse")
    }

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn host_and_port_are_parsed_from_flags() {
        let cli = parse(&["highorder", "--host", "0.0.0.0", "--port", "9000"]);
        assert_eq!(cli.host, "0.0.0.0");
        assert_eq!(cli.port, 9000);
    }

    #[test]
    fn assets_flag_is_optional() {
        assert!(parse(&["highorder"]).assets.is_none());

        let cli = parse(&["highorder", "--assets", "apps/webapp/dist"]);
        assert_eq!(
            cli.assets.as_deref(),
            Some(std::path::Path::new("apps/webapp/dist"))
        );
    }

    #[test]
    fn defaults_are_loopback_8080_and_no_input() {
        let cli = parse(&["highorder"]);
        assert!(cli.command.is_none());
        assert!(cli.input.is_none());
        assert!(!cli.serve);
        assert_eq!(cli.host, "127.0.0.1");
        assert_eq!(cli.port, 8080);
        assert_eq!(cli.log, "info");
    }

    #[test]
    fn another_name_changes_only_the_port_default() {
        let cli =
            Cli::try_parse_argv_from("highorder-desktop", 0, ["highorder-desktop", "app.hola"])
                .expect("args should parse");
        assert_eq!(cli.input, Some(PathBuf::from("app.hola")));
        assert_eq!(cli.port, 0);
        assert_eq!(cli.host, "127.0.0.1");

        // An explicit port always wins, so the desktop can still ask for 8080.
        let explicit = Cli::try_parse_argv_from(
            "highorder-desktop",
            0,
            ["highorder-desktop", "--port", "8080"],
        )
        .expect("args should parse");
        assert_eq!(explicit.port, 8080);
    }

    #[test]
    fn the_input_is_positional() {
        let cli = parse(&["highorder", "examples/hello.hola"]);
        assert_eq!(cli.input, Some(PathBuf::from("examples/hello.hola")));
        assert!(cli.command.is_none());
    }

    #[test]
    fn program_selects_a_program_by_name() {
        let cli = parse(&["highorder", "examples/multi.hola", "--program", "hello"]);
        assert_eq!(cli.program.as_deref(), Some("hello"));
    }

    #[test]
    fn serve_forces_the_http_mode() {
        let cli = parse(&["highorder", "examples/hello.hola", "--serve"]);
        assert!(cli.serve);
    }

    #[test]
    fn watch_is_a_flag() {
        let cli = parse(&["highorder", "app.hola", "--watch"]);
        assert!(cli.watch);
    }

    #[test]
    fn a_server_session_store_is_a_flag() {
        let cli = parse(&[
            "highorder",
            "app.hola",
            "--serve",
            "--session-store",
            "sessions.json",
        ]);
        assert_eq!(cli.session_store, Some(PathBuf::from("sessions.json")));
    }

    #[test]
    fn session_and_store_snapshots_are_flags() {
        let cli = parse(&[
            "highorder",
            "examples/session.hola",
            "--session",
            "session.json",
            "--store",
            "store.json",
        ]);
        assert_eq!(cli.session, Some(PathBuf::from("session.json")));
        assert_eq!(cli.store, Some(PathBuf::from("store.json")));
    }

    #[test]
    fn http_security_flags_parse() {
        let cli = parse(&[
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
        ]);

        assert_eq!(cli.max_body, 2048);
        assert_eq!(cli.max_header, 1024);
        assert_eq!(cli.max_headers, 20);
        assert!(cli.cookie_secure);
        assert_eq!(cli.allow_origin, ["https://app.example"]);
        assert_eq!(cli.auth_token.as_deref(), Some("secret"));
    }

    #[test]
    fn build_has_an_input_and_optional_output() {
        let cli = parse(&["highorder", "build", "app.hola"]);
        match cli.command {
            Some(Command::Build { input, output }) => {
                assert_eq!(input, PathBuf::from("app.hola"));
                assert!(output.is_none());
            }
            other => panic!("expected build subcommand, got {other:?}"),
        }

        let cli = parse(&["highorder", "build", "shop/", "--output", "dist/shop.hob"]);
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
        let cli = parse(&["highorder", "migrate", "app.hola", "--store", "store.json"]);
        match cli.command {
            Some(Command::Migrate { file, store }) => {
                assert_eq!(file, PathBuf::from("app.hola"));
                assert_eq!(store, PathBuf::from("store.json"));
            }
            other => panic!("expected migrate subcommand, got {other:?}"),
        }
    }

    #[test]
    fn no_input_means_serve_nothing() {
        assert_eq!(
            decide(&parse(&["highorder"])).unwrap(),
            Mode::Serve {
                input: None,
                watch: false
            }
        );
    }

    #[test]
    fn an_input_without_a_switch_is_a_run() {
        let cli = parse(&["highorder", "app.hola"]);
        assert_eq!(
            decide(&cli).unwrap(),
            Mode::Run {
                input: Path::new("app.hola"),
                program: None,
                watch: false
            }
        );
    }

    #[test]
    fn serve_wins_over_run_for_an_input() {
        let cli = parse(&["highorder", "app.hola", "--serve", "--watch"]);
        assert_eq!(
            decide(&cli).unwrap(),
            Mode::Serve {
                input: Some(Path::new("app.hola")),
                watch: true
            }
        );
    }

    #[test]
    fn the_usage_rules_are_the_old_error_messages() {
        let cases = [
            (
                vec!["highorder", "--watch", "build", "app.hola"],
                "--watch only applies to running an INPUT; build and migrate are one-shot",
            ),
            (
                vec!["highorder", "--program", "hello"],
                "--program needs an INPUT file or directory",
            ),
            (
                vec!["highorder", "app.hola", "--serve", "--program", "hello"],
                "--program only selects a console Program; do not combine it with --serve",
            ),
            (
                vec!["highorder", "app.hola", "--serve", "--session", "s.json"],
                "--session only applies to console runs; do not combine it with --serve",
            ),
            (
                vec!["highorder", "--watch"],
                "--watch needs an INPUT file or directory",
            ),
        ];

        for (argv, expected) in cases {
            let cli = parse(&argv);
            assert_eq!(decide(&cli).unwrap_err(), expected, "{argv:?}");
        }
    }

    #[test]
    fn a_subcommand_wins_over_the_run_switches() {
        // `--serve` is an outer flag, so it parses before the subcommand; the
        // subcommand still decides what runs.
        let cli = parse(&["highorder", "--serve", "build", "app.hola"]);
        assert!(matches!(decide(&cli).unwrap(), Mode::Build { .. }));
    }

    #[test]
    fn run_options_carry_the_snapshots() {
        let cli = parse(&[
            "highorder",
            "app.hola",
            "--program",
            "main",
            "--session",
            "s.json",
            "--store",
            "d.json",
        ]);
        let options = run_options(&cli).expect("an input gives run options");
        assert_eq!(options.file, Path::new("app.hola"));
        assert_eq!(options.program, Some("main"));
        assert_eq!(options.session, Some(Path::new("s.json")));
        assert_eq!(options.store, Some(Path::new("d.json")));

        assert!(run_options(&parse(&["highorder"])).is_none());
    }

    #[test]
    fn server_config_maps_every_switch() {
        let cli = parse(&[
            "highorder",
            "app.hola",
            "--serve",
            "--host",
            "0.0.0.0",
            "--port",
            "9000",
            "--assets",
            "dist",
            "--store",
            "data.sqlite",
            "--session-store",
            "sessions.sqlite",
            "--max-body",
            "2048",
            "--max-header",
            "1024",
            "--max-headers",
            "20",
            "--cookie-secure",
            "--allow-origin",
            "https://a.example",
            "--allow-origin",
            "https://b.example",
            "--auth-token",
            "secret",
        ]);

        let config = server_config(&cli);
        assert_eq!(config.host(), "0.0.0.0");
        assert_eq!(config.port(), 9000);
        assert_eq!(config.program(), Some(Path::new("app.hola")));
        assert_eq!(config.assets(), Some(Path::new("dist")));
        assert_eq!(config.store(), Some(Path::new("data.sqlite")));
        assert_eq!(config.session_store(), Some(Path::new("sessions.sqlite")));
        assert_eq!(config.max_body_bytes(), 2048);
        assert_eq!(config.max_header_bytes(), 1024);
        assert_eq!(config.max_headers(), 20);
        assert!(config.cookie_secure());
        assert_eq!(
            config.allowed_origins(),
            ["https://a.example", "https://b.example"]
        );
        assert_eq!(config.auth_token(), Some("secret"));
    }
}
