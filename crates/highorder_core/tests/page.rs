//! Page rendering (`docs/hola/page.md` §2).

use hola_bytecode::shared::Shared;
use hola_bytecode::value::Value;
use hola_compiler::compile_source_with;
use hola_system::{ConsoleHost, MemoryConsole};

use highorder_core::App;

fn render() -> Value {
    let source = r#"
Page {
    name: "home"
    route: "/"
    locals: { title: "Hello" }
    elements: [
        Card {
            text: {{ locals.title }}
            PlainText { text: "world" }
        }
    ]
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
