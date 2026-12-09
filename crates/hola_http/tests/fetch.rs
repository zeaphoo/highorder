//! `Fetch` against a real server on loopback.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::Path;
use axum::http::StatusCode;
use axum::routing::get;
use axum::Router;
use hola_bytecode::handler::RuntimeContext;
use hola_bytecode::shared::Shared;
use hola_compiler::compile_source;
use hola_core::Hash;
use hola_system::{ConsoleHost, MemoryConsole};
use hola_vm::{Vm, VmExecution, VmOutcome};

/// The names `Fetch` answers to, checked against what `install` registers.
#[test]
fn the_declared_names_are_what_install_registers() {
    // `NAMES` is what the compiler checks call sites against, so the two must
    // be the same list: a name here which `install` does not register would
    // reject a program that would have worked.
    let mut context = RuntimeContext::new();
    hola_http::install(&mut context);

    assert_eq!(context.len(), hola_http::NAMES.len());

    for name in hola_http::NAMES {
        let path = name.split('.').collect::<Vec<_>>();
        assert!(context.get(&Hash::type_hash(path)).is_some(), "`{name}`");
    }
}

/// How long the slow route waits before answering.
const SLOW: Duration = Duration::from_millis(120);

/// How long a rendezvous is allowed to take before the test calls it dead.
///
/// Generous: the point is to fail in seconds rather than hang, not to measure.
const RENDEZVOUS: Duration = Duration::from_secs(10);

/// A server whose routes answer slowly, so "did these run at once" is
/// observable: two sources take about `SLOW` together and `2 * SLOW` in sequence.
///
/// `/pair/*` is the same question answered without a clock: two requests must
/// both be in flight before either answers, so a client which sent them one
/// after the other would wait for `RENDEZVOUS` instead of passing. The timing
/// version flakes under a loaded machine; this one cannot.
async fn serve() -> SocketAddr {
    let both = Arc::new(tokio::sync::Barrier::new(2));

    let app = Router::new()
        .route("/slow/{name}", get(slow))
        .route("/pair/{name}", get(move |path| pair(path, both)))
        .route("/status/{code}", get(status))
        .route("/json", get(json))
        .route("/not-json", get(not_json));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    addr
}

async fn slow(Path(name): Path<String>) -> String {
    tokio::time::sleep(SLOW).await;
    format!("body of {name}")
}

/// Answer only once both requests have arrived.
async fn pair(
    Path(name): Path<String>,
    both: Arc<tokio::sync::Barrier>,
) -> Result<String, StatusCode> {
    if tokio::time::timeout(RENDEZVOUS, both.wait()).await.is_err() {
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    }

    Ok(format!("body of {name}"))
}

async fn status(Path(code): Path<u16>) -> (StatusCode, String) {
    (
        StatusCode::from_u16(code).unwrap(),
        format!("status {code}"),
    )
}

async fn json() -> &'static str {
    r#"{"user":{"name":"ada"},"ids":[1,2,3],"ok":true,"missing":null}"#
}

async fn not_json() -> &'static str {
    "<html>not json</html>"
}

/// Run a program and return what it printed.
async fn run(source: &str) -> String {
    let compiled = compile_source(source).expect("the source should compile");
    let program = compiled.select(None).expect("one program");

    let console = Shared::new(MemoryConsole::new());

    let mut context = RuntimeContext::new();
    hola_http::install(&mut context);
    ConsoleHost::new(console.clone()).install(&mut context);

    let entry = Hash::type_hash([program.entry()]);

    let mut vm = Vm::new(Arc::new(context), Arc::new(program.unit.clone()));
    vm.enter(entry, []).expect("the entry exists");

    let mut execution = VmExecution::new(vm);

    match execution.resume().await.expect("the program runs") {
        VmOutcome::Complete(_) => {}
        other => panic!("unexpected outcome: {other:?}"),
    }

    let output = console.borrow().unwrap().output().to_owned();
    output
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_command_fetches_every_source_at_once() {
    let addr = serve().await;

    // Both routes only answer once *both* requests have arrived, so this cannot
    // pass unless the two are in flight together — and it cannot flake on a
    // loaded machine, because no clock is involved.
    let source = format!(
        r#"Program {{
            Fetch {{
                into: "fetched"
                sources: [
                    {{
                        name: "a"
                        url: "http://{addr}/pair/a"
                    }}
                    {{
                        name: "b"
                        url: "http://{addr}/pair/b"
                    }}
                ]
            }}
            ConsoleOut {{
                text: {{{{ locals.fetched.a.body }}}}
                end: ""
            }}
            ConsoleOut {{
                text: {{{{ locals.fetched.b.body }}}}
                end: ""
            }}
        }}"#
    );

    let output = tokio::time::timeout(RENDEZVOUS, run(&source))
        .await
        .expect("the two sources were not fetched at once");

    assert_eq!(output, "body of abody of b", "output: {output:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_source_which_answers_with_an_error_status_is_still_a_value() {
    let addr = serve().await;

    let source = format!(
        r#"Program {{
            Fetch {{
                into: "fetched"
                sources: [
                    {{
                        name: "bad"
                        url: "http://{addr}/status/503"
                    }}
                ]
            }}
            ConsoleOut {{
                text: {{{{ locals.fetched.bad.status }}}}
                end: ""
            }}
            ConsoleOut {{
                text: {{{{ locals.fetched.bad.body }}}}
                end: ""
            }}
        }}"#
    );

    let output = run(&source).await;

    assert_eq!(output, "503status 503");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_unreachable_source_does_not_fail_the_others() {
    let addr = serve().await;

    let source = format!(
        r#"Program {{
            Fetch {{
                into: "fetched"
                sources: [
                    {{
                        name: "gone"
                        url: "http://127.0.0.1:1/"
                    }}
                    {{
                        name: "ok"
                        url: "http://{addr}/slow/ok"
                    }}
                ]
            }}
            ConsoleOut {{
                text: {{{{ locals.fetched.ok.body }}}}
                end: ""
            }}
            ConsoleOut {{
                text: {{{{ locals.fetched.gone.error }}}}
                end: ""
            }}
        }}"#
    );

    let output = run(&source).await;

    assert!(output.starts_with("body of ok"), "output: {output:?}");
    assert!(output.contains("request failed"), "output: {output:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn https_is_attempted_rather_than_reported_as_unsupported() {
    // Nothing listens on port 1, so the answer has to be the connection rather
    // than "https is unsupported" — which is what proves the TLS path is wired.
    // A full handshake needs a server with a trusted certificate, which the
    // client unit tests and a manual check cover.
    let source = r#"Program {
        Fetch {
            into: "fetched"
            sources: [
                {
                    name: "web"
                    url: "https://127.0.0.1:1/"
                }
            ]
        }
        ConsoleOut {
            text: {{ locals.fetched.web.error }}
            end: ""
        }
    }"#;

    let output = run(source).await;

    assert!(output.contains("request failed"), "output: {output:?}");
    assert!(!output.contains("unsupported"), "output: {output:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_body_read_as_json_is_an_ordinary_value() {
    let addr = serve().await;

    let source = format!(
        r#"Program {{
            Fetch {{
                into: "fetched"
                sources: [
                    {{
                        name: "doc"
                        url: "http://{addr}/json"
                        as: "json"
                    }}
                ]
            }}
            ConsoleOut {{
                text: {{{{ locals.fetched.doc.body.user.name }}}}
                end: "|"
            }}
            ConsoleOut {{
                text: {{{{ locals.fetched.doc.body.ids[1] }}}}
                end: "|"
            }}
            ConsoleOut {{
                text: {{{{ locals.fetched.doc.body.ok }}}}
                end: "|"
            }}
            ConsoleOut {{
                text: {{{{ locals.fetched.doc.body.missing }}}}
            }}
        }}"#
    );

    let output = run(&source).await;

    assert_eq!(output, "ada|2|true|null\n", "output: {output:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_body_which_is_not_json_keeps_its_status() {
    let addr = serve().await;

    let source = format!(
        r#"Program {{
            Fetch {{
                into: "fetched"
                sources: [
                    {{
                        name: "doc"
                        url: "http://{addr}/not-json"
                        as: "json"
                    }}
                ]
            }}
            ConsoleOut {{
                text: {{{{ locals.fetched.doc.status }}}}
                end: "|"
            }}
            ConsoleOut {{
                text: {{{{ locals.fetched.doc.error }}}}
            }}
        }}"#
    );

    let output = run(&source).await;

    assert!(output.starts_with("200|"), "output: {output:?}");
    assert!(output.contains("not JSON"), "output: {output:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn as_must_be_text_or_json() {
    let source = r#"Program {
        Fetch {
            into: "fetched"
            sources: [
                {
                    name: "doc"
                    url: "http://127.0.0.1:1/"
                    as: "xml"
                }
            ]
        }
    }"#;

    let compiled = compile_source(source).expect("the source should compile");
    let program = compiled.select(None).expect("one program");

    let console = Shared::new(MemoryConsole::new());

    let mut context = RuntimeContext::new();
    hola_http::install(&mut context);
    ConsoleHost::new(console.clone()).install(&mut context);

    let entry = Hash::type_hash([program.entry()]);
    let mut vm = Vm::new(Arc::new(context), Arc::new(program.unit.clone()));
    vm.enter(entry, []).expect("the entry exists");

    let mut execution = VmExecution::new(vm);
    let error = execution.resume().await.expect_err("`as` is checked");

    assert!(error.to_string().contains("text"), "error: {error}");
}
