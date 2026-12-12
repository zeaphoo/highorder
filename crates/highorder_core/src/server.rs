//! HTTP server lifecycle.

use std::net::SocketAddr;
use std::sync::Arc;

use hola_bytecode::handler::RuntimeContext;
use hola_bytecode::shared::Shared;
use hola_system::{ConsoleHost, StdConsole};

use crate::app::App;
use crate::config::ServerConfig;
use crate::router::router;
use crate::state::{AppState, ModalApp, PageApp, PageEventApp, ServiceApp};

/// A server that is running, owned by whoever started it.
///
/// `serve` waits for ctrl-c and never returns while the server is up; an
/// embedding host (the desktop shell, a test) needs the bound address and a way
/// to stop, so the same assembly returns a handle instead.
///
/// ```no_run
/// # async fn run(config: highorder_core::ServerConfig) -> anyhow::Result<()> {
/// let (stop, stopped) = tokio::sync::oneshot::channel();
/// let server = highorder_core::serve_with(config, None, stopped).await?;
/// println!("{}", server.url()); // http://127.0.0.1:54321
/// let _ = stop.send(()); // graceful shutdown
/// server.join().await?;
/// # Ok(()) }
/// ```
pub struct ServeHandle {
    addr: SocketAddr,
    join: tokio::task::JoinHandle<anyhow::Result<()>>,
}

impl ServeHandle {
    /// The address actually bound, which is what `--port 0` needs.
    #[inline]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// A URL a browser on this machine can open.
    ///
    /// A server bound to `0.0.0.0` or `::` is reachable on loopback, so the
    /// returned URL says loopback instead of a wildcard nobody can navigate to.
    pub fn url(&self) -> String {
        let ip = self.addr.ip();
        let host = if ip.is_unspecified() {
            if ip.is_ipv6() {
                "::1".to_owned()
            } else {
                "127.0.0.1".to_owned()
            }
        } else if ip.is_ipv6() {
            format!("[{ip}]")
        } else {
            ip.to_string()
        };
        format!("http://{host}:{}/", self.addr.port())
    }

    /// Whether the server task has already stopped.
    #[inline]
    pub fn is_finished(&self) -> bool {
        self.join.is_finished()
    }

    /// Wait for the server to stop; an I/O failure inside the accept loop is
    /// returned here rather than being lost in the background.
    pub async fn join(self) -> anyhow::Result<()> {
        self.join
            .await
            .map_err(|error| anyhow::anyhow!("the server task ended unexpectedly: {error}"))??;
        Ok(())
    }
}

/// Runs the HighOrder HTTP server until a shutdown signal is received.
///
/// The program named in the configuration is compiled once, here; every request
/// then gets a machine of its own (`docs/hola/vm-architecture.md` §0).
pub async fn serve(config: ServerConfig) -> anyhow::Result<()> {
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let signals = tokio::spawn(async move {
        shutdown_signal().await;
        let _ = stop.send(());
    });

    match serve_with(config, None, stopped).await {
        Ok(server) => {
            let result = server.join().await;
            signals.abort();
            result
        }
        Err(error) => {
            signals.abort();
            Err(error)
        }
    }
}

/// Start the server, with an optional pre-bound listener and an explicit stop.
///
/// `listener` is `None` for the CLI, which binds late — after compiling, so a
/// bad input does not occupy a port. A host that must know the port first (the
/// desktop shell binds `127.0.0.1:0` and opens a window at that URL) passes its
/// own listener; assembly still happens before the router is served, so a
/// compile error surfaces from this call either way.
///
/// `shutdown` resolves when the caller wants the server to stop. Dropping the
/// sender also stops it, so a dying window cannot leave a listener behind.
pub async fn serve_with(
    config: ServerConfig,
    listener: Option<tokio::net::TcpListener>,
    shutdown: tokio::sync::oneshot::Receiver<()>,
) -> anyhow::Result<ServeHandle> {
    let requested = match &listener {
        Some(listener) => listener.local_addr()?,
        None => config.socket_addr()?,
    };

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
            "persisting the HTTP session table (the extension selects JSON or SQLite)"
        );
        state
            .attach_session_backend(crate::sessions::backend_for(path))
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

    let listener = match listener {
        Some(listener) => listener,
        None => tokio::net::TcpListener::bind(requested).await?,
    };
    let addr = listener.local_addr()?;
    tracing::info!("highorder listening on http://{}", addr);

    let join = tokio::spawn(async move {
        axum::serve(listener, router(state))
            .with_graceful_shutdown(async move {
                // A dropped sender means the owner is gone: stop as well.
                let _ = shutdown.await;
            })
            .await
            .map_err(anyhow::Error::from)?;

        tracing::info!("highorder stopped");
        Ok::<(), anyhow::Error>(())
    });

    Ok(ServeHandle { addr, join })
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

    /// One request, one connection, closed by `Connection: close`.
    async fn http_get(addr: std::net::SocketAddr, path: &str) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let mut stream = tokio::net::TcpStream::connect(addr)
            .await
            .expect("the server should accept connections");
        let request = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
        stream.write_all(request.as_bytes()).await.unwrap();

        let mut response = Vec::new();
        stream.read_to_end(&mut response).await.unwrap();
        String::from_utf8_lossy(&response).into_owned()
    }

    #[tokio::test]
    async fn a_provided_listener_decides_the_port_and_can_be_stopped() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let bound = listener.local_addr().unwrap();

        // The configuration's port is deliberately wrong: a caller that brings a
        // listener has already decided where the server lives.
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let server = serve_with(ServerConfig::new("127.0.0.1", 1), Some(listener), stopped)
            .await
            .expect("the listener should be served");

        assert_eq!(server.addr(), bound);
        assert_eq!(server.url(), format!("http://127.0.0.1:{}/", bound.port()));

        let response = http_get(bound, "/health").await;
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");

        stop.send(()).unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(5), server.join())
            .await
            .expect("a shutdown signal should stop the server")
            .expect("the server should stop cleanly");

        // The port is free again, so a restarted session can take it back.
        assert!(tokio::net::TcpListener::bind(bound).await.is_ok());
    }

    #[tokio::test]
    async fn dropping_the_owner_stops_the_server() {
        let (_, stopped) = tokio::sync::oneshot::channel::<()>();
        let server = serve_with(ServerConfig::new("127.0.0.1", 0), None, stopped)
            .await
            .expect("the server should start");
        let addr = server.addr();

        // `stopped` is dropped here: a closed window must not leave a listener.
        tokio::time::timeout(std::time::Duration::from_secs(5), server.join())
            .await
            .expect("a dropped sender should stop the server")
            .expect("the server should stop cleanly");
        assert!(tokio::net::TcpListener::bind(addr).await.is_ok());
    }

    #[tokio::test]
    async fn a_wildcard_bind_is_reported_as_a_loopback_url() {
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let server = serve_with(ServerConfig::new("0.0.0.0", 0), None, stopped)
            .await
            .expect("the wildcard bind should work");

        assert_eq!(server.addr().ip().to_string(), "0.0.0.0");
        assert!(
            server.url().starts_with("http://127.0.0.1:"),
            "{}",
            server.url()
        );

        let _ = stop.send(());
        let _ = tokio::time::timeout(std::time::Duration::from_secs(5), server.join()).await;
    }
}
