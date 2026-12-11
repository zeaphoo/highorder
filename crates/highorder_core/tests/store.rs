//! Cross-execution `Store` snapshots (`docs/hola/data-model.md` §5.3).

use std::collections::BTreeMap;

use hola_bytecode::shared::Shared;
use hola_bytecode::value::Value;
use hola_compiler::compile_source_with;
use hola_system::{ConsoleHost, MemoryConsole};

use highorder_core::App;

fn app() -> App {
    let source = r#"
Store {
    Shape {
        name: "prefs"
        Property { name: "theme" data_type: "string" default: "light" }
    }
    Schema {
        name: "todo"
        Property { name: "title" data_type: "string" required: true }
    }
}

Program {
    Update { to: "object.prefs" value: { theme: "dark" } into: "p" }
    CreateObject { name: "object.todo" value: { title: "a" } into: "a" }
    ConsoleOut { text: {{ locals.p.theme + ":" + str(locals.a._id) }} }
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
fn a_store_snapshot_survives_into_the_next_execution() {
    let app = app();
    let empty = BTreeMap::new();

    let (_, first) = app
        .execute_with_store(&empty, [])
        .expect("the first execution should run");
    let (_, second) = app
        .execute_with_store(&first, [])
        .expect("the second execution should run");

    let prefs = second.get("object.prefs").expect("prefs");
    assert_eq!(
        prefs
            .as_object()
            .and_then(|object| object.get("theme").cloned())
            .and_then(|value| value.as_string().map(|value| value.as_str().to_owned())),
        Some("dark".to_owned())
    );

    let rows = second.get("object.todo").expect("rows");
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
    assert_eq!(ids, vec![0, 1]);
}

#[test]
fn session_and_store_do_not_leak_into_each_other() {
    let app = app();
    let store = BTreeMap::new();
    let session = BTreeMap::new();

    let (_, session, store) = app
        .execute_with_data(&session, &store, [])
        .expect("the execution should run");

    assert!(session.is_empty(), "this program has no session data");
    assert_eq!(store.len(), 2);
}

#[test]
fn a_fresh_store_starts_from_defaults() {
    let app = app();
    let empty = BTreeMap::new();

    let (_, first) = app.execute_with_store(&empty, []).unwrap();
    let (_, second) = app.execute_with_store(&empty, []).unwrap();

    assert_eq!(first, second);
    let rows = first.get("object.todo").unwrap();
    assert_eq!(rows.as_vec().unwrap().len(), 1);
    assert!(Value::bool(true).is_bool());
}
