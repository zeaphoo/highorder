//! Application router.
//!
//! `/run` is the one interesting route: it runs the configured program as a task
//! of its own, with a machine of its own
//! (`docs/hola/vm-architecture.md` §0).
//!
//! What bounds one execution, and why they are three different things:
//!
//! - **permits** limit how many run at once, so a burst cannot exhaust memory;
//! - **budget** bounds instructions, deterministically: a program which loops
//!   without waiting stops at the same place every time;
//! - **deadline** bounds wall-clock time, which a budget cannot: a program which
//!   waits on the network spends no instructions.
//!
//! A client which disconnects drops the handler future, and dropping the future
//! drops the execution — that is `tokio`'s cancellation, and the machine is
//! built to be dropped at any suspension point.

use std::collections::BTreeMap;
use std::time::Duration;

use axum::{
    body::Bytes,
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        DefaultBodyLimit, OriginalUri, Request, State,
    },
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{any, get, post},
    Json, Router,
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tower::ServiceBuilder;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::trace::TraceLayer;

use crate::auth::Identity;
use crate::execute::{
    execute_with_data_status_user, execute_with_effects_status_user,
    execute_with_event_status_user, ExecError,
};
use crate::failure::execution_error_public;
use crate::state::AppState;

/// Builds the HighOrder application router.
///
/// Two modes, one router. Without assets it is an API: `/` says it is alive.
/// With assets it also serves the web client — and then `/` is the app, because
/// that is what the browser asked for. Either way the page and the endpoints
/// share an origin, so the client needs no proxy and no CORS.
pub fn router(state: AppState) -> Router {
    let assets = state.assets().cloned();
    let assets_fallback = state.assets_fallback();
    let pages = state.pages().to_vec();
    let has_root_page = pages.iter().any(|page| page.route == "/");

    let mut router = Router::new()
        .route("/health", get(health))
        .route("/_ho/api/health", get(health))
        .route("/_ho/api/call", post(call_envelope))
        .route("/run", post(run))
        // An unknown path under the API prefix is a wrong call, not a client
        // route: answer in JSON instead of handing back index.html.
        .route("/api/{*rest}", any(api_not_found))
        // The reserved namespace keeps its JSON 404 even when the web client
        // has an index.html fallback.
        .route("/_ho", any(api_not_found))
        .route("/_ho/{*rest}", any(api_not_found));

    for page in &pages {
        router = router.route(&axum_path(&page.route), get(render_page).post(page_event));
    }
    for service in state.services() {
        router = router.route(&axum_path(&service.path), any(call_service));
    }
    for (at, dir, cache) in state.static_dirs() {
        let service = ServeDir::new(dir);
        match cache.as_deref() {
            Some("immutable") => {
                router = router.nest_service(
                    at,
                    ServiceBuilder::new()
                        .layer(SetResponseHeaderLayer::overriding(
                            header::CACHE_CONTROL,
                            HeaderValue::from_static("public, max-age=31536000, immutable"),
                        ))
                        .service(service),
                );
            }
            Some("no-cache") => {
                router = router.nest_service(
                    at,
                    ServiceBuilder::new()
                        .layer(SetResponseHeaderLayer::overriding(
                            header::CACHE_CONTROL,
                            HeaderValue::from_static("no-cache"),
                        ))
                        .service(service),
                );
            }
            _ => {
                router = router.nest_service(at, service);
            }
        }
    }
    if state.websocket() {
        router = router.route("/_ho/api/ws", get(page_ws));
    }

    // Request limits and the same-origin gate run before routing, so a huge
    // body, an oversized header block, a traversal path or a foreign Origin is
    // refused the same way for every endpoint.
    let max_body = state.max_body_bytes();
    let mut router = router
        .with_state(state.clone())
        .layer(DefaultBodyLimit::max(max_body))
        .layer(middleware::from_fn_with_state(state.clone(), request_guard))
        .layer(TraceLayer::new_for_http());

    match assets {
        Some(dir) => {
            if assets_fallback {
                router = router.fallback_service(client(dir));
            } else {
                router = router.fallback_service(ServeDir::new(dir));
            }
        }
        None => {
            if !has_root_page {
                router = router.route("/", get(root));
            }
            // API mode has no client to route: an unknown path is a JSON
            // miss, not an empty body.
            router = router.fallback(api_not_found);
        }
    }

    router
}

/// The final response headers shared by API and app routes.
async fn request_guard(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let headers = request.headers();

    if headers.len() > state.max_headers() {
        return security_error(
            StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE,
            "too many request headers",
            "header_limit",
        );
    }

    let mut header_bytes = 0usize;
    for (name, value) in headers {
        header_bytes = header_bytes
            .saturating_add(name.as_str().len())
            .saturating_add(value.as_bytes().len());
    }
    if header_bytes > state.max_header_bytes() {
        return security_error(
            StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE,
            "request headers are too large",
            "header_limit",
        );
    }

    if !safe_path(request.uri().path()) {
        return security_error(
            StatusCode::BAD_REQUEST,
            "invalid request path",
            "invalid_path",
        );
    }

    let origin = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);

    let allowed_origin = origin.as_deref().filter(|origin| {
        origin == &same_origin(headers) || state.allowed_origins().iter().any(|item| item == origin)
    });

    if origin.is_some() && allowed_origin.is_none() {
        return security_error(
            StatusCode::FORBIDDEN,
            "origin is not allowed",
            "origin_not_allowed",
        );
    }

    if let Some(site) = headers
        .get("sec-fetch-site")
        .and_then(|value| value.to_str().ok())
    {
        if site.eq_ignore_ascii_case("cross-site") && allowed_origin.is_none() {
            return security_error(
                StatusCode::FORBIDDEN,
                "cross-site request is not allowed",
                "origin_not_allowed",
            );
        }
    }

    // A browser preflight never reaches a route: answer it from the guard.
    if request.method() == Method::OPTIONS
        && headers.contains_key(header::ACCESS_CONTROL_REQUEST_METHOD)
    {
        let mut response = StatusCode::NO_CONTENT.into_response();
        if let Some(origin) = allowed_origin {
            apply_cors(response.headers_mut(), origin);
            response.headers_mut().insert(
                header::ACCESS_CONTROL_ALLOW_METHODS,
                HeaderValue::from_static("GET, POST, PUT, PATCH, DELETE, OPTIONS"),
            );
            response.headers_mut().insert(
                header::ACCESS_CONTROL_ALLOW_HEADERS,
                HeaderValue::from_static(
                    "content-type, authorization, x-highorder-auth, x-highorder-user, x-highorder-name, x-highorder-roles, x-highorder-login",
                ),
            );
            response.headers_mut().insert(
                header::ACCESS_CONTROL_MAX_AGE,
                HeaderValue::from_static("600"),
            );
        }
        return response;
    }

    let mut response = next.run(request).await;
    if let Some(origin) = allowed_origin {
        apply_cors(response.headers_mut(), origin);
    }
    response.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response.headers_mut().insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("same-origin"),
    );
    response
        .headers_mut()
        .insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    response
}

fn security_error(status: StatusCode, message: &str, code: &str) -> Response {
    (
        status,
        Json(json!({ "error": { "code": code, "message": message } })),
    )
        .into_response()
}

/// The client gets a stable code; the backend's path and OS error stay in logs.
fn store_failure(envelope: bool) -> Response {
    let error = json!({
        "code": "store_unavailable",
        "message": "the store is unavailable",
    });
    let body = if envelope {
        json!({ "v": 1, "ok": false, "error": error })
    } else {
        json!({ "error": error })
    };
    reply(StatusCode::INTERNAL_SERVER_ERROR, body, None)
}

fn same_origin(headers: &HeaderMap) -> String {
    let host = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("localhost");
    let scheme = headers
        .get("x-forwarded-proto")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("http");
    format!("{scheme}://{host}")
}

fn apply_cors(headers: &mut HeaderMap, origin: &str) {
    if let Ok(value) = HeaderValue::from_str(origin) {
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, value);
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_CREDENTIALS,
            HeaderValue::from_static("true"),
        );
        headers.insert(header::VARY, HeaderValue::from_static("Origin"));
    }
}

/// Reject traversal before `ServeDir` ever sees it.
///
/// Percent-decoding is deliberately small: only path separators, dots and NUL
/// matter here, and rejecting a malformed escape is safer than guessing.
fn safe_path(path: &str) -> bool {
    if path.len() > 8192 || path.contains('\\') || path.contains('\0') {
        return false;
    }

    let mut decoded = String::with_capacity(path.len());
    let bytes = path.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len() {
                return false;
            }
            let high = (bytes[index + 1] as char).to_digit(16);
            let low = (bytes[index + 2] as char).to_digit(16);
            let (Some(high), Some(low)) = (high, low) else {
                return false;
            };
            let byte = ((high << 4) | low) as u8;
            decoded.push(byte as char);
            index += 3;
        } else {
            decoded.push(bytes[index] as char);
            index += 1;
        }
    }

    if decoded.contains('\0') {
        return false;
    }

    decoded
        .split(['/', '\\'])
        .all(|segment| segment.is_empty() || (segment != ".." && segment != "."))
}

async fn root() -> &'static str {
    "highorder server ok"
}

async fn api_not_found() -> (StatusCode, Json<Value>) {
    (
        StatusCode::NOT_FOUND,
        Json(json!({ "error": "no such operation" })),
    )
}

/// The built client as a service.
///
/// Asset requests are answered from the directory; anything else falls back to
/// `index.html`, because the app routes on the client — a deep link is a page,
/// not a 404. A missing hashed asset therefore also returns the page, which the
/// browser reports as a wrong content type: acceptable, and better than a hard
/// 404 on a route that exists.
fn client(dir: std::path::PathBuf) -> ServeDir<ServeFile> {
    let index = dir.join("index.html");
    ServeDir::new(dir).fallback(ServeFile::new(index))
}

async fn health() -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

/// Run the configured program once.
async fn run(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(app) = state.app().cloned() else {
        return reply(
            StatusCode::SERVICE_UNAVAILABLE,
            json!({ "error": "this server was started without a program" }),
            None,
        );
    };

    // Refuse rather than queue: a queue lets the response time grow without
    // bound, and the program behind it is already too slow.
    let Some(_permit) = state.try_acquire() else {
        return reply(
            StatusCode::TOO_MANY_REQUESTS,
            json!({ "error": "too many executions in flight" }),
            None,
        );
    };

    let budget = state.limits();
    let deadline = state.deadline();

    // The host owns session identity (`session.md` §2): a cookie names the
    // session, and the language only sees the resulting `session.*` values.
    let (session_id, session, identity, user) = request_session(&state, &headers).await;
    let _store_guard = state.lock_store().await;
    let store = match state.try_store().await {
        Ok(store) => store,
        Err(error) => {
            tracing::error!("cannot load store: {error}");
            return store_failure(false);
        }
    };

    // A machine of its own per request: its own stack, globals, budget and
    // cancellation flag (`App` only shares the unit and the context).
    let execution = execute_with_data_status_user(
        app,
        hola_vm::CancelFlag::new(),
        budget,
        &session,
        &store,
        Some(&user),
    );

    let outcome = match tokio::time::timeout(deadline, execution).await {
        Ok(outcome) => outcome,
        Err(_) => {
            return reply(
                StatusCode::GATEWAY_TIMEOUT,
                json!({ "error": format!("no result within {deadline:?}") }),
                None,
            )
        }
    };

    match outcome {
        Ok((value, session, store, logged_out)) => {
            if let Err(error) = state.try_save_store(store).await {
                tracing::error!("cannot save store: {error}");
                return store_failure(false);
            }

            let cookie = if logged_out {
                state.revoke_identity(identity.id.as_deref());
                state.remove_session(&session_id).await;
                expired_session_cookie(&state)
            } else {
                state
                    .save_session_for(session_id.clone(), session, identity.id.clone())
                    .await;
                session_cookie_header(&state, &session_id)
            };

            reply(
                StatusCode::OK,
                json!({ "value": display(&value) }),
                Some(cookie),
            )
        }
        Err(ExecError::Budget) => reply(
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "error": "the program ran out of its instruction budget" }),
            None,
        ),
        Err(ExecError::Cancelled) => reply(
            StatusCode::REQUEST_TIMEOUT,
            json!({ "error": "the execution was cancelled" }),
            None,
        ),
        Err(error) => reply(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({ "error": execution_error_public(&error) }),
            None,
        ),
    }
}

fn service_authorized(service: &crate::state::ServiceApp, identity: &Identity) -> bool {
    if service.auth != "required" {
        return true;
    }

    !identity.is_anonymous()
}

/// The `/_ho/api/call` envelope (`serve.md` §3).
async fn call_envelope(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(envelope): Json<Value>,
) -> Response {
    let operation = envelope
        .get("operation")
        .and_then(Value::as_str)
        .unwrap_or("");
    let Some(service) = state.service_by_path(operation) else {
        return reply(
            StatusCode::NOT_FOUND,
            json!({ "v": 1, "ok": false, "error": { "code": "no_route", "message": "no such operation" } }),
            None,
        );
    };
    let identity = state.identity(&headers);
    if !service_authorized(&service, &identity) {
        return reply(
            StatusCode::FORBIDDEN,
            json!({ "v": 1, "ok": false, "error": { "code": "permission_denied", "message": "authentication required" } }),
            None,
        );
    }

    let Some(_permit) = state.try_acquire() else {
        return reply(
            StatusCode::TOO_MANY_REQUESTS,
            json!({ "v": 1, "ok": false, "error": { "code": "host", "message": "too many executions in flight" } }),
            None,
        );
    };

    let payload = envelope
        .get("payload")
        .cloned()
        .unwrap_or(serde_json::Value::Object(serde_json::Map::new()));
    let event = match payload {
        serde_json::Value::Object(_) => hola_http::json::to_value(&payload),
        _ => hola_bytecode::value::Value::object(hola_bytecode::value::Object::new()),
    };

    let (session_id, session, identity, user) = request_session(&state, &headers).await;
    let _store_guard = state.lock_store().await;
    let store = match state.try_store().await {
        Ok(store) => store,
        Err(error) => {
            tracing::error!("cannot load store: {error}");
            return store_failure(false);
        }
    };
    let budget = state.limits();
    let deadline = state.deadline();

    let execution = execute_with_event_status_user(
        service.app.clone(),
        hola_vm::CancelFlag::new(),
        budget,
        &session,
        &store,
        Some(&event),
        Some(&user),
    );

    let outcome = match tokio::time::timeout(deadline, execution).await {
        Ok(outcome) => outcome,
        Err(_) => {
            return reply(
                StatusCode::GATEWAY_TIMEOUT,
                json!({ "v": 1, "ok": false, "error": { "code": "host", "message": "timeout" } }),
                None,
            )
        }
    };

    match outcome {
        Ok((value, session, store, logged_out)) => {
            if let Err(error) = state.try_save_store(store).await {
                tracing::error!("cannot save store: {error}");
                return store_failure(true);
            }
            let cookie = if logged_out {
                state.revoke_identity(identity.id.as_deref());
                state.remove_session(&session_id).await;
                expired_session_cookie(&state)
            } else {
                state
                    .save_session_for(session_id.clone(), session, identity.id.clone())
                    .await;
                session_cookie_header(&state, &session_id)
            };

            reply(
                StatusCode::OK,
                json!({ "v": 1, "ok": true, "data": hola_http::json::to_json(&value) }),
                Some(cookie),
            )
        }
        Err(ExecError::Budget) => reply(
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "v": 1, "ok": false, "error": { "code": "host", "message": "instruction budget exhausted" } }),
            None,
        ),
        Err(ExecError::Cancelled) => reply(
            StatusCode::REQUEST_TIMEOUT,
            json!({ "v": 1, "ok": false, "error": { "code": "host", "message": "cancelled" } }),
            None,
        ),
        Err(error) => reply(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({ "v": 1, "ok": false, "error": execution_error_public(&error) }),
            None,
        ),
    }
}

/// Call one `Service` endpoint (`service.md` §3).
async fn call_service(
    State(state): State<AppState>,
    OriginalUri(uri): OriginalUri,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(service) = state.service_for(method.as_str(), uri.path()) else {
        return reply(StatusCode::NOT_FOUND, json!({ "error": "no_route" }), None);
    };
    let identity = state.identity(&headers);
    if !service_authorized(&service, &identity) {
        return reply(
            StatusCode::FORBIDDEN,
            json!({ "error": "permission_denied" }),
            None,
        );
    }

    let Some(_permit) = state.try_acquire() else {
        return reply(
            StatusCode::TOO_MANY_REQUESTS,
            json!({ "error": "too many executions in flight" }),
            None,
        );
    };

    let (session_id, session, identity, user) = request_session(&state, &headers).await;
    let _store_guard = state.lock_store().await;
    let store = match state.try_store().await {
        Ok(store) => store,
        Err(error) => {
            tracing::error!("cannot load store: {error}");
            return store_failure(false);
        }
    };
    let payload = if body.is_empty() {
        serde_json::Value::Null
    } else {
        match serde_json::from_slice::<serde_json::Value>(&body) {
            Ok(payload) => payload,
            Err(_) => {
                return reply(
                    StatusCode::BAD_REQUEST,
                    json!({ "error": "invalid_json" }),
                    None,
                )
            }
        }
    };
    let event = match payload {
        serde_json::Value::Object(_) => hola_http::json::to_value(&payload),
        serde_json::Value::Null => {
            hola_bytecode::value::Value::object(hola_bytecode::value::Object::new())
        }
        _ => {
            return reply(
                StatusCode::BAD_REQUEST,
                json!({ "error": "payload must be an object" }),
                None,
            )
        }
    };

    let budget = state.limits();
    let deadline = state.deadline();
    let execution = execute_with_event_status_user(
        service.app.clone(),
        hola_vm::CancelFlag::new(),
        budget,
        &session,
        &store,
        Some(&event),
        Some(&user),
    );

    let outcome = match tokio::time::timeout(deadline, execution).await {
        Ok(outcome) => outcome,
        Err(_) => {
            return reply(
                StatusCode::GATEWAY_TIMEOUT,
                json!({ "error": format!("no result within {deadline:?}") }),
                None,
            )
        }
    };

    match outcome {
        Ok((value, session, store, logged_out)) => {
            if let Err(error) = state.try_save_store(store).await {
                tracing::error!("cannot save store: {error}");
                return store_failure(false);
            }
            let cookie = if logged_out {
                state.revoke_identity(identity.id.as_deref());
                state.remove_session(&session_id).await;
                expired_session_cookie(&state)
            } else {
                state
                    .save_session_for(session_id.clone(), session, identity.id.clone())
                    .await;
                session_cookie_header(&state, &session_id)
            };

            reply(
                StatusCode::OK,
                json!({ "value": hola_http::json::to_json(&value) }),
                Some(cookie),
            )
        }
        Err(ExecError::Budget) => reply(
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "error": "the program ran out of its instruction budget" }),
            None,
        ),
        Err(ExecError::Cancelled) => reply(
            StatusCode::REQUEST_TIMEOUT,
            json!({ "error": "the execution was cancelled" }),
            None,
        ),
        Err(error) => reply(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({ "error": execution_error_public(&error) }),
            None,
        ),
    }
}

/// The `/_ho/api/ws` call/reply endpoint (`serve.md` §3).
async fn page_ws(
    State(state): State<AppState>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    let (session_id, _, identity, user) = request_session(&state, &headers).await;
    ws.on_upgrade(move |socket| ws_loop(state, socket, session_id, identity, user))
}

async fn ws_loop(
    state: AppState,
    socket: WebSocket,
    session_id: String,
    identity: Identity,
    user: hola_bytecode::value::Value,
) {
    let connection = state.next_connection_id();
    let (mut sink, mut stream) = socket.split();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();

    loop {
        tokio::select! {
            Some(message) = stream.next() => {
                let Ok(message) = message else { break };
                let Message::Text(text) = message else { continue };
                let Ok(envelope) = serde_json::from_str::<Value>(&text) else {
                    let reply = json!({ "v": 1, "ok": false, "error": { "code": "protocol_mismatch", "message": "invalid JSON" } });
                    let _ = sink.send(Message::Text(reply.to_string().into())).await;
                    continue;
                };

                let operation = envelope.get("operation").and_then(Value::as_str).unwrap_or("");
                let Some(service) = state.service_by_path(operation) else {
                    let reply = json!({ "v": 1, "ok": false, "error": { "code": "no_route", "message": "no such operation" } });
                    let _ = sink.send(Message::Text(reply.to_string().into())).await;
                    continue;
                };
                if !service_authorized(&service, &identity) {
                    let reply = json!({ "v": 1, "ok": false, "error": { "code": "permission_denied", "message": "authentication required" } });
                    let _ = sink.send(Message::Text(reply.to_string().into())).await;
                    continue;
                }

                let payload = envelope.get("payload").cloned().unwrap_or(serde_json::Value::Object(serde_json::Map::new()));
                let event = if matches!(payload, serde_json::Value::Object(_)) {
                    hola_http::json::to_value(&payload)
                } else {
                    hola_bytecode::value::Value::object(hola_bytecode::value::Object::new())
                };

                let _store_guard = state.lock_store().await;
                let mut session = state.session(&session_id).await;
                let mut store = match state.try_store().await {
                    Ok(store) => store,
                    Err(error) => {
                        tracing::error!("cannot load store: {error}");
                        let reply = json!({ "v": 1, "ok": false, "error": { "code": "store_unavailable", "message": "the store is unavailable" } });
                        let _ = sink.send(Message::Text(reply.to_string().into())).await;
                        continue;
                    }
                };

                let execution = execute_with_effects_status_user(
                    service.app,
                    hola_vm::CancelFlag::new(),
                    state.limits(),
                    &session,
                    &store,
                    Some(&event),
                    Some(&user),
                );

                match tokio::time::timeout(state.deadline(), execution).await {
                    Ok(Ok((value, effects, next_session, next_store, logged_out))) => {
                        session = next_session;
                        store = next_store;
                        if let Err(error) = state.try_save_store(store.clone()).await {
                            tracing::error!("cannot save store: {error}");
                            let reply = json!({ "v": 1, "ok": false, "error": { "code": "store_unavailable", "message": "the store is unavailable" } });
                            let _ = sink.send(Message::Text(reply.to_string().into())).await;
                            continue;
                        }
                        if logged_out {
                            state.revoke_identity(identity.id.as_deref());
                            state.remove_session(&session_id).await;
                        } else {
                            state
                                .save_session_for(
                                    session_id.clone(),
                                    session.clone(),
                                    identity.id.clone(),
                                )
                                .await;
                        }
                        // Topic fan-out and the socket write can wait on another
                        // peer; neither needs the store lock.
                        drop(_store_guard);

                        let effect_list = effects
                            .as_vec()
                            .map(|values| values.as_slice().to_vec())
                            .unwrap_or_default();
                        {
                            for effect in &effect_list {
                                let Some(object) = effect.as_object().map(|object| (*object).clone()) else { continue };
                                let op = object.get("op").and_then(|value| value.as_string().map(|value| value.as_str().to_owned())).unwrap_or_default();
                                let topic = object.get("topic").and_then(|value| value.as_string().map(|value| value.as_str().to_owned())).unwrap_or_default();
                                match op.as_str() {
                                    "subscribe" => state.subscribe(connection, &topic, tx.clone()).await,
                                    "unsubscribe" => state.unsubscribe(connection, &topic).await,
                                    "publish" => {
                                        let data = hola_http::json::to_json(
                                            &object.get("value").cloned().unwrap_or_else(hola_bytecode::value::Value::null),
                                        );
                                        let message = json!({ "v": 1, "event": "topic", "topic": topic, "data": data });
                                        state.publish(&topic, message.to_string()).await;
                                    }
                                    _ => {}
                                }
                            }
                        }

                        let reply = json!({ "v": 1, "ok": true, "data": hola_http::json::to_json(&value) });
                        let _ = sink.send(Message::Text(reply.to_string().into())).await;
                    }
                    Ok(Err(ExecError::Budget)) => {
                        let reply = json!({ "v": 1, "ok": false, "error": { "code": "host", "message": "instruction budget exhausted" } });
                        let _ = sink.send(Message::Text(reply.to_string().into())).await;
                    }
                    Ok(Err(ExecError::Cancelled)) => {
                        let reply = json!({ "v": 1, "ok": false, "error": { "code": "host", "message": "cancelled" } });
                        let _ = sink.send(Message::Text(reply.to_string().into())).await;
                    }
                    Ok(Err(error)) => {
                        let reply = json!({ "v": 1, "ok": false, "error": execution_error_public(&error) });
                        let _ = sink.send(Message::Text(reply.to_string().into())).await;
                    }
                    Err(_) => {
                        let reply = json!({ "v": 1, "ok": false, "error": { "code": "host", "message": "timeout" } });
                        let _ = sink.send(Message::Text(reply.to_string().into())).await;
                    }
                }
            }
            Some(message) = rx.recv() => {
                let _ = sink.send(Message::Text(message.into())).await;
            }
            else => break,
        }
    }

    state.drop_connection(connection).await;
}

fn accepts_html(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.contains("text/html"))
}

fn page_shell(page: &str, url: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"></head><body><highorder-app data-page=\"{page}\" data-url=\"{url}\"></highorder-app></body></html>"
    )
}

fn axum_path(route: &str) -> String {
    route
        .split('/')
        .map(|segment| {
            if let Some(name) = segment.strip_prefix(':') {
                format!("{{{name}}}")
            } else if let Some(name) = segment.strip_prefix('*') {
                format!("{{*{name}}}")
            } else {
                segment.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Render one `Page` as JSON (`page.md` §2).
async fn render_page(
    State(state): State<AppState>,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
) -> Response {
    let Some(page) = state.page_for(uri.path()) else {
        return reply(StatusCode::NOT_FOUND, json!({ "error": "no_route" }), None);
    };
    if !page.valid_for(&headers, uri.query()) {
        return reply(StatusCode::NOT_FOUND, json!({ "error": "no_route" }), None);
    }

    if accepts_html(&headers) {
        let html = page_shell(&page.name, uri.path());
        return (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            html,
        )
            .into_response();
    }

    let Some(_permit) = state.try_acquire() else {
        return reply(
            StatusCode::TOO_MANY_REQUESTS,
            json!({ "error": "too many executions in flight" }),
            None,
        );
    };

    let (session_id, session, identity, user) = request_session(&state, &headers).await;
    let _store_guard = state.lock_store().await;
    let store = match state.try_store().await {
        Ok(store) => store,
        Err(error) => {
            tracing::error!("cannot load store: {error}");
            return store_failure(false);
        }
    };
    let budget = state.limits();
    let deadline = state.deadline();

    let execution = execute_with_data_status_user(
        page.app.clone(),
        hola_vm::CancelFlag::new(),
        budget,
        &session,
        &store,
        Some(&user),
    );

    let outcome = match tokio::time::timeout(deadline, execution).await {
        Ok(outcome) => outcome,
        Err(_) => {
            return reply(
                StatusCode::GATEWAY_TIMEOUT,
                json!({ "error": format!("no result within {deadline:?}") }),
                None,
            )
        }
    };

    match outcome {
        Ok((tree, session, store, logged_out)) => {
            if let Err(error) = state.try_save_store(store).await {
                tracing::error!("cannot save store: {error}");
                return store_failure(false);
            }

            let cookie = if logged_out {
                state.revoke_identity(identity.id.as_deref());
                state.remove_session(&session_id).await;
                expired_session_cookie(&state)
            } else {
                state
                    .save_session_for(session_id.clone(), session, identity.id.clone())
                    .await;
                session_cookie_header(&state, &session_id)
            };

            let revision = state.next_revision(&session_id, &page.name).await;

            reply(
                StatusCode::OK,
                json!({
                    "page": page.name,
                    "url": uri.path(),
                    "revision": revision,
                    "tree": hola_http::json::to_json(&tree),
                    "refresh": page.refresh,
                    "effects": [],
                }),
                Some(cookie),
            )
        }
        Err(ExecError::Budget) => reply(
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "error": "the program ran out of its instruction budget" }),
            None,
        ),
        Err(ExecError::Cancelled) => reply(
            StatusCode::REQUEST_TIMEOUT,
            json!({ "error": "the execution was cancelled" }),
            None,
        ),
        Err(error) => reply(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({ "error": execution_error_public(&error) }),
            None,
        ),
    }
}

/// Handle a Page event POST (`page.md` §4).
async fn page_event(
    State(state): State<AppState>,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> Response {
    let Some(page) = state.page_for(uri.path()) else {
        return reply(StatusCode::NOT_FOUND, json!({ "error": "no_route" }), None);
    };
    if !page.valid_for(&headers, uri.query()) {
        return reply(StatusCode::NOT_FOUND, json!({ "error": "no_route" }), None);
    }

    let event_name = payload.get("event").and_then(Value::as_str).unwrap_or("");
    let owner = payload.get("name").and_then(Value::as_str).unwrap_or("");
    let Some(handler) = state.event_for(&page, owner, event_name) else {
        return reply(
            StatusCode::BAD_REQUEST,
            json!({ "error": "no_handler" }),
            None,
        );
    };

    let Some(_permit) = state.try_acquire() else {
        return reply(
            StatusCode::TOO_MANY_REQUESTS,
            json!({ "error": "too many executions in flight" }),
            None,
        );
    };

    let (session_id, mut session, identity, user) = request_session(&state, &headers).await;
    let _store_guard = state.lock_store().await;
    let mut store = match state.try_store().await {
        Ok(store) => store,
        Err(error) => {
            tracing::error!("cannot load store: {error}");
            return store_failure(false);
        }
    };

    let mut event = hola_bytecode::value::Object::new();
    event.insert(
        "meta",
        payload
            .get("meta")
            .map(hola_http::json::to_value)
            .unwrap_or_else(hola_bytecode::value::Value::null),
    );
    let mut values = hola_bytecode::value::Object::new();
    if let Some(serde_json::Value::Object(inputs)) = payload.get("values") {
        for (key, value) in inputs {
            if page.inputs.iter().any(|name| name == key) {
                values.insert(key.as_str(), hola_http::json::to_value(value));
            }
        }
    }
    event.insert("values", hola_bytecode::value::Value::object(values));
    event.insert("name", hola_bytecode::value::Value::string(owner));
    event.insert("event", hola_bytecode::value::Value::string(event_name));
    let event = hola_bytecode::value::Value::object(event);

    let budget = state.limits();
    let deadline = state.deadline();

    let execution = execute_with_event_status_user(
        handler.app.clone(),
        hola_vm::CancelFlag::new(),
        budget,
        &session,
        &store,
        Some(&event),
        Some(&user),
    );

    let outcome = match tokio::time::timeout(deadline, execution).await {
        Ok(outcome) => outcome,
        Err(_) => {
            return reply(
                StatusCode::GATEWAY_TIMEOUT,
                json!({ "error": format!("no result within {deadline:?}") }),
                None,
            )
        }
    };

    let (effects, logged_out) = match outcome {
        Ok((effects, next_session, next_store, logged_out)) => {
            session = next_session;
            store = next_store;
            (effects, logged_out)
        }
        Err(ExecError::Budget) => {
            return reply(
                StatusCode::UNPROCESSABLE_ENTITY,
                json!({ "error": "the program ran out of its instruction budget" }),
                None,
            )
        }
        Err(ExecError::Cancelled) => {
            return reply(
                StatusCode::REQUEST_TIMEOUT,
                json!({ "error": "the execution was cancelled" }),
                None,
            )
        }
        Err(error) => {
            return reply(
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({ "error": execution_error_public(&error) }),
                None,
            )
        }
    };

    // `open_modal` carries the modal's rendered tree (`page.md` §6).
    let effect_list = effects
        .as_vec()
        .map(|values| values.as_slice().to_vec())
        .unwrap_or_default();
    let mut enriched = Vec::new();
    for effect in &effect_list {
        let Some(mut object) = effect.as_object().map(|object| (*object).clone()) else {
            enriched.push(effect.clone());
            continue;
        };

        let op = object
            .get("op")
            .and_then(|value| value.as_string().map(|value| value.as_str().to_owned()));

        if op.as_deref() == Some("open_modal") {
            if let Some(name) = object
                .get("name")
                .and_then(|value| value.as_string().map(|value| value.as_str().to_owned()))
            {
                if let Some(modal) = state.modal_for(&name) {
                    let execution = execute_with_data_status_user(
                        modal.app,
                        hola_vm::CancelFlag::new(),
                        budget,
                        &session,
                        &store,
                        Some(&user),
                    );

                    if let Ok(Ok((tree, next_session, next_store, _))) =
                        tokio::time::timeout(deadline, execution).await
                    {
                        session = next_session;
                        store = next_store;
                        object.insert("tree", tree);
                    }
                }
            }
        }

        enriched.push(hola_bytecode::value::Value::object(object));
    }
    let effects = hola_bytecode::value::Value::vec(enriched);

    let execution = execute_with_data_status_user(
        page.app.clone(),
        hola_vm::CancelFlag::new(),
        budget,
        &session,
        &store,
        Some(&user),
    );

    let outcome = match tokio::time::timeout(deadline, execution).await {
        Ok(outcome) => outcome,
        Err(_) => {
            return reply(
                StatusCode::GATEWAY_TIMEOUT,
                json!({ "error": format!("no result within {deadline:?}") }),
                None,
            )
        }
    };

    match outcome {
        Ok((tree, session, store, render_logout)) => {
            if let Err(error) = state.try_save_store(store).await {
                tracing::error!("cannot save store: {error}");
                return store_failure(false);
            }

            let logged_out = logged_out || render_logout;
            let cookie = if logged_out {
                state.revoke_identity(identity.id.as_deref());
                state.remove_session(&session_id).await;
                expired_session_cookie(&state)
            } else {
                state
                    .save_session_for(session_id.clone(), session, identity.id.clone())
                    .await;
                session_cookie_header(&state, &session_id)
            };

            let revision = state.next_revision(&session_id, &page.name).await;
            let effects = effects
                .as_vec()
                .map(|values| {
                    values
                        .iter()
                        .map(hola_http::json::to_json)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();

            reply(
                StatusCode::OK,
                json!({
                    "page": page.name,
                    "url": uri.path(),
                    "revision": revision,
                    "tree": hola_http::json::to_json(&tree),
                    "refresh": page.refresh,
                    "effects": effects,
                }),
                Some(cookie),
            )
        }
        Err(ExecError::Budget) => reply(
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "error": "the program ran out of its instruction budget" }),
            None,
        ),
        Err(ExecError::Cancelled) => reply(
            StatusCode::REQUEST_TIMEOUT,
            json!({ "error": "the execution was cancelled" }),
            None,
        ),
        Err(error) => reply(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({ "error": execution_error_public(&error) }),
            None,
        ),
    }
}

fn reply(status: StatusCode, body: Value, cookie: Option<String>) -> Response {
    let mut response = (status, Json(body)).into_response();

    if let Some(cookie) = cookie {
        if let Ok(value) = cookie.parse() {
            response.headers_mut().insert(header::SET_COOKIE, value);
        }
    }

    response
}

/// Resolve the request identity and its session, rotating a pre-login cookie
/// when the caller is authenticated for the first time (`session.md` §2.1).
async fn request_session(
    state: &AppState,
    headers: &HeaderMap,
) -> (
    String,
    BTreeMap<String, hola_bytecode::value::Value>,
    Identity,
    hola_bytecode::value::Value,
) {
    let identity = state.identity(headers);
    let initial = session_cookie(headers).unwrap_or_else(|| state.next_session_id());
    let session_id = state
        .rotate_on_login(&initial, identity.id.as_deref())
        .await;
    let session = state.session(&session_id).await;
    let user = identity.to_value();
    (session_id, session, identity, user)
}

fn session_cookie(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::COOKIE)?
        .to_str()
        .ok()?
        .split(';')
        .find_map(|part| {
            let (name, value) = part.trim().split_once('=')?;
            (name == "ho_session").then(|| value.to_owned())
        })
}

fn session_cookie_header(state: &AppState, id: &str) -> String {
    let secure = if state.cookie_secure() {
        "; Secure"
    } else {
        ""
    };
    format!("ho_session={id}; Path=/; HttpOnly; SameSite=Lax{secure}")
}

fn expired_session_cookie(state: &AppState) -> String {
    let secure = if state.cookie_secure() {
        "; Secure"
    } else {
        ""
    };
    format!("ho_session=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax{secure}")
}

/// How a value is reported to a client.
///
/// `Value` is not JSON (it carries functions, futures and host objects), and a
/// document's result is usually `()`, so the display form is what a caller can
/// act on.
fn display(value: &hola_bytecode::value::Value) -> String {
    value.to_string()
}

/// The timeout a request is given, for tests and logs.
pub const DEADLINE: Duration = crate::state::DEFAULT_DEADLINE;

#[cfg(test)]
mod tests {
    use super::*;

    use std::collections::BTreeMap;
    use std::sync::Arc;

    use axum::body::Body;
    use axum::http::Request;
    use hola_bytecode::handler::RuntimeContext;
    use hola_bytecode::shared::Shared;
    use hola_compiler::compile_source;
    use hola_system::{ConsoleHost, MemoryConsole};
    use tower::ServiceExt;

    use crate::app::App;
    use crate::state::{ModalApp, PageApp, PageEventApp, ServiceApp};
    use crate::store::{StoreBackend, StoreError};

    fn app_with_console(console: Shared<MemoryConsole>) -> Arc<App> {
        let compiled = compile_source(r#"Program { ConsoleOut { text: "hi" } }"#)
            .expect("the source should compile");

        Arc::new(
            App::from_file(compiled, None, |context: &mut RuntimeContext| {
                ConsoleHost::new(console).install(context);
            })
            .expect("the app should assemble"),
        )
    }

    async fn post_run(state: AppState) -> (StatusCode, Value) {
        let response = router(state)
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/run")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .unwrap();

        (status, serde_json::from_slice(&body).unwrap())
    }

    async fn post_run_with_cookie(
        state: AppState,
        cookie: Option<&str>,
    ) -> (StatusCode, Value, Option<String>) {
        let mut request = Request::builder().method("POST").uri("/run");

        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }

        let response = router(state)
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();

        let status = response.status();
        let cookie = response
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .unwrap();

        (status, serde_json::from_slice(&body).unwrap(), cookie)
    }

    #[tokio::test]
    async fn a_request_runs_the_program() {
        let console = Shared::new(MemoryConsole::new());
        let state = AppState::new(Some(app_with_console(console.clone())));

        let (status, body) = post_run(state).await;

        assert_eq!(status, StatusCode::OK, "body: {body}");
        assert_eq!(console.borrow().unwrap().output(), "hi\n");
        assert_eq!(body["value"], "()");
    }

    #[tokio::test]
    async fn a_server_without_a_program_says_so() {
        let (status, body) = post_run(AppState::empty()).await;

        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(body["error"]
            .as_str()
            .unwrap()
            .contains("without a program"));
    }

    #[tokio::test]
    async fn a_spent_budget_is_reported() {
        let console = Shared::new(MemoryConsole::new());
        let state = AppState::new(Some(app_with_console(console)))
            .with_limits(crate::execute::Limits::budget(0));

        let (status, body) = post_run(state).await;

        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "body: {body}");
        assert!(body["error"].as_str().unwrap().contains("budget"));
    }

    #[tokio::test]
    async fn a_busy_server_refuses_instead_of_queueing() {
        let console = Shared::new(MemoryConsole::new());
        let state = AppState::new(Some(app_with_console(console))).with_concurrency(0);

        let (status, body) = post_run(state).await;

        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "body: {body}");
        assert!(body["error"].as_str().unwrap().contains("in flight"));
    }

    #[tokio::test]
    async fn a_program_which_never_returns_hits_the_deadline() {
        use hola_bytecode::error::VmError;
        use hola_bytecode::handler::FunctionHandler;
        use hola_bytecode::host::{HostCtx, HostFuture};
        use hola_bytecode::inst::{Address, Output};
        use hola_bytecode::stack::Stack;
        use hola_bytecode::value::Value;

        /// A command which never resolves: only the deadline can stop it.
        fn pending(
            stack: &mut Stack,
            _: Address,
            _: usize,
            out: Output,
            host: &dyn HostCtx,
        ) -> Result<(), VmError> {
            let value = host
                .future(HostFuture::new(async {
                    std::future::pending::<()>().await;
                    Ok(Value::null())
                }))
                .ok_or_else(|| VmError::host("the execution cannot wait"))?;

            stack.store(out, value).map_err(VmError::from)
        }

        let compiled = compile_source(r#"Program { Pending { } }"#).expect("compiles");
        let app = Arc::new(
            App::from_file(compiled, None, |context: &mut RuntimeContext| {
                context.function(["Pending"], FunctionHandler::new("Pending", 1, pending));
            })
            .expect("assembles"),
        );

        let state = AppState::new(Some(app)).with_deadline(Duration::from_millis(20));

        let (status, body) = post_run(state).await;

        assert_eq!(status, StatusCode::GATEWAY_TIMEOUT, "body: {body}");
        assert!(body["error"].as_str().unwrap().contains("no result within"));
    }

    #[tokio::test]
    async fn health_returns_ok() {
        let response = router(AppState::empty())
            .oneshot(
                Request::builder()
                    .uri("/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
    }

    /// A throwaway assets directory: index.html, one hashed-looking asset.
    fn assets_dir(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("highorder-assets-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(
            dir.join("index.html"),
            "<!doctype html><title>app</title><script src=\"/assets/app.js\"></script>",
        )
        .unwrap();
        std::fs::write(dir.join("assets/app.js"), "console.log('app')").unwrap();
        dir
    }

    async fn get(state: AppState, uri: &str) -> (StatusCode, String, Option<String>) {
        let response = router(state)
            .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();

        let status = response.status();
        let content_type = response
            .headers()
            .get(axum::http::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .unwrap();

        (
            status,
            String::from_utf8_lossy(&body).into_owned(),
            content_type,
        )
    }

    #[tokio::test]
    async fn without_assets_the_root_is_an_api_answer() {
        let (status, body, _) = get(AppState::empty(), "/").await;

        assert_eq!(status, StatusCode::OK);
        assert!(body.contains("highorder server ok"));
    }

    #[tokio::test]
    async fn assets_replace_the_root_with_the_app() {
        let dir = assets_dir("root");
        let state = AppState::empty().with_assets(&dir);

        let (status, body, content_type) = get(state, "/").await;

        assert_eq!(status, StatusCode::OK);
        assert!(body.contains("<title>app</title>"));
        assert!(content_type.unwrap_or_default().contains("text/html"));

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn assets_are_served_with_their_content_type() {
        let dir = assets_dir("asset");
        let state = AppState::empty().with_assets(&dir);

        let (status, body, content_type) = get(state, "/assets/app.js").await;

        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, "console.log('app')");
        assert!(content_type.unwrap_or_default().contains("javascript"));

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn a_client_route_is_the_app_not_a_404() {
        // The app routes on the client, so a deep link has to arrive as a page.
        let dir = assets_dir("deep-link");
        let state = AppState::empty().with_assets(&dir);

        let (status, body, _) = get(state, "/inbox/42").await;

        assert_eq!(status, StatusCode::OK);
        assert!(body.contains("<title>app</title>"));

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn an_unknown_operation_is_json_even_with_assets() {
        // `/api/*` is the protocol, not the client: a typo must not look like a
        // successful page load.
        let dir = assets_dir("api");
        let state = AppState::empty().with_assets(&dir);

        let (status, body, content_type) = get(state, "/api/v1/nope").await;

        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(content_type.unwrap_or_default().contains("json"));
        assert!(body.contains("no such operation"));

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn unknown_route_is_404() {
        let response = router(AppState::empty())
            .oneshot(Request::builder().uri("/nope").body(Body::empty()).unwrap())
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
    #[tokio::test]
    async fn a_static_directory_sets_its_cache_header() {
        let dir = std::env::temp_dir().join(format!(
            "highorder-static-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "hello").unwrap();

        let state = AppState::empty().with_static_dirs(vec![(
            "/media".to_owned(),
            dir.clone(),
            Some("immutable".to_owned()),
        )]);

        let response = router(state)
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/media/a.txt")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        assert!(response
            .headers()
            .get(header::CACHE_CONTROL)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.contains("immutable")));

        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_required_service_rejects_anonymous_requests() {
        let source = r#"
Service {
    method: "POST"
    path: "/api/private"
    auth: "required"
    result: {{ locals.name }}
}
"#;
        let compiled = compile_source(source).expect("the service should compile");
        let program = compiled.services[0].program.clone();
        let console = Shared::new(MemoryConsole::new());
        let app = Arc::new(
            App::from_file(compiled, Some(&program), |context: &mut RuntimeContext| {
                ConsoleHost::new(console).install(context);
            })
            .expect("the service app should assemble"),
        );
        let state = AppState::empty().with_services(vec![ServiceApp {
            method: "POST".to_owned(),
            path: "/api/private".to_owned(),
            auth: "required".to_owned(),
            app,
        }]);

        let request = |user: Option<&str>| {
            let mut request = Request::builder()
                .method("POST")
                .uri("/api/private")
                .header(header::CONTENT_TYPE, "application/json");
            if let Some(user) = user {
                request = request.header("x-highorder-user", user);
            }
            request.body(Body::from(r#"{"name":"Ada"}"#)).unwrap()
        };

        let response = router(state.clone()).oneshot(request(None)).await.unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);

        let response = router(state).oneshot(request(Some("u_1"))).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn the_call_envelope_reaches_a_service() {
        let source = r#"
Service {
    method: "POST"
    path: "/api/echo"
    result: {{ locals.name }}
}
"#;
        let compiled = compile_source(source).expect("the service should compile");
        let program = compiled.services[0].program.clone();
        let console = Shared::new(MemoryConsole::new());
        let app = Arc::new(
            App::from_file(compiled, Some(&program), |context: &mut RuntimeContext| {
                ConsoleHost::new(console).install(context);
            })
            .expect("the service app should assemble"),
        );
        let state = AppState::empty().with_services(vec![ServiceApp {
            method: "POST".to_owned(),
            path: "/api/echo".to_owned(),
            auth: "session".to_owned(),
            app,
        }]);

        let response = router(state)
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/_ho/api/call")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"v":1,"operation":"/api/echo","payload":{"name":"Ada"}}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["ok"], true);
        assert_eq!(body["data"], "Ada");
    }

    #[tokio::test]
    async fn the_call_envelope_returns_a_failure_report() {
        let source = r#"
Service {
    method: "POST"
    path: "/api/fail"
    Assert { condition: false message: "boom" code: "teapot" }
    result: 1
}
"#;
        let compiled = compile_source(source).expect("the service should compile");
        let program = compiled.services[0].program.clone();
        let console = Shared::new(MemoryConsole::new());
        let app = Arc::new(
            App::from_file(compiled, Some(&program), |context: &mut RuntimeContext| {
                ConsoleHost::new(console).install(context);
            })
            .expect("the service app should assemble"),
        );
        let state = AppState::empty().with_services(vec![ServiceApp {
            method: "POST".to_owned(),
            path: "/api/fail".to_owned(),
            auth: "session".to_owned(),
            app,
        }]);

        let response = router(state)
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/_ho/api/call")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"v":1,"operation":"/api/fail","payload":{}}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();

        assert_eq!(body["ok"], false);
        assert_eq!(body["error"]["code"], "teapot");
        assert_eq!(body["error"]["message"], "boom");
        assert_eq!(body["error"]["location"]["file"], "<source>");
        assert!(body["error"]["location"]["line"].as_u64().is_some());
    }

    #[tokio::test]
    async fn a_service_endpoint_returns_its_result() {
        let source = r#"
Service {
    method: "POST"
    path: "/api/echo"
    result: {{ locals.name }}
}
"#;
        let compiled = compile_source(source).expect("the service should compile");
        let program = compiled.services[0].program.clone();
        let console = Shared::new(MemoryConsole::new());
        let app = Arc::new(
            App::from_file(compiled, Some(&program), |context: &mut RuntimeContext| {
                ConsoleHost::new(console).install(context);
            })
            .expect("the service app should assemble"),
        );
        let state = AppState::empty().with_services(vec![ServiceApp {
            method: "POST".to_owned(),
            path: "/api/echo".to_owned(),
            auth: "session".to_owned(),
            app,
        }]);

        let response = router(state)
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/echo")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"name":"Ada"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["value"], "Ada");
    }

    #[tokio::test]
    async fn show_modal_attaches_the_modal_tree() {
        let source = r#"
Modal {
    name: "edit"
     PlainText { text: "modal" } 
}

Page {
    name: "modal-page"
    route: "/modal"
    
        Button {
            name: "open"
            events: { click: ShowModal { name: "edit" } }
        }
    
}
"#;
        let render = compile_source(source).expect("the page should compile");
        let page_program = render.pages[0].program.clone();
        let event_program = render.pages[0].events[0].program.clone();
        let modal_program = render.modals[0].program.clone();
        let console = Shared::new(MemoryConsole::new());
        let install = |context: &mut RuntimeContext| {
            ConsoleHost::new(console.clone()).install(context);
        };

        let render_app =
            Arc::new(App::from_file(render, Some(&page_program), install).expect("page app"));
        let event_compiled = compile_source(source).expect("compile");
        let event_app = Arc::new(
            App::from_file(event_compiled, Some(&event_program), install).expect("event app"),
        );
        let modal_compiled = compile_source(source).expect("compile");
        let modal_app = Arc::new(
            App::from_file(modal_compiled, Some(&modal_program), install).expect("modal app"),
        );

        let state = AppState::empty()
            .with_pages(vec![PageApp {
                name: "modal-page".to_owned(),
                route: "/modal".to_owned(),
                app: render_app,
                events: vec![PageEventApp {
                    name: "open".to_owned(),
                    event: "click".to_owned(),
                    app: event_app,
                }],
                valid: Vec::new(),
                refresh: None,
                inputs: Vec::new(),
            }])
            .with_modals(vec![ModalApp {
                name: "edit".to_owned(),
                app: modal_app,
            }]);

        let response = router(state)
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/modal")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"event":"click","name":"open","meta":{},"values":{}}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["effects"][0]["op"], "open_modal");
        assert_eq!(body["effects"][0]["tree"]["type"], "Modal");
        assert_eq!(
            body["effects"][0]["tree"]["children"][0]["type"],
            "PlainText"
        );
    }

    #[tokio::test]
    async fn a_page_event_returns_effects_and_rerenders() {
        let source = r#"
Page {
    name: "event"
    route: "/event"
    
        Button {
            name: "go"
            meta: { id: "x" }
            events: {
                click: ShowAlert {
                    text: {{ meta.id }}
                    Button { text: "OK" }
                }
            }
        }
    
}
"#;
        let render = compile_source(source).expect("the page should compile");
        let program = render.pages[0].program.clone();
        let event_program = render.pages[0].events[0].program.clone();
        let console = Shared::new(MemoryConsole::new());

        let render_app = Arc::new(
            App::from_file(render, Some(&program), |context: &mut RuntimeContext| {
                ConsoleHost::new(console.clone()).install(context);
            })
            .expect("the page app should assemble"),
        );
        let event_compiled = compile_source(source).expect("the page should compile again");
        let event_app = Arc::new(
            App::from_file(
                event_compiled,
                Some(&event_program),
                |context: &mut RuntimeContext| {
                    ConsoleHost::new(console.clone()).install(context);
                },
            )
            .expect("the event app should assemble"),
        );
        let state = AppState::empty().with_pages(vec![PageApp {
            name: "event".to_owned(),
            route: "/event".to_owned(),
            app: render_app,
            events: vec![PageEventApp {
                name: "go".to_owned(),
                event: "click".to_owned(),
                app: event_app,
            }],
            valid: Vec::new(),
            refresh: None,
            inputs: Vec::new(),
        }]);

        let response = router(state)
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/event")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"event":"click","name":"go","meta":{"id":"x"},"values":{}}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["page"], "event");
        assert_eq!(body["tree"]["type"], "Page");
        assert_eq!(body["effects"][0]["op"], "alert");
        assert_eq!(body["effects"][0]["text"], "x");
        assert_eq!(body["effects"][0]["elements"][0]["type"], "Button");
    }

    #[tokio::test]
    async fn a_page_route_renders_json_with_a_revision() {
        let source = r#"
Page {
    name: "home"
    route: "/"
    locals: { title: "Hello" }
     Card { text: {{ locals.title }} } 
}
"#;
        let compiled = compile_source(source).expect("the page should compile");
        let program = compiled.pages[0].program.clone();
        let console = Shared::new(MemoryConsole::new());
        let app = Arc::new(
            App::from_file(compiled, Some(&program), |context: &mut RuntimeContext| {
                ConsoleHost::new(console).install(context);
            })
            .expect("the page app should assemble"),
        );
        let state = AppState::empty().with_pages(vec![PageApp {
            name: "home".to_owned(),
            route: "/".to_owned(),
            app,
            events: Vec::new(),
            valid: Vec::new(),
            refresh: None,
            inputs: Vec::new(),
        }]);

        let response = router(state.clone())
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let cookie = response
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(';').next())
            .expect("a page render sets a session cookie")
            .to_owned();
        let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();

        assert_eq!(body["page"], "home");
        assert_eq!(body["revision"], 1);
        assert_eq!(body["tree"]["type"], "Page");
        assert_eq!(body["tree"]["children"][0]["type"], "Card");
        assert_eq!(body["tree"]["children"][0]["props"]["text"], "Hello");

        let response = router(state.clone())
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/")
                    .header(header::COOKIE, cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["revision"], 2, "each render bumps the revision");

        let response = router(state)
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/")
                    .header(header::ACCEPT, "text/html")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok()),
            Some("text/html; charset=utf-8")
        );
        let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();
        assert!(body.contains("<highorder-app"), "{body}");
    }

    #[tokio::test]
    async fn a_session_cookie_carries_state_between_requests() {
        let source = r#"
Session {
    Shape {
        name: "wizard"
        Property { name: "step" data_type: "int" default: 1 }
    }
}

Program {
    Load { from: "session.wizard" into: "w" }
    Update {
        to: "session.wizard"
        value: { step: {{ locals.w.step + 1 }} }
        into: "w"
    }
    ConsoleOut { text: {{ str(locals.w.step) }} }
}
"#;
        let console = Shared::new(MemoryConsole::new());
        let compiled = compile_source(source).expect("the source should compile");
        let app = Arc::new(
            App::from_file(compiled, None, |context: &mut RuntimeContext| {
                ConsoleHost::new(console.clone()).install(context);
            })
            .expect("the app should assemble"),
        );
        let state = AppState::new(Some(app));

        let (status, _, cookie) = post_run_with_cookie(state.clone(), None).await;
        assert_eq!(status, StatusCode::OK);
        let cookie = cookie.expect("the first request should set a cookie");
        assert!(cookie.starts_with("ho_session="), "{cookie}");
        let pair = cookie.split(';').next().unwrap().to_owned();

        let (status, _, _) = post_run_with_cookie(state.clone(), Some(&pair)).await;
        assert_eq!(status, StatusCode::OK);

        assert_eq!(console.borrow().unwrap().output(), "2\n3\n");
        assert_eq!(
            state.session_count().await,
            1,
            "the cookie reuses one session"
        );
    }
    #[tokio::test]
    async fn logout_expires_the_session_cookie() {
        let source = r#"
Session {
    Shape {
        name: "wizard"
        Property { name: "step" data_type: "int" default: 1 }
    }
}

Program {
    Update { to: "session.wizard" value: { step: 5 } into: "w" }
    Logout { }
}
"#;
        let console = Shared::new(MemoryConsole::new());
        let compiled = compile_source(source).expect("the source should compile");
        let app = Arc::new(
            App::from_file(compiled, None, |context: &mut RuntimeContext| {
                ConsoleHost::new(console).install(context);
            })
            .expect("the app should assemble"),
        );
        let state = AppState::new(Some(app));

        let (status, _, cookie) =
            post_run_with_cookie(state.clone(), Some("ho_session=known")).await;

        assert_eq!(status, StatusCode::OK);
        let cookie = cookie.expect("logout should set a cookie");
        assert!(cookie.starts_with("ho_session=;"), "{cookie}");
        assert!(cookie.contains("Max-Age=0"), "{cookie}");
        assert_eq!(state.session_count().await, 0);
    }

    /// A backend which records whether two snapshot operations overlap.
    ///
    /// `StoreBackend` is synchronous, so a short sleep is enough to expose a
    /// handler that reads a snapshot without taking the store lock.
    struct ProbeStore {
        data: std::sync::Mutex<BTreeMap<String, hola_bytecode::value::Value>>,
        delay: Duration,
        active: std::sync::atomic::AtomicUsize,
        max_active: std::sync::atomic::AtomicUsize,
    }

    impl ProbeStore {
        fn new(delay: Duration) -> Self {
            Self {
                data: std::sync::Mutex::new(BTreeMap::new()),
                delay,
                active: std::sync::atomic::AtomicUsize::new(0),
                max_active: std::sync::atomic::AtomicUsize::new(0),
            }
        }

        fn enter(&self) {
            use std::sync::atomic::Ordering;
            let active = self.active.fetch_add(1, Ordering::SeqCst) + 1;
            self.max_active.fetch_max(active, Ordering::SeqCst);
            std::thread::sleep(self.delay);
        }

        fn leave(&self) {
            self.active
                .fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    impl crate::store::StoreBackend for ProbeStore {
        fn load(
            &self,
        ) -> Result<BTreeMap<String, hola_bytecode::value::Value>, crate::store::StoreError>
        {
            self.enter();
            let snapshot = self.data.lock().unwrap().clone();
            self.leave();
            Ok(snapshot)
        }

        fn save(
            &self,
            snapshot: &BTreeMap<String, hola_bytecode::value::Value>,
        ) -> Result<(), crate::store::StoreError> {
            self.enter();
            *self.data.lock().unwrap() = snapshot.clone();
            self.leave();
            Ok(())
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_store_executions_take_one_snapshot_at_a_time() {
        let source = r#"
Store {
    Shape {
        name: "counter"
        Property { name: "n" data_type: "int" default: 0 }
    }
}

Program {
    Load { from: "object.counter" into: "c" }
    Update {
        to: "object.counter"
        value: { n: {{ locals.c.n + 1 }} }
        into: "c"
    }
}
"#;
        let compiled = compile_source(source).expect("the source should compile");
        let app = Arc::new(
            App::from_file(compiled, None, |context: &mut RuntimeContext| {
                ConsoleHost::new(Shared::new(MemoryConsole::new())).install(context);
            })
            .expect("the app should assemble"),
        );
        let backend = Arc::new(ProbeStore::new(Duration::from_millis(10)));
        let state = AppState::new(Some(app)).with_store_backend(backend.clone());

        let (first, second) = tokio::join!(post_run(state.clone()), post_run(state.clone()));
        assert_eq!(first.0, StatusCode::OK, "body: {}", first.1);
        assert_eq!(second.0, StatusCode::OK, "body: {}", second.1);

        let snapshot = backend.data.lock().unwrap();
        let counter = snapshot.get("object.counter").expect("counter");
        let n = counter
            .as_object()
            .and_then(|object| object.get("n").cloned())
            .and_then(|value| value.as_signed());
        assert_eq!(n, Some(2), "both increments survive");
        assert_eq!(
            backend.max_active.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "load/save never overlap"
        );
    }
    fn service_with(source: &str) -> AppState {
        let compiled = compile_source(source).expect("the service should compile");
        let program = compiled.services[0].program.clone();
        let app = Arc::new(
            App::from_file(compiled, Some(&program), |context: &mut RuntimeContext| {
                ConsoleHost::new(Shared::new(MemoryConsole::new())).install(context);
            })
            .expect("the service app should assemble"),
        );

        AppState::empty().with_services(vec![ServiceApp {
            method: "POST".to_owned(),
            path: "/api/who".to_owned(),
            auth: "required".to_owned(),
            app,
        }])
    }

    #[tokio::test]
    async fn a_foreign_origin_is_refused_but_the_same_origin_is_not() {
        let response = router(AppState::empty())
            .oneshot(
                Request::builder()
                    .uri("/health")
                    .header(header::HOST, "app.test")
                    .header(header::ORIGIN, "https://evil.test")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);

        let response = router(AppState::empty())
            .oneshot(
                Request::builder()
                    .uri("/health")
                    .header(header::HOST, "app.test")
                    .header("x-forwarded-proto", "https")
                    .header(header::ORIGIN, "https://app.test")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn an_allowed_origin_gets_cors_and_a_preflight_is_answered() {
        let state = AppState::empty().with_allowed_origins(vec!["https://app.example".to_owned()]);

        let response = router(state.clone())
            .oneshot(
                Request::builder()
                    .uri("/health")
                    .header(header::ORIGIN, "https://app.example")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .unwrap(),
            "https://app.example"
        );
        assert_eq!(
            response
                .headers()
                .get(header::X_CONTENT_TYPE_OPTIONS)
                .unwrap(),
            "nosniff"
        );

        let response = router(state)
            .oneshot(
                Request::builder()
                    .method("OPTIONS")
                    .uri("/_ho/api/call")
                    .header(header::ORIGIN, "https://app.example")
                    .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        assert!(response
            .headers()
            .get(header::ACCESS_CONTROL_ALLOW_METHODS)
            .is_some());
    }

    #[tokio::test]
    async fn header_and_body_limits_are_enforced() {
        let state = AppState::empty().with_http_limits(8, 64, 2);
        let response = router(state)
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/_ho/api/call")
                    .header("x-one", "1")
                    .header("x-two", "2")
                    .header("x-three", "3")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE
        );

        let state = AppState::empty().with_http_limits(4, 4096, 100);
        let response = router(state)
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/_ho/api/call")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from("{\"too\":\"large\"}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    }

    #[tokio::test]
    async fn traversal_is_refused_before_static_serving() {
        assert!(!safe_path("/../secret"));
        assert!(!safe_path("/%2e%2e/secret"));
        assert!(!safe_path("/a/%2e%2e%2fsecret"));
        assert!(!safe_path("/a\\..\\secret"));
        assert!(!safe_path("/%zz"));
        assert!(safe_path("/a/b"));
        assert!(safe_path("/a/%20b"));
    }

    #[tokio::test]
    async fn identity_headers_reach_the_user_global() {
        let state = service_with(
            r#"Service {
                method: "POST"
                path: "/api/who"
                auth: "required"
                result: {{ user.id + ":" + user.name }}
            }"#,
        )
        .with_auth_token(Some("secret".to_owned()));

        let response = router(state.clone())
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/who")
                    .header("x-highorder-user", "u_1")
                    .header("x-highorder-name", "Ada")
                    .header("x-highorder-auth", "secret")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["value"], "u_1:Ada");

        let response = router(state)
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/who")
                    .header("x-highorder-user", "u_1")
                    .header("x-highorder-auth", "wrong")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        // Without the token, the identity is anonymous and `required` refuses.
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn a_configured_auth_token_gates_identity() {
        let state = service_with(
            r#"Service {
                method: "POST"
                path: "/api/who"
                auth: "required"
                result: {{ user.id }}
            }"#,
        )
        .with_auth_token(Some("secret".to_owned()));

        let response = router(state)
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/who")
                    .header("x-highorder-user", "u_1")
                    .header("x-highorder-auth", "secret")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn login_rotates_the_cookie_and_marks_it_secure() {
        let state = AppState::empty()
            .with_app(app_with_console(Shared::new(MemoryConsole::new())))
            .with_cookie_secure(true);

        let response = router(state.clone())
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/run")
                    .header(header::COOKIE, "ho_session=old")
                    .header("x-highorder-user", "u_1")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let cookie = response
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        assert!(!cookie.starts_with("ho_session=old"), "{cookie}");
        assert!(cookie.contains("Secure"), "{cookie}");

        let session = cookie.split(';').next().unwrap().to_owned();
        let response = router(state)
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/run")
                    .header(header::COOKIE, &session)
                    .header("x-highorder-user", "u_1")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let second = response
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap();
        assert!(second.starts_with(&session), "{second}");
    }
    struct BrokenStore {
        load: bool,
        save: bool,
    }

    impl StoreBackend for BrokenStore {
        fn load(&self) -> Result<BTreeMap<String, hola_bytecode::value::Value>, StoreError> {
            if self.load {
                return Err(StoreError("corrupt /srv/private/store.json".to_owned()));
            }
            Ok(BTreeMap::new())
        }

        fn save(
            &self,
            _: &BTreeMap<String, hola_bytecode::value::Value>,
        ) -> Result<(), StoreError> {
            if self.save {
                return Err(StoreError(
                    "cannot write /srv/private/store.json".to_owned(),
                ));
            }
            Ok(())
        }
    }

    #[tokio::test]
    async fn a_store_load_failure_is_500_and_does_not_look_empty() {
        let state = AppState::new(Some(app_with_console(Shared::new(MemoryConsole::new()))))
            .with_store_backend(Arc::new(BrokenStore {
                load: true,
                save: false,
            }));

        let (status, body) = post_run(state).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(body["error"]["code"], "store_unavailable");
        assert!(!body.to_string().contains("private"));
    }

    #[tokio::test]
    async fn a_store_save_failure_is_500_and_reported() {
        let state = AppState::new(Some(app_with_console(Shared::new(MemoryConsole::new()))))
            .with_store_backend(Arc::new(BrokenStore {
                load: false,
                save: true,
            }));

        let (status, body) = post_run(state).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(body["error"]["code"], "store_unavailable");
    }

    #[tokio::test]
    async fn logout_revokes_the_identity_until_a_login_signal() {
        let service_source = r#"
Service {
    method: "POST"
    path: "/api/who"
    auth: "session"
    result: {{ str(user.anonymous) }}
}
"#;
        let compiled = compile_source(service_source).expect("service source");
        let program = compiled.services[0].program.clone();
        let service_app = Arc::new(
            App::from_file(compiled, Some(&program), |_| {})
                .expect("the service app should assemble"),
        );

        let compiled = compile_source("Program { Logout { } }").expect("logout source");
        let logout_app = Arc::new(
            App::from_file(compiled, None, |_| {}).expect("the logout app should assemble"),
        );

        let state = AppState::empty()
            .with_app(logout_app)
            .with_services(vec![ServiceApp {
                method: "POST".to_owned(),
                path: "/api/who".to_owned(),
                auth: "session".to_owned(),
                app: service_app,
            }]);

        let response = router(state.clone())
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/run")
                    .header("x-highorder-user", "u_1")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);

        let response = router(state.clone())
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/who")
                    .header("x-highorder-user", "u_1")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["value"], "true", "{body}");

        let response = router(state)
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/who")
                    .header("x-highorder-user", "u_1")
                    .header("x-highorder-login", "1")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["value"], "false", "{body}");
    }
}
