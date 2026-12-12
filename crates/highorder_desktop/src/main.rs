//! HighOrder desktop shell.
//!
//! One process, one window. With an input, the arguments are the CLI's
//! (`highorder_cli`), and the only thing this crate adds is the output place: a
//! Program's console becomes a window, a served application's port becomes the
//! window's URL.
//!
//! Without an input the window is the **launcher** (`docs/desktop.md` §4): pick
//! or drop a `.hola` file/directory, read what is inside it (`describe`), then
//! start a session. A session is a *child process of this same binary* with
//! `[INPUT]` and optionally `--program` / `--serve` — the same argv the CLI takes,
//! so there is no second launch path to keep in sync.
//!
//! `--watch` re-runs a Program in the same window and restarts a server behind
//! the same window, using the one watcher in `highorder_core::source`.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use highorder_cli::Cli;
use highorder_core::{serve_with, CancelFlag, InputSummary, RunOptions, ServeHandle, ServerConfig};
use highorder_desktop::assets;
use highorder_desktop::console as desktop_console;
use highorder_desktop::launch::{self, Plan};
use highorder_desktop::launcher::Choice;
use highorder_desktop::recents::{Recent, Recents};
use highorder_desktop::session::Status;
use hola_bytecode::shared::Shared;
use serde::Serialize;
use tauri::path::BaseDirectory;
use tauri::{Emitter, Manager, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_dialog::DialogExt;

/// A session window. The label is also the session id.
const WINDOW: &str = "session-1";
/// The launcher window (only exists when the input is `None`).
const LAUNCHER: &str = "launcher";
/// The page a Run/Task/Failure window loads.
const CONSOLE_PAGE: &str = "console.html";
/// The page with no input.
const LAUNCHER_PAGE: &str = "launcher.html";

/// A line the program wrote, with the sequence number the page de-duplicates on.
#[derive(Debug, Clone, Serialize)]
struct Chunk {
    seq: u64,
    text: String,
}

/// The end of one run, as the page shows it.
#[derive(Debug, Clone, Serialize)]
struct Exit {
    seq: u64,
    code: i32,
    message: Option<String>,
    /// `--watch`: the run ended but another may follow; the page must not lock.
    watching: bool,
}

/// What a freshly loaded console page asks for: everything that happened before
/// its listeners existed.
#[derive(Debug, Serialize)]
struct Snapshot {
    /// `run`, `task` or `failure`: which console controls make sense.
    kind: String,
    chunks: Vec<Chunk>,
    exit: Option<Exit>,
    wanting_input: bool,
    watching: bool,
}

/// The transcript, so a page that loads late still sees the whole run.
///
/// Events alone are not enough: a Program can print its last line before the
/// webview finishes loading, and a page that only listens would show an empty
/// window. The page listens first, then asks for this snapshot, and drops chunks
/// whose `seq` it already has.
#[derive(Default)]
struct Feed {
    next: AtomicU64,
    chunks: Mutex<Vec<Chunk>>,
    exit: Mutex<Option<Exit>>,
    wanting_input: AtomicBool,
    watching: AtomicBool,
    kind: Mutex<String>,
}

impl Feed {
    fn kind(&self) -> String {
        self.kind
            .lock()
            .map(|kind| kind.clone())
            .unwrap_or_else(|_| "failure".to_owned())
    }

    fn set_kind(&self, kind: &str) {
        if let Ok(mut slot) = self.kind.lock() {
            *slot = kind.to_owned();
        }
    }

    fn set_watching(&self, watching: bool) {
        self.watching.store(watching, Ordering::SeqCst);
    }

    fn push(&self, text: &str) -> Chunk {
        let seq = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        let chunk = Chunk {
            seq,
            text: text.to_owned(),
        };
        if let Ok(mut chunks) = self.chunks.lock() {
            chunks.push(chunk.clone());
        }
        chunk
    }

    /// Announce the input request once per run.
    fn want_input(&self) -> bool {
        !self.wanting_input.swap(true, Ordering::SeqCst)
    }

    fn reset_input(&self) {
        self.wanting_input.store(false, Ordering::SeqCst);
    }

    /// The latest run's outcome. A rerun replaces it: the snapshot describes the
    /// session now, not its history.
    fn finish(&self, code: i32, message: Option<String>, watching: bool) -> Exit {
        let exit = Exit {
            seq: self.next.fetch_add(1, Ordering::SeqCst) + 1,
            code,
            message,
            watching,
        };
        if let Ok(mut slot) = self.exit.lock() {
            *slot = Some(exit.clone());
        }
        exit
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            kind: self.kind(),
            chunks: self.chunks.lock().map(|c| c.clone()).unwrap_or_default(),
            exit: self.exit.lock().ok().and_then(|exit| exit.clone()),
            wanting_input: self.wanting_input.load(Ordering::SeqCst),
            watching: self.watching.load(Ordering::SeqCst),
        }
    }
}

/// The console's window-facing half: text becomes an event.
struct WindowSink {
    app: tauri::AppHandle,
    label: String,
    feed: Arc<Feed>,
}

impl desktop_console::Sink for WindowSink {
    fn output(&self, text: &str) {
        let chunk = self.feed.push(text);
        let _ = self.app.emit_to(&self.label, "console://out", chunk);
    }

    fn wanting_input(&self) {
        if self.feed.want_input() {
            let _ = self.app.emit_to(&self.label, "console://input", ());
        }
    }
}

/// Where the page's typed lines go. `None` before a run starts, and again when
/// the user stops one, so a blocked `read_line` sees EOF instead of hanging.
type StdinSlot = Arc<Mutex<Option<mpsc::Sender<String>>>>;

/// Everything that happened before the page loaded.
#[tauri::command]
fn console_snapshot(feed: tauri::State<'_, Arc<Feed>>) -> Snapshot {
    feed.snapshot()
}

/// Deliver one typed line to a Program blocked on `read_line`.
///
/// `false` means nobody was reading (or the session already ended): the page
/// says so instead of silently swallowing the line.
#[tauri::command]
fn console_input(line: String, stdin: tauri::State<'_, StdinSlot>) -> bool {
    match stdin.lock() {
        Ok(slot) => slot.as_ref().is_some_and(|lines| lines.send(line).is_ok()),
        Err(_) => false,
    }
}

/// What the console window can ask a run to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Signal {
    /// Run again now (enabled after a run finished).
    Rerun,
    /// End the session: stop waiting for changes and cancel the current run.
    Stop,
}

/// The run supervisor's handle: the page's Stop/Rerun talk to it through here.
#[derive(Default)]
struct RunControl {
    signal: Mutex<Option<tokio::sync::mpsc::UnboundedSender<Signal>>>,
    cancel: Mutex<Option<CancelFlag>>,
}

impl RunControl {
    fn send(&self, signal: Signal) -> bool {
        match self.signal.lock() {
            Ok(slot) => slot.as_ref().is_some_and(|tx| tx.send(signal).is_ok()),
            Err(_) => false,
        }
    }

    fn begin(&self, cancel: CancelFlag) {
        if let Ok(mut slot) = self.cancel.lock() {
            *slot = Some(cancel);
        }
    }

    fn end(&self) {
        if let Ok(mut slot) = self.cancel.lock() {
            *slot = None;
        }
    }

    /// Cancel the running Program (the VM checks the flag between commands).
    /// `false` when nothing was running.
    fn cancel(&self) -> bool {
        match self.cancel.lock() {
            Ok(slot) => match slot.as_ref() {
                Some(cancel) => {
                    cancel.cancel();
                    true
                }
                None => false,
            },
            Err(_) => false,
        }
    }
}

/// Stop the current run and end the session.
#[tauri::command]
fn console_stop(
    control: tauri::State<'_, Arc<RunControl>>,
    stdin: tauri::State<'_, StdinSlot>,
) -> bool {
    // Cancel the run, not the session: Stop is the console's Ctrl-C, and the
    // window must stay usable for a Rerun. Ending the session is closing it.
    let cancelled = control.cancel();
    // A Program blocked on `read_line` does not see the cancel flag; closing its
    // input turns the read into EOF, which is what a terminal Ctrl-D would do.
    if let Ok(mut slot) = stdin.lock() {
        slot.take();
    }
    cancelled
}

/// Run the Program again in this window.
#[tauri::command]
fn console_rerun(control: tauri::State<'_, Arc<RunControl>>) -> bool {
    control.send(Signal::Rerun)
}

/// One child session the launcher started.
struct Spawned {
    id: u64,
    choice: Choice,
    child: Child,
    /// Set once `try_wait` reports an exit.
    exit: Option<Option<i32>>,
}

impl Spawned {
    fn status(&self) -> String {
        match self.exit {
            Some(Some(code)) => format!("exit {code}"),
            Some(None) => "stopped".to_owned(),
            None => "running".to_owned(),
        }
    }
}

/// The children this process owns. Sessions outlive the launcher only as long as
/// their own windows do; this is just what the panel can see and stop.
#[derive(Default)]
struct Children {
    next: AtomicU64,
    items: Mutex<Vec<Spawned>>,
}

impl Children {
    /// Reap finished children and describe the rest.
    fn list(&self) -> Vec<SessionView> {
        let Ok(mut items) = self.items.lock() else {
            return Vec::new();
        };

        for item in items.iter_mut() {
            if item.exit.is_none() {
                match item.child.try_wait() {
                    Ok(Some(status)) => item.exit = Some(status.code()),
                    Ok(None) => {}
                    Err(_) => item.exit = Some(None),
                }
            }
        }

        items
            .iter()
            .map(|item| SessionView {
                id: item.id,
                input: item.choice.label(),
                status: item.status(),
                running: item.exit.is_none(),
            })
            .collect()
    }

    fn stop(&self, id: u64) -> bool {
        let Ok(mut items) = self.items.lock() else {
            return false;
        };
        let Some(item) = items.iter_mut().find(|item| item.id == id) else {
            return false;
        };
        if item.exit.is_some() {
            return false;
        }

        let _ = item.child.kill();
        item.exit = Some(item.child.wait().ok().and_then(|status| status.code()));
        true
    }
}

/// One row of the launcher's session panel.
#[derive(Debug, Clone, Serialize)]
struct SessionView {
    id: u64,
    input: String,
    status: String,
    running: bool,
}

/// The recents table, filled once the app knows its data directory.
#[derive(Default)]
struct RecentsSlot(Mutex<Option<Recents>>);

impl RecentsSlot {
    fn with<T>(&self, f: impl FnOnce(&Recents) -> Result<T, String>) -> Result<T, String> {
        let guard = self
            .0
            .lock()
            .map_err(|_| "the recents slot was poisoned".to_owned())?;
        match guard.as_ref() {
            Some(recents) => f(recents),
            None => Err("the recents database is unavailable".to_owned()),
        }
    }
}

/// The serving session's current server, so a restart and the exit path can stop
/// the one that is actually running.
#[derive(Default)]
struct ServeState {
    current: Mutex<Option<(ServeHandle, tokio::sync::oneshot::Sender<()>)>>,
}

impl ServeState {
    fn install(&self, handle: ServeHandle, stop: tokio::sync::oneshot::Sender<()>) {
        if let Ok(mut slot) = self.current.lock() {
            *slot = Some((handle, stop));
        }
    }

    /// Take the running server and ask it to stop.
    fn stop(&self) -> Option<ServeHandle> {
        let (handle, stop) = self.current.lock().ok()?.take()?;
        let _ = stop.send(());
        Some(handle)
    }
}

/// Open the native picker; `kind` is `"file"` or `"folder"`.
#[tauri::command]
async fn launcher_pick(
    app: tauri::AppHandle,
    recents: tauri::State<'_, Arc<RecentsSlot>>,
    kind: String,
) -> Result<Option<String>, String> {
    let mut dialog = app.dialog().file().set_title("选择 .hola 文件或目录");

    if let Some(directory) = recents
        .with(|recents| Ok(recents.last_directory()))
        .ok()
        .flatten()
    {
        dialog = dialog.set_directory(directory);
    }

    let picked = if kind == "folder" {
        dialog.blocking_pick_folder()
    } else {
        dialog
            .add_filter("Hola", &["hola", "hob"])
            .blocking_pick_file()
    };

    match picked {
        Some(path) => path
            .into_path()
            .map(|path| Some(path.display().to_string()))
            .map_err(|error| format!("the picker returned no filesystem path: {error}")),
        None => Ok(None),
    }
}

/// Read a chosen input and remember it.
#[tauri::command]
async fn launcher_describe(
    recents: tauri::State<'_, Arc<RecentsSlot>>,
    input: String,
) -> Result<InputSummary, String> {
    let path = PathBuf::from(&input);
    let summary = highorder_desktop::launcher::describe(&path)?;

    let kind = if summary.is_directory {
        "directory"
    } else {
        "file"
    };
    if let Err(error) = recents.with(|recents| recents.record(&path, kind)) {
        tracing::warn!("{error}");
    }

    Ok(summary)
}

/// Start a session: the same binary with the same argv the CLI would take.
#[tauri::command]
async fn launcher_start(
    children: tauri::State<'_, Arc<Children>>,
    input: String,
    program: Option<String>,
    serve: bool,
) -> Result<SessionView, String> {
    let input = PathBuf::from(input);
    let choice = if serve {
        Choice::serve(input)
    } else {
        Choice::run(input, program)
    };

    let exe = std::env::current_exe()
        .map_err(|error| format!("cannot find the shell executable: {error}"))?;
    let child = std::process::Command::new(exe)
        .args(choice.argv())
        .spawn()
        .map_err(|error| format!("cannot start {}: {error}", choice.label()))?;

    let id = children.next.fetch_add(1, Ordering::SeqCst) + 1;
    let view = SessionView {
        id,
        input: choice.label(),
        status: "running".to_owned(),
        running: true,
    };

    children
        .items
        .lock()
        .map_err(|_| "the session list was poisoned".to_owned())?
        .push(Spawned {
            id,
            choice,
            child,
            exit: None,
        });

    Ok(view)
}

/// The session panel, with finished children reaped.
#[tauri::command]
fn launcher_sessions(children: tauri::State<'_, Arc<Children>>) -> Vec<SessionView> {
    children.list()
}

/// Stop one child session.
#[tauri::command]
fn launcher_stop(children: tauri::State<'_, Arc<Children>>, id: u64) -> bool {
    children.stop(id)
}

/// The launcher's recent inputs.
#[tauri::command]
fn launcher_recents(recents: tauri::State<'_, Arc<RecentsSlot>>) -> Result<Vec<Recent>, String> {
    recents.with(|recents| recents.list(8))
}

/// Forget the recent inputs.
#[tauri::command]
fn launcher_forget(recents: tauri::State<'_, Arc<RecentsSlot>>) -> Result<(), String> {
    recents.with(Recents::clear)
}

/// The owned form of a console run, so the supervisor can be `'static`.
struct RunSpec {
    file: PathBuf,
    program: Option<String>,
    session: Option<PathBuf>,
    store: Option<PathBuf>,
    watch: bool,
    name: String,
}

impl RunSpec {
    fn from_cli(cli: &Cli, watch: bool, name: String) -> Self {
        Self {
            file: cli.input.clone().expect("Mode::Run guarantees an INPUT"),
            program: cli.program.clone(),
            session: cli.session.clone(),
            store: cli.store.clone(),
            watch,
            name,
        }
    }
}

fn main() -> anyhow::Result<()> {
    init_logging();

    let cli = Cli::parse_argv("highorder-desktop", 0);
    let plan = launch::plan(&cli);

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;

    let feed = Arc::new(Feed::default());
    let stdin: StdinSlot = Arc::new(Mutex::new(None));
    let children = Arc::new(Children::default());
    let recents = Arc::new(RecentsSlot::default());
    let control = Arc::new(RunControl::default());
    let serve_state = Arc::new(ServeState::default());

    let launcher = matches!(plan, Plan::Launcher);

    if let Plan::Failure {
        message,
        code,
        input: _,
    } = &plan
    {
        feed.set_kind("failure");
        let message = message.clone();
        feed.push(&format!("{message}\n"));
        feed.finish(*code, Some(message), false);
    }

    let window_label = if launcher { LAUNCHER } else { WINDOW };
    let window_title = if launcher {
        "HighOrder — 选择要运行的程序".to_owned()
    } else {
        format!(
            "HighOrder — {} — {}",
            plan.input_name(),
            Status::Starting.label()
        )
    };

    let handle = runtime.handle().clone();
    let app_feed = feed.clone();
    let app_stdin = stdin.clone();
    let app_recents = recents.clone();
    let app_children = children.clone();
    let app_control = control.clone();
    let app_serve = serve_state.clone();
    let setup_cli = cli.clone();
    let setup_plan = plan.clone();

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(app_feed.clone())
        .manage(app_stdin.clone())
        .manage(app_recents.clone())
        .manage(app_children.clone())
        .manage(app_control.clone())
        .invoke_handler(tauri::generate_handler![
            console_snapshot,
            console_input,
            console_stop,
            console_rerun,
            launcher_pick,
            launcher_describe,
            launcher_start,
            launcher_sessions,
            launcher_stop,
            launcher_recents,
            launcher_forget
        ])
        .setup(move |app| {
            // The data directory needs the app handle, so recents open here.
            match app.path().app_data_dir() {
                Ok(directory) => match Recents::open(&directory.join("desktop.sqlite")) {
                    Ok(opened) => {
                        if let Ok(mut slot) = app_recents.0.lock() {
                            *slot = Some(opened);
                        }
                    }
                    Err(error) => tracing::warn!("{error}"),
                },
                Err(error) => tracing::warn!("cannot resolve the app data directory: {error}"),
            }

            // Serving needs its URL before the webview exists, so the server
            // starts here; a watch session then restarts it behind the window.
            let mut remote: Option<String> = None;
            // A Serve window that could not start still needs a page: it becomes
            // the console page, whose transcript already holds the refusal.
            let mut serve_failed = false;

            if let Plan::Serve { watch, .. } = &setup_plan {
                let config = server_config(&setup_cli, app.handle(), *watch);
                match handle.block_on(start_server(config)) {
                    Ok((server, stop)) => {
                        tracing::info!(url = %server.url(), "session started");
                        remote = Some(server.url());
                        app_serve.install(server, stop);
                        set_title(app.handle(), &setup_plan.input_name(), Status::Running);
                    }
                    Err(error) => {
                        serve_failed = true;
                        let _ = set_serve_failed_title(app.handle(), &setup_plan.input_name());
                        let message = error.to_string();
                        app_feed.set_kind("failure");
                        app_feed.push(&format!("{message}\n"));
                        app_feed.finish(1, Some(message), false);
                    }
                }
            }

            let page = if serve_failed {
                CONSOLE_PAGE
            } else if launcher {
                LAUNCHER_PAGE
            } else if matches!(
                setup_plan,
                Plan::Run { .. } | Plan::Build { .. } | Plan::Migrate { .. } | Plan::Failure { .. }
            ) {
                CONSOLE_PAGE
            } else {
                LAUNCHER_PAGE
            };

            let target = match &remote {
                Some(url) => WebviewUrl::External(url.parse()?),
                None => WebviewUrl::App(page.into()),
            };

            let window = WebviewWindowBuilder::new(app, window_label, target)
                .title(window_title.clone())
                .inner_size(1280.0, 832.0)
                .min_inner_size(720.0, 480.0)
                .build()?;

            if !serve_failed {
                if let Plan::Serve {
                    input: Some(input),
                    watch: true,
                } = &setup_plan
                {
                    start_serve_watch(
                        handle.clone(),
                        app.handle().clone(),
                        window.clone(),
                        setup_cli.clone(),
                        app_serve.clone(),
                        input.clone(),
                    );
                    return Ok(());
                }
                if matches!(setup_plan, Plan::Serve { .. }) {
                    return Ok(());
                }
            }

            match setup_plan.clone() {
                Plan::Run { watch, .. } => {
                    app_feed.set_kind("run");
                    let name = setup_plan.input_name();
                    start_run(
                        handle.clone(),
                        app.handle().clone(),
                        app_feed.clone(),
                        app_stdin.clone(),
                        app_control.clone(),
                        RunSpec::from_cli(&setup_cli, watch, name),
                    );
                }
                plan @ (Plan::Build { .. } | Plan::Migrate { .. }) => {
                    app_feed.set_kind("task");
                    start_task(handle.clone(), app.handle().clone(), app_feed.clone(), plan);
                }
                // Launcher and Failure have nothing left to start.
                _ => {}
            }

            Ok(())
        })
        .on_window_event(move |window, event| {
            // A file dropped on the launcher behaves exactly like one picked.
            if window.label() != LAUNCHER {
                return;
            }
            let tauri::WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) = event
            else {
                return;
            };
            let Some(path) = paths.first().cloned() else {
                return;
            };

            let app = window.app_handle().clone();
            std::thread::spawn(move || match highorder_desktop::launcher::describe(&path) {
                Ok(summary) => {
                    let kind = if summary.is_directory {
                        "directory"
                    } else {
                        "file"
                    };
                    let _ = app
                        .state::<Arc<RecentsSlot>>()
                        .with(|recents| recents.record(&path, kind));
                    let _ = app.emit_to(LAUNCHER, "launcher://selection", summary);
                }
                Err(error) => {
                    let _ = app.emit_to(LAUNCHER, "launcher://error", error);
                }
            });
        })
        .build(tauri::generate_context!())?;

    // `run_return` (not `run`) is what makes the cleanup possible: `run` calls
    // `std::process::exit` on the way out, so the graceful stop would be skipped.
    let exit_code = app.run_return(|_app, _event| {});

    control.send(Signal::Stop);
    control.cancel();
    if let Some(handle) = serve_state.stop() {
        let _ = runtime
            .block_on(async { tokio::time::timeout(Duration::from_secs(5), handle.join()).await });
        tracing::info!("session stopped");
    }

    if launcher {
        // Sessions started from the launcher are their own processes: closing
        // the launcher must not kill windows the user still has open.
        let running = children
            .list()
            .iter()
            .filter(|session| session.running)
            .count();
        if running > 0 {
            tracing::info!("{running} session window(s) are still open");
        }
    }

    std::process::exit(exit_code);
}

/// The configuration for this process's server.
///
/// A Serve session gets a per-process data directory by default
/// (`<app_data>/sessions/<pid>/{store,sessions}.sqlite`, `docs/desktop.md` §3.4),
/// so two windows never fight over one `StoreLock`. An explicit `--store` /
/// `--session-store` still wins, and a console run writes nothing unless asked:
/// one execution has no state worth a file of its own.
fn server_config(cli: &Cli, app: &tauri::AppHandle, watching: bool) -> ServerConfig {
    let mut config = highorder_cli::server_config(cli);

    // The built client is the window's content: the bundled copy, or the one
    // next to the workspace during development. An explicit `--assets` wins.
    if cli.assets.is_none() {
        if let Some(assets) = web_assets(app) {
            config = config.with_assets(assets);
        }
    }

    if let Ok(directory) = app.path().app_data_dir() {
        let session = directory
            .join("sessions")
            .join(std::process::id().to_string());
        // `StoreLock` and SQLite create their files, not their directory.
        if (cli.store.is_none() || cli.session_store.is_none()) && !session.exists() {
            if let Err(error) = std::fs::create_dir_all(&session) {
                tracing::warn!("cannot create {}: {error}", session.display());
            }
        }
        if cli.store.is_none() {
            config = config.with_store(session.join("store.sqlite"));
        }
        if cli.session_store.is_none() {
            config = config.with_session_store(session.join("sessions.sqlite"));
        }
    }

    if watching {
        tracing::info!("watching the input; the server restarts on change");
    }

    config
}

/// Bind, then assemble. An explicit `--port` is honoured (and a busy one is an
/// error the user sees); the default is `0`, so the OS picks a free port.
async fn start_server(
    config: ServerConfig,
) -> anyhow::Result<(ServeHandle, tokio::sync::oneshot::Sender<()>)> {
    let bind: SocketAddr = if config.port() == 0 {
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0))
    } else {
        config.socket_addr()?
    };

    let listener = tokio::net::TcpListener::bind(bind).await?;
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let handle = serve_with(config, Some(listener), stopped).await?;
    Ok((handle, stop))
}

/// Restart the server behind the window whenever the input changes.
fn start_serve_watch(
    runtime: tokio::runtime::Handle,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    cli: Cli,
    state: Arc<ServeState>,
    input: PathBuf,
) {
    let name = input
        .file_name()
        .unwrap_or(input.as_os_str())
        .to_string_lossy()
        .into_owned();

    runtime.spawn(async move {
        let mut stamp = match highorder_core::source::fingerprint(&input) {
            Ok(stamp) => stamp,
            Err(error) => {
                tracing::warn!("{error}");
                return;
            }
        };

        loop {
            stamp = highorder_core::source::wait_for_change(&input, stamp).await;
            tracing::info!("change detected; restarting the server");

            if let Some(handle) = state.stop() {
                let _ = handle.join().await;
            }

            let config = server_config(&cli, &app, true);
            match start_server(config).await {
                Ok((server, stop)) => {
                    let url = server.url();
                    tracing::info!(url = %url, "server restarted");
                    state.install(server, stop);
                    if let Ok(url) = url.parse() {
                        let _ = window.navigate(url);
                    }
                }
                Err(error) => {
                    tracing::warn!("restart failed: {error}");
                    let _ = window.set_title(&format!(
                        "HighOrder — {name} — restart failed (see the log)"
                    ));
                }
            }
        }
    });
}

/// Run a `Program`, re-running it when `--watch` asks for it.
fn start_run(
    runtime: tokio::runtime::Handle,
    app: tauri::AppHandle,
    feed: Arc<Feed>,
    stdin: StdinSlot,
    control: Arc<RunControl>,
    spec: RunSpec,
) {
    let (signals, mut signal) = tokio::sync::mpsc::unbounded_channel();
    if let Ok(mut slot) = control.signal.lock() {
        *slot = Some(signals);
    }

    runtime.spawn(async move {
        let mut first = true;
        // `watching` differs from `spec.watch` after a cancel: Stop means "I do
        // not want this run to continue", so the session stops following the
        // file until the user asks for another run.
        let mut watching = spec.watch;
        let mut stamp = highorder_core::source::fingerprint(&spec.file).unwrap_or(0);
        feed.set_watching(watching);

        'session: loop {
            if !first {
                let chunk = feed.push("\n── re-running ──\n");
                let _ = app.emit_to(WINDOW, "console://out", chunk);
            }
            first = false;

            feed.reset_input();
            let _ = app.emit_to(WINDOW, "console://run", ());
            set_title(&app, &spec.name, Status::Running);

            // A fresh console per run: a new input channel, and a cancel flag the
            // Stop button can reach.
            let sink = Arc::new(WindowSink {
                app: app.clone(),
                label: WINDOW.to_owned(),
                feed: feed.clone(),
            });
            let (lines, waiting) = mpsc::channel();
            if let Ok(mut slot) = stdin.lock() {
                *slot = Some(lines);
            }
            let console = Shared::new(desktop_console::EventConsole::new(sink, waiting));

            let cancel = CancelFlag::new();
            control.begin(cancel.clone());

            let options = RunOptions {
                file: &spec.file,
                program: spec.program.as_deref(),
                session: spec.session.as_deref(),
                store: spec.store.as_deref(),
            };

            let outcome =
                highorder_core::run_file_with_console_and_cancel(options, console, cancel.clone())
                    .await;
            control.end();

            let cancelled = cancel.is_cancelled();
            let (code, message) = match outcome {
                Ok(code) => (code, None),
                Err(_) if cancelled => (130, Some("cancelled".to_owned())),
                Err(error) => (error.code, Some(error.message)),
            };

            if let Some(message) = &message {
                let chunk = feed.push(&format!("{message}\n"));
                let _ = app.emit_to(WINDOW, "console://out", chunk);
            }
            if cancelled {
                watching = false;
            }
            feed.set_watching(watching);
            // A cancelled run ends this run even when the session was watching.
            let exit = feed.finish(code, message, spec.watch && !cancelled);
            let _ = app.emit_to(WINDOW, "console://exit", exit);

            if watching {
                set_title(&app, &spec.name, Status::Running);
            } else {
                set_title(&app, &spec.name, Status::Exited { code });
            }

            // Wait for the next trigger. Without `--watch` only Rerun (or Stop)
            // wakes the loop; with it, a file change does too. One wake-up, not a
            // nested loop: the outer `'session` loop is the re-run.
            let restart = if watching {
                tokio::select! {
                    next = highorder_core::source::wait_for_change(&spec.file, stamp) => {
                        stamp = next;
                        true
                    }
                    signal = signal.recv() => match signal {
                        Some(Signal::Rerun) => {
                            // Rerun turns watching back on for a watch session.
                            watching = spec.watch;
                            feed.set_watching(watching);
                            stamp = highorder_core::source::fingerprint(&spec.file).unwrap_or(stamp);
                            true
                        }
                        _ => false,
                    },
                }
            } else {
                matches!(signal.recv().await, Some(Signal::Rerun))
            };

            if !restart {
                break 'session;
            }
        }

        feed.set_watching(false);
    });
}

/// Run `build` / `migrate` and show the report it prints.
fn start_task(runtime: tokio::runtime::Handle, app: tauri::AppHandle, feed: Arc<Feed>, plan: Plan) {
    let name = plan.input_name();
    set_title(&app, &name, Status::Running);

    runtime.spawn(async move {
        let outcome = match &plan {
            Plan::Build { input, output } => highorder_cli::build(input, output.as_deref()),
            Plan::Migrate { file, store } => highorder_cli::migrate(file, store).await,
            _ => unreachable!("start_task is only called for tasks"),
        };

        let (code, message) = match outcome {
            Ok(report) => {
                if !report.is_empty() {
                    let chunk = feed.push(&report);
                    let _ = app.emit_to(WINDOW, "console://out", chunk);
                }
                (0, None)
            }
            Err(message) => (1, Some(message)),
        };

        if let Some(message) = &message {
            let chunk = feed.push(&format!("{message}\n"));
            let _ = app.emit_to(WINDOW, "console://out", chunk);
        }
        let exit = feed.finish(code, message, false);
        let _ = app.emit_to(WINDOW, "console://exit", exit);
        set_title(&app, &name, Status::Exited { code });
    });
}

/// A Serve window whose server refused to start says so in its title.
fn set_serve_failed_title(app: &tauri::AppHandle, name: &str) -> Option<()> {
    let window = app.get_webview_window(WINDOW)?;
    let _ = window.set_title(&format!(
        "HighOrder — {name} — failed to start (see the window)"
    ));
    Some(())
}

/// `HighOrder — app.hola — done`; the title is the only chrome a Serve window has.
fn set_title(app: &tauri::AppHandle, name: &str, status: Status) {
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.set_title(&format!("HighOrder — {name} — {}", status.label()));
    }
}

/// Where the built web client is (`docs/desktop.md` §6).
///
/// The installed app carries it as a Tauri resource (`bundle.resources` maps
/// `apps/webapp/dist` to `webapp/`); a development run falls back to the
/// workspace copy, so `cargo run -p highorder_desktop` needs no packaging step.
fn web_assets(app: &tauri::AppHandle) -> Option<PathBuf> {
    let from_env = std::env::var_os("HIGHORDER_ASSETS").map(PathBuf::from);
    let resource = app.path().resolve("webapp", BaseDirectory::Resource).ok();
    let workspace = Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/webapp/dist"));

    let picked = assets::pick(from_env, resource, workspace);
    if picked.is_none() {
        tracing::warn!(
            "no web client found (run `pnpm build:webapp`); the window will only reach API routes"
        );
    }
    picked
}

fn init_logging() {
    let filter = std::env::var("HIGHORDER_LOG").unwrap_or_else(|_| "info".to_owned());
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::new(filter))
        .init();
}
