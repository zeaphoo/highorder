//! HTTP server lifecycle.

use std::sync::Arc;

use hola_bytecode::handler::RuntimeContext;
use hola_bytecode::shared::Shared;
use hola_compiler::compile_sources;
use hola_system::{ConsoleHost, StdConsole};

use crate::app::App;
use crate::config::ServerConfig;
use crate::router::router;
use crate::state::{AppState, ModalApp, PageApp, PageEventApp, ServiceApp};

/// Runs the HighOrder HTTP server until a shutdown signal is received.
///
/// The program named in the configuration is compiled once, here; every request
/// then gets a machine of its own (`docs/hola/vm-architecture.md` §0).
pub async fn serve(config: ServerConfig) -> anyhow::Result<()> {
    let addr = config.socket_addr()?;

    let mut state = match config.program() {
        Some(path) => {
            let (app, pages, modals, services, serve) = assemble(path)?;
            if app.is_some() {
                tracing::info!(program = %path.display(), "serving a Hola program on /run");
            }
            if !pages.is_empty() {
                tracing::info!(program = %path.display(), pages = pages.len(), "serving Pages");
            }
            let mut state = AppState::new(app)
                .with_pages(pages)
                .with_modals(modals)
                .with_services(services);

            if let Some(serve) = serve {
                let base = if path.is_dir() {
                    path.to_path_buf()
                } else {
                    path.parent()
                        .unwrap_or(std::path::Path::new("."))
                        .to_path_buf()
                };

                if let Some(website) = serve.website {
                    let dir = website
                        .from
                        .as_ref()
                        .map(|from| base.join(from))
                        .or_else(|| website.path.as_ref().map(std::path::PathBuf::from))
                        .expect("the compiler checked from/path");
                    if !dir.join("index.html").is_file() {
                        anyhow::bail!(
                            "{} does not contain index.html (Serve.website)",
                            dir.display()
                        );
                    }
                    state = state
                        .with_assets(dir)
                        .with_assets_fallback(website.fallback);
                }

                if let Some(static_dir) = serve.static_dir {
                    let dir = static_dir
                        .from
                        .as_ref()
                        .map(|from| base.join(from))
                        .or_else(|| static_dir.path.as_ref().map(std::path::PathBuf::from))
                        .expect("the compiler checked from/path");
                    state = state.with_static_dirs(vec![(static_dir.at, dir, static_dir.cache)]);
                }

                if serve.websocket {
                    state = state.with_websocket(true);
                }
            }

            state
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

/// Compile a file into the main `Program` app and every `Page` app.
fn assemble(
    path: &std::path::Path,
) -> anyhow::Result<(
    Option<Arc<App>>,
    Vec<PageApp>,
    Vec<ModalApp>,
    Vec<ServiceApp>,
    Option<hola_compiler::ServeDecl>,
)> {
    let inputs = crate::source::load_input(path).map_err(|error| anyhow::anyhow!(error))?;
    let registry = crate::functions::standard();
    let compiled = compile_sources(&inputs, &registry)
        .map_err(|error| anyhow::anyhow!("{}", error.render_sources(&inputs)))?;

    for warning in &compiled.warnings {
        tracing::warn!(program = %path.display(), "{warning}");
    }

    let pages = compiled.pages.clone();
    let modals = compiled.modals.clone();
    let services = compiled.services.clone();
    let serve = compiled.serve.clone();
    let has_program = compiled.programs.iter().any(|program| {
        !program
            .name
            .as_deref()
            .is_some_and(|name| name.starts_with("__page__") || name.starts_with("__migration__"))
    });

    let app = if has_program {
        let app = App::from_file(compiled, None, |context: &mut RuntimeContext| {
            ConsoleHost::new(Shared::new(StdConsole)).install(context);
            hola_http::install(context);
        })
        .map_err(|error| anyhow::anyhow!("{}: {error}", path.display()))?;
        Some(Arc::new(app))
    } else {
        None
    };

    let mut page_apps = Vec::with_capacity(pages.len());
    for page in pages {
        let compiled = compile_sources(&inputs, &registry)
            .map_err(|error| anyhow::anyhow!("{}", error.render_sources(&inputs)))?;
        let app = App::from_file(
            compiled,
            Some(&page.program),
            |context: &mut RuntimeContext| {
                ConsoleHost::new(Shared::new(StdConsole)).install(context);
                hola_http::install(context);
            },
        )
        .map_err(|error| anyhow::anyhow!("{}: {error}", path.display()))?;

        let mut events = Vec::with_capacity(page.events.len());
        for handler in page.events {
            let compiled = compile_sources(&inputs, &registry)
                .map_err(|error| anyhow::anyhow!("{}", error.render_sources(&inputs)))?;
            let event_app = App::from_file(
                compiled,
                Some(&handler.program),
                |context: &mut RuntimeContext| {
                    ConsoleHost::new(Shared::new(StdConsole)).install(context);
                    hola_http::install(context);
                },
            )
            .map_err(|error| anyhow::anyhow!("{}: {error}", path.display()))?;
            events.push(PageEventApp {
                name: handler.name,
                event: handler.event,
                app: Arc::new(event_app),
            });
        }

        page_apps.push(PageApp {
            name: page.name,
            route: page.route,
            app: Arc::new(app),
            events,
            valid: page.valid,
            refresh: page.refresh,
            inputs: page.inputs,
        });
    }

    let mut modal_apps = Vec::with_capacity(modals.len());
    for modal in modals {
        let compiled = compile_sources(&inputs, &registry)
            .map_err(|error| anyhow::anyhow!("{}", error.render_sources(&inputs)))?;
        let app = App::from_file(
            compiled,
            Some(&modal.program),
            |context: &mut RuntimeContext| {
                ConsoleHost::new(Shared::new(StdConsole)).install(context);
                hola_http::install(context);
            },
        )
        .map_err(|error| anyhow::anyhow!("{}: {error}", path.display()))?;
        modal_apps.push(ModalApp {
            name: modal.name,
            app: Arc::new(app),
        });
    }

    let mut service_apps = Vec::with_capacity(services.len());
    for service in services {
        let compiled = compile_sources(&inputs, &registry)
            .map_err(|error| anyhow::anyhow!("{}", error.render_sources(&inputs)))?;
        let app = App::from_file(
            compiled,
            Some(&service.program),
            |context: &mut RuntimeContext| {
                ConsoleHost::new(Shared::new(StdConsole)).install(context);
                hola_http::install(context);
            },
        )
        .map_err(|error| anyhow::anyhow!("{}: {error}", path.display()))?;
        service_apps.push(ServiceApp {
            method: service.method,
            path: service.path,
            auth: service.auth,
            app: Arc::new(app),
        });
    }

    Ok((app, page_apps, modal_apps, service_apps, serve))
}

/// Resolves once the process should shut down (Ctrl-C).
pub async fn shutdown_signal() {
    if let Err(err) = tokio::signal::ctrl_c().await {
        tracing::error!("failed to listen for shutdown signal: {err}");
    }
    tracing::info!("shutdown signal received");
}
