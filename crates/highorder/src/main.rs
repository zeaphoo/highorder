//! HighOrder command line tool.
//!
//! This binary only dispatches. The argument surface, the usage rules and the
//! mapping onto `highorder_core` live in `highorder_cli`, because
//! `highorder-desktop` takes the same arguments (`docs/desktop.md` §2): there is
//! one definition and therefore one meaning for `--program`.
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

use std::path::Path;

use clap::Parser;
use highorder_cli::{Cli, Mode};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();

    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::new(cli.log.clone()))
        .init();

    match highorder_cli::decide(&cli).map_err(anyhow::Error::msg)? {
        Mode::Build { input, output } => {
            println!(
                "{}",
                highorder_cli::build(input, output).map_err(anyhow::Error::msg)?
            );
            Ok(())
        }
        Mode::Migrate { file, store } => {
            print!(
                "{}",
                highorder_cli::migrate(file, store)
                    .await
                    .map_err(anyhow::Error::msg)?
            );
            Ok(())
        }
        Mode::Serve { .. } => {
            if cli.watch {
                watch(&cli).await
            } else {
                serve(&cli).await
            }
        }
        Mode::Run { .. } => {
            if cli.watch {
                return watch(&cli).await;
            }

            // `decide` guarantees an input for `Mode::Run`.
            let options = highorder_cli::run_options(&cli).expect("Mode::Run has an INPUT");

            match highorder_core::run_file(options).await {
                Ok(0) => Ok(()),
                Ok(code) => std::process::exit(code),
                // Page/Service/Serve inputs are applications. Serving them is
                // the default even when they also declare a Program.
                Err(error) if error.needs_server() => serve(&cli).await,
                Err(error) => {
                    eprintln!("error: {}", error.message);
                    std::process::exit(error.code);
                }
            }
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
        next = highorder_core::source::wait_for_change(input, stamp) => {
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
        match highorder_cli::decide(cli).map_err(anyhow::Error::msg)? {
            Mode::Serve { .. } => {
                match serve_until_change(cli, input, stamp).await? {
                    Some(next) => stamp = next,
                    None => return Ok(()),
                }
                continue;
            }
            Mode::Run { .. } => {
                let options = highorder_cli::run_options(cli).expect("Mode::Run has an INPUT");

                match highorder_core::run_file(options).await {
                    Ok(0) => {}
                    Ok(code) => {
                        eprintln!("program exited with status {code}; watching for changes")
                    }
                    Err(error) if error.needs_server() => {
                        match serve_until_change(cli, input, stamp).await? {
                            Some(next) => stamp = next,
                            None => return Ok(()),
                        }
                        continue;
                    }
                    Err(error) => eprintln!("error: {}; watching for changes", error.message),
                }

                stamp = highorder_core::source::wait_for_change(input, stamp).await;
                eprintln!("change detected; re-running");
            }
            Mode::Build { .. } | Mode::Migrate { .. } => {
                anyhow::bail!(
                    "--watch only applies to running an INPUT; build and migrate are one-shot"
                );
            }
        }
    }
}

/// Start the HTTP server with the input, Store and assets from the CLI.
async fn serve(cli: &Cli) -> anyhow::Result<()> {
    // `decide` rejects these combinations for `--serve`; the check stays here
    // for the fallback path (an application input without `--serve`).
    if cli.program.is_some() {
        anyhow::bail!("--program only selects a console Program; do not combine it with serving");
    }
    if cli.session.is_some() {
        anyhow::bail!("--session only applies to console runs; do not combine it with serving");
    }

    highorder_core::serve(highorder_cli::server_config(cli)).await
}
