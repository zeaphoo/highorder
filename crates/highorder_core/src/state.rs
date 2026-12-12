//! What every request shares.
//!
//! One [`App`] (the bytecode plus the runtime context) is assembled when the
//! server starts; every request gets a machine of its own
//! (`docs/hola/vm-architecture.md` §0), a fresh cancellation flag and a slice of
//! the concurrency budget.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use hola_bytecode::value::Value;
use tokio::sync::{mpsc::UnboundedSender, Mutex, Semaphore};

use crate::sessions::{SessionBackend, SessionRecord};
use crate::store::{MemoryStore, StoreBackend};

use crate::app::App;
use crate::execute::Limits;

struct SessionEntry {
    data: BTreeMap<String, Value>,
    touched: Instant,
    /// The identity this session was last saved for, if any. A change from
    /// anonymous to authenticated rotates the id (`session.md` §2.1).
    identity: Option<String>,
}

/// One compiled event handler on a Page.
#[derive(Clone)]
pub struct PageEventApp {
    pub name: String,
    pub event: String,
    pub app: Arc<App>,
}

/// One compiled `Service` endpoint.
#[derive(Clone)]
pub struct ServiceApp {
    pub method: String,
    pub path: String,
    pub auth: String,
    pub app: Arc<App>,
}

/// One compiled `Modal` plus its name.
#[derive(Clone)]
pub struct ModalApp {
    pub name: String,
    pub app: Arc<App>,
}

/// One compiled `Page` plus the route it answers.
#[derive(Clone)]
pub struct PageApp {
    pub name: String,
    pub route: String,
    pub app: Arc<App>,
    pub events: Vec<PageEventApp>,
    pub valid: Vec<(String, Vec<String>)>,
    pub refresh: Option<i64>,
    pub inputs: Vec<String>,
}

impl PageApp {
    /// Whether this page is valid for the request's reported facts.
    pub fn valid_for(&self, headers: &axum::http::HeaderMap, query: Option<&str>) -> bool {
        if self.valid.is_empty() {
            return true;
        }

        let facts = query
            .unwrap_or_default()
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .collect::<std::collections::BTreeMap<_, _>>();

        self.valid.iter().all(|(name, accepted)| {
            let header = match name.as_str() {
                "page_size" => "x-page-size",
                "platform" => "x-platform",
                _ => name.as_str(),
            };
            let value = facts
                .get(name.as_str())
                .copied()
                .or_else(|| headers.get(header).and_then(|value| value.to_str().ok()));

            value.is_some_and(|value| accepted.iter().any(|candidate| candidate == value))
        })
    }

    /// Whether `path` matches this page's route (`:id` segments are wildcards).
    pub fn matches(&self, path: &str) -> bool {
        let route = self
            .route
            .split('/')
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>();
        let path = path
            .split('/')
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>();

        let mut path_index = 0;
        for segment in route {
            if let Some(_rest) = segment.strip_prefix('*') {
                return true;
            }
            let Some(current) = path.get(path_index) else {
                return false;
            };
            if !segment.starts_with(':') && segment != *current {
                return false;
            }
            path_index += 1;
        }

        path_index == path.len()
    }
}

/// The state an HTTP handler is given.
#[derive(Clone)]
pub struct AppState {
    /// The program to run, or `None` when the server was started without one.
    app: Option<Arc<App>>,
    /// How many executions may run at once.
    permits: Arc<Semaphore>,
    /// What one execution is allowed to spend.
    limits: Limits,
    /// How long one execution may take.
    deadline: Duration,
    /// Where the built web client is served from, when there is one.
    assets: Option<Arc<PathBuf>>,
    /// Whether unknown asset paths fall back to index.html.
    assets_fallback: bool,
    /// Session snapshots keyed by the host-assigned session id.
    sessions: Arc<Mutex<BTreeMap<String, SessionEntry>>>,
    /// How long an untouched session survives, or forever when `None`.
    session_ttl: Option<Duration>,
    /// How many sessions are held; the oldest is evicted first.
    session_capacity: usize,
    /// Store backend shared by every request of this server.
    store: Arc<dyn StoreBackend>,
    /// Serializes load → execute → save for the Store.
    ///
    /// The language assumes one host process owns a store (`data-model.md` §10);
    /// without this guard two requests can both read the same snapshot and the
    /// later save silently erases the earlier one. Sessions are not serialized:
    /// their contract is last-write-wins.
    store_lock: Arc<Mutex<()>>,
    /// Monotonic id source; the host owns session identity (`session.md` §2).
    next_session: Arc<AtomicU64>,
    /// Page routes and their compiled apps.
    pages: Arc<Vec<PageApp>>,
    /// Modal trees compiled once and rendered per open_modal effect.
    modals: Arc<Vec<ModalApp>>,
    /// HTTP Service endpoints.
    services: Arc<Vec<ServiceApp>>,
    /// Extra static directories from `Serve.static`.
    static_dirs: Arc<Vec<(String, PathBuf, Option<String>)>>,
    /// Whether `/_ho/api/ws` is enabled.
    websocket: bool,
    /// WebSocket subscribers by topic.
    topics: Arc<Mutex<BTreeMap<String, BTreeMap<u64, UnboundedSender<String>>>>>,
    /// Monotonic WebSocket connection id.
    next_connection: Arc<AtomicU64>,
    /// Per-session, per-page render revisions.
    revisions: Arc<Mutex<BTreeMap<String, u64>>>,
    /// Maximum request body in bytes.
    max_body_bytes: usize,
    /// Maximum summed header bytes.
    max_header_bytes: usize,
    /// Maximum header count.
    max_headers: usize,
    /// Whether the session cookie carries `Secure`.
    cookie_secure: bool,
    /// Origins allowed to call the API cross-origin.
    allowed_origins: Arc<Vec<String>>,
    /// Shared secret required before identity headers are trusted.
    auth_token: Option<Arc<str>>,
    /// Optional persistence for the session table.
    session_backend: Option<Arc<dyn SessionBackend>>,
    /// Identities which logged out, until the host reports a new login.
    revoked_identities: Arc<std::sync::Mutex<std::collections::BTreeSet<String>>>,
}

impl AppState {
    /// The state of a server which runs nothing.
    pub fn empty() -> Self {
        Self::new(None)
    }

    /// The state of a server which runs `app`.
    pub fn new(app: Option<Arc<App>>) -> Self {
        Self {
            app,
            permits: Arc::new(Semaphore::new(DEFAULT_CONCURRENCY)),
            limits: Limits::budget(DEFAULT_BUDGET),
            deadline: DEFAULT_DEADLINE,
            assets: None,
            assets_fallback: true,
            sessions: Arc::new(Mutex::new(BTreeMap::new())),
            session_ttl: None,
            session_capacity: DEFAULT_SESSION_CAPACITY,
            store: Arc::new(MemoryStore::new()),
            store_lock: Arc::new(Mutex::new(())),
            next_session: Arc::new(AtomicU64::new(1)),
            pages: Arc::new(Vec::new()),
            modals: Arc::new(Vec::new()),
            services: Arc::new(Vec::new()),
            static_dirs: Arc::new(Vec::new()),
            websocket: false,
            topics: Arc::new(Mutex::new(BTreeMap::new())),
            next_connection: Arc::new(AtomicU64::new(1)),
            revisions: Arc::new(Mutex::new(BTreeMap::new())),
            max_body_bytes: 1024 * 1024,
            max_header_bytes: 32 * 1024,
            max_headers: 100,
            cookie_secure: false,
            allowed_origins: Arc::new(Vec::new()),
            auth_token: None,
            session_backend: None,
            revoked_identities: Arc::new(std::sync::Mutex::new(std::collections::BTreeSet::new())),
        }
    }

    /// Attach the program `/run` executes.
    #[must_use]
    pub fn with_app(mut self, app: Arc<App>) -> Self {
        self.app = Some(app);
        self
    }

    /// Set how many executions may run at once.
    #[must_use]
    pub fn with_concurrency(mut self, permits: usize) -> Self {
        self.permits = Arc::new(Semaphore::new(permits));
        self
    }

    /// Set what one execution may spend.
    #[must_use]
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// Serve the web client from `path`.
    #[must_use]
    pub fn with_assets(mut self, path: impl Into<PathBuf>) -> Self {
        self.assets = Some(Arc::new(path.into()));
        self
    }

    /// Set whether unknown asset paths fall back to `index.html`.
    #[must_use]
    pub fn with_assets_fallback(mut self, fallback: bool) -> Self {
        self.assets_fallback = fallback;
        self
    }

    /// Whether unknown asset paths fall back to `index.html`.
    #[inline]
    pub fn assets_fallback(&self) -> bool {
        self.assets_fallback
    }

    /// Where the web client is served from, if anywhere.
    #[inline]
    pub fn assets(&self) -> Option<&PathBuf> {
        self.assets.as_deref()
    }

    /// Set how long one execution may take.
    #[must_use]
    pub fn with_deadline(mut self, deadline: Duration) -> Self {
        self.deadline = deadline;
        self
    }

    /// Configure the request surface limits.
    #[must_use]
    pub fn with_http_limits(
        mut self,
        max_body_bytes: usize,
        max_header_bytes: usize,
        max_headers: usize,
    ) -> Self {
        self.max_body_bytes = max_body_bytes.max(1);
        self.max_header_bytes = max_header_bytes.max(1);
        self.max_headers = max_headers.max(1);
        self
    }

    #[inline]
    pub fn max_body_bytes(&self) -> usize {
        self.max_body_bytes
    }

    #[inline]
    pub fn max_header_bytes(&self) -> usize {
        self.max_header_bytes
    }

    #[inline]
    pub fn max_headers(&self) -> usize {
        self.max_headers
    }

    /// Set whether session cookies carry `Secure`.
    #[must_use]
    pub fn with_cookie_secure(mut self, secure: bool) -> Self {
        self.cookie_secure = secure;
        self
    }

    #[inline]
    pub fn cookie_secure(&self) -> bool {
        self.cookie_secure
    }

    /// Allow cross-origin API calls from these origins.
    #[must_use]
    pub fn with_allowed_origins(mut self, origins: Vec<String>) -> Self {
        self.allowed_origins = Arc::new(origins);
        self
    }

    #[inline]
    pub fn allowed_origins(&self) -> &[String] {
        &self.allowed_origins
    }

    /// Require this token in `X-HighOrder-Auth` before trusting identity.
    #[must_use]
    pub fn with_auth_token(mut self, token: Option<String>) -> Self {
        self.auth_token = token.map(Arc::from);
        self
    }

    #[inline]
    pub fn auth_token(&self) -> Option<&str> {
        self.auth_token.as_deref()
    }

    /// The caller identity described by the request headers.
    ///
    /// `X-HighOrder-Login: 1` is the host's "a new login succeeded" signal; it
    /// clears an earlier revocation before the identity is returned. Without
    /// that signal a logged-out id stays anonymous for this process.
    pub fn identity(&self, headers: &axum::http::HeaderMap) -> crate::auth::Identity {
        let identity = crate::auth::from_headers(headers, self.auth_token());
        let login = headers
            .get("x-highorder-login")
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true"));

        if let Some(id) = identity.id.as_deref() {
            if login {
                self.resume_identity(Some(id));
            } else if self.identity_revoked(id) {
                return crate::auth::Identity::anonymous();
            }
        }

        identity
    }

    /// Load an existing session table and persist every later change through
    /// `backend`.
    pub async fn attach_session_backend(&mut self, backend: Arc<dyn SessionBackend>) {
        match backend.load() {
            Ok(records) => {
                let mut sessions = self.sessions.lock().await;
                for (id, record) in records {
                    sessions.insert(
                        id,
                        SessionEntry {
                            data: record.data,
                            touched: Instant::now(),
                            identity: record.identity,
                        },
                    );
                }
            }
            Err(error) => {
                tracing::error!("cannot load sessions: {error}");
            }
        }
        self.session_backend = Some(backend);
    }

    fn persist_sessions(&self, sessions: &BTreeMap<String, SessionEntry>) {
        let Some(backend) = &self.session_backend else {
            return;
        };
        let records = sessions
            .iter()
            .map(|(id, entry)| {
                (
                    id.clone(),
                    SessionRecord {
                        data: entry.data.clone(),
                        identity: entry.identity.clone(),
                    },
                )
            })
            .collect::<BTreeMap<_, _>>();
        if let Err(error) = backend.save(&records) {
            tracing::error!("cannot persist sessions: {error}");
        }
    }

    /// The program to run, if the server has one.
    #[inline]
    pub fn app(&self) -> Option<&Arc<App>> {
        self.app.as_ref()
    }

    /// The limits one execution is given.
    #[inline]
    pub fn limits(&self) -> Limits {
        self.limits
    }

    /// How long one execution may take.
    #[inline]
    pub fn deadline(&self) -> Duration {
        self.deadline
    }

    /// Set the session TTL (`None` means no expiry).
    #[must_use]
    pub fn with_session_ttl(mut self, ttl: Option<Duration>) -> Self {
        self.session_ttl = ttl;
        self
    }

    /// Set how many sessions are held; the least recently used is evicted.
    #[must_use]
    pub fn with_session_capacity(mut self, capacity: usize) -> Self {
        self.session_capacity = capacity.max(1);
        self
    }

    fn purge_expired(&self, sessions: &mut BTreeMap<String, SessionEntry>) {
        if let Some(ttl) = self.session_ttl {
            sessions.retain(|_, entry| entry.touched.elapsed() < ttl);
        }
    }

    /// The snapshot for `id`, or an empty one when the id is unknown/expired.
    pub async fn session(&self, id: &str) -> BTreeMap<String, Value> {
        let mut sessions = self.sessions.lock().await;
        self.purge_expired(&mut sessions);

        let Some(entry) = sessions.get_mut(id) else {
            return BTreeMap::new();
        };
        entry.touched = Instant::now();
        entry.data.clone()
    }

    /// Save a session snapshot, evicting the least recently used if full.
    pub async fn save_session(&self, id: String, snapshot: BTreeMap<String, Value>) {
        self.save_session_for(id, snapshot, None).await;
    }

    /// Save a snapshot and remember which authenticated identity owns it.
    pub async fn save_session_for(
        &self,
        id: String,
        snapshot: BTreeMap<String, Value>,
        identity: Option<String>,
    ) {
        let mut sessions = self.sessions.lock().await;
        self.purge_expired(&mut sessions);

        if !sessions.contains_key(&id) && sessions.len() >= self.session_capacity {
            if let Some(oldest) = sessions
                .iter()
                .min_by_key(|(_, entry)| entry.touched)
                .map(|(key, _)| key.clone())
            {
                sessions.remove(&oldest);
            }
        }

        let previous = sessions.get(&id).and_then(|entry| entry.identity.clone());
        sessions.insert(
            id,
            SessionEntry {
                data: snapshot,
                touched: Instant::now(),
                identity: identity.or(previous),
            },
        );
        self.persist_sessions(&sessions);
    }

    /// The identity a session was last saved for.
    pub async fn session_identity(&self, id: &str) -> Option<String> {
        let mut sessions = self.sessions.lock().await;
        self.purge_expired(&mut sessions);
        sessions.get(id).and_then(|entry| entry.identity.clone())
    }

    /// Rotate the id of a *newly authenticated* session in place.
    ///
    /// Returns `id` unchanged when it is already owned by `identity`, so a
    /// logged-in client does not get a new cookie on every request.
    pub async fn rotate_on_login(&self, id: &str, identity: Option<&str>) -> String {
        let Some(identity) = identity else {
            return id.to_owned();
        };

        if self.session_identity(id).await.as_deref() == Some(identity) {
            return id.to_owned();
        }

        let next = self.renew_session(id).await;
        {
            let mut sessions = self.sessions.lock().await;
            if let Some(entry) = sessions.get_mut(&next) {
                entry.identity = Some(identity.to_owned());
            }
        }
        next
    }

    /// Rotate a session id, keeping its data (`session.md` §2.1).
    ///
    /// A host calls this after login so a pre-login cookie cannot become an
    /// authenticated session.
    pub async fn renew_session(&self, id: &str) -> String {
        let mut sessions = self.sessions.lock().await;
        let entry = sessions.remove(id);
        let next = self.next_session_id();

        if let Some(mut entry) = entry {
            entry.touched = Instant::now();
            entry.identity = None;
            sessions.insert(next.clone(), entry);
        }
        self.persist_sessions(&sessions);

        next
    }

    /// Forget a session (logout or expiry).
    pub async fn remove_session(&self, id: &str) {
        let mut sessions = self.sessions.lock().await;
        sessions.remove(id);
        self.persist_sessions(&sessions);
    }

    /// Replace the store backend (JSON file, SQLite adapter, …).
    #[must_use]
    pub fn with_store_backend(mut self, backend: Arc<dyn StoreBackend>) -> Self {
        self.store = backend;
        self
    }

    /// Take the Store transaction lock.
    ///
    /// Hold it from the snapshot read until `save_store`; this is what turns
    /// two read-modify-write requests into a serial history. It is deliberately
    /// not re-entrant: a handler calls it once and passes the same snapshot
    /// through every execution it performs.
    pub async fn lock_store(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.store_lock.lock().await
    }

    /// The store snapshot shared by this server.
    ///
    /// A backend failure is returned, never turned into an empty snapshot: a
    /// corrupt JSON file must not look like "the store is empty" and then be
    /// overwritten by the next successful save.
    pub async fn try_store(&self) -> Result<BTreeMap<String, Value>, crate::store::StoreError> {
        self.store.load()
    }

    /// Replace the store snapshot after an execution.
    pub async fn try_save_store(
        &self,
        snapshot: BTreeMap<String, Value>,
    ) -> Result<(), crate::store::StoreError> {
        self.store.save(&snapshot)
    }

    /// Forget a logged-out identity until the host reports a new login.
    ///
    /// Identity headers come from a trusted proxy; without this table a
    /// `Logout` would expire the cookie but the next request with the same
    /// `X-HighOrder-User` would be authenticated again immediately.
    pub fn revoke_identity(&self, id: Option<&str>) {
        if let Some(id) = id {
            if let Ok(mut revoked) = self.revoked_identities.lock() {
                if revoked.len() >= MAX_REVOKED_IDENTITIES {
                    if let Some(oldest) = revoked.iter().next().cloned() {
                        revoked.remove(&oldest);
                    }
                }
                revoked.insert(id.to_owned());
            }
        }
    }

    /// Clear a revocation on a host-reported login (`X-HighOrder-Login: 1`).
    pub fn resume_identity(&self, id: Option<&str>) {
        if let Some(id) = id {
            if let Ok(mut revoked) = self.revoked_identities.lock() {
                revoked.remove(id);
            }
        }
    }

    /// Whether the identity has logged out and not logged in again.
    pub fn identity_revoked(&self, id: &str) -> bool {
        self.revoked_identities
            .lock()
            .map(|revoked| revoked.contains(id))
            .unwrap_or(false)
    }

    /// How many live sessions are currently held.
    pub async fn session_count(&self) -> usize {
        let mut sessions = self.sessions.lock().await;
        self.purge_expired(&mut sessions);
        sessions.len()
    }

    /// A fresh session id. The host owns identity; the language never sees it.
    ///
    /// The id is unguessable when the OS random source is available; the
    /// counter fallback only exists so a broken RNG cannot stop the server.
    pub fn next_session_id(&self) -> String {
        let counter = self.next_session.fetch_add(1, Ordering::Relaxed);
        let mut bytes = [0u8; 16];

        if getrandom::getrandom(&mut bytes).is_ok() {
            let mut id = String::with_capacity(32);
            for byte in bytes {
                use std::fmt::Write;
                let _ = write!(id, "{byte:02x}");
            }
            return id;
        }

        format!("s{}-{counter}", std::process::id())
    }

    /// Attach compiled Pages to the server.
    #[must_use]
    pub fn with_pages(mut self, pages: Vec<PageApp>) -> Self {
        self.pages = Arc::new(pages);
        self
    }

    /// The compiled page routes.
    #[inline]
    pub fn pages(&self) -> &[PageApp] {
        &self.pages
    }

    /// Attach compiled Modal trees.
    #[must_use]
    pub fn with_modals(mut self, modals: Vec<ModalApp>) -> Self {
        self.modals = Arc::new(modals);
        self
    }

    /// Find a compiled Modal by name.
    pub fn modal_for(&self, name: &str) -> Option<ModalApp> {
        self.modals.iter().find(|modal| modal.name == name).cloned()
    }

    /// Attach Service endpoints.
    #[must_use]
    pub fn with_services(mut self, services: Vec<ServiceApp>) -> Self {
        self.services = Arc::new(services);
        self
    }

    /// The compiled Service endpoints.
    #[inline]
    pub fn services(&self) -> &[ServiceApp] {
        &self.services
    }

    /// Attach static directories from `Serve.static`.
    #[must_use]
    pub fn with_static_dirs(mut self, dirs: Vec<(String, PathBuf, Option<String>)>) -> Self {
        self.static_dirs = Arc::new(dirs);
        self
    }

    /// The static directories served by this app.
    #[inline]
    pub fn static_dirs(&self) -> &[(String, PathBuf, Option<String>)] {
        &self.static_dirs
    }

    /// Enable or disable `/_ho/api/ws`.
    #[must_use]
    pub fn with_websocket(mut self, enabled: bool) -> Self {
        self.websocket = enabled;
        self
    }

    /// Whether `/_ho/api/ws` is mounted.
    #[inline]
    pub fn websocket(&self) -> bool {
        self.websocket
    }

    /// Find a Service by its operation path, regardless of method.
    pub fn service_by_path(&self, path: &str) -> Option<ServiceApp> {
        self.services
            .iter()
            .find(|service| service.path == path)
            .cloned()
    }

    /// Find a Service by method and path.
    pub fn service_for(&self, method: &str, path: &str) -> Option<ServiceApp> {
        self.services
            .iter()
            .find(|service| service.method.eq_ignore_ascii_case(method) && service.path == path)
            .cloned()
    }

    /// Find the page for a request path.
    pub fn page_for(&self, path: &str) -> Option<PageApp> {
        self.pages.iter().find(|page| page.matches(path)).cloned()
    }

    /// Find an event handler on a page.
    pub fn event_for(&self, page: &PageApp, name: &str, event: &str) -> Option<PageEventApp> {
        page.events
            .iter()
            .find(|handler| handler.name == name && handler.event == event)
            .cloned()
    }

    /// Increment and return the render revision for one session/page pair.
    pub async fn next_revision(&self, session: &str, page: &str) -> u64 {
        let mut revisions = self.revisions.lock().await;
        let key = format!("{session}|{page}");
        let value = revisions.entry(key).or_insert(0);
        *value += 1;
        *value
    }

    /// The id for a new WebSocket connection.
    pub fn next_connection_id(&self) -> u64 {
        self.next_connection.fetch_add(1, Ordering::Relaxed)
    }

    /// Subscribe a connection to a topic.
    pub async fn subscribe(&self, connection: u64, topic: &str, sender: UnboundedSender<String>) {
        self.topics
            .lock()
            .await
            .entry(topic.to_owned())
            .or_default()
            .insert(connection, sender);
    }

    /// Remove one connection from one topic.
    pub async fn unsubscribe(&self, connection: u64, topic: &str) {
        let mut topics = self.topics.lock().await;
        if let Some(senders) = topics.get_mut(topic) {
            senders.remove(&connection);
            if senders.is_empty() {
                topics.remove(topic);
            }
        }
    }

    /// Drop every subscription a closed connection had.
    pub async fn drop_connection(&self, connection: u64) {
        let mut topics = self.topics.lock().await;
        topics.retain(|_, senders| {
            senders.remove(&connection);
            !senders.is_empty()
        });
    }

    /// Send one topic message to every subscriber; no subscribers is fine.
    pub async fn publish(&self, topic: &str, message: String) {
        let senders = self
            .topics
            .lock()
            .await
            .get(topic)
            .map(|senders| senders.values().cloned().collect::<Vec<_>>())
            .unwrap_or_default();

        for sender in senders {
            let _ = sender.send(message.clone());
        }
    }

    /// Take a permit to run an execution.
    ///
    /// `None` means the server is already running as many as it allows, which
    /// the handler reports as "too many requests" rather than queueing: a queue
    /// would let the response time grow without bound.
    pub fn try_acquire(&self) -> Option<tokio::sync::SemaphorePermit<'_>> {
        self.permits.try_acquire().ok()
    }
}

/// How many executions may run at once by default.
pub const DEFAULT_CONCURRENCY: usize = 32;

/// How many sessions are held by default before the oldest is evicted.
pub const DEFAULT_SESSION_CAPACITY: usize = 1024;

/// Upper bound on process-local logout revocations; the oldest id is dropped
/// first so a hostile identity stream cannot grow the table without bound.
pub const MAX_REVOKED_IDENTITIES: usize = 10_000;

/// How many instructions one execution may run by default.
///
/// A document is driven by I/O, so this only has to catch a program which loops
/// without waiting for anything.
pub const DEFAULT_BUDGET: usize = 10_000_000;

/// How long one execution may take by default.
///
/// This is the wall-clock bound, which a budget cannot give: a program which
/// waits on the network is not spending instructions.
pub const DEFAULT_DEADLINE: Duration = Duration::from_secs(30);

impl std::fmt::Debug for AppState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppState")
            .field("app", &self.app.is_some())
            .field("permits", &self.permits.available_permits())
            .field("limits", &self.limits)
            .field("deadline", &self.deadline)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_without_a_program_shares_nothing() {
        let state = AppState::empty();

        assert!(state.app().is_none());
        assert!(state.try_acquire().is_some());
    }

    #[test]
    fn the_concurrency_limit_is_a_limit() {
        let state = AppState::empty().with_concurrency(2);

        let a = state.try_acquire().expect("first");
        let b = state.try_acquire().expect("second");
        assert!(state.try_acquire().is_none(), "the third is refused");

        drop(a);
        assert!(state.try_acquire().is_some());
        drop(b);
    }

    #[test]
    fn the_limits_and_deadline_can_be_set() {
        let state = AppState::empty()
            .with_limits(Limits::budget(10))
            .with_deadline(Duration::from_millis(5));

        assert_eq!(state.limits().budget, Some(10));
        assert_eq!(state.deadline(), Duration::from_millis(5));
    }

    fn empty() -> BTreeMap<String, Value> {
        BTreeMap::new()
    }

    #[tokio::test]
    async fn topic_publish_reaches_subscribers() {
        let state = AppState::new(None);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        state.subscribe(1, "todo.u1", tx).await;

        state.publish("todo.u1", "hello".to_owned()).await;
        assert_eq!(rx.recv().await.as_deref(), Some("hello"));

        state.unsubscribe(1, "todo.u1").await;
        state.publish("todo.u1", "ignored".to_owned()).await;
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn renewing_a_session_keeps_its_data_under_a_new_id() {
        let state = AppState::new(None);
        let mut data = BTreeMap::new();
        data.insert("session.wizard".to_owned(), Value::integer(2));
        state.save_session("old".to_owned(), data.clone()).await;

        let next = state.renew_session("old").await;

        assert_ne!(next, "old");
        assert!(state.session("old").await.is_empty());
        assert_eq!(state.session(&next).await, data);
    }

    #[tokio::test]
    async fn login_rotates_once_and_then_keeps_the_id() {
        let state = AppState::new(None);
        state.save_session("anonymous".to_owned(), empty()).await;

        let authenticated = state.rotate_on_login("anonymous", Some("u_1")).await;
        assert_ne!(authenticated, "anonymous");
        assert_eq!(
            state.session_identity(&authenticated).await.as_deref(),
            Some("u_1")
        );

        assert_eq!(
            state.rotate_on_login(&authenticated, Some("u_1")).await,
            authenticated
        );
        assert_eq!(
            state.session_identity(&authenticated).await.as_deref(),
            Some("u_1")
        );
    }

    #[tokio::test]
    async fn a_session_backend_is_hydrated_and_written_through() {
        let path = std::env::temp_dir().join(format!(
            "highorder-state-sessions-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let backend = std::sync::Arc::new(crate::sessions::JsonSessionBackend::new(&path));
        let mut state = AppState::new(None);
        state.attach_session_backend(backend).await;

        let mut data = BTreeMap::new();
        data.insert("session.step".to_owned(), Value::integer(3));
        state
            .save_session_for("s1".to_owned(), data.clone(), Some("u_1".to_owned()))
            .await;

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("s1"));
        assert!(text.contains("session.step"));

        let mut reopened = AppState::new(None);
        reopened
            .attach_session_backend(std::sync::Arc::new(
                crate::sessions::JsonSessionBackend::new(&path),
            ))
            .await;
        assert_eq!(reopened.session("s1").await, data);
        assert_eq!(
            reopened.session_identity("s1").await.as_deref(),
            Some("u_1")
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn a_sqlite_session_backend_round_trips_through_the_state() {
        let path = std::env::temp_dir().join(format!(
            "highorder-state-sessions-{}-{}.sqlite",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut state = AppState::new(None);
        state
            .attach_session_backend(std::sync::Arc::new(
                crate::sessions::SqliteSessionBackend::new(&path),
            ))
            .await;

        let mut data = BTreeMap::new();
        data.insert("session.step".to_owned(), Value::integer(4));
        state
            .save_session_for("s1".to_owned(), data.clone(), Some("u_2".to_owned()))
            .await;

        let mut reopened = AppState::new(None);
        reopened
            .attach_session_backend(crate::sessions::backend_for(&path))
            .await;
        assert_eq!(reopened.session("s1").await, data);
        assert_eq!(
            reopened.session_identity("s1").await.as_deref(),
            Some("u_2")
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn capacity_evicts_the_least_recently_used_session() {
        let state = AppState::new(None).with_session_capacity(2);

        state.save_session("a".to_owned(), empty()).await;
        state.save_session("b".to_owned(), empty()).await;
        // Touch `a` so `b` becomes the oldest.
        let _ = state.session("a").await;
        state.save_session("c".to_owned(), empty()).await;

        assert_eq!(state.session_count().await, 2);
        assert!(state.sessions.lock().await.contains_key("a"));
        assert!(!state.sessions.lock().await.contains_key("b"));
        assert!(state.sessions.lock().await.contains_key("c"));
    }

    #[tokio::test]
    async fn an_expired_session_reads_as_empty_and_disappears() {
        let state = AppState::new(None).with_session_ttl(Some(Duration::from_millis(10)));
        state.save_session("a".to_owned(), empty()).await;

        tokio::time::sleep(Duration::from_millis(20)).await;

        assert!(state.session("a").await.is_empty());
        assert_eq!(state.session_count().await, 0);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_session_ids_are_unique() {
        let state = AppState::new(None);
        let mut tasks = Vec::new();

        for _ in 0..64 {
            let state = state.clone();
            tasks.push(tokio::spawn(async move { state.next_session_id() }));
        }

        let mut ids = std::collections::BTreeSet::new();
        for task in tasks {
            assert!(
                ids.insert(task.await.expect("task")),
                "duplicate session id"
            );
        }
        assert_eq!(ids.len(), 64);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_writes_keep_distinct_sessions() {
        let state = AppState::new(None).with_session_capacity(128);
        let mut tasks = Vec::new();

        for index in 0..64 {
            let state = state.clone();
            tasks.push(tokio::spawn(async move {
                let mut data = BTreeMap::new();
                data.insert(format!("session.s{index}"), Value::integer(index));
                state.save_session(format!("s{index}"), data).await;
            }));
        }

        for task in tasks {
            task.await.expect("task");
        }

        assert_eq!(state.session_count().await, 64);
        for index in 0..64 {
            let data = state.session(&format!("s{index}")).await;
            assert_eq!(
                data.get(&format!("session.s{index}")),
                Some(&Value::integer(index))
            );
        }
    }
}
