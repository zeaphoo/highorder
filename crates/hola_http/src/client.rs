//! A small HTTP client: one request in, one status and body out.
//!
//! This is deliberately not a general client. It is built on the `hyper` which
//! is already in the tree (through the server), so it adds no transport of its
//! own, and it only speaks what `Fetch` needs:
//!
//! - plain HTTP. `https://` is reported as unsupported until a TLS layer is
//!   wired in — see [`Fetch`](crate::fetch) for why that is a decision and not
//!   an oversight;
//! - a request is one round trip: connect, send, read the whole body. A
//!   document does not stream, and a status plus a body is what it can hold.

use std::time::Duration;

use bytes::Bytes;
use http::{Method, Request};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::client::legacy::Client as HyperClient;
use hyper_util::rt::TokioExecutor;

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
    inner: HyperClient<HttpConnector, Full<Bytes>>,
}

impl Default for HttpClient {
    fn default() -> Self {
        Self::new()
    }
}

impl HttpClient {
    /// Construct a client.
    ///
    /// Connections are pooled by `hyper`, so one client per app is the intended
    /// shape.
    pub fn new() -> Self {
        Self {
            inner: HyperClient::builder(TokioExecutor::new()).build_http(),
        }
    }

    /// Make one request, giving up after `timeout`.
    pub async fn send(
        &self,
        spec: RequestSpec,
        timeout: Duration,
    ) -> Result<Response, ClientError> {
        if !spec.url.starts_with("http://") {
            // `hyper`'s plain connector speaks HTTP only; saying so here is
            // better than a confusing connection error.
            return Err(ClientError::new(format!(
                "`{}` is not supported yet: only `http://` works, HTTPS needs a TLS layer",
                spec.url
            )));
        }

        match tokio::time::timeout(timeout, self.send_inner(spec)).await {
            Ok(result) => result,
            Err(_) => Err(ClientError::new(format!(
                "no response within {timeout:?}"
            ))),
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

    String::from_utf8(bytes.to_vec())
        .map_err(|_| ClientError::new("the body is not valid UTF-8"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn https_is_reported_as_unsupported() {
        let client = HttpClient::new();

        let error = client
            .send(RequestSpec::get("https://example.com"), Duration::from_secs(1))
            .await
            .expect_err("no TLS layer");

        assert!(error.message().contains("HTTPS"), "{error}");
    }

    #[tokio::test]
    async fn a_refused_connection_is_an_error_not_a_panic() {
        let client = HttpClient::new();

        // Port 1 on loopback is not listening.
        let error = client
            .send(RequestSpec::get("http://127.0.0.1:1/"), Duration::from_secs(2))
            .await
            .expect_err("nothing listens there");

        assert!(error.message().contains("request failed"), "{error}");
    }
}
