//! `Fetch` against a real server on loopback.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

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

/// How long the slow route waits before answering.
const SLOW: Duration = Duration::from_millis(120);

/// A server whose routes answer slowly, so "did these run at once" is
/// observable: two sources take about `SLOW` together and `2 * SLOW` in sequence.
async fn serve() -> SocketAddr {
    let app = Router::new()
        .route("/slow/{name}", get(slow))
        .route("/status/{code}", get(status));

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

async fn status(Path(code): Path<u16>) -> (StatusCode, String) {
    (StatusCode::from_u16(code).unwrap(), format!("status {code}"))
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

    let source = format!(
        r#"Program {{
            Fetch {{
                into: "fetched"
                sources: [
                    {{
                        name: "a"
                        url: "http://{addr}/slow/a"
                    }}
                    {{
                        name: "b"
                        url: "http://{addr}/slow/b"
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

    let started = Instant::now();
    let output = run(&source).await;
    let elapsed = started.elapsed();

    assert_eq!(output, "body of abody of b", "output: {output:?}");

    assert!(
        elapsed < SLOW * 2,
        "the two requests took {elapsed:?}, which is sequential"
    );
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
async fn https_is_reported_rather_than_quietly_failing() {
    let source = r#"Program {
        Fetch {
            into: "fetched"
            sources: [
                {
                    name: "web"
                    url: "https://example.com/"
                }
            ]
        }
        ConsoleOut {
            text: {{ locals.fetched.web.error }}
            end: ""
        }
    }"#;

    let output = run(source).await;

    assert!(output.contains("HTTPS"), "output: {output:?}");
}
