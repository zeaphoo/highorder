//! `Transaction.idempotency_key` survives an execution boundary.

use std::collections::BTreeMap;

use hola_bytecode::handler::RuntimeContext;
use hola_bytecode::shared::Shared;
use hola_compiler::compile_source;
use hola_system::{ConsoleHost, MemoryConsole};

use highorder_core::App;

fn app() -> App {
    let source = r#"
Store {
    Schema {
        name: "orders"
        Property { name: "sku" data_type: "string" }
    }
}

Program {
    Transaction {
        idempotency_key: "checkout-42"
        CreateObject { name: "object.orders" value: { sku: "a" } }
    }
}
"#;
    let compiled = compile_source(source).expect("the source should compile");
    App::from_file(compiled, None, |context: &mut RuntimeContext| {
        ConsoleHost::new(Shared::new(MemoryConsole::new())).install(context);
    })
    .expect("the app should assemble")
}

#[test]
fn the_same_key_runs_the_transaction_once() {
    let app = app();
    let session = BTreeMap::new();
    let store = BTreeMap::new();

    let (_, _, store) = app.execute_with_data(&session, &store, []).unwrap();
    let (_, _, store) = app.execute_with_data(&session, &store, []).unwrap();

    let orders = store
        .get("object.orders")
        .and_then(|value| value.as_vec())
        .expect("the store table exists");
    assert_eq!(orders.len(), 1, "{orders:?}");
    assert!(store.contains_key("_ho_idempotency"), "{store:?}");
}

#[test]
fn different_keys_are_both_applied() {
    let source = r#"
Store {
    Schema {
        name: "orders"
        Property { name: "sku" data_type: "string" }
    }
}

Program {
    Transaction {
        idempotency_key: "a"
        CreateObject { name: "object.orders" value: { sku: "a" } }
    }
    Transaction {
        idempotency_key: "b"
        CreateObject { name: "object.orders" value: { sku: "b" } }
    }
}
"#;
    let compiled = compile_source(source).expect("source");
    let app = App::from_file(compiled, None, |context: &mut RuntimeContext| {
        ConsoleHost::new(Shared::new(MemoryConsole::new())).install(context);
    })
    .unwrap();

    let (_, _, store) = app
        .execute_with_data(&BTreeMap::new(), &BTreeMap::new(), [])
        .unwrap();
    let orders = store.get("object.orders").unwrap().as_vec().unwrap();
    assert_eq!(orders.len(), 2);
}
