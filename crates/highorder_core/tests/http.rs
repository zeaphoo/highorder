//! HTTP corpus (`docs/hola/serve.md` §6).
//!
//! Each case is a source file plus request/status/body headers. The runner
//! compiles the source, assembles its Page or Service, sends one request, and
//! compares status and JSON body. Cases with no Page/Service use the same
//! empty state the real server uses when no application is configured.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use highorder_core::state::PageApp;
use highorder_core::{App, AppState};
use hola_bytecode::shared::Shared;
use hola_compiler::compile_source_with;
use hola_system::{ConsoleHost, MemoryConsole};
use tower::ServiceExt;

use crate::common::{assert_spec, corpus, header, name, read};

fn app_from(compiled: hola_compiler::CompiledFile, program: &str) -> App {
    let console = Shared::new(MemoryConsole::new());
    App::from_file(compiled, Some(program), |context| {
        ConsoleHost::new(console).install(context);
    })
    .expect("the app should assemble")
}

fn state_for(source: &str) -> AppState {
    let compiled = compile_source_with(source, &highorder_core::functions::standard())
        .expect("the HTTP case should compile");

    if let Some(page) = compiled.pages.first() {
        let page = page.clone();
        let app = app_from(compiled, &page.program);
        return AppState::empty().with_pages(vec![PageApp {
            name: page.name,
            route: page.route,
            app: std::sync::Arc::new(app),
            events: Vec::new(),
            valid: page.valid,
            refresh: page.refresh,
            inputs: page.inputs,
        }]);
    }

    if let Some(service) = compiled.services.first() {
        let service = service.clone();
        let app = app_from(compiled, &service.program);
        return AppState::empty().with_services(vec![highorder_core::ServiceApp {
            method: service.method,
            path: service.path,
            auth: service.auth,
            app: std::sync::Arc::new(app),
        }]);
    }

    AppState::empty()
}

#[tokio::test]
async fn http_corpus() {
    for path in corpus("http") {
        let source = read(&path);
        let expected = header(&source);
        assert_spec(&path, &expected);

        let (method, uri) = expected
            .request
            .as_ref()
            .unwrap_or_else(|| panic!("{} has no `// request:`", name(&path)));
        let status = expected
            .status
            .unwrap_or_else(|| panic!("{} has no `// status:`", name(&path)));

        let mut request = Request::builder().method(method.as_str()).uri(uri.as_str());
        for (key, value) in &expected.headers {
            request = request.header(key.as_str(), value.as_str());
        }

        let body = if expected.input.is_empty() {
            Body::empty()
        } else {
            Body::from(expected.input.join("\n"))
        };

        let response = highorder_core::router(state_for(&source))
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap();

        assert_eq!(
            response.status(),
            StatusCode::from_u16(status).expect("a valid status"),
            "{}: status differs",
            name(&path)
        );

        let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let actual: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_else(|error| {
            panic!(
                "{}: response is not JSON ({error}): {}",
                name(&path),
                String::from_utf8_lossy(&bytes)
            )
        });
        let expected: serde_json::Value = serde_json::from_str(&expected.output.join("\n"))
            .unwrap_or_else(|error| panic!("{}: invalid JSON output: {error}", name(&path)));

        assert_eq!(actual, expected, "{}: response differs", name(&path));
    }
}
