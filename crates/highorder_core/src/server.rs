//! HTTP server lifecycle.

use std::sync::Arc;

use hola_bytecode::handler::RuntimeContext;
use hola_bytecode::shared::Shared;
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

    // One process owns one store. Take the filesystem lock before compiling or
    // binding, so a second server exits with a clear error instead of racing
    // the first over the JSON snapshot.
    let _store_lock = match config.store() {
        Some(path) => Some(
            crate::store::StoreLock::acquire(path)
                .map_err(|error| anyhow::anyhow!(error.to_string()))?,
        ),
        None => None,
    };
    let _session_lock = match config.session_store() {
        Some(path) => Some(
            crate::store::StoreLock::acquire(path)
                .map_err(|error| anyhow::anyhow!(error.to_string()))?,
        ),
        None => None,
    };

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
                let base = crate::source::input_base(path).map_err(anyhow::Error::msg)?;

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
            tracing::info!(
                "no input configured; only /health answers (pass a .hola file or directory)"
            );
            AppState::empty()
        }
    };

    state = state
        .with_http_limits(
            config.max_body_bytes(),
            config.max_header_bytes(),
            config.max_headers(),
        )
        .with_cookie_secure(config.cookie_secure())
        .with_allowed_origins(config.allowed_origins().to_vec())
        .with_auth_token(config.auth_token().map(str::to_owned));

    if let Some(path) = config.store() {
        let backend =
            crate::store::backend_for(path).map_err(|error| anyhow::anyhow!(error.to_string()))?;
        tracing::info!(store = %path.display(), "persisting the Store");
        state = state.with_store_backend(backend);
    }

    if let Some(path) = config.session_store() {
        tracing::info!(
            sessions = %path.display(),
            "persisting the HTTP session table to JSON"
        );
        state
            .attach_session_backend(Arc::new(crate::sessions::JsonSessionBackend::new(path)))
            .await;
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
    let registry = crate::functions::standard();
    let compiled = crate::artifact::load_compiled(path, &registry)
        .map_err(anyhow::Error::msg)?
        .compiled;

    for warning in &compiled.warnings {
        tracing::warn!(program = %path.display(), "{warning}");
    }

    let pages = compiled.pages.clone();
    let modals = compiled.modals.clone();
    let services = compiled.services.clone();
    let serve = compiled.serve.clone();
    let has_program = compiled.has_user_program();

    let app = if has_program {
        let app = App::from_file(compiled.clone(), None, |context: &mut RuntimeContext| {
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
        let app = App::from_file(
            compiled.clone(),
            Some(&page.program),
            |context: &mut RuntimeContext| {
                ConsoleHost::new(Shared::new(StdConsole)).install(context);
                hola_http::install(context);
            },
        )
        .map_err(|error| anyhow::anyhow!("{}: {error}", path.display()))?;

        let mut events = Vec::with_capacity(page.events.len());
        for handler in page.events {
            let event_app = App::from_file(
                compiled.clone(),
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
        let app = App::from_file(
            compiled.clone(),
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
        let app = App::from_file(
            compiled.clone(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_v2_artifact_assembles_pages_and_services_without_sources() {
        let directory = std::env::temp_dir().join(format!(
            "highorder-server-artifact-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let source = directory.join("app.hola");
        std::fs::write(
            &source,
            r#"
Page { name: "home" route: "/" PlainText { text: "from unit" } }
Service { method: "GET" path: "/api/hello" result: "ok" }
"#,
        )
        .unwrap();
        let artifact = directory.join("app.hob");
        crate::artifact::build(&source, &artifact).expect("artifact should build");

        // Remove the source: assembling the artifact must not need it.
        std::fs::remove_file(&source).unwrap();

        let (_, pages, _, services, _) = assemble(&artifact).expect("artifact should assemble");
        assert_eq!(pages.len(), 1);
        assert_eq!(services.len(), 1);

        let tree = pages[0]
            .app
            .execute([])
            .expect("the serialized page unit should run");
        assert!(tree.to_string().contains("from unit"), "tree: {tree}");
        let value = services[0]
            .app
            .execute([])
            .expect("the serialized service unit should run");
        assert_eq!(value.to_string(), "\"ok\"");

        let _ = std::fs::remove_dir_all(directory);
    }

    #[tokio::test]
    async fn a_second_server_cannot_use_the_same_store() {
        let directory = std::env::temp_dir().join(format!(
            "highorder-server-lock-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let store = directory.join("data.json");
        let _lock = crate::store::StoreLock::acquire(&store).expect("first lock");

        let config = ServerConfig::new("127.0.0.1", 0).with_store(&store);
        let error = tokio::time::timeout(std::time::Duration::from_secs(2), serve(config))
            .await
            .expect("the lock check must not wait")
            .expect_err("a second server must be refused");

        assert!(
            error.to_string().contains("already using this store"),
            "{error}"
        );
        let _ = std::fs::remove_dir_all(directory);
    }
}
