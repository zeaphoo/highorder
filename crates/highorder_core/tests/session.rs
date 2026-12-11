//! Cross-execution `Session` snapshots (`docs/hola/session.md` §2).

use std::collections::BTreeMap;

use hola_bytecode::shared::Shared;
use hola_bytecode::value::Value;
use hola_compiler::compile_source_with;
use hola_system::{ConsoleHost, MemoryConsole};

use highorder_core::{App, AppError};

fn app() -> App {
    let source = r#"
Session {
    Shape {
        name: "wizard"
        Property { name: "step" data_type: "int" default: 1 }
    }
    Schema {
        name: "line"
        Property { name: "sku" data_type: "string" required: true }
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

    CreateObject { name: "session.line" value: { sku: "a" } into: "line" }
    ConsoleOut { text: {{ str(locals.line._id) }} }
}
"#;

    let compiled = compile_source_with(source, &highorder_core::functions::standard())
        .expect("the source should compile");
    let console = Shared::new(MemoryConsole::new());

    App::from_file(compiled, None, |context| {
        ConsoleHost::new(console).install(context);
    })
    .expect("the app should assemble")
}

#[test]
fn a_session_snapshot_survives_into_the_next_execution() {
    let app = app();
    let empty = BTreeMap::new();

    let (_, first) = app
        .execute_with_session(&empty, [])
        .expect("the first execution should run");
    let (_, second) = app
        .execute_with_session(&first, [])
        .expect("the second execution should run");

    assert_eq!(
        first.get("session.wizard").expect("wizard"),
        &Value::object({
            let mut object = hola_bytecode::value::Object::new();
            object.insert("step", Value::integer(2));
            object
        })
    );

    let rows = second.get("session.line").expect("lines");
    assert_eq!(rows.as_vec().expect("a list").len(), 2, "rows accumulate");

    let ids = rows
        .as_vec()
        .expect("a list")
        .iter()
        .filter_map(|row| {
            row.as_object()
                .and_then(|object| object.get("_id").cloned())
                .and_then(|value| value.as_signed())
        })
        .collect::<Vec<_>>();
    assert_eq!(ids, vec![0, 1], "the id counter follows stored rows");
}

#[test]
fn without_a_snapshot_each_execution_starts_from_defaults() {
    let app = app();
    let empty = BTreeMap::new();

    let (_, first) = app.execute_with_session(&empty, []).unwrap();
    let (_, second) = app.execute_with_session(&empty, []).unwrap();

    assert_eq!(
        first.get("session.wizard"),
        second.get("session.wizard"),
        "a fresh map means a fresh session"
    );
}

#[test]
fn a_unit_without_data_declarations_has_no_session_slots() {
    let compiled = compile_source_with(
        "Program { ConsoleOut { text: \"hi\" } }",
        &highorder_core::functions::standard(),
    )
    .unwrap();
    let console = Shared::new(MemoryConsole::new());
    let app = App::from_file(compiled, None, |context| {
        ConsoleHost::new(console).install(context);
    })
    .unwrap();

    assert!(app.data().is_empty());
    assert!(app
        .execute_with_session(&BTreeMap::new(), [])
        .unwrap()
        .1
        .is_empty());
}

#[allow(dead_code)]
fn _assert_error_type(_: AppError) {}
