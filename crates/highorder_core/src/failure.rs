//! The top-level failure report (`docs/hola/failure.md` §10).
//!
//! A caught failure lives in `error`; a failure which escapes the execution gets
//! this shape. It is deliberately a value, not a formatted string: the code is
//! stable, the location comes from compile-time spans, and details/trace are
//! optional.

use serde::Serialize;

use hola_bytecode::error::VmError;

use crate::execute::ExecError;

/// One resolved source position.
#[derive(Debug, Clone, Serialize)]
pub struct FailureLocation {
    pub file: String,
    pub line: usize,
    pub column: usize,
}

/// The JSON shape of an uncaught failure.
#[derive(Debug, Clone, Serialize)]
pub struct FailureReport {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<FailureLocation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub trace: Vec<String>,
}

impl FailureReport {
    /// Build the report from a VM error.
    ///
    /// `VmError::as_value` already owns the stable `code`/`message`/`command`/
    /// `details` rules (`error` object contract); reuse it rather than defining
    /// a second derivation which could drift.
    pub fn from_vm(error: &VmError) -> Self {
        let value = error.as_value();
        let object = value.as_object();

        let field = |key: &str| object.as_ref().and_then(|object| object.get(key).cloned());

        let code = field("code")
            .and_then(|value| value.as_string().map(|value| value.as_str().to_owned()))
            .unwrap_or_else(|| error.code().to_owned());

        let message = field("message")
            .and_then(|value| value.as_string().map(|value| value.as_str().to_owned()))
            .unwrap_or_else(|| error.kind().to_string());

        let command = field("command")
            .and_then(|value| value.as_string().map(|value| value.as_str().to_owned()))
            .filter(|value| !value.is_empty());

        let details = field("details").map(|value| hola_http::json::to_json(&value));

        let location = error.source().map(|source| FailureLocation {
            file: source.name.clone(),
            line: source.line,
            column: source.column,
        });

        let trace = error
            .trace()
            .iter()
            .filter_map(|frame| frame.location.clone())
            .collect();

        Self {
            code,
            message,
            command,
            location,
            details,
            trace,
        }
    }

    /// The report as a JSON value, ready for an HTTP/WS envelope.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self).expect("a failure report is serializable")
    }
}

impl From<&VmError> for FailureReport {
    fn from(error: &VmError) -> Self {
        Self::from_vm(error)
    }
}

/// The `error` member of an execution response.
///
/// A VM failure gets the full report; budget/cancellation/unsupported stay the
/// existing host-shaped error because they have no source span or details.
pub fn execution_error(error: &ExecError) -> serde_json::Value {
    match error {
        ExecError::Vm(error) => FailureReport::from_vm(error).to_json(),
        other => serde_json::json!({
            "code": "host",
            "message": other.to_string(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hola_bytecode::error::{TraceFrame, VmErrorKind};
    use hola_bytecode::value::{Object, Value};
    use hola_core::Span;

    #[test]
    fn an_assert_failure_carries_every_report_field() {
        let mut details = Object::new();
        details.insert("count", Value::integer(0));

        let mut error = VmError::assertion(
            "cart_empty",
            "items must not be empty",
            Some(Value::object(details)),
        )
        .with_source(hola_bytecode::error::SourceLocation {
            file: 0,
            name: "pages/cart.hola".to_owned(),
            line: 42,
            column: 5,
            span: Span::new(10, 20),
        })
        .with_location("Program.shop.ConsoleOut.text");
        error.push_frame(TraceFrame {
            ip: 7,
            span: None,
            location: Some("InvokeAction.checkout".to_owned()),
        });

        let report = FailureReport::from_vm(&error);
        let json = report.to_json();

        assert_eq!(json["code"], "cart_empty");
        assert_eq!(json["message"], "items must not be empty");
        assert_eq!(json["command"], "text");
        assert_eq!(json["location"]["file"], "pages/cart.hola");
        assert_eq!(json["location"]["line"], 42);
        assert_eq!(json["location"]["column"], 5);
        assert_eq!(json["details"]["count"], 0);
        assert_eq!(json["trace"][0], "InvokeAction.checkout");
    }

    #[test]
    fn a_host_failure_has_no_invented_location() {
        let error = VmError::new(VmErrorKind::Host {
            message: "boom".to_owned(),
        });
        let json = FailureReport::from_vm(&error).to_json();

        assert_eq!(json["code"], "host");
        assert_eq!(json["message"], "boom");
        assert!(json.get("location").is_none());
        assert!(json.get("trace").is_none());
    }
}
