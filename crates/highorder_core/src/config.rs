//! Server configuration.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

/// Where the HTTP server should listen, and what it should serve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
    /// The Hola file `/run` executes, when one is configured.
    program: Option<PathBuf>,
    /// The directory holding the built web client, when one is configured.
    assets: Option<PathBuf>,
    /// The JSON file backing the Store, when one is configured.
    store: Option<PathBuf>,
    /// The file backing the server's session table (JSON, or SQLite by extension).
    session_store: Option<PathBuf>,
    /// Maximum request body in bytes.
    max_body_bytes: usize,
    /// Maximum sum of header name/value bytes.
    max_header_bytes: usize,
    /// Maximum number of request headers.
    max_headers: usize,
    /// Whether session cookies carry `Secure` (HTTPS deployments).
    cookie_secure: bool,
    /// Origins allowed to call the API cross-origin; empty means same-origin only.
    allowed_origins: Vec<String>,
    /// Shared secret a trusted proxy sends with `X-HighOrder-Auth`.
    auth_token: Option<String>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_owned(),
            port: 8080,
            program: None,
            assets: None,
            store: None,
            session_store: None,
            max_body_bytes: 1024 * 1024,
            max_header_bytes: 32 * 1024,
            max_headers: 100,
            cookie_secure: false,
            allowed_origins: Vec::new(),
            auth_token: None,
        }
    }
}

impl ServerConfig {
    pub fn new(host: impl Into<String>, port: u16) -> Self {
        Self {
            host: host.into(),
            port,
            program: None,
            assets: None,
            store: None,
            session_store: None,
            max_body_bytes: 1024 * 1024,
            max_header_bytes: 32 * 1024,
            max_headers: 100,
            cookie_secure: false,
            allowed_origins: Vec::new(),
            auth_token: None,
        }
    }

    /// The host the server binds to.
    #[inline]
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The port the server binds to (`0` asks the operating system to pick one).
    #[inline]
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Serve the program in `path` on `/run`.
    #[must_use]
    pub fn with_program(mut self, path: impl Into<PathBuf>) -> Self {
        self.program = Some(path.into());
        self
    }

    /// The program `/run` executes, if one is configured.
    #[inline]
    pub fn program(&self) -> Option<&Path> {
        self.program.as_deref()
    }

    /// Serve the built web client from `path`.
    ///
    /// One origin: the page, its assets and the protocol endpoint come from the
    /// same server, so there is no CORS and no proxy, and the browser and the
    /// runtime are always the same build.
    #[must_use]
    pub fn with_assets(mut self, path: impl Into<PathBuf>) -> Self {
        self.assets = Some(path.into());
        self
    }

    /// The directory the web client is served from, if one is configured.
    #[inline]
    pub fn assets(&self) -> Option<&Path> {
        self.assets.as_deref()
    }

    /// Persist the Store to `path` (JSON).
    #[must_use]
    pub fn with_store(mut self, path: impl Into<PathBuf>) -> Self {
        self.store = Some(path.into());
        self
    }

    /// The Store backend file, if one is configured.
    #[inline]
    pub fn store(&self) -> Option<&Path> {
        self.store.as_deref()
    }

    /// Persist the HTTP server's session table to `path`.
    #[must_use]
    pub fn with_session_store(mut self, path: impl Into<PathBuf>) -> Self {
        self.session_store = Some(path.into());
        self
    }

    #[inline]
    pub fn session_store(&self) -> Option<&Path> {
        self.session_store.as_deref()
    }

    /// Limit request bodies (bytes).
    #[must_use]
    pub fn with_max_body_bytes(mut self, bytes: usize) -> Self {
        self.max_body_bytes = bytes.max(1);
        self
    }

    #[inline]
    pub fn max_body_bytes(&self) -> usize {
        self.max_body_bytes
    }

    /// Limit the summed header name/value bytes.
    #[must_use]
    pub fn with_max_header_bytes(mut self, bytes: usize) -> Self {
        self.max_header_bytes = bytes.max(1);
        self
    }

    #[inline]
    pub fn max_header_bytes(&self) -> usize {
        self.max_header_bytes
    }

    /// Limit the number of request headers.
    #[must_use]
    pub fn with_max_headers(mut self, count: usize) -> Self {
        self.max_headers = count.max(1);
        self
    }

    #[inline]
    pub fn max_headers(&self) -> usize {
        self.max_headers
    }

    /// Mark session cookies `Secure`; required whenever the server is on HTTPS.
    #[must_use]
    pub fn with_cookie_secure(mut self, secure: bool) -> Self {
        self.cookie_secure = secure;
        self
    }

    #[inline]
    pub fn cookie_secure(&self) -> bool {
        self.cookie_secure
    }

    /// Allow an origin to call the API cross-origin (repeatable).
    #[must_use]
    pub fn with_allowed_origin(mut self, origin: impl Into<String>) -> Self {
        let origin = origin.into();
        if !origin.trim().is_empty() && !self.allowed_origins.contains(&origin) {
            self.allowed_origins.push(origin);
        }
        self
    }

    #[inline]
    pub fn allowed_origins(&self) -> &[String] {
        &self.allowed_origins
    }

    /// Require `X-HighOrder-Auth: <token>` before trusting identity headers.
    #[must_use]
    pub fn with_auth_token(mut self, token: impl Into<String>) -> Self {
        self.auth_token = Some(token.into());
        self
    }

    #[inline]
    pub fn auth_token(&self) -> Option<&str> {
        self.auth_token.as_deref()
    }

    /// Resolves the configuration into a socket address.
    ///
    /// Accepts either a plain IP (`127.0.0.1`) or a host name (`localhost`).
    pub fn socket_addr(&self) -> anyhow::Result<SocketAddr> {
        let host = self.host.trim();
        if host.is_empty() {
            anyhow::bail!("host must not be empty");
        }

        let candidate = format!("{host}:{}", self.port);
        candidate.parse().or_else(|parse_err| {
            // Fall back to DNS resolution for host names such as `localhost`.
            use std::net::ToSocketAddrs;
            candidate
                .to_socket_addrs()
                .map_err(|dns_err| {
                    anyhow::anyhow!("invalid listen address {candidate}: {parse_err} ({dns_err})")
                })?
                .next()
                .ok_or_else(|| anyhow::anyhow!("{candidate} did not resolve to any address"))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_loopback_8080() {
        let addr = ServerConfig::default().socket_addr().unwrap();
        assert_eq!(addr.to_string(), "127.0.0.1:8080");
    }

    #[test]
    fn assets_can_be_configured() {
        let config = ServerConfig::default().with_assets("web/dist");
        assert_eq!(config.assets(), Some(Path::new("web/dist")));
        assert!(ServerConfig::default().assets().is_none());
    }

    #[test]
    fn a_program_can_be_configured() {
        let config = ServerConfig::new("127.0.0.1", 8080);
        assert!(config.program().is_none());

        let config = config.with_program("examples/hello.hola");
        assert_eq!(config.program(), Some(Path::new("examples/hello.hola")));
    }

    #[test]
    fn accepts_host_names() {
        let addr = ServerConfig::new("localhost", 9000).socket_addr().unwrap();
        assert_eq!(addr.port(), 9000);
    }

    #[test]
    fn rejects_empty_host() {
        assert!(ServerConfig::new("  ", 8080).socket_addr().is_err());
    }

    #[test]
    fn rejects_garbage_host() {
        assert!(ServerConfig::new("not a host", 8080).socket_addr().is_err());
    }

    #[test]
    fn security_limits_have_safe_defaults_and_builders() {
        let config = ServerConfig::default();
        assert_eq!(config.max_body_bytes(), 1024 * 1024);
        assert_eq!(config.max_header_bytes(), 32 * 1024);
        assert_eq!(config.max_headers(), 100);
        assert!(!config.cookie_secure());
        assert!(config.allowed_origins().is_empty());
        assert!(config.auth_token().is_none());

        let config = config
            .with_max_body_bytes(10)
            .with_max_header_bytes(20)
            .with_max_headers(3)
            .with_cookie_secure(true)
            .with_allowed_origin("https://app.example")
            .with_allowed_origin("https://app.example")
            .with_auth_token("secret");

        assert_eq!(config.max_body_bytes(), 10);
        assert_eq!(config.max_header_bytes(), 20);
        assert_eq!(config.max_headers(), 3);
        assert!(config.cookie_secure());
        assert_eq!(config.allowed_origins(), ["https://app.example"]);
        assert_eq!(config.auth_token(), Some("secret"));
    }
}
