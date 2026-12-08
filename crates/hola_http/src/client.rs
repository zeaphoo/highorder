//! A small HTTP client: one request in, one status and body out.
//!
//! This is deliberately not a general client. It is built on the `hyper` which
//! is already in the tree (through the server), so it adds no transport of its
//! own, and it only speaks what `Fetch` needs:
//!
//! - HTTP and HTTPS. TLS is `rustls` with its `ring` provider, trusting the
//!   **system** certificate store (`rustls-native-certs`): whatever the
//!   operator installed is what the program trusts, so a private CA works
//!   without a rebuild. A self-signed certificate is still refused — `rustls`
//!   only accepts a chain which reaches a trust anchor, and there is
//!   deliberately no hook for a custom verifier;
//! - a request is one round trip: connect, send, read the whole body. A
//!   document does not stream, and a status plus a body is what it can hold.

use std::time::Duration;

use bytes::Bytes;
use http::{Method, Request};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper_rustls::HttpsConnector;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::client::legacy::Client as HyperClient;
use hyper_util::rt::TokioExecutor;

/// The connector: plain TCP for `http://`, rustls for `https://`.
///
/// The system store is the whole trust decision. Reading it can fail (a
/// container with no CA bundle), which is why building a client is fallible;
/// the handler reports that at call time rather than pretending HTTPS works.
type Connector = HttpsConnector<HttpConnector>;

/// Why a request produced no response.
#[derive(Debug, Clone)]
pub struct ClientError {
    message: String,
}

impl ClientError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    /// The message a document sees.
    #[inline]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl std::fmt::Display for ClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// What a request produced.
#[derive(Debug, Clone)]
pub struct Response {
    /// The status code.
    pub status: u16,
    /// The whole body, as text.
    ///
    /// A document interpolates text and indexes objects; a byte array would be
    /// a second value type for the same payload, so a body which is not valid
    /// UTF-8 is reported as an error instead.
    pub body: String,
}

/// A request to make.
#[derive(Debug, Clone)]
pub struct RequestSpec {
    pub method: Method,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
}

impl RequestSpec {
    /// A `GET` for `url`.
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            method: Method::GET,
            url: url.into(),
            headers: Vec::new(),
            body: None,
        }
    }
}

/// One connection-wide client, shared by every request an app makes.
#[derive(Debug, Clone)]
pub struct HttpClient {
    inner: HyperClient<Connector, Full<Bytes>>,
}

impl HttpClient {
    /// Construct a client.
    ///
    /// Connections are pooled by `hyper`, so one client per app is the intended
    /// shape.
    pub fn new() -> Result<Self, ClientError> {
        let mut http = HttpConnector::new();
        // `hyper` refuses to talk to a scheme other than the one it was built
        // for; the connector is built for both and picks per request.
        http.enforce_http(false);

        let tls = hyper_rustls::HttpsConnectorBuilder::new()
            .with_native_roots()
            .map_err(|error| {
                ClientError::new(format!(
                    "the system certificate store could not be read: {error}"
                ))
            })?
            .https_or_http()
            .enable_http1()
            .wrap_connector(http);

        Ok(Self {
            inner: HyperClient::builder(TokioExecutor::new()).build(tls),
        })
    }

    /// Make one request, giving up after `timeout`.
    pub async fn send(
        &self,
        spec: RequestSpec,
        timeout: Duration,
    ) -> Result<Response, ClientError> {
        if !(spec.url.starts_with("http://") || spec.url.starts_with("https://")) {
            return Err(ClientError::new(format!(
                "`{}` is not an http:// or https:// URL",
                spec.url
            )));
        }

        match tokio::time::timeout(timeout, self.send_inner(spec)).await {
            Ok(result) => result,
            Err(_) => Err(ClientError::new(format!("no response within {timeout:?}"))),
        }
    }

    async fn send_inner(&self, spec: RequestSpec) -> Result<Response, ClientError> {
        let mut request = Request::builder().method(spec.method).uri(&spec.url);

        for (name, value) in &spec.headers {
            request = request.header(name.as_str(), value.as_str());
        }

        let body = spec.body.map(Bytes::from).unwrap_or_default();

        let request = request
            .body(Full::new(body))
            .map_err(|error| ClientError::new(format!("invalid request: {error}")))?;

        let response = self
            .inner
            .request(request)
            .await
            .map_err(|error| ClientError::new(format!("request failed: {error}")))?;

        let status = response.status().as_u16();
        let body = collect(response.into_body()).await?;

        Ok(Response { status, body })
    }
}

async fn collect(body: Incoming) -> Result<String, ClientError> {
    let bytes = body
        .collect()
        .await
        .map_err(|error| ClientError::new(format!("reading the body failed: {error}")))?
        .to_bytes();

    String::from_utf8(bytes.to_vec()).map_err(|_| ClientError::new("the body is not valid UTF-8"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_scheme_which_is_not_http_is_reported() {
        let client = HttpClient::new().expect("the system store is readable");

        let error = client
            .send(
                RequestSpec::get("ftp://example.com"),
                Duration::from_secs(1),
            )
            .await
            .expect_err("ftp is not http");

        assert!(error.message().contains("http://"), "{error}");
    }

    #[tokio::test]
    async fn https_is_attempted_over_tls() {
        let client = HttpClient::new().expect("the system store is readable");

        // Nothing listens on port 1: the error has to be the connection, not
        // "https is unsupported", which is what proves the TLS path is wired.
        let error = client
            .send(
                RequestSpec::get("https://127.0.0.1:1/"),
                Duration::from_secs(2),
            )
            .await
            .expect_err("nothing listens there");

        assert!(error.message().contains("request failed"), "{error}");
        assert!(!error.message().contains("unsupported"), "{error}");
    }

    #[tokio::test]
    async fn a_refused_connection_is_an_error_not_a_panic() {
        let client = HttpClient::new().expect("the system store is readable");

        // Port 1 on loopback is not listening.
        let error = client
            .send(
                RequestSpec::get("http://127.0.0.1:1/"),
                Duration::from_secs(2),
            )
            .await
            .expect_err("nothing listens there");

        assert!(error.message().contains("request failed"), "{error}");
    }
}
