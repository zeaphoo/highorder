//! `Fetch`: several requests, one value.
//!
//! This is what concurrency looks like in HOLA. The language has no `async`
//! and no `select` (`docs/hola/vm-async.md` §3): a document waits for one value
//! at a time, and a command which fans out does the fanning out **inside its own
//! future**. The compiler put an `Await` after the call, so from the document's
//! point of view this is a single step.
//!
//! ```hola
//! Program {
//!     Fetch {
//!         into: "data"
//!         sources: [
//!             { name: "todos" url: "http://api/todos" }
//!             { name: "user"  url: "http://api/me" }
//!         ]
//!     }
//!     ConsoleOut { text: {{ data.todos.body }} }
//! }
//! ```
//!
//! # How a body is read
//!
//! By default a body is text. `as: "json"` turns it into ordinary HOLA values
//! (objects, lists, numbers, `null`) with [`crate::json::to_value`], so a
//! document indexes it with the syntax it already has:
//!
//! ```hola
//! Fetch {
//!     into: "data"
//!     sources: [
//!         { name: "user" url: "http://api/me" as: "json" }
//!     ]
//! }
//! ConsoleOut { text: {{ data.user.body.name }} }
//! ```
//!
//! # What a failure does
//!
//! Nothing fails the command: one source which cannot be reached becomes a
//! `{ error }` entry and the others still arrive. A document is a rendering
//! description, and "the side bar could not load" is something a page shows,
//! not something which blanks the page. A program which wants the opposite
//! checks for `error` itself.
//!
//! # The shapes a source can take
//!
//! | situation | the entry |
//! |---|---|
//! | transport failed | `{ error }` |
//! | answered | `{ status, body }` |
//! | answered, `as: "json"`, body is not JSON | `{ status, error }` |
//!
//! A non-2xx status is not a failure: `status` is part of the value, so a
//! program decides whether `503` means "retry", "show a placeholder" or
//! nothing at all.

use std::time::Duration;

use hola_bytecode::error::{VmError, VmErrorKind};
use hola_bytecode::handler::{FunctionHandler, RuntimeContext};
use hola_bytecode::host::HostFuture;
use hola_bytecode::inst::Address;
use hola_bytecode::shared::Shared;
use hola_bytecode::stack::Stack;
use hola_bytecode::value::{Object, Value};

use crate::client::{ClientError, HttpClient, RequestSpec};

/// The name the command is registered under.
pub const FETCH: &str = "Fetch";

/// How long one request may take when the source does not say.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);

/// Installs `Fetch` into a runtime context.
///
/// Building the client can fail — a machine with no certificate store cannot do
/// TLS — and that failure is reported when the command is called rather than
/// when the app is assembled: a document which never fetches should still run.
/// The names this module answers to, for the compiler's call-site check.
///
/// `hola_http/tests/fetch.rs` asserts that `install` registers exactly these.
pub const NAMES: &[&str] = &[FETCH];

pub fn install(context: &mut RuntimeContext) {
    install_client(context, HttpClient::new());
}

/// Installs `Fetch` over a client the caller owns.
///
/// One client per app: `hyper` pools the connections inside it.
pub fn install_with(context: &mut RuntimeContext, client: HttpClient) {
    install_client(context, Ok(client));
}

fn install_client(context: &mut RuntimeContext, client: Result<HttpClient, ClientError>) {
    let client = client.map(Shared::new);

    context.function(
        [FETCH],
        FunctionHandler::with_shared(FETCH, 1, move |stack, addr, _, out, host| {
            let request = read_request(stack, addr)?;

            let client = match &client {
                Ok(client) => client.borrow().map_err(VmError::from)?.clone(),
                Err(error) => {
                    return Err(host_error(format!(
                        "Fetch is unavailable on this machine: {error}"
                    )))
                }
            };

            // The fanning out happens here, in a host future: the machine only
            // sees "a value which is not ready yet".
            let future = async move { Ok(fetch_all(client, request).await) };

            let value = host
                .future(HostFuture::new(future))
                .ok_or_else(|| host_error("this execution cannot wait for a value"))?;

            stack.store(out, value).map_err(VmError::from)
        }),
    );
}

/// What the command was asked to do.
struct Request {
    sources: Vec<Source>,
}

struct Source {
    name: String,
    spec: RequestSpec,
    timeout: Duration,
    /// How the body is read: `None` is text, `Some(..)` is parsed.
    reader: Reader,
}

/// How a body is turned into a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reader {
    Text,
    Json,
}

impl Reader {
    fn parse(self, body: String) -> Result<Value, String> {
        match self {
            Reader::Text => Ok(Value::string(body)),
            Reader::Json => serde_json::from_str::<serde_json::Value>(&body)
                .map(|value| crate::json::to_value(&value))
                .map_err(|error| format!("the body is not JSON: {error}")),
        }
    }
}

fn read_request(stack: &Stack, addr: Address) -> Result<Request, VmError> {
    let argument = stack.at(addr);

    let argument = argument.as_object().ok_or_else(|| {
        VmError::new(VmErrorKind::ExpectedType {
            expected: "object",
            actual: argument.type_info(),
        })
    })?;

    let timeout = match argument.get("timeout_ms") {
        Some(value) => Duration::from_millis(as_millis(value, "Fetch.timeout_ms")?),
        None => DEFAULT_TIMEOUT,
    };

    let sources = argument
        .get("sources")
        .ok_or_else(|| host_error("Fetch requires `sources`"))?;

    let sources = sources
        .as_vec()
        .ok_or_else(|| host_error("Fetch.sources must be a list"))?;

    if sources.is_empty() {
        return Err(host_error("Fetch.sources must not be empty"));
    }

    let mut out = Vec::with_capacity(sources.len());

    for (index, source) in sources.iter().enumerate() {
        out.push(read_source(source, index, timeout)?);
    }

    Ok(Request { sources: out })
}

fn read_source(value: &Value, index: usize, default_timeout: Duration) -> Result<Source, VmError> {
    let object = value
        .as_object()
        .ok_or_else(|| host_error(format!("Fetch.sources[{index}] must be an object")))?;

    let name = object
        .get("name")
        .and_then(|value| value.as_string())
        .map(|name| name.as_str().to_owned())
        .ok_or_else(|| host_error(format!("Fetch.sources[{index}] requires `name`")))?;

    let url = object
        .get("url")
        .and_then(|value| value.as_string())
        .map(|url| url.as_str().to_owned())
        .ok_or_else(|| host_error(format!("Fetch.sources[{index}] requires `url`")))?;

    let mut spec = RequestSpec::get(url);

    if let Some(method) = object.get("method") {
        let method = method
            .as_string()
            .ok_or_else(|| host_error(format!("Fetch.sources[{index}].method must be a string")))?;

        spec.method = method.as_str().parse().map_err(|_| {
            host_error(format!(
                "Fetch.sources[{index}].method `{}` is not an HTTP method",
                method.as_str()
            ))
        })?;
    }

    if let Some(body) = object.get("body") {
        let body = body
            .as_string()
            .ok_or_else(|| host_error(format!("Fetch.sources[{index}].body must be a string")))?;

        spec.body = Some(body.as_str().to_owned());
    }

    if let Some(headers) = object.get("headers") {
        let headers = headers.as_object().ok_or_else(|| {
            host_error(format!("Fetch.sources[{index}].headers must be an object"))
        })?;

        for (name, value) in headers.iter() {
            let value = value.as_string().ok_or_else(|| {
                host_error(format!(
                    "Fetch.sources[{index}].headers.{name} must be a string"
                ))
            })?;

            spec.headers
                .push((name.to_string(), value.as_str().to_owned()));
        }
    }

    let timeout = match object.get("timeout_ms") {
        Some(value) => Duration::from_millis(as_millis(
            value,
            &format!("Fetch.sources[{index}].timeout_ms"),
        )?),
        None => default_timeout,
    };

    let reader = match object.get("as") {
        None => Reader::Text,
        Some(value) => match value.as_string().map(|as_| as_.as_str().to_owned()) {
            Some(as_) if as_ == "text" => Reader::Text,
            Some(as_) if as_ == "json" => Reader::Json,
            _ => {
                return Err(host_error(format!(
                    "Fetch.sources[{index}].as must be \"text\" or \"json\""
                )))
            }
        },
    };

    Ok(Source {
        name,
        spec,
        timeout,
        reader,
    })
}

fn as_millis(value: &Value, what: &str) -> Result<u64, VmError> {
    match value.as_signed() {
        Some(millis) if millis >= 0 => Ok(millis as u64),
        _ => Err(host_error(format!("{what} must be a non-negative number"))),
    }
}

/// Run every source at once and collect the answers by name.
///
/// A source which fails becomes `{ error }` rather than failing the command: a
/// page can show that one panel did not load, which is what a rendering
/// description wants.
async fn fetch_all(client: HttpClient, request: Request) -> Value {
    // `JoinSet` is what makes this concurrent without pulling in `futures`: the
    // futures are tasks, and dropping the set (which happens when the driver
    // drops an execution) aborts them.
    let mut set = tokio::task::JoinSet::new();

    for source in request.sources {
        let client = client.clone();

        set.spawn(async move {
            let result = client.send(source.spec, source.timeout).await;
            (source.name, source.reader, result)
        });
    }

    let mut result = Object::new();

    while let Some(joined) = set.join_next().await {
        let (name, reader, response) = match joined {
            Ok(value) => value,
            Err(error) => {
                // A task which panicked: name it after the error, since the
                // source it belonged to is gone.
                result.insert(
                    "error",
                    Value::string(format!("a request task failed: {error}")),
                );
                continue;
            }
        };

        let value = match response {
            Ok(response) => {
                let mut entry = Object::new();
                entry.insert("status", Value::integer(i64::from(response.status)));

                match reader.parse(response.body) {
                    Ok(body) => {
                        entry.insert("body", body);
                    }
                    // The request worked and the answer was not what was asked
                    // for: the status is still worth keeping, since "200 with
                    // HTML" and "502" call for different things.
                    Err(error) => {
                        entry.insert("error", Value::string(error));
                    }
                }

                Value::object(entry)
            }
            Err(error) => {
                let mut entry = Object::new();
                entry.insert("error", Value::string(error.message()));
                Value::object(entry)
            }
        };

        result.insert(name, value);
    }

    Value::object(result)
}

fn host_error(message: impl Into<String>) -> VmError {
    VmError::new(VmErrorKind::Host {
        message: message.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_timeout_is_a_second_scale_bound() {
        assert!(DEFAULT_TIMEOUT >= Duration::from_secs(1));
        assert!(DEFAULT_TIMEOUT <= Duration::from_secs(60));
    }
}
