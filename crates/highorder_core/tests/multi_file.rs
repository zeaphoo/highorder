//! Multi-file compilation (`docs/hola/modules.md` §2).

use std::sync::Arc;

use hola_bytecode::shared::Shared;
use hola_compiler::compile_sources;
use hola_system::{ConsoleHost, MemoryConsole};
use hola_vm::CancelFlag;

use highorder_core::execute::{execute, ExecError, Limits};

async fn run(sources: &[(String, String)]) -> Result<String, String> {
    let compiled = compile_sources(sources, &highorder_core::functions::standard())
        .map_err(|error| error.render_sources(sources))?;

    let console = Shared::new(MemoryConsole::new());
    let app = highorder_core::App::from_file(compiled, None, |context| {
        ConsoleHost::new(console.clone()).install(context);
        hola_http::install(context);
    })
    .map_err(|error| error.to_string())?;

    match execute(Arc::new(app), CancelFlag::default(), Limits::unlimited()).await {
        Ok(_) => Ok(console
            .borrow()
            .expect("the console is not borrowed elsewhere")
            .output()
            .to_owned()),
        Err(ExecError::Vm(error)) => Err(error.to_string()),
        Err(other) => Err(other.to_string()),
    }
}

#[tokio::test]
async fn declarations_from_another_file_are_visible() {
    let output = run(&[
        (
            "lib.hola".to_owned(),
            r#"Function { name: "answer" result: 42 }"#.to_owned(),
        ),
        (
            "app.hola".to_owned(),
            r#"Program { ConsoleOut { text: {{ str(answer()) }} } }"#.to_owned(),
        ),
    ])
    .await
    .unwrap();

    assert_eq!(output, "42\n");
}

#[tokio::test]
async fn a_runtime_error_names_the_file_it_came_from() {
    let error = run(&[
        (
            "lib.hola".to_owned(),
            "Function { name: \"f\" result: 1 }".to_owned(),
        ),
        (
            "app.hola".to_owned(),
            "Program {\n    ConsoleOut { text: {{ 1 / 0 }} }\n}".to_owned(),
        ),
    ])
    .await
    .unwrap_err();

    assert!(error.contains("app.hola:2:"), "{error}");
}

#[test]
fn a_duplicate_function_is_a_compile_error() {
    let sources = vec![
        (
            "a.hola".to_owned(),
            r#"Function { name: "f" result: 1 }"#.to_owned(),
        ),
        (
            "b.hola".to_owned(),
            r#"Function { name: "f" result: 2 }"#.to_owned(),
        ),
        ("app.hola".to_owned(), "Program { }".to_owned()),
    ];

    let error = compile_sources(&sources, &highorder_core::functions::standard())
        .expect_err("the function name is duplicated");

    assert!(
        error.message.contains("duplicate Function name `f`"),
        "{}",
        error.message
    );
}

#[test]
fn a_directory_is_read_recursively_and_skips_dot_files() {
    use std::fs;

    let directory = std::env::temp_dir().join(format!(
        "highorder-input-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(directory.join("nested")).unwrap();
    fs::write(directory.join("a.hola"), "Program { }").unwrap();
    fs::write(
        directory.join("nested/b.hola"),
        "Function { name: \"f\" result: 1 }",
    )
    .unwrap();
    fs::write(directory.join(".hidden.hola"), "Program { }").unwrap();

    let inputs = highorder_core::source::load_input(&directory).unwrap();
    assert_eq!(inputs.len(), 2);
    assert!(inputs.iter().any(|(name, _)| name.ends_with("a.hola")));
    assert!(inputs.iter().any(|(name, _)| name.ends_with("b.hola")));

    fs::remove_dir_all(directory).unwrap();
}
