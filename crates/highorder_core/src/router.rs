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

use std::time::Duration;

use axum::{
    extract::State,
    http::StatusCode,
    routing::{get, post},
    Json, Router,
};
use serde_json::{json, Value};
use tower_http::trace::TraceLayer;

use crate::execute::{execute, ExecError};
use crate::state::AppState;

/// Builds the HighOrder application router.
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/", get(root))
        .route("/health", get(health))
        .route("/run", post(run))
        .with_state(state)
        .layer(TraceLayer::new_for_http())
}

async fn root() -> &'static str {
    "highorder server ok"
}

async fn health() -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

/// Run the configured program once.
async fn run(State(state): State<AppState>) -> (StatusCode, Json<Value>) {
    let Some(app) = state.app().cloned() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "this server was started without a program" })),
        );
    };

    // Refuse rather than queue: a queue lets the response time grow without
    // bound, and the program behind it is already too slow.
    let Some(_permit) = state.try_acquire() else {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "error": "too many executions in flight" })),
        );
    };

    let budget = state.limits();
    let deadline = state.deadline();

    // A machine of its own per request: its own stack, globals, budget and
    // cancellation flag (`App` only shares the unit and the context).
    let execution = execute(app, hola_vm::CancelFlag::new(), budget);

    let outcome = match tokio::time::timeout(deadline, execution).await {
        Ok(outcome) => outcome,
        Err(_) => {
            return (
                StatusCode::GATEWAY_TIMEOUT,
                Json(json!({ "error": format!("no result within {deadline:?}") })),
            )
        }
    };

    match outcome {
        Ok(value) => (
            StatusCode::OK,
            Json(json!({ "value": display(&value) })),
        ),
        Err(ExecError::Budget) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({ "error": "the program ran out of its instruction budget" })),
        ),
        Err(ExecError::Cancelled) => (
            StatusCode::REQUEST_TIMEOUT,
            Json(json!({ "error": "the execution was cancelled" })),
        ),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": error.to_string() })),
        ),
    }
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

    use std::sync::Arc;

    use axum::body::Body;
    use axum::http::Request;
    use hola_bytecode::handler::RuntimeContext;
    use hola_bytecode::shared::Shared;
    use hola_compiler::compile_source;
    use hola_system::{ConsoleHost, MemoryConsole};
    use tower::ServiceExt;

    use crate::app::App;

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
        assert!(body["error"].as_str().unwrap().contains("without a program"));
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

    #[tokio::test]
    async fn unknown_route_is_404() {
        let response = router(AppState::empty())
            .oneshot(
                Request::builder()
                    .uri("/nope")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
}
