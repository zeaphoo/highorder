//! Page rendering (`docs/hola/page.md` §2).

mod common;

use hola_bytecode::shared::Shared;
use hola_bytecode::value::{Object, Value};
use hola_compiler::compile_source_with;
use hola_system::{ConsoleHost, MemoryConsole};

use highorder_core::App;

fn render() -> Value {
    let source = r#"
Page {
    name: "home"
    route: "/"
    locals: { title: "Hello" }
    
        Card {
            text: {{ locals.title }}
            PlainText { text: "world" }
        }
    
}
"#;

    let compiled = compile_source_with(source, &highorder_core::functions::standard())
        .expect("the page should compile");
    let program = compiled.pages[0].program.clone();
    let console = Shared::new(MemoryConsole::new());
    let app = App::from_file(compiled, Some(&program), |context| {
        ConsoleHost::new(console).install(context);
    })
    .expect("the page app should assemble");

    app.execute([]).expect("the page should render")
}

fn object(value: &Value) -> hola_bytecode::value::Object {
    value.as_object().expect("an object").clone()
}

#[test]
fn a_page_renders_the_protocol_tree() {
    let tree = render();
    let tree = object(&tree);

    assert_eq!(
        tree.get("kind")
            .and_then(|value| value.as_string().map(|s| s.as_str().to_owned())),
        Some("element".to_owned())
    );
    assert_eq!(
        tree.get("type")
            .and_then(|value| value.as_string().map(|s| s.as_str().to_owned())),
        Some("Page".to_owned())
    );

    let children = tree.get("children").expect("children").clone();
    let children = children.as_vec().expect("a list");
    assert_eq!(children.len(), 1);

    let card = object(&children[0]);
    assert_eq!(
        card.get("type")
            .and_then(|value| value.as_string().map(|s| s.as_str().to_owned())),
        Some("Card".to_owned())
    );

    let props = card.get("props").expect("props").clone();
    let props = props.as_object().expect("an object");
    assert_eq!(
        props
            .get("text")
            .and_then(|value| value.as_string().map(|s| s.as_str().to_owned())),
        Some("Hello".to_owned())
    );

    let card_children = card.get("children").expect("children").clone();
    let card_children = card_children.as_vec().expect("a list");
    assert_eq!(card_children.len(), 1);
    assert_eq!(
        object(&card_children[0])
            .get("type")
            .and_then(|value| value.as_string().map(|s| s.as_str().to_owned())),
        Some("PlainText".to_owned())
    );
}

#[test]
fn elements_is_not_a_ui_property() {
    let source = r#"
Page {
    name: "old"
    route: "/old"
    elements: [ PlainText { text: "old" } ]
}
"#;
    let error = compile_source_with(source, &highorder_core::functions::standard())
        .expect_err("the old list property is gone");
    assert!(
        error.to_string().contains("has no property `elements`"),
        "{error}"
    );
}

#[test]
fn duplicate_page_routes_are_compile_errors() {
    let source = r#"
Page { name: "a" route: "/x" }
Page { name: "b" route: "/x" }
"#;
    let error = compile_source_with(source, &highorder_core::functions::standard())
        .expect_err("routes must be unique");
    assert!(
        error.to_string().contains("duplicate Page route"),
        "{error}"
    );
}
#[test]
fn foreach_expands_rows_with_it_and_it_index() {
    let source = r#"
Store {
    Schema {
        name: "todo"
        Property { name: "title" data_type: "string" }
    }
}

Page {
    name: "rows"
    route: "/rows"
    
        Foreach {
            model: Query { from: "object.todo" order_by: "_id" }
            Row {
                name: "row"
                meta: { id: {{ it._id }} index: {{ it_index }} }
                PlainText { text: {{ it.title }} }
            }
        }
    
}
"#;
    let compiled = compile_source_with(source, &highorder_core::functions::standard())
        .expect("the page should compile");
    let program = compiled.pages[0].program.clone();
    let console = Shared::new(MemoryConsole::new());
    let app = App::from_file(compiled, Some(&program), |context| {
        ConsoleHost::new(console).install(context);
    })
    .expect("the page app should assemble");

    let rows = [("a", 0), ("b", 1)]
        .into_iter()
        .map(|(title, id)| {
            let mut object = Object::new();
            object.insert("_id", Value::integer(id));
            object.insert("_version", Value::integer(1));
            object.insert("title", Value::string(title));
            Value::object(object)
        })
        .collect::<Vec<_>>();
    let mut store = std::collections::BTreeMap::new();
    store.insert("object.todo".to_owned(), Value::vec(rows));

    let (tree, _) = app.execute_with_store(&store, []).expect("render");
    let tree = object(&tree);
    let children = tree.get("children").expect("children").clone();
    let children = children.as_vec().expect("a list");
    assert_eq!(children.len(), 2, "Foreach produces sibling rows");

    let first = object(&children[0]);
    let meta = first.get("props").expect("props").clone();
    let meta = meta.as_object().expect("props");
    let meta = meta.get("meta").expect("meta").clone();
    let meta = meta.as_object().expect("meta");
    assert_eq!(meta.get("index").and_then(Value::as_signed), Some(0));
    assert_eq!(meta.get("id").and_then(Value::as_signed), Some(0));
}
#[test]
fn hooks_load_runs_before_the_tree_is_rendered() {
    let source = r#"
Store {
    Schema {
        name: "todo"
        Property { name: "title" data_type: "string" }
    }
}

Page {
    name: "hooks"
    route: "/hooks"
    hooks: {
        load: {
            handlers: [
                Query { from: "object.todo" into: "todos" }
            ]
        }
    }
    
        PlainText { text: {{ locals.todos[0].title }} }
    
}
"#;
    let compiled = compile_source_with(source, &highorder_core::functions::standard())
        .expect("the page should compile");
    let program = compiled.pages[0].program.clone();
    let console = Shared::new(MemoryConsole::new());
    let app = App::from_file(compiled, Some(&program), |context| {
        ConsoleHost::new(console).install(context);
    })
    .expect("the page app should assemble");

    let mut row = Object::new();
    row.insert("_id", Value::integer(0));
    row.insert("title", Value::string("loaded"));
    let mut store = std::collections::BTreeMap::new();
    store.insert(
        "object.todo".to_owned(),
        Value::vec(vec![Value::object(row)]),
    );

    let (tree, _) = app.execute_with_store(&store, []).expect("render");
    let tree = object(&tree);
    let children = tree.get("children").expect("children").clone();
    let first = object(&children.as_vec().expect("a list")[0]);
    let props = first.get("props").expect("props").clone();
    let props = props.as_object().expect("props");
    assert_eq!(
        props
            .get("text")
            .and_then(|value| value.as_string().map(|s| s.as_str().to_owned())),
        Some("loaded".to_owned())
    );
}

#[test]
fn datatable_data_runs_the_query_into_props_rows() {
    let source = r#"
Store {
    Schema {
        name: "todo"
        Property { name: "title" data_type: "string" }
    }
}

Page {
    name: "table"
    route: "/table"
    
        DataTable {
            name: "todos"
            data: Query { from: "object.todo" order_by: "_id" }
            TableColumn { name: "title" data: {{ it.title }} }
        }
    
}
"#;
    let compiled = compile_source_with(source, &highorder_core::functions::standard())
        .expect("the page should compile");
    let program = compiled.pages[0].program.clone();
    let console = Shared::new(MemoryConsole::new());
    let app = App::from_file(compiled, Some(&program), |context| {
        ConsoleHost::new(console).install(context);
    })
    .expect("the page app should assemble");

    let row = |id: i64, title: &str| {
        let mut object = Object::new();
        object.insert("_id", Value::integer(id));
        object.insert("title", Value::string(title));
        Value::object(object)
    };
    let mut store = std::collections::BTreeMap::new();
    store.insert(
        "object.todo".to_owned(),
        Value::vec(vec![row(0, "a"), row(1, "b")]),
    );

    let (tree, _) = app.execute_with_store(&store, []).expect("render");
    let tree = object(&tree);
    let children = tree.get("children").expect("children").clone();
    let table = object(&children.as_vec().expect("a list")[0]);
    let props = table.get("props").expect("props").clone();
    let props = props.as_object().expect("props");
    let rows = props.get("rows").expect("rows").clone();
    assert_eq!(rows.as_vec().expect("a list").len(), 2);
    assert!(props.get("data").is_none(), "the query itself is not sent");
}
#[test]
fn page_valid_and_refresh_are_compiled_metadata() {
    let source = r#"
Page {
    name: "valid"
    route: "/valid"
    valid: { page_size: ["medium", "large"] }
    refresh: { interval: 6 }
}
"#;
    let compiled = compile_source_with(source, &highorder_core::functions::standard())
        .expect("the page should compile");
    let page = &compiled.pages[0];
    assert_eq!(
        page.valid,
        vec![(
            "page_size".to_owned(),
            vec!["medium".to_owned(), "large".to_owned()]
        )]
    );
    assert_eq!(page.refresh, Some(6));
}
#[test]
fn component_use_inlines_the_component_children() {
    let source = r#"
Component {
    name: "badge"
     PlainText { text: {{ locals.title }} } 
}

Page {
    name: "component"
    route: "/component"
    locals: { title: "inline" }
     ComponentUse { name: "badge" } 
}
"#;
    let compiled = compile_source_with(source, &highorder_core::functions::standard())
        .expect("the page should compile");
    let program = compiled.pages[0].program.clone();
    let console = Shared::new(MemoryConsole::new());
    let app = App::from_file(compiled, Some(&program), |context| {
        ConsoleHost::new(console).install(context);
    })
    .expect("the page app should assemble");

    let tree = app.execute([]).expect("render");
    let tree = object(&tree);
    let children = tree.get("children").expect("children").clone();
    let first = object(&children.as_vec().expect("a list")[0]);
    assert_eq!(
        first
            .get("type")
            .and_then(|value| value.as_string().map(|s| s.as_str().to_owned())),
        Some("PlainText".to_owned())
    );
}
#[test]
fn serve_declaration_compiles_website_and_static() {
    let source = r#"
Serve {
    website: { from: "public" at: "/" fallback: true }
    static: { path: "/srv/media" at: "/media" cache: "immutable" }
    websocket: true
}

Program { }
"#;
    let compiled = compile_source_with(source, &highorder_core::functions::standard())
        .expect("the serve should compile");
    let serve = compiled.serve.expect("a Serve declaration");
    assert_eq!(serve.website.as_ref().map(|dir| dir.at.as_str()), Some("/"));
    assert_eq!(
        serve.website.as_ref().and_then(|dir| dir.from.as_deref()),
        Some("public")
    );
    assert_eq!(
        serve.static_dir.as_ref().map(|dir| dir.at.as_str()),
        Some("/media")
    );
    assert!(serve.websocket);
}
#[test]
fn every_registered_ui_object_renders_as_an_element() {
    use hola_bytecode::registry::{find, Category};

    let names = hola_bytecode::registry::names()
        .filter(|name| find(name).is_some_and(|spec| spec.category == Category::Ui))
        .collect::<Vec<_>>();
    assert!(names.len() > 20, "the UI registry should not be tiny");

    let objects = names
        .iter()
        .map(|name| format!("{name} {{ }}"))
        .collect::<Vec<_>>()
        .join("\n");
    let source = format!("Page {{ name: \"contracts\" route: \"/contracts\" \n{objects}\n }}");

    let compiled = compile_source_with(&source, &highorder_core::functions::standard())
        .expect("all UI names should compile in a Page");
    let program = compiled.pages[0].program.clone();
    let console = Shared::new(MemoryConsole::new());
    let app = App::from_file(compiled, Some(&program), |context| {
        ConsoleHost::new(console).install(context);
    })
    .expect("the page app should assemble");

    let tree = app.execute([]).expect("render");
    let tree = object(&tree);
    let children = tree.get("children").expect("children").clone();
    assert_eq!(children.as_vec().expect("a list").len(), names.len());
}

/// Render one `tests/pages` case without a Store snapshot.
fn render_source(source: &str) -> serde_json::Value {
    let compiled = compile_source_with(source, &highorder_core::functions::standard())
        .expect("the page should compile");
    let program = compiled.pages[0].program.clone();
    let console = Shared::new(MemoryConsole::new());
    let app = App::from_file(compiled, Some(&program), |context| {
        ConsoleHost::new(console).install(context);
    })
    .expect("the page app should assemble");

    let tree = app.execute([]).expect("the page should render");
    hola_http::json::to_json(&tree)
}

#[test]
fn page_golden_corpus() {
    use crate::common::{assert_spec, corpus, header, name, read};

    for path in corpus("pages") {
        let source = read(&path);
        let expected_header = header(&source);
        assert_spec(&path, &expected_header);

        let expected: serde_json::Value = serde_json::from_str(&expected_header.output.join("\n"))
            .unwrap_or_else(|error| panic!("{}: invalid JSON output: {error}", name(&path)));

        assert_eq!(
            render_source(&source),
            expected,
            "{}: rendered tree differs",
            name(&path)
        );
    }
}
