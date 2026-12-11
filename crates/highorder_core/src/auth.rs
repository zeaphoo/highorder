//! Host-supplied identity (`docs/hola/session.md` §3).
//!
//! Authentication itself is not a language feature. A reverse proxy, an OAuth
//! callback, or the embedding host resolves the user and forwards a small set
//! of headers. This module turns those headers into the read-only `user`
//! object every execution sees.
//!
//! Identity headers are only trustworthy when the request came through a
//! trusted hop. Configure [`crate::ServerConfig::with_auth_token`] and the
//! proxy must also send `X-HighOrder-Auth: <token>`; without a token the
//! headers are accepted for local development and trusted-proxy setups where
//! the listener is not publicly reachable.

use axum::http::HeaderMap;
use hola_bytecode::value::{Object, Value};

/// The authenticated (or anonymous) caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub id: Option<String>,
    pub name: Option<String>,
    pub roles: Vec<String>,
}

impl Identity {
    pub fn anonymous() -> Self {
        Self {
            id: None,
            name: None,
            roles: Vec::new(),
        }
    }

    pub fn is_anonymous(&self) -> bool {
        self.id.is_none()
    }

    /// The `user` object the VM reads: `{ anonymous, id, name, roles }`.
    pub fn to_value(&self) -> Value {
        let mut object = Object::new();
        object.insert("anonymous", Value::bool(self.is_anonymous()));
        object.insert(
            "id",
            self.id
                .as_ref()
                .map(|id| Value::string(id.as_str()))
                .unwrap_or_else(Value::null),
        );
        object.insert(
            "name",
            self.name
                .as_ref()
                .map(|name| Value::string(name.as_str()))
                .unwrap_or_else(Value::null),
        );
        object.insert(
            "roles",
            Value::vec(
                self.roles
                    .iter()
                    .map(|role| Value::string(role.as_str()))
                    .collect(),
            ),
        );
        Value::object(object)
    }
}

/// Parse identity headers, optionally requiring the shared secret `token`.
///
/// `X-HighOrder-User` is the identity; `X-HighOrder-Name` is display text and
/// `X-HighOrder-Roles` is a comma-separated role list. An empty user header is
/// anonymous.
pub fn from_headers(headers: &HeaderMap, token: Option<&str>) -> Identity {
    if let Some(expected) = token {
        let supplied = headers
            .get("x-highorder-auth")
            .and_then(|value| value.to_str().ok())
            .unwrap_or("");
        if !constant_time_eq(expected.as_bytes(), supplied.as_bytes()) {
            return Identity::anonymous();
        }
    }

    let Some(id) = headers
        .get("x-highorder-user")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return Identity::anonymous();
    };

    let name = headers
        .get("x-highorder-name")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);

    let roles = headers
        .get("x-highorder-roles")
        .and_then(|value| value.to_str().ok())
        .map(|value| {
            value
                .split(',')
                .map(str::trim)
                .filter(|role| !role.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();

    Identity {
        id: Some(id.to_owned()),
        name,
        roles,
    }
}

/// Compare two byte strings without an early exit on the first mismatch.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }

    let mut difference = 0u8;
    for (left, right) in a.iter().zip(b) {
        difference |= left ^ right;
    }
    difference == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in pairs {
            headers.insert(*name, HeaderValue::from_str(value).unwrap());
        }
        headers
    }

    #[test]
    fn no_headers_is_anonymous() {
        let identity = from_headers(&HeaderMap::new(), None);
        assert!(identity.is_anonymous());
        let value = identity.to_value();
        assert_eq!(
            value.as_object().unwrap().get("anonymous"),
            Some(&Value::bool(true))
        );
    }

    #[test]
    fn identity_headers_are_read() {
        let identity = from_headers(
            &headers(&[
                ("x-highorder-user", "u_1"),
                ("x-highorder-name", "Ada"),
                ("x-highorder-roles", "admin, editor"),
            ]),
            None,
        );
        assert_eq!(identity.id.as_deref(), Some("u_1"));
        assert_eq!(identity.name.as_deref(), Some("Ada"));
        assert_eq!(identity.roles, ["admin", "editor"]);
    }

    #[test]
    fn a_configured_token_is_required_before_identity_is_trusted() {
        let identity = from_headers(
            &headers(&[("x-highorder-user", "u_1"), ("x-highorder-auth", "wrong")]),
            Some("secret"),
        );
        assert!(identity.is_anonymous());

        let identity = from_headers(
            &headers(&[("x-highorder-user", "u_1"), ("x-highorder-auth", "secret")]),
            Some("secret"),
        );
        assert_eq!(identity.id.as_deref(), Some("u_1"));
    }

    #[test]
    fn token_comparison_does_not_accept_a_prefix() {
        assert!(!constant_time_eq(b"secret", b"secre"));
        assert!(!constant_time_eq(b"secret", b"Secret"));
        assert!(constant_time_eq(b"secret", b"secret"));
    }
}
