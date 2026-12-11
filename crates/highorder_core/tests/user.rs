//! The read-only `user` root variable (`docs/hola/session.md` §3).

use std::collections::BTreeMap;

use hola_bytecode::shared::Shared;
use hola_bytecode::value::{Object, Value};
use hola_compiler::compile_source_with;
use hola_system::{ConsoleHost, MemoryConsole};

use highorder_core::App;

fn app() -> (App, Shared<MemoryConsole>) {
    let source = r#"
Program {
    ConsoleOut {
        text: {{ str(user.anonymous) + ":" + str(user.id) + ":" + str(user.name) }}
    }
}
"#;

    let compiled = compile_source_with(source, &highorder_core::functions::standard())
        .expect("the source should compile");
    let console = Shared::new(MemoryConsole::new());
    let app = App::from_file(compiled, None, |context| {
        ConsoleHost::new(console.clone()).install(context);
    })
    .expect("the app should assemble");

    (app, console)
}

#[test]
fn the_default_user_is_anonymous() {
    let (app, console) = app();
    let empty = BTreeMap::new();

    app.execute_with_data(&empty, &empty, []).unwrap();

    assert_eq!(console.borrow().unwrap().output(), "true:null:null\n");
}

#[test]
fn a_host_can_inject_the_user_context() {
    let (app, console) = app();
    let empty = BTreeMap::new();

    let mut user = Object::new();
    user.insert("anonymous", Value::bool(false));
    user.insert("id", Value::string("u_1"));
    user.insert("name", Value::string("Ada"));
    user.insert("roles", Value::vec(vec![Value::string("admin")]));

    app.execute_with_context(&empty, &empty, Some(&Value::object(user)), [])
        .unwrap();

    assert_eq!(console.borrow().unwrap().output(), "false:u_1:Ada\n");
}
