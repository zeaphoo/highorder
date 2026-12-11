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
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_owned(),
            port: 8080,
            program: None,
            assets: None,
            store: None,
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
        }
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
}
