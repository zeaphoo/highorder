//! WebSocket call/reply and topic tests (`docs/hola/service.md` §5).
//!
//! The endpoint needs a real upgrade, so these tests bind an ephemeral port and
//! use tokio-tungstenite rather than calling the router as a tower service.

use std::sync::Arc;
use std::time::Duration;

use axum::http::{HeaderName, HeaderValue};
use futures_util::{SinkExt, StreamExt};
use highorder_core::state::ServiceApp;
use highorder_core::{App, AppState};
use hola_bytecode::shared::Shared;
use hola_compiler::compile_source_with;
use hola_system::{ConsoleHost, MemoryConsole};
use serde_json::{json, Value};
use tokio::net::TcpStream;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

fn state(source: &str) -> AppState {
    let compiled = compile_source_with(source, &highorder_core::functions::standard())
        .expect("the source should compile");
    let services = compiled.services.iter().cloned().collect::<Vec<_>>();
    let mut apps = Vec::new();

    for service in services {
        let compiled = compile_source_with(source, &highorder_core::functions::standard())
            .expect("the source should compile");
        let console = Shared::new(MemoryConsole::new());
        let app = App::from_file(compiled, Some(&service.program), |context| {
            ConsoleHost::new(console).install(context);
        })
        .expect("the service app should assemble");

        apps.push(ServiceApp {
            method: service.method,
            path: service.path,
            auth: service.auth,
            app: Arc::new(app),
        });
    }

    AppState::empty().with_services(apps).with_websocket(true)
}

async fn connect(
    state: AppState,
    headers: &[(&'static str, &'static str)],
) -> (Socket, JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let address = listener.local_addr().expect("address");
    let server = tokio::spawn(async move {
        axum::serve(listener, highorder_core::router(state))
            .await
            .expect("serve");
    });

    let mut request = format!("ws://{address}/_ho/api/ws")
        .into_client_request()
        .expect("request");
    for (key, value) in headers {
        request.headers_mut().insert(
            HeaderName::from_bytes(key.as_bytes()).expect("header name"),
            HeaderValue::from_static(value),
        );
    }

    let (socket, _) = connect_async(request).await.expect("websocket handshake");
    (socket, server)
}

async fn send(socket: &mut Socket, value: Value) {
    socket
        .send(Message::Text(value.to_string().into()))
        .await
        .expect("send");
}

async fn recv(socket: &mut Socket) -> Value {
    loop {
        let message = socket
            .next()
            .await
            .expect("a message")
            .expect("valid message");
        if let Message::Text(text) = message {
            return serde_json::from_str(&text).expect("JSON reply");
        }
    }
}

fn call(operation: &str, payload: Value) -> Value {
    json!({ "v": 1, "operation": operation, "payload": payload })
}

#[tokio::test]
async fn a_ws_call_reaches_a_service() {
    let (mut socket, server) = connect(
        state(r#"Service { method: "POST" path: "/api/echo" result: {{ locals.name }} }"#),
        &[],
    )
    .await;

    send(&mut socket, call("/api/echo", json!({ "name": "Ada" }))).await;
    assert_eq!(
        recv(&mut socket).await,
        json!({ "v": 1, "ok": true, "data": "Ada" })
    );

    server.abort();
}

#[tokio::test]
async fn a_ws_call_returns_non_string_results() {
    let (mut socket, server) = connect(
        state(r#"Service { method: "POST" path: "/api/value" result: {{ 7 * 6 }} }"#),
        &[],
    )
    .await;

    send(&mut socket, call("/api/value", json!({}))).await;
    assert_eq!(recv(&mut socket).await["data"], 42);

    server.abort();
}

#[tokio::test]
async fn an_unknown_operation_is_no_route() {
    let (mut socket, server) = connect(
        state(r#"Service { method: "POST" path: "/api/echo" result: 1 }"#),
        &[],
    )
    .await;

    send(&mut socket, call("/api/nope", json!({}))).await;
    let reply = recv(&mut socket).await;
    assert_eq!(reply["ok"], false);
    assert_eq!(reply["error"]["code"], "no_route");

    server.abort();
}

#[tokio::test]
async fn invalid_json_is_protocol_mismatch() {
    let (mut socket, server) = connect(
        state(r#"Service { method: "POST" path: "/api/echo" result: 1 }"#),
        &[],
    )
    .await;

    socket
        .send(Message::Text("not json".into()))
        .await
        .expect("send");
    let reply = recv(&mut socket).await;
    assert_eq!(reply["ok"], false);
    assert_eq!(reply["error"]["code"], "protocol_mismatch");

    server.abort();
}

#[tokio::test]
async fn auth_required_rejects_anonymous_ws_calls() {
    let (mut socket, server) = connect(
        state(
            r#"Service { method: "POST" path: "/api/private" auth: "required" result: "secret" }"#,
        ),
        &[],
    )
    .await;

    send(&mut socket, call("/api/private", json!({}))).await;
    let reply = recv(&mut socket).await;
    assert_eq!(reply["error"]["code"], "permission_denied");

    server.abort();
}

#[tokio::test]
async fn auth_required_accepts_an_identified_ws_call() {
    let (mut socket, server) = connect(
        state(
            r#"Service { method: "POST" path: "/api/private" auth: "required" result: "secret" }"#,
        ),
        &[("x-highorder-user", "ada")],
    )
    .await;

    send(&mut socket, call("/api/private", json!({}))).await;
    assert_eq!(recv(&mut socket).await["data"], "secret");

    server.abort();
}

#[tokio::test]
async fn a_non_object_payload_is_an_empty_event() {
    let (mut socket, server) = connect(
        state(r#"Service { method: "POST" path: "/api/echo" result: {{ locals.name }} }"#),
        &[],
    )
    .await;

    send(&mut socket, call("/api/echo", json!([1, 2, 3]))).await;
    assert_eq!(recv(&mut socket).await["data"], Value::Null);

    server.abort();
}

#[tokio::test]
async fn subscribe_returns_its_service_result() {
    let (mut socket, server) = connect(
        state(
            r#"Service { method: "POST" path: "/api/sub" Subscribe { topic: "room" } result: "ok" }"#,
        ),
        &[],
    )
    .await;

    send(&mut socket, call("/api/sub", json!({}))).await;
    assert_eq!(recv(&mut socket).await["data"], "ok");

    server.abort();
}

#[tokio::test]
async fn publish_reaches_a_subscribed_connection() {
    let source = r#"
Service { method: "POST" path: "/api/sub" Subscribe { topic: "room" } result: "subscribed" }
Service { method: "POST" path: "/api/pub" Publish { topic: "room" value: { n: 1 } } result: "published" }
"#;
    let state = state(source);
    let (mut subscriber, server) = connect(state.clone(), &[]).await;
    let (mut publisher, _) = connect(state, &[]).await;

    send(&mut subscriber, call("/api/sub", json!({}))).await;
    assert_eq!(recv(&mut subscriber).await["data"], "subscribed");

    send(&mut publisher, call("/api/pub", json!({}))).await;
    let event = recv(&mut subscriber).await;
    assert_eq!(event["event"], "topic");
    assert_eq!(event["topic"], "room");
    assert_eq!(event["data"]["n"], 1);
    assert_eq!(recv(&mut publisher).await["data"], "published");

    server.abort();
}

#[tokio::test]
async fn unsubscribe_stops_topic_delivery() {
    let source = r#"
Service { method: "POST" path: "/api/sub" Subscribe { topic: "room" } result: "subscribed" }
Service { method: "POST" path: "/api/unsub" Unsubscribe { topic: "room" } result: "unsubscribed" }
Service { method: "POST" path: "/api/pub" Publish { topic: "room" value: 1 } result: "published" }
"#;
    let state = state(source);
    let (mut subscriber, server) = connect(state.clone(), &[]).await;
    let (mut publisher, _) = connect(state, &[]).await;

    send(&mut subscriber, call("/api/sub", json!({}))).await;
    let _ = recv(&mut subscriber).await;
    send(&mut subscriber, call("/api/unsub", json!({}))).await;
    let _ = recv(&mut subscriber).await;

    send(&mut publisher, call("/api/pub", json!({}))).await;
    assert_eq!(recv(&mut publisher).await["data"], "published");

    let quiet = tokio::time::timeout(Duration::from_millis(250), subscriber.next()).await;
    assert!(
        quiet.is_err(),
        "an unsubscribed connection receives nothing"
    );

    server.abort();
}
