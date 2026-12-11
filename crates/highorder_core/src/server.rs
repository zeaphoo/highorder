//! HTTP server lifecycle.

use std::sync::Arc;

use hola_bytecode::handler::RuntimeContext;
use hola_bytecode::shared::Shared;
use hola_compiler::compile_sources;
use hola_system::{ConsoleHost, StdConsole};

use crate::app::App;
use crate::config::ServerConfig;
use crate::router::router;
use crate::state::AppState;

/// Runs the HighOrder HTTP server until a shutdown signal is received.
///
/// The program named in the configuration is compiled once, here; every request
/// then gets a machine of its own (`docs/hola/vm-architecture.md` §0).
pub async fn serve(config: ServerConfig) -> anyhow::Result<()> {
    let addr = config.socket_addr()?;

    let mut state = match config.program() {
        Some(path) => {
            let app = assemble(path)?;
            tracing::info!(program = %path.display(), "serving a Hola program on /run");
            AppState::new(Some(app))
        }
        None => {
            tracing::info!("no program configured; only /health answers (use --program <file>)");
            AppState::empty()
        }
    };

    if let Some(path) = config.store() {
        tracing::info!(store = %path.display(), "persisting the Store to a JSON snapshot");
        state = state.with_store_backend(Arc::new(crate::store::JsonStore::new(path)));
    }

    if let Some(dir) = config.assets() {
        if !dir.join("index.html").is_file() {
            anyhow::bail!(
                "{} does not contain index.html (build the web client first: pnpm --filter @highorder/webapp build)",
                dir.display()
            );
        }
        tracing::info!(assets = %dir.display(), "serving the web client on /");
        state = state.with_assets(dir);
    }

    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("highorder listening on http://{}", listener.local_addr()?);

    axum::serve(listener, router(state))
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    tracing::info!("highorder stopped");
    Ok(())
}

/// Compile a file into the app every request shares.
fn assemble(path: &std::path::Path) -> anyhow::Result<Arc<App>> {
    let inputs = crate::source::load_input(path).map_err(|error| anyhow::anyhow!(error))?;

    let compiled = compile_sources(&inputs, &crate::functions::standard())
        .map_err(|error| anyhow::anyhow!("{}", error.render_sources(&inputs)))?;

    for warning in &compiled.warnings {
        tracing::warn!(program = %path.display(), "{warning}");
    }

    let app = App::from_file(compiled, None, |context: &mut RuntimeContext| {
        ConsoleHost::new(Shared::new(StdConsole)).install(context);
        hola_http::install(context);
    })
    .map_err(|error| anyhow::anyhow!("{}: {error}", path.display()))?;

    Ok(Arc::new(app))
}

/// Resolves once the process should shut down (Ctrl-C).
pub async fn shutdown_signal() {
    if let Err(err) = tokio::signal::ctrl_c().await {
        tracing::error!("failed to listen for shutdown signal: {err}");
    }
    tracing::info!("shutdown signal received");
}
