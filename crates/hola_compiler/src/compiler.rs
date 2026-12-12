//! AST → `Unit` lowering.
//!
//! The compiler emits the new contract directly: frame-relative slots, inline
//! literals, static string/constant tables and entries keyed by hash. What the
//! old compiler emitted as `CallHost { name }` is now `Call { hash }`, and what
//! it emitted as `ObjectCreate` + `ObjectSet` is now a single `Kind::Object`
//! over a pre-interned key set.
//!
//! Every `Program` is a function taking no arguments; its `locals` object lives
//! in slot 0 for the whole program, which is what `into:` writes back into.

use hola_bytecode::const_value::ConstValue;
use hola_bytecode::inst::{Address, Inst, InstArithmeticOp, InstOp, InstValue, Kind, Output};
use hola_bytecode::unit::{Call, Unit, UnitFn};
use hola_core::{Hash, Span as CoreSpan};
use hola_parser::ast::{
    AstRoot, BinaryOperator, Expr, ExprKind, LiteralKind, LogicalOperator, NumberValue, ObjectNode,
    Properties, PropertyValue, PropertyValueKind, UnaryOperator,
};
use hola_parser::{
    expression_parser,
    tokenizer::{TokenKind, Tokenizer},
};

use crate::{
    CompileError, CompiledFile, CompiledProgram, DataContainer, DataDecl, FunctionRegistry,
    MigrationDecl, ModalDecl, PageDecl, PageEventDecl, ServeDecl, ServeDirectory, ServiceDecl,
};

/// The parser's span type: byte offsets, as the AST records them.
type ParserSpan = hola_parser::ast::Span;

/// A top-level `Function` declaration, in the form the compiler needs.
#[derive(Debug, Clone)]
struct FunctionDef {
    name: String,
    path: Vec<String>,
    keys: Vec<String>,
    defaults: Vec<PropertyValue>,
    result: PropertyValue,
    on_error: Option<PropertyValue>,
    file: u32,
    span: ParserSpan,
}

/// A top-level `Action` declaration.
#[derive(Debug, Clone)]
struct ActionDef {
    name: String,
    keys: Vec<String>,
    defaults: Vec<PropertyValue>,
    children: Vec<ObjectNode>,
    on_error: Option<PropertyValue>,
    file: u32,
    span: ParserSpan,
}

fn validate_property(value: &ConstValue) -> Option<PropertyValue> {
    let literal = match value {
        ConstValue::Bool(value) => LiteralKind::Bool(*value),
        ConstValue::String(value) => LiteralKind::String(value.clone()),
        ConstValue::Signed(value) => LiteralKind::Number(NumberValue::Int(*value)),
        ConstValue::Unsigned(value) => LiteralKind::Number(NumberValue::BigInt(value.to_string())),
        ConstValue::Float(value) => LiteralKind::Number(NumberValue::Float(*value)),
        ConstValue::BigInt(value) => LiteralKind::Number(NumberValue::BigInt(value.clone())),
        ConstValue::Decimal(value) => LiteralKind::Number(NumberValue::Decimal(value.clone())),
        ConstValue::Null => return None,
        _ => return None,
    };

    Some(PropertyValue::new(
        PropertyValueKind::Literal(literal),
        ParserSpan::empty(),
    ))
}

fn push_rule(rules: &mut Vec<(String, Vec<ValidateRule>)>, field: &str, rule: ValidateRule) {
    if let Some((_, existing)) = rules.iter_mut().find(|(name, _)| name == field) {
        existing.push(rule);
    } else {
        rules.push((field.to_owned(), vec![rule]));
    }
}

/// One `Memory` declaration: a global slot and its initial value.
#[derive(Debug, Clone)]
struct MemoryDef {
    name: String,
    initial: ConstValue,
    fields: Vec<FieldDef>,
    unique_keys: Vec<Vec<String>>,
    is_schema: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct FieldDef {
    name: String,
    data_type: Option<String>,
    required: bool,
    default: Option<ConstValue>,
    values: Option<Vec<String>>,
    unique: bool,
    min_length: Option<ConstValue>,
    max_length: Option<ConstValue>,
    min: Option<ConstValue>,
    max: Option<ConstValue>,
    pattern: Option<String>,
    format: Option<String>,
    validate: Option<String>,
}

#[derive(Debug, Clone)]
enum ValidateRule {
    Required,
    MinLength(PropertyValue),
    MaxLength(PropertyValue),
    Min(PropertyValue),
    Max(PropertyValue),
    Equals(String),
    RequiredIf(Expr),
    Format(String, String),
    Pattern(String),
    Function(String),
}

/// The keys a command hands to its handler. `when` and `on_error` are
/// language-level and are stripped (`docs/hola/flow.md` §2.2); `into` stays in
/// the argument object because a handler such as `ConsoleInput` reads it, and
/// is also lowered to the `IndexSet` the language defines.
const COMMAND_RESERVED_KEYS: &[&str] = &["when", "on_error"];

/// The slot holding the `locals` object for the whole program.
const LOCALS_SLOT: usize = 0;

/// Compile all top-level `Program` objects, without checking call sites.
pub fn compile(root: &AstRoot) -> Result<CompiledFile, CompileError> {
    compile_with(root, &FunctionRegistry::unchecked())
}

/// Compile all top-level `Program` objects, checking every call site.
///
/// The source name is what a runtime error prints; a caller which parsed text
/// should use [`compile_with_source`] so it can also supply line starts.
pub fn compile_with(
    root: &AstRoot,
    registry: &FunctionRegistry,
) -> Result<CompiledFile, CompileError> {
    compile_with_source(root, registry, "<ast>", Vec::new())
}

/// Collect the single `Serve` declaration (`service.md` §2).
fn collect_serve(root: &AstRoot) -> Result<Option<ServeDecl>, CompileError> {
    let mut serves = root.objects.iter().filter(|object| object.name == "Serve");
    let Some(serve) = serves.next() else {
        return Ok(None);
    };
    if serves.next().is_some() {
        return Err(
            CompileError::new("an application may declare at most one Serve")
                .at(serve.name_span_or_whole(), serve.span)
                .with_file(serve.file),
        );
    }

    fn directory(value: &PropertyValue, file: u32) -> Result<ServeDirectory, CompileError> {
        let PropertyValueKind::Object(object) = &value.kind else {
            return Err(CompileError::new("Serve directory must be an object")
                .at(value.span, value.span)
                .with_file(file));
        };
        let at = object
            .properties
            .get("at")
            .and_then(|value| match &value.kind {
                PropertyValueKind::Literal(LiteralKind::String(at)) => Some(at.clone()),
                _ => None,
            })
            .ok_or_else(|| {
                CompileError::new("Serve directory needs a string `at`")
                    .at(object.name_span_or_whole(), object.span)
                    .with_file(file)
            })?;
        let from = object
            .properties
            .get("from")
            .and_then(|value| match &value.kind {
                PropertyValueKind::Literal(LiteralKind::String(from)) => Some(from.clone()),
                _ => None,
            });
        let path = object
            .properties
            .get("path")
            .and_then(|value| match &value.kind {
                PropertyValueKind::Literal(LiteralKind::String(path)) => Some(path.clone()),
                _ => None,
            });
        if from.is_some() == path.is_some() {
            return Err(
                CompileError::new("Serve directory needs exactly one of `from` or `path`")
                    .at(object.name_span_or_whole(), object.span)
                    .with_file(file),
            );
        }
        if at.starts_with("/_ho/") || at.starts_with("/.well-known/") {
            return Err(CompileError::new(format!(
                "Serve directory `at` uses a reserved prefix: `{at}`"
            ))
            .at(object.name_span_or_whole(), object.span)
            .with_file(file));
        }
        let fallback = object
            .properties
            .get("fallback")
            .and_then(|value| match &value.kind {
                PropertyValueKind::Literal(LiteralKind::Bool(fallback)) => Some(*fallback),
                _ => None,
            })
            .unwrap_or(true);
        let cache = object
            .properties
            .get("cache")
            .and_then(|value| match &value.kind {
                PropertyValueKind::Literal(LiteralKind::String(cache)) => Some(cache.clone()),
                _ => None,
            });

        Ok(ServeDirectory {
            at,
            from,
            path,
            fallback,
            cache,
        })
    }

    let website = serve
        .properties
        .get("website")
        .map(|value| directory(value, serve.file))
        .transpose()?;
    let static_dir = serve
        .properties
        .get("static")
        .map(|value| directory(value, serve.file))
        .transpose()?;
    let websocket = serve
        .properties
        .get("websocket")
        .and_then(|value| match &value.kind {
            PropertyValueKind::Literal(LiteralKind::Bool(value)) => Some(*value),
            _ => None,
        })
        .unwrap_or(false);

    Ok(Some(ServeDecl {
        website,
        static_dir,
        websocket,
    }))
}

/// Collect `Service` declarations into synthetic endpoint Programs.
fn collect_services(root: &AstRoot) -> Result<(Vec<ObjectNode>, Vec<ServiceDecl>), CompileError> {
    let mut programs = Vec::new();
    let mut declarations = Vec::new();
    let mut paths = std::collections::HashSet::new();

    for (index, service) in root
        .objects
        .iter()
        .filter(|object| object.name == "Service")
        .enumerate()
    {
        let method = service
            .properties
            .get("method")
            .and_then(|value| match &value.kind {
                PropertyValueKind::Literal(LiteralKind::String(method)) => Some(method.clone()),
                _ => None,
            })
            .ok_or_else(|| {
                CompileError::new("Service.method must be a string literal")
                    .at(service.name_span_or_whole(), service.span)
                    .with_file(service.file)
            })?;
        let path = service
            .properties
            .get("path")
            .and_then(|value| match &value.kind {
                PropertyValueKind::Literal(LiteralKind::String(path)) => Some(path.clone()),
                _ => None,
            })
            .ok_or_else(|| {
                CompileError::new("Service.path must be a string literal")
                    .at(service.name_span_or_whole(), service.span)
                    .with_file(service.file)
            })?;

        let method = method.to_ascii_uppercase();
        if !matches!(method.as_str(), "GET" | "POST" | "PUT" | "PATCH" | "DELETE") {
            return Err(CompileError::new(format!(
                "Service.method must be GET/POST/PUT/PATCH/DELETE, found `{method}`"
            ))
            .at(service.name_span_or_whole(), service.span)
            .with_file(service.file));
        }
        if !paths.insert((method.clone(), path.clone())) {
            return Err(
                CompileError::new(format!("duplicate Service endpoint `{method} {path}`"))
                    .at(service.name_span_or_whole(), service.span)
                    .with_file(service.file),
            );
        }
        if !path.starts_with('/') {
            return Err(CompileError::new("Service.path must start with `/`")
                .at(service.name_span_or_whole(), service.span)
                .with_file(service.file));
        }
        if path.starts_with("/_ho/") || path.starts_with("/.well-known/") {
            return Err(CompileError::new(format!(
                "Service.path `{path}` uses a reserved URL prefix"
            ))
            .at(service.name_span_or_whole(), service.span)
            .with_file(service.file));
        }

        let auth = service
            .properties
            .get("auth")
            .and_then(|value| match &value.kind {
                PropertyValueKind::Literal(LiteralKind::String(auth)) => Some(auth.clone()),
                _ => None,
            })
            .unwrap_or_else(|| "session".to_owned());
        if !matches!(auth.as_str(), "session" | "required") {
            return Err(CompileError::new(format!(
                "Service.auth must be `session` or `required`, found `{auth}`"
            ))
            .at(service.name_span_or_whole(), service.span)
            .with_file(service.file));
        }

        let result = service.properties.get("result");
        let Some(result) = result else {
            return Err(CompileError::new("Service.result is required")
                .at(service.name_span_or_whole(), service.span)
                .with_file(service.file));
        };

        let span = service.span;
        let empty = ParserSpan::empty();
        let program_name = format!("__service__{index}");

        let mut properties = Properties::new();
        properties.insert_at(
            "name",
            empty,
            PropertyValue::new(
                PropertyValueKind::Literal(LiteralKind::String(program_name.clone())),
                span,
            ),
        );
        properties.insert_at(
            "locals",
            empty,
            PropertyValue::new(
                PropertyValueKind::Expression(Expr::new(
                    ExprKind::Variable("event".to_owned()),
                    span,
                )),
                span,
            ),
        );
        properties.insert_at("result", empty, result.clone());

        programs.push(ObjectNode {
            file: service.file,
            name: "Program".to_owned(),
            name_span: Some(empty),
            span,
            properties,
            children: service.children.clone(),
        });
        declarations.push(ServiceDecl {
            method,
            path,
            auth,
            program: program_name,
        });
    }

    Ok((programs, declarations))
}

/// Collect `Modal` declarations into synthetic render Programs.
fn collect_modals(root: &AstRoot) -> Result<(Vec<ObjectNode>, Vec<ModalDecl>), CompileError> {
    let mut programs = Vec::new();
    let mut declarations = Vec::new();
    let mut names = std::collections::HashSet::new();

    for modal in root.objects.iter().filter(|object| object.name == "Modal") {
        let name = match modal.properties.get("name") {
            Some(PropertyValue {
                kind: PropertyValueKind::Literal(LiteralKind::String(name)),
                ..
            }) => name.clone(),
            _ => {
                return Err(CompileError::new("Modal.name must be a string literal")
                    .at(modal.name_span_or_whole(), modal.span)
                    .with_file(modal.file))
            }
        };
        if !names.insert(name.clone()) {
            return Err(CompileError::new(format!("duplicate Modal name `{name}`"))
                .at(modal.name_span_or_whole(), modal.span)
                .with_file(modal.file));
        }

        let span = modal.span;
        let empty = ParserSpan::empty();
        let program_name = format!("__modal__{name}");

        let mut properties = Properties::new();
        properties.insert_at(
            "name",
            empty,
            PropertyValue::new(
                PropertyValueKind::Literal(LiteralKind::String(program_name.clone())),
                span,
            ),
        );
        if let Some(locals) = modal.properties.get("locals") {
            properties.insert_at("locals", empty, locals.clone());
        }
        properties.insert_at(
            "render",
            empty,
            PropertyValue::new(PropertyValueKind::Object(modal.clone()), span),
        );
        properties.insert_at(
            "render_type",
            empty,
            PropertyValue::new(
                PropertyValueKind::Literal(LiteralKind::String("Modal".to_owned())),
                span,
            ),
        );

        programs.push(ObjectNode {
            file: modal.file,
            name: "Program".to_owned(),
            name_span: Some(empty),
            span,
            properties,
            children: page_load_commands(modal)?,
        });
        declarations.push(ModalDecl {
            name,
            program: program_name,
        });
    }

    Ok((programs, declarations))
}

/// Names of elements which can contribute values to an event.
fn page_input_names(page: &ObjectNode) -> Vec<String> {
    fn visit(object: &ObjectNode, names: &mut Vec<String>) {
        if let Some(name) = object
            .properties
            .get("name")
            .and_then(|value| match &value.kind {
                PropertyValueKind::Literal(LiteralKind::String(name)) => Some(name.clone()),
                _ => None,
            })
        {
            if !names.contains(&name) {
                names.push(name);
            }
        }

        for child in &object.children {
            visit(child, names);
        }
    }

    let mut names = Vec::new();
    visit(page, &mut names);
    names.remove(0); // the Page's own name is not an input
    names
}

/// Lower every `events: { click: Cmd }` handler into a synthetic Program.
fn page_event_programs(
    page: &ObjectNode,
    page_name: &str,
    counter: &mut usize,
) -> Result<(Vec<ObjectNode>, Vec<PageEventDecl>), CompileError> {
    let mut programs = Vec::new();
    let mut events = Vec::new();
    let mut seen = std::collections::HashSet::new();

    fn visit(
        object: &ObjectNode,
        page_name: &str,
        counter: &mut usize,
        seen: &mut std::collections::HashSet<(String, String)>,
        programs: &mut Vec<ObjectNode>,
        events: &mut Vec<PageEventDecl>,
    ) -> Result<(), CompileError> {
        if let Some(handlers) = object.properties.get("events") {
            let PropertyValueKind::Object(handlers) = &handlers.kind else {
                return Err(CompileError::new("events must be an object")
                    .at(handlers.span, handlers.span)
                    .with_file(object.file));
            };

            let owner = object
                .properties
                .get("name")
                .and_then(|value| match &value.kind {
                    PropertyValueKind::Literal(LiteralKind::String(name)) => Some(name.clone()),
                    _ => None,
                })
                .or_else(|| (object.name == "Page").then(|| page_name.to_owned()))
                .ok_or_else(|| {
                    CompileError::new("an object with events must have a `name`")
                        .at(object.name_span_or_whole(), object.span)
                        .with_file(object.file)
                })?;

            for handler in &handlers.properties {
                let commands = match &handler.value.kind {
                    PropertyValueKind::Object(command) => vec![command.clone()],
                    PropertyValueKind::List(items) => {
                        let mut commands = Vec::new();
                        for item in items {
                            let PropertyValueKind::Object(command) = &item.kind else {
                                return Err(CompileError::new("event handlers must be commands")
                                    .at(item.span, item.span)
                                    .with_file(object.file));
                            };
                            commands.push(command.clone());
                        }
                        commands
                    }
                    _ => {
                        return Err(CompileError::new("event handlers must be commands")
                            .at(handler.value.span, handler.value.span)
                            .with_file(object.file))
                    }
                };

                if !seen.insert((owner.clone(), handler.key.clone())) {
                    return Err(CompileError::new(format!(
                        "duplicate event handler `{}` on `{owner}`",
                        handler.key
                    ))
                    .at(handler.key_span, handler.span)
                    .with_file(object.file));
                }

                *counter += 1;
                let program_name = format!("__page_event__{page_name}__{}", *counter);
                let span = handler.span;
                let empty = ParserSpan::empty();

                let mut properties = Properties::new();
                properties.insert_at(
                    "name",
                    empty,
                    PropertyValue::new(
                        PropertyValueKind::Literal(LiteralKind::String(program_name.clone())),
                        span,
                    ),
                );
                properties.insert_at(
                    "locals",
                    empty,
                    PropertyValue::new(
                        PropertyValueKind::Expression(Expr::new(
                            ExprKind::Variable("event".to_owned()),
                            span,
                        )),
                        span,
                    ),
                );
                properties.insert_at(
                    "result",
                    empty,
                    PropertyValue::new(
                        PropertyValueKind::Expression(Expr::new(
                            ExprKind::Variable("effects".to_owned()),
                            span,
                        )),
                        span,
                    ),
                );

                programs.push(ObjectNode {
                    file: object.file,
                    name: "Program".to_owned(),
                    name_span: Some(empty),
                    span,
                    properties,
                    children: commands,
                });
                events.push(PageEventDecl {
                    name: owner.clone(),
                    event: handler.key.clone(),
                    program: program_name,
                });
            }
        }

        for child in &object.children {
            visit(child, page_name, counter, seen, programs, events)?;
        }

        Ok(())
    }

    visit(
        page,
        page_name,
        counter,
        &mut seen,
        &mut programs,
        &mut events,
    )?;
    Ok((programs, events))
}

/// The `hooks.load.handlers` commands, which run before a Page renders.
fn page_load_commands(page: &ObjectNode) -> Result<Vec<ObjectNode>, CompileError> {
    let Some(hooks) = page.properties.get("hooks") else {
        return Ok(Vec::new());
    };

    let load = match &hooks.kind {
        PropertyValueKind::Object(hooks) => hooks.properties.get("load"),
        PropertyValueKind::List(items) => items.iter().find_map(|item| {
            let PropertyValueKind::Object(hook) = &item.kind else {
                return None;
            };
            let is_load = hook
                .properties
                .get("name")
                .and_then(|value| match &value.kind {
                    PropertyValueKind::Literal(LiteralKind::String(name)) => {
                        Some(name.as_str() == "load")
                    }
                    _ => None,
                })
                .unwrap_or(false);
            is_load.then(|| hook.properties.get("handlers")).flatten()
        }),
        _ => None,
    };

    let Some(load) = load else {
        return Ok(Vec::new());
    };
    let PropertyValueKind::Object(load) = &load.kind else {
        return Err(CompileError::new("Page.hooks.load must be an object")
            .at(load.span, load.span)
            .with_file(page.file));
    };
    let Some(handlers) = load.properties.get("handlers") else {
        return Ok(Vec::new());
    };

    let mut commands = Vec::new();
    match &handlers.kind {
        PropertyValueKind::Object(command) => commands.push(command.clone()),
        PropertyValueKind::List(items) => {
            for item in items {
                let PropertyValueKind::Object(command) = &item.kind else {
                    return Err(CompileError::new("Page hooks handlers must be commands")
                        .at(item.span, item.span)
                        .with_file(page.file));
                };
                commands.push(command.clone());
            }
        }
        _ => {
            return Err(
                CompileError::new("Page hooks handlers must be a command or list")
                    .at(handlers.span, handlers.span)
                    .with_file(page.file),
            )
        }
    }

    Ok(commands)
}

/// Collect `Page` declarations into synthetic render Programs.
fn collect_pages(root: &AstRoot) -> Result<(Vec<ObjectNode>, Vec<PageDecl>), CompileError> {
    let mut programs = Vec::new();
    let mut declarations = Vec::new();
    let mut names = std::collections::HashSet::new();
    let mut routes = std::collections::HashSet::new();

    for page in root.objects.iter().filter(|object| object.name == "Page") {
        let name = match page.properties.get("name") {
            Some(PropertyValue {
                kind: PropertyValueKind::Literal(LiteralKind::String(name)),
                ..
            }) => name.clone(),
            _ => {
                return Err(CompileError::new("Page.name must be a string literal")
                    .at(page.name_span_or_whole(), page.span)
                    .with_file(page.file))
            }
        };
        let route = match page.properties.get("route") {
            Some(PropertyValue {
                kind: PropertyValueKind::Literal(LiteralKind::String(route)),
                ..
            }) => route.clone(),
            _ => {
                return Err(CompileError::new("Page.route must be a string literal")
                    .at(page.name_span_or_whole(), page.span)
                    .with_file(page.file))
            }
        };

        if !names.insert(name.clone()) {
            return Err(CompileError::new(format!("duplicate Page name `{name}`"))
                .at(page.name_span_or_whole(), page.span)
                .with_file(page.file));
        }
        if !routes.insert(route.clone()) {
            return Err(CompileError::new(format!("duplicate Page route `{route}`"))
                .at(page.name_span_or_whole(), page.span)
                .with_file(page.file));
        }
        if route.starts_with("/_ho/") || route.starts_with("/.well-known/") {
            return Err(CompileError::new(format!(
                "Page.route `{route}` uses a reserved URL prefix"
            ))
            .at(page.name_span_or_whole(), page.span)
            .with_file(page.file));
        }

        let span = page.span;
        let empty = ParserSpan::empty();
        let program_name = format!("__page__{name}");

        let mut properties = Properties::new();
        properties.insert_at(
            "name",
            empty,
            PropertyValue::new(
                PropertyValueKind::Literal(LiteralKind::String(program_name.clone())),
                span,
            ),
        );
        if let Some(locals) = page.properties.get("locals") {
            properties.insert_at("locals", empty, locals.clone());
        }
        properties.insert_at(
            "render",
            empty,
            PropertyValue::new(PropertyValueKind::Object(page.clone()), span),
        );

        let (event_programs, events) = page_event_programs(page, &name, &mut programs.len())?;

        let mut valid = Vec::new();
        if let Some(value) = page.properties.get("valid") {
            let PropertyValueKind::Object(valid_object) = &value.kind else {
                return Err(CompileError::new("Page.valid must be an object")
                    .at(value.span, value.span)
                    .with_file(page.file));
            };
            for entry in &valid_object.properties {
                let PropertyValueKind::List(items) = &entry.value.kind else {
                    return Err(CompileError::new("Page.valid entries must be lists")
                        .at(entry.value.span, entry.value.span)
                        .with_file(page.file));
                };
                let mut values = Vec::new();
                for item in items {
                    let PropertyValueKind::Literal(LiteralKind::String(value)) = &item.kind else {
                        return Err(CompileError::new("Page.valid entries must be strings")
                            .at(item.span, item.span)
                            .with_file(page.file));
                    };
                    values.push(value.clone());
                }
                valid.push((entry.key.clone(), values));
            }
        }

        let refresh = match page.properties.get("refresh") {
            None => None,
            Some(value) => {
                let PropertyValueKind::Object(refresh) = &value.kind else {
                    return Err(CompileError::new("Page.refresh must be an object")
                        .at(value.span, value.span)
                        .with_file(page.file));
                };
                refresh
                    .properties
                    .get("interval")
                    .and_then(|interval| match &interval.kind {
                        PropertyValueKind::Literal(LiteralKind::Number(NumberValue::Int(
                            value,
                        ))) => Some(*value),
                        _ => None,
                    })
            }
        };

        programs.push(ObjectNode {
            file: page.file,
            name: "Program".to_owned(),
            name_span: Some(empty),
            span,
            properties,
            children: page_load_commands(page)?,
        });
        programs.extend(event_programs);
        declarations.push(PageDecl {
            name,
            route,
            program: program_name,
            events,
            valid,
            refresh,
            inputs: page_input_names(page),
        });
    }

    Ok((programs, declarations))
}

/// Collect `Migration` declarations and lower each one to a synthetic Program
/// that processes exactly one batch (`pending`, then the body for each row).
///
/// The host loops over batches; the language does not need a `while`.
fn collect_migrations(
    root: &AstRoot,
) -> Result<(Vec<ObjectNode>, Vec<MigrationDecl>), CompileError> {
    let mut programs = Vec::new();
    let mut declarations = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for migration in root
        .objects
        .iter()
        .filter(|object| object.name == "Migration")
    {
        let name = migration
            .properties
            .get("name")
            .and_then(|value| match &value.kind {
                PropertyValueKind::Literal(LiteralKind::String(name)) => Some(name.clone()),
                _ => None,
            })
            .ok_or_else(|| {
                CompileError::new("Migration.name must be a string literal")
                    .at(migration.name_span_or_whole(), migration.span)
                    .with_file(migration.file)
            })?;

        if !seen.insert(name.clone()) {
            return Err(
                CompileError::new(format!("duplicate Migration name `{name}`"))
                    .at(migration.name_span_or_whole(), migration.span)
                    .with_file(migration.file),
            );
        }

        let pause_ms = migration
            .properties
            .get("pause_ms")
            .map(|value| match &value.kind {
                PropertyValueKind::Literal(LiteralKind::Number(NumberValue::Int(ms)))
                    if *ms >= 0 =>
                {
                    Ok(*ms as u64)
                }
                _ => Err(
                    CompileError::new("Migration.pause_ms must be a non-negative int")
                        .at(value.span, value.span)
                        .with_file(migration.file),
                ),
            })
            .transpose()?
            .unwrap_or(0);

        let Some(pending) = migration.properties.get("pending") else {
            return Err(CompileError::new("Migration.pending is required")
                .at(migration.name_span_or_whole(), migration.span)
                .with_file(migration.file));
        };
        let PropertyValueKind::Object(pending) = &pending.kind else {
            return Err(
                CompileError::new("Migration.pending must be a Query object")
                    .at(pending.span, pending.span)
                    .with_file(migration.file),
            );
        };
        if pending.name != "Query" {
            return Err(
                CompileError::new("Migration.pending must be a Query object")
                    .at(pending.name_span_or_whole(), pending.span)
                    .with_file(migration.file),
            );
        }
        if pending.properties.get("into").is_some() {
            return Err(CompileError::new("Migration.pending cannot have `into`")
                .at(pending.name_span_or_whole(), pending.span)
                .with_file(migration.file));
        }
        if migration.children.is_empty() {
            return Err(
                CompileError::new("Migration needs at least one body command")
                    .at(migration.name_span_or_whole(), migration.span)
                    .with_file(migration.file),
            );
        }

        let table = pending
            .properties
            .get("from")
            .and_then(|value| match &value.kind {
                PropertyValueKind::Literal(LiteralKind::String(table)) => Some(table.clone()),
                _ => None,
            })
            .ok_or_else(|| {
                CompileError::new("Migration.pending.from must be a string literal")
                    .at(pending.name_span_or_whole(), pending.span)
                    .with_file(migration.file)
            })?;

        let span = migration.span;
        let empty = ParserSpan::empty();

        let mut query = pending.clone();
        query.properties.insert_at(
            "into",
            empty,
            PropertyValue::new(
                PropertyValueKind::Literal(LiteralKind::String("__migration_rows".to_owned())),
                span,
            ),
        );
        if query.properties.get("limit").is_none() {
            query.properties.insert_at(
                "limit",
                empty,
                PropertyValue::new(
                    PropertyValueKind::Literal(LiteralKind::Number(NumberValue::Int(500))),
                    span,
                ),
            );
        }

        let over = Expr::new(
            ExprKind::Get(
                Box::new(Expr::new(ExprKind::Variable("locals".to_owned()), span)),
                "__migration_rows".to_owned(),
            ),
            span,
        );

        let mut each = ObjectNode {
            file: migration.file,
            name: "Each".to_owned(),
            name_span: Some(empty),
            span,
            properties: Properties::new(),
            children: migration.children.clone(),
        };
        each.properties.insert_at(
            "over",
            empty,
            PropertyValue::new(PropertyValueKind::Expression(over), span),
        );
        if let Some(on_error) = migration.properties.get("on_error") {
            each.properties
                .insert_at("on_error", empty, on_error.clone());
        }

        let mut local = ObjectNode {
            file: migration.file,
            name: "LocalValue".to_owned(),
            name_span: Some(empty),
            span,
            properties: Properties::new(),
            children: Vec::new(),
        };
        local.properties.insert_at(
            "field",
            empty,
            PropertyValue::new(
                PropertyValueKind::Literal(LiteralKind::String("__migration_rows".to_owned())),
                span,
            ),
        );

        let program_name = format!("__migration__{name}");

        let mut properties = Properties::new();
        properties.insert_at(
            "name",
            empty,
            PropertyValue::new(
                PropertyValueKind::Literal(LiteralKind::String(program_name.clone())),
                span,
            ),
        );

        let result = Expr::new(
            ExprKind::Get(
                Box::new(Expr::new(ExprKind::Variable("locals".to_owned()), span)),
                "__migration_rows".to_owned(),
            ),
            span,
        );
        properties.insert_at(
            "result",
            empty,
            PropertyValue::new(PropertyValueKind::Expression(result), span),
        );

        programs.push(ObjectNode {
            file: migration.file,
            name: "Program".to_owned(),
            name_span: Some(empty),
            span,
            properties,
            children: vec![query, each, local],
        });

        declarations.push(MigrationDecl {
            name,
            pause_ms,
            program: program_name,
            table,
        });
    }

    declarations.sort_by(|a, b| a.name.cmp(&b.name));
    Ok((programs, declarations))
}

/// Compile an AST together with the source it came from.
///
/// `line_starts` is the byte offset of every line start, produced by
/// [`line_starts`]. It is what turns an instruction span into `line:column`
/// when a program fails at runtime.
pub fn compile_with_source(
    root: &AstRoot,
    registry: &FunctionRegistry,
    source_name: &str,
    line_starts: Vec<usize>,
) -> Result<CompiledFile, CompileError> {
    compile_with_sources(root, registry, vec![(source_name.to_owned(), line_starts)])
}

/// Compile an AST whose objects may come from several files.
///
/// `sources` is indexed by [`hola_parser::ast::ObjectNode::file`]; each
/// program's unit receives the whole table, so a runtime error names the file
/// its instruction came from.
pub fn compile_with_sources(
    root: &AstRoot,
    registry: &FunctionRegistry,
    sources: Vec<(String, Vec<usize>)>,
) -> Result<CompiledFile, CompileError> {
    // The editor runs the same pass before it draws a squiggle. Keeping the
    // check here means native and wasm reject the same trees, including
    // unknown command names and typos in closed property lists.
    if let Some(error) = crate::semantic::check(root, registry).into_iter().next() {
        return Err(error);
    }

    let user_programs: Vec<&ObjectNode> = root
        .objects
        .iter()
        .filter(|object| object.name == "Program")
        .collect();
    let (migration_programs, migrations) = collect_migrations(root)?;
    let (page_programs, pages) = collect_pages(root)?;
    let (modal_programs, modals) = collect_modals(root)?;
    let (service_programs, services) = collect_services(root)?;
    let serve = collect_serve(root)?;

    if user_programs.is_empty()
        && migration_programs.is_empty()
        && page_programs.is_empty()
        && modal_programs.is_empty()
        && service_programs.is_empty()
    {
        return Err(CompileError::new(
            "no Program entry found; serve the application instead",
        ));
    }

    let mut warnings = Vec::new();

    if user_programs.len() == 1 {
        if program_name(user_programs[0])?.is_none() {
            warnings.push(
                "Program has no name; it can be run directly but cannot be selected with --program"
                    .to_owned(),
            );
        }
    } else if !user_programs.is_empty() {
        let mut seen = std::collections::HashSet::with_capacity(user_programs.len());

        for (index, program) in user_programs.iter().enumerate() {
            let Some(name) = program_name(program)? else {
                return Err(CompileError::new(format!(
                    "multiple Programs require names; Program #{} has no name",
                    index + 1
                )));
            };

            if !seen.insert(name) {
                return Err(CompileError::new(format!(
                    "duplicate Program name `{name}`"
                )));
            }
        }
    }

    let programs: Vec<&ObjectNode> = user_programs
        .iter()
        .copied()
        .chain(migration_programs.iter())
        .chain(page_programs.iter())
        .chain(modal_programs.iter())
        .chain(service_programs.iter())
        .collect();

    let (functions, actions) = collect_callables(root, &sources)?;
    let memory = collect_memory(root)?;
    for def in &memory {
        for field in &def.fields {
            if let Some(name) = &field.validate {
                if !functions.iter().any(|function| function.name == *name) {
                    return Err(CompileError::new(format!(
                        "Property.validate names unknown Function `{name}`"
                    )));
                }
            }
        }
    }
    let components = collect_components(root)?;
    let mut compiled = Vec::with_capacity(programs.len());

    for program in programs {
        let name = program_name(program)?.map(ToOwned::to_owned);
        let unit = Compiler::new(
            name.as_deref(),
            registry,
            sources.clone(),
            functions.clone(),
            actions.clone(),
            memory.clone(),
            components.clone(),
        )
        .compile_program(program)?;

        let data = memory
            .iter()
            .filter_map(|def| {
                let hash = Hash::type_hash([def.name.as_str()]);
                let slot = unit.global_slot(&hash)?;
                let container = if def.name.starts_with("session.") {
                    DataContainer::Session
                } else if def.name.starts_with("object.") {
                    DataContainer::Store
                } else {
                    DataContainer::Memory
                };
                Some(DataDecl {
                    address: def.name.clone(),
                    container,
                    slot,
                })
            })
            .collect();

        compiled.push(CompiledProgram { name, unit, data });
    }

    Ok(CompiledFile {
        programs: compiled,
        pages,
        modals,
        services,
        serve,
        migrations,
        warnings,
    })
}

/// The byte offset of the first character of every line.
///
/// Kept here rather than in `hola_bytecode`: the bytecode crate is a contract
/// and should not depend on the parser's source handling, but it does need the
/// offsets as plain data.
pub fn line_starts(source: &str) -> Vec<usize> {
    let mut starts = vec![0];

    for (offset, byte) in source.bytes().enumerate() {
        if byte == b'\n' {
            starts.push(offset + 1);
        }
    }

    starts
}

/// Read the top-level `Function`/`Action` declarations.
///
/// They are compiled into every program's unit, because a unit is the app's
/// callable table (`docs/hola/modules.md` §2): a `Program` which calls a
/// `Function` and a second `Program` which calls the same one must see the
/// same body.
fn collect_components(root: &AstRoot) -> Result<Vec<(String, ObjectNode)>, CompileError> {
    let mut components = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for object in root
        .objects
        .iter()
        .filter(|object| object.name == "Component")
    {
        let name = object
            .properties
            .get("name")
            .and_then(|value| match &value.kind {
                PropertyValueKind::Literal(LiteralKind::String(name)) => Some(name.clone()),
                _ => None,
            })
            .ok_or_else(|| {
                CompileError::new("Component.name must be a string literal")
                    .at(object.name_span_or_whole(), object.span)
                    .with_file(object.file)
            })?;

        if !seen.insert(name.clone()) {
            return Err(
                CompileError::new(format!("duplicate Component name `{name}`"))
                    .at(object.name_span_or_whole(), object.span)
                    .with_file(object.file),
            );
        }

        components.push((name, object.clone()));
    }

    Ok(components)
}

fn collect_memory(root: &AstRoot) -> Result<Vec<MemoryDef>, CompileError> {
    let mut defs: Vec<MemoryDef> = Vec::new();
    let mut positions: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut homes: std::collections::HashMap<String, String> = std::collections::HashMap::new();

    for object in &root.objects {
        let prefix = match object.name.as_str() {
            "Memory" => "memory",
            "Session" => "session",
            "Store" => "object",
            _ => continue,
        };

        for child in &object.children {
            if child.name != "Shape" && child.name != "Schema" {
                continue;
            }

            let name = string_property(child, "name", &child.name)?;
            let address = format!("{prefix}.{name}");
            let is_schema = child.name == "Schema";

            if let Some(home) = homes.get(name) {
                if home != &address {
                    return Err(CompileError::new(format!(
                        "data name `{name}` is declared in both `{home}` and `{address}`; a name has exactly one container"
                    ))
                    .at(child.name_span_or_whole(), child.span)
                    .with_file(child.file));
                }
            } else {
                homes.insert(name.to_owned(), address.clone());
            }

            let fields = memory_fields(child)?;
            let unique_keys = memory_unique_keys(child, &fields)?;
            memory_indexes(child, &fields)?;

            let Some(index) = positions.get(&address).copied() else {
                positions.insert(address.clone(), defs.len());
                defs.push(MemoryDef {
                    name: address,
                    initial: memory_initial(&fields, is_schema),
                    fields,
                    unique_keys,
                    is_schema,
                });
                continue;
            };

            let def = &mut defs[index];

            if def.is_schema != is_schema {
                return Err(CompileError::new(format!(
                    "`{address}` is declared as both a Shape and a Schema"
                ))
                .at(child.name_span_or_whole(), child.span)
                .with_file(child.file));
            }

            for field in fields {
                match def
                    .fields
                    .iter()
                    .find(|existing| existing.name == field.name)
                {
                    Some(existing) if existing == &field => {}
                    Some(_) => {
                        return Err(CompileError::new(format!(
                            "field `{}` of `{address}` is declared twice with different definitions",
                            field.name
                        ))
                        .at(child.name_span_or_whole(), child.span)
                        .with_file(child.file));
                    }
                    None => def.fields.push(field),
                }
            }

            for key in unique_keys {
                if !def.unique_keys.contains(&key) {
                    def.unique_keys.push(key);
                }
            }

            def.initial = memory_initial(&def.fields, def.is_schema);
        }
    }

    Ok(defs)
}

fn memory_initial(fields: &[FieldDef], is_schema: bool) -> ConstValue {
    if is_schema {
        return ConstValue::Vec(Vec::new());
    }

    let mut object = std::collections::BTreeMap::new();
    for field in fields {
        if let Some(default) = &field.default {
            object.insert(field.name.clone(), default.clone());
        }
    }
    ConstValue::Object(object)
}

fn memory_unique_keys(
    shape: &ObjectNode,
    fields: &[FieldDef],
) -> Result<Vec<Vec<String>>, CompileError> {
    let Some(value) = shape.properties.get("unique_keys") else {
        return Ok(Vec::new());
    };

    let keys = match &value.kind {
        PropertyValueKind::Literal(LiteralKind::String(key)) => vec![vec![key.clone()]],
        PropertyValueKind::List(items) => {
            let mut strings = Vec::new();
            let mut groups = Vec::new();
            let mut nested = false;

            for item in items {
                match &item.kind {
                    PropertyValueKind::Literal(LiteralKind::String(key)) => {
                        strings.push(key.clone());
                    }
                    PropertyValueKind::List(inner) => {
                        nested = true;
                        let mut group = Vec::new();
                        for entry in inner {
                            let PropertyValueKind::Literal(LiteralKind::String(key)) = &entry.kind
                            else {
                                return Err(CompileError::new(
                                    "`unique_keys` entries must be strings",
                                )
                                .at(entry.span, entry.span)
                                .with_file(shape.file));
                            };
                            group.push(key.clone());
                        }
                        groups.push(group);
                    }
                    _ => {
                        return Err(CompileError::new("`unique_keys` entries must be strings")
                            .at(item.span, item.span)
                            .with_file(shape.file));
                    }
                }
            }

            if nested {
                if !strings.is_empty() {
                    return Err(
                        CompileError::new("`unique_keys` cannot mix strings and lists")
                            .at(value.span, value.span)
                            .with_file(shape.file),
                    );
                }
                groups
            } else {
                vec![strings]
            }
        }
        _ => {
            return Err(
                CompileError::new("`unique_keys` must be a string or a list")
                    .at(value.span, value.span)
                    .with_file(shape.file),
            );
        }
    };

    for key in keys.iter().flatten() {
        if !fields.iter().any(|field| &field.name == key) {
            return Err(
                CompileError::new(format!("`unique_keys` names undeclared field `{key}`"))
                    .at(value.span, value.span)
                    .with_file(shape.file),
            );
        }
    }

    Ok(keys)
}

/// `Schema.index` is a performance hint, but a name which is not a field is a
/// typo: silently ignoring it would make the declaration a lie.
fn memory_indexes(shape: &ObjectNode, fields: &[FieldDef]) -> Result<(), CompileError> {
    let Some(value) = shape.properties.get("index") else {
        return Ok(());
    };

    let names = match &value.kind {
        PropertyValueKind::Literal(LiteralKind::String(name)) => vec![name.clone()],
        PropertyValueKind::List(items) => items
            .iter()
            .map(|item| match &item.kind {
                PropertyValueKind::Literal(LiteralKind::String(name)) => Ok(name.clone()),
                _ => Err(CompileError::new("`index` entries must be strings")
                    .at(item.span, item.span)
                    .with_file(shape.file)),
            })
            .collect::<Result<Vec<_>, _>>()?,
        _ => {
            return Err(CompileError::new("`index` must be a string or a list")
                .at(value.span, value.span)
                .with_file(shape.file))
        }
    };

    for name in names {
        if !fields.iter().any(|field| field.name == name) {
            return Err(
                CompileError::new(format!("`index` names undeclared field `{name}`"))
                    .at(value.span, value.span)
                    .with_file(shape.file),
            );
        }
    }
    Ok(())
}

fn memory_fields(shape: &ObjectNode) -> Result<Vec<FieldDef>, CompileError> {
    let mut fields = Vec::new();

    for child in &shape.children {
        if child.name != "Property" {
            continue;
        }

        let name = string_property(child, "name", "Property")?.to_owned();

        let data_type = child
            .properties
            .get("data_type")
            .and_then(|value| match &value.kind {
                PropertyValueKind::Literal(LiteralKind::String(value)) => Some(value.clone()),
                _ => None,
            });

        let values = child
            .properties
            .get("data_type")
            .and_then(|value| match &value.kind {
                PropertyValueKind::Object(object) if object.name == "Enum" => {
                    let values = object.properties.get("values")?;

                    let PropertyValueKind::List(items) = &values.kind else {
                        return None;
                    };

                    let mut values = Vec::new();
                    for item in items {
                        let PropertyValueKind::Literal(LiteralKind::String(value)) = &item.kind
                        else {
                            return None;
                        };
                        values.push(value.clone());
                    }
                    Some(values)
                }
                _ => None,
            });

        let required = child
            .properties
            .get("required")
            .and_then(|value| match &value.kind {
                PropertyValueKind::Literal(LiteralKind::Bool(value)) => Some(*value),
                _ => None,
            })
            .unwrap_or(false);

        let default = child.properties.get("default").map(const_value);
        let unique = child
            .properties
            .get("unique")
            .and_then(|value| match &value.kind {
                PropertyValueKind::Literal(LiteralKind::Bool(value)) => Some(*value),
                _ => None,
            })
            .unwrap_or(false);

        let min_length = child.properties.get("min_length").map(const_value);
        let max_length = child.properties.get("max_length").map(const_value);
        let min = child.properties.get("min").map(const_value);
        let max = child.properties.get("max").map(const_value);

        let pattern = child
            .properties
            .get("pattern")
            .map(|value| match &value.kind {
                PropertyValueKind::Literal(LiteralKind::String(pattern)) => {
                    if let Err(error) = hola_bytecode::regex::validate(pattern) {
                        return Err(CompileError::new(format!(
                            "invalid Property.pattern ({})",
                            error.code()
                        ))
                        .at(value.span, value.span)
                        .with_file(shape.file));
                    }
                    Ok(pattern.clone())
                }
                _ => Err(
                    CompileError::new("Property.pattern must be a string literal")
                        .at(value.span, value.span)
                        .with_file(shape.file),
                ),
            })
            .transpose()?;

        let format = child
            .properties
            .get("format")
            .map(|value| match &value.kind {
                PropertyValueKind::Literal(LiteralKind::String(format)) => {
                    if hola_bytecode::regex::format_pattern(format).is_none() {
                        return Err(CompileError::new(format!(
                            "unknown Property.format `{format}`; expected email, url, uuid, ipv4, date, time or datetime"
                        ))
                        .at(value.span, value.span)
                        .with_file(shape.file));
                    }
                    Ok(format.clone())
                }
                _ => Err(CompileError::new("Property.format must be a string literal")
                    .at(value.span, value.span)
                    .with_file(shape.file)),
            })
            .transpose()?;

        let validate = child
            .properties
            .get("validate")
            .map(|value| match &value.kind {
                PropertyValueKind::Literal(LiteralKind::String(name)) => Ok(name.clone()),
                _ => Err(
                    CompileError::new("Property.validate must be a Function name")
                        .at(value.span, value.span)
                        .with_file(shape.file),
                ),
            })
            .transpose()?;

        fields.push(FieldDef {
            name,
            data_type,
            required,
            default,
            values,
            unique,
            min_length,
            max_length,
            min,
            max,
            pattern,
            format,
            validate,
        });
    }

    Ok(fields)
}

enum TemplatePart {
    Text(String),
    Path(String),
}

/// Parse a `Format` template into literal runs and `{path}` placeholders.
fn parse_template(template: &str) -> Result<Vec<TemplatePart>, String> {
    let mut parts = Vec::new();
    let mut literal = String::new();
    let mut chars = template.char_indices().peekable();

    while let Some((index, ch)) = chars.next() {
        match ch {
            '{' if chars.peek().is_some_and(|(_, next)| *next == '{') => {
                chars.next();
                literal.push('{');
            }
            '}' if chars.peek().is_some_and(|(_, next)| *next == '}') => {
                chars.next();
                literal.push('}');
            }
            '{' => {
                if !literal.is_empty() {
                    parts.push(TemplatePart::Text(std::mem::take(&mut literal)));
                }
                let mut path = String::new();
                let mut closed = false;
                for (_, next) in chars.by_ref() {
                    if next == '}' {
                        closed = true;
                        break;
                    }
                    path.push(next);
                }
                if !closed {
                    return Err(format!("placeholder at byte {index} is not closed"));
                }
                if path.trim().is_empty() {
                    return Err(format!("placeholder at byte {index} has no path"));
                }
                parts.push(TemplatePart::Path(path.trim().to_owned()));
            }
            '}' => literal.push('}'),
            other => literal.push(other),
        }
    }

    if !literal.is_empty() {
        parts.push(TemplatePart::Text(literal));
    }
    Ok(parts)
}

/// Parse a legacy string expression with the same Pratt parser `{{ }}` uses.
fn parse_legacy_expression(text: &str) -> Result<Expr, String> {
    let source = format!("{{{{ {text} }}}}");
    let tokens = Tokenizer::new(&source)
        .filter(|token| {
            !matches!(
                token.kind,
                TokenKind::LBraceLBrace | TokenKind::RBraceRBrace
            )
        })
        .collect::<Vec<_>>();

    expression_parser::parse_expression(&tokens).map_err(|error| error.to_string())
}

fn const_value(value: &PropertyValue) -> ConstValue {
    match &value.kind {
        PropertyValueKind::Literal(literal) => match literal {
            LiteralKind::String(value) | LiteralKind::Color(value) => {
                ConstValue::String(value.clone())
            }
            LiteralKind::Bool(value) => ConstValue::Bool(*value),
            LiteralKind::Null => ConstValue::Null,
            LiteralKind::Number(NumberValue::Int(value)) => ConstValue::Signed(*value),
            LiteralKind::Number(NumberValue::BigInt(value)) => ConstValue::BigInt(value.clone()),
            LiteralKind::Number(NumberValue::Decimal(value)) => ConstValue::Decimal(value.clone()),
            LiteralKind::Number(NumberValue::Float(value)) => ConstValue::Float(*value),
        },
        PropertyValueKind::List(items) => ConstValue::Vec(items.iter().map(const_value).collect()),
        PropertyValueKind::Object(object) => ConstValue::Object(
            object
                .properties
                .iter()
                .map(|property| (property.key.clone(), const_value(&property.value)))
                .collect(),
        ),
        // A default which needs the VM cannot be part of the static slot
        // initializer; it becomes null and `Load` applies the declaration's
        // default later.
        PropertyValueKind::Expression(_) => ConstValue::Null,
    }
}

fn collect_callables(
    root: &AstRoot,
    sources: &[(String, Vec<usize>)],
) -> Result<(Vec<FunctionDef>, Vec<ActionDef>), CompileError> {
    let mut functions = Vec::new();
    let mut actions = Vec::new();
    let mut function_names = std::collections::HashMap::new();
    let mut action_names = std::collections::HashMap::new();

    for object in &root.objects {
        match object.name.as_str() {
            "Function" => {
                let name = string_property(object, "name", "Function")?;
                let path = name.split('.').map(ToOwned::to_owned).collect::<Vec<_>>();

                if path.is_empty() || !path.iter().all(|segment| is_identifier(segment)) {
                    return Err(CompileError::new(format!(
                        "Function.name must be an identifier or a dotted name, found `{name}`"
                    ))
                    .at(
                        object
                            .properties
                            .get("name")
                            .map_or(object.span, |v| v.span),
                        object.span,
                    ));
                }

                if let Some((first_file, first_span)) = function_names.get(name) {
                    return Err(CompileError::new(format!(
                        "duplicate Function name `{name}` (first at {}, again at {})",
                        position(sources, *first_file, *first_span),
                        position(sources, object.file, object.name_span_or_whole()),
                    ))
                    .at(object.name_span_or_whole(), object.span)
                    .with_file(object.file));
                }

                function_names.insert(name.to_owned(), (object.file, object.name_span_or_whole()));

                if let Some(child) = object.children.first() {
                    return Err(CompileError::new(
                        "Function is an expression and cannot contain commands; use Action for effects",
                    )
                    .at(child.name_span_or_whole(), child.span));
                }

                let (keys, defaults) = local_defaults(object, "Function")?;

                let result = object.properties.get("result").cloned().ok_or_else(|| {
                    CompileError::new("Function.result is required")
                        .at(object.name_span_or_whole(), object.span)
                })?;

                let on_error = object.properties.get("on_error").cloned();

                if let Some(on_error) = &on_error {
                    if !matches!(on_error.kind, PropertyValueKind::Expression(_)) {
                        return Err(CompileError::new(
                            "Function.on_error must be a bare expression (a fallback value)",
                        )
                        .at(on_error.span, on_error.span));
                    }
                }

                functions.push(FunctionDef {
                    name: name.to_owned(),
                    path,
                    keys,
                    defaults,
                    result,
                    on_error,
                    file: object.file,
                    span: object.span,
                });
            }
            "Action" => {
                let name = string_property(object, "name", "Action")?;

                if name.is_empty() {
                    return Err(CompileError::new("Action.name must not be empty")
                        .at(object.name_span_or_whole(), object.span));
                }

                if let Some((first_file, first_span)) = action_names.get(name) {
                    return Err(CompileError::new(format!(
                        "duplicate Action name `{name}` (first at {}, again at {})",
                        position(sources, *first_file, *first_span),
                        position(sources, object.file, object.name_span_or_whole()),
                    ))
                    .at(object.name_span_or_whole(), object.span)
                    .with_file(object.file));
                }

                action_names.insert(name.to_owned(), (object.file, object.name_span_or_whole()));

                let (keys, defaults) = local_defaults(object, "Action")?;

                actions.push(ActionDef {
                    name: name.to_owned(),
                    keys,
                    defaults,
                    children: object.children.clone(),
                    on_error: object.properties.get("on_error").cloned(),
                    file: object.file,
                    span: object.span,
                });
            }
            _ => {}
        }
    }

    Ok((functions, actions))
}

fn local_defaults(
    object: &ObjectNode,
    owner: &str,
) -> Result<(Vec<String>, Vec<PropertyValue>), CompileError> {
    let Some(value) = object.properties.get("locals") else {
        return Ok((Vec::new(), Vec::new()));
    };

    let PropertyValueKind::Object(locals) = &value.kind else {
        return Err(
            CompileError::new(format!("{owner}.locals must be an object"))
                .at(value.span, value.span),
        );
    };

    let mut keys = Vec::new();
    let mut defaults = Vec::new();

    for property in locals.properties.iter() {
        keys.push(property.key.clone());
        defaults.push(property.value.clone());
    }

    Ok((keys, defaults))
}

fn extract_routines(children: &[ObjectNode]) -> Result<Vec<(String, ObjectNode)>, CompileError> {
    let mut routines = Vec::new();
    let mut names = std::collections::HashSet::new();

    for child in children {
        if child.name != "Routine" {
            continue;
        }

        let name = string_property(child, "name", "Routine")?;

        if name.is_empty() {
            return Err(CompileError::new("Routine.name must not be empty")
                .at(child.name_span_or_whole(), child.span));
        }

        if child.properties.get("locals").is_some() {
            return Err(CompileError::new(
                "Routine has no locals of its own; it reads and writes the caller's",
            )
            .at(child.name_span_or_whole(), child.span));
        }

        if !names.insert(name.to_owned()) {
            return Err(
                CompileError::new(format!("duplicate Routine name `{name}`"))
                    .at(child.name_span_or_whole(), child.span),
            );
        }

        routines.push((name.to_owned(), child.clone()));
    }

    validate_routine_cycles(&routines)?;

    Ok(routines)
}

/// Find a recursive `InvokeRoutine` before any of them runs.
///
/// The compiler expands routines at the call site, so a cycle would unroll
/// forever. Checking the call graph once at collection time also catches a
/// cycle in a routine nobody invokes yet.
fn validate_routine_cycles(routines: &[(String, ObjectNode)]) -> Result<(), CompileError> {
    use std::collections::HashMap;

    let mut graph: HashMap<String, Vec<(String, ParserSpan)>> = HashMap::new();

    for (name, body) in routines {
        let mut calls = Vec::new();
        collect_routine_calls(&body.children, &mut calls);
        graph.insert(name.clone(), calls);
    }

    let mut state: HashMap<String, u8> = HashMap::new();

    for (name, _) in routines {
        visit_routine(name, &graph, &mut state, &mut Vec::new())?;
    }

    Ok(())
}

fn collect_routine_calls(children: &[ObjectNode], calls: &mut Vec<(String, ParserSpan)>) {
    for child in children {
        if child.name == "InvokeRoutine" {
            if let Some(PropertyValue {
                kind: PropertyValueKind::Literal(LiteralKind::String(name)),
                span,
            }) = child.properties.get("name")
            {
                calls.push((name.clone(), *span));
            }
        }

        collect_routine_calls(&child.children, calls);

        for key in ["otherwise", "alt"] {
            if let Some(PropertyValue {
                kind: PropertyValueKind::List(items),
                ..
            }) = child.properties.get(key)
            {
                for item in items {
                    if let PropertyValueKind::Object(object) = &item.kind {
                        collect_routine_calls(std::slice::from_ref(object), calls);
                    }
                }
            }
        }
    }
}

fn visit_routine(
    name: &str,
    graph: &std::collections::HashMap<String, Vec<(String, ParserSpan)>>,
    state: &mut std::collections::HashMap<String, u8>,
    stack: &mut Vec<String>,
) -> Result<(), CompileError> {
    match state.get(name).copied().unwrap_or(0) {
        2 => return Ok(()),
        1 => {
            return Err(CompileError::new(format!(
                "Routine `{name}` calls itself (directly or indirectly)"
            )));
        }
        _ => {}
    }

    state.insert(name.to_owned(), 1);
    stack.push(name.to_owned());

    if let Some(edges) = graph.get(name) {
        for (target, span) in edges {
            if state.get(target).copied() == Some(1) {
                return Err(CompileError::new(format!(
                    "Routine `{target}` calls itself (directly or indirectly)"
                ))
                .at(*span, *span));
            }

            visit_routine(target, graph, state, stack)?;
        }
    }

    stack.pop();
    state.insert(name.to_owned(), 2);

    Ok(())
}

fn position(sources: &[(String, Vec<usize>)], file: u32, span: ParserSpan) -> String {
    let Some((name, line_starts)) = sources.get(file as usize) else {
        return format!("<source>:{}", span.start.0 + 1);
    };

    let offset = span.start.0 as usize;
    let line = match line_starts.binary_search(&offset) {
        Ok(index) => index,
        Err(index) => index.saturating_sub(1),
    };
    let column = offset.saturating_sub(line_starts.get(line).copied().unwrap_or(0)) + 1;

    format!("{name}:{}:{column}", line + 1)
}

fn string_property<'a>(
    object: &'a ObjectNode,
    key: &str,
    owner: &str,
) -> Result<&'a str, CompileError> {
    let Some(value) = object.properties.get(key) else {
        return Err(CompileError::new(format!("{owner}.{key} is required"))
            .at(object.name_span_or_whole(), object.span));
    };

    match &value.kind {
        PropertyValueKind::Literal(LiteralKind::String(value)) => Ok(value.as_str()),
        _ => Err(
            CompileError::new(format!("{owner}.{key} must be a string literal"))
                .at(value.span, value.span),
        ),
    }
}

fn program_name(program: &ObjectNode) -> Result<Option<&str>, CompileError> {
    let Some(value) = program.properties.get("name") else {
        return Ok(None);
    };

    match &value.kind {
        PropertyValueKind::Literal(LiteralKind::String(name)) => Ok(Some(name.as_str())),
        _ => Err(CompileError::new("Program.name must be a string literal")
            .at(value.span, program.name_span_or_whole())),
    }
}

struct CompilerState {
    next_slot: usize,
    path: Vec<String>,
    pending_jumps: Vec<(usize, u32)>,
    labels: Vec<(u32, usize)>,
    next_label: u32,
    span: ParserSpan,
    locals_slot: usize,
    it_slot: Option<usize>,
    it_index_slot: Option<usize>,
    error_slot: Option<usize>,
    routines: Vec<(String, ObjectNode)>,
    routine_stack: Vec<String>,
}

struct Compiler<'r> {
    unit: Unit,
    /// What a call site is allowed to name.
    registry: &'r FunctionRegistry,
    next_slot: usize,
    /// The entry name the unit is compiled under (`Program.name` or `main`).
    name: String,
    /// The object-tree path currently being compiled, e.g.
    /// `["Program", "home", "ConsoleOut", "text"]`.
    ///
    /// This is what a *runtime* error reports for the instruction it happened
    /// at: the tree now carries spans, but a `Unit` does not, so the path is
    /// still the only thing the machine can say. Compile-time problems use the
    /// spans (`CompileError::render`).
    path: Vec<String>,
    /// Jumps whose target is a label not placed yet.
    pending_jumps: Vec<(usize, u32)>,
    /// Placed labels.
    labels: Vec<(u32, usize)>,
    next_label: u32,
    /// The span the next instruction is compiled from. Updated at every AST
    /// boundary, so `emit` never has to guess.
    span: ParserSpan,
    /// The source id spans carry.
    file: u32,
    /// The slot holding the current object's `locals` object.
    ///
    /// `0` for a `Program` (its locals are the only object), the built object
    /// slot for a `Function`/`Action` (their arguments come in as slots).
    locals_slot: usize,
    /// The slot holding `it` while a loop body is compiled.
    it_slot: Option<usize>,
    /// The slot holding `it_index` while a `Foreach` body is compiled.
    it_index_slot: Option<usize>,
    /// The slot holding `error` while an `on_error` body is compiled.
    error_slot: Option<usize>,
    /// Top-level functions by dotted name.
    functions: Vec<FunctionDef>,
    /// Top-level actions by string name.
    actions: Vec<ActionDef>,
    /// `Routine` declarations visible in the current container.
    routines: Vec<(String, ObjectNode)>,
    /// Guards `InvokeRoutine` against indirect recursion.
    routine_stack: Vec<String>,
    /// `Component` declarations by name, inlined by `ComponentUse`.
    components: Vec<(String, ObjectNode)>,
    /// `Memory` declarations, compiled into globals before any body.
    memory: Vec<MemoryDef>,
    /// Address (`memory.name`) to global slot.
    globals: std::collections::HashMap<String, usize>,
    /// `_id` counter for `CreateObject`.
    id_slot: usize,
    /// Set to `true` by `Logout` so the host can expire the session cookie.
    logout_slot: usize,
    /// The read-only `user` context injected by the host.
    user_slot: usize,
    /// The event object injected for a Page event handler.
    event_slot: usize,
    /// Effect objects appended by UI commands.
    effects_slot: usize,
    /// Committed `Transaction.idempotency_key` results, persisted by the host
    /// alongside the declared Store slots.
    idempotency_slot: usize,
}

impl<'r> Compiler<'r> {
    fn new(
        name: Option<&str>,
        registry: &'r FunctionRegistry,
        sources: Vec<(String, Vec<usize>)>,
        functions: Vec<FunctionDef>,
        actions: Vec<ActionDef>,
        memory: Vec<MemoryDef>,
        components: Vec<(String, ObjectNode)>,
    ) -> Self {
        let mut path = vec!["Program".to_owned()];

        if let Some(name) = name {
            path.push(name.to_owned());
        }

        let mut unit = Unit::new();

        for (source_name, line_starts) in &sources {
            unit.add_source(source_name.clone(), line_starts.clone());
        }

        let file = 0;

        Self {
            unit,
            registry,
            next_slot: 1,
            name: name.unwrap_or("main").to_owned(),
            path,
            pending_jumps: Vec::new(),
            labels: Vec::new(),
            next_label: 0,
            span: ParserSpan::empty(),
            file,
            locals_slot: LOCALS_SLOT,
            it_slot: None,
            it_index_slot: None,
            error_slot: None,
            functions,
            actions,
            components,
            routines: Vec::new(),
            routine_stack: Vec::new(),
            memory,
            globals: std::collections::HashMap::new(),
            id_slot: 0,
            logout_slot: 0,
            user_slot: 0,
            event_slot: 0,
            effects_slot: 0,
            idempotency_slot: 0,
        }
    }

    /// Push a path component for as long as the closure runs.
    fn with_path<T>(&mut self, component: impl Into<String>, f: impl FnOnce(&mut Self) -> T) -> T {
        self.path.push(component.into());
        let result = f(self);
        self.path.pop();
        result
    }

    fn compile_program(self, program: &ObjectNode) -> Result<Unit, CompileError> {
        let file = program.file;

        self.compile_program_inner(program)
            .map_err(|error| error.with_file(file))
    }

    fn compile_program_inner(mut self, program: &ObjectNode) -> Result<Unit, CompileError> {
        let program_file = program.file;

        self.install_memory();

        // Functions and actions are compiled first, into the same unit: a call
        // is a hash, and the callee's offset does not depend on where the
        // program body starts. A `Jump` at offset 0 is not needed because the
        // program's entry offset is recorded explicitly below.
        for index in 0..self.functions.len() {
            let function = self.functions[index].clone();
            self.compile_function(&function)?;
        }

        for index in 0..self.actions.len() {
            let action = self.actions[index].clone();
            self.compile_action(&action)?;
        }

        self.next_slot = 1;
        self.locals_slot = LOCALS_SLOT;
        self.it_slot = None;
        self.it_index_slot = None;
        self.error_slot = None;
        self.routines = extract_routines(&program.children)?;
        self.routine_stack.clear();
        self.pending_jumps.clear();
        self.labels.clear();
        self.path = vec!["Program".to_owned()];

        if let Some(name) = &program.properties.get("name") {
            if let PropertyValueKind::Literal(LiteralKind::String(name)) = &name.kind {
                self.path.push(name.clone());
            }
        }

        self.span = program.span;
        self.file = program_file;
        let offset = self.unit.instructions_len();
        let hash = Hash::type_hash([self.name.as_str()]);

        self.unit.insert_function(
            hash,
            UnitFn::Offset {
                offset,
                call: Call::Immediate,
                args: 0,
                captures: None,
            },
        );
        self.unit.insert_entry(hash, hash);
        self.unit.set_name(hash, self.name.clone());

        // The frame size is only known once the body is compiled, so the
        // prologue is emitted first and patched afterwards.
        let prologue = self.emit(Kind::Allocate { size: 0 });

        // `locals` is an object in slot 0 for the whole program.
        match program.properties.get("locals") {
            Some(value) => match &value.kind {
                PropertyValueKind::Object(locals) => {
                    self.compile_object(&locals.properties, locals.span, &[], LOCALS_SLOT)?;
                }
                PropertyValueKind::Expression(expression) => {
                    self.compile_expr(expression, LOCALS_SLOT)?;
                }
                _ => {
                    return Err(CompileError::new(
                        "Program.locals must be an object or a `{{ }}` expression",
                    )
                    .at(value.span, value.span))
                }
            },
            None => self.compile_object(&Properties::new(), program.span, &[], LOCALS_SLOT)?,
        }

        let commands = program
            .children
            .iter()
            .filter(|child| child.name != "Routine")
            .cloned()
            .collect::<Vec<_>>();

        if let Some(handler) = program.properties.get("on_error") {
            let end = self.fresh_label();
            self.compile_protected(&commands, handler, end)?;
            self.place_label(end);
        } else {
            self.compile_commands(&commands)?;
        }

        if let Some(render) = program.properties.get("render") {
            let PropertyValueKind::Object(page) = &render.kind else {
                return Err(CompileError::new("Page render source must be an object")
                    .at(render.span, render.span));
            };
            let render_type = program
                .properties
                .get("render_type")
                .and_then(|value| match &value.kind {
                    PropertyValueKind::Literal(LiteralKind::String(name)) => Some(name.as_str()),
                    _ => None,
                })
                .unwrap_or("Page");
            let tree = self.alloc();
            self.compile_render_element(page, render_type, tree)?;
            self.emit(Kind::Return {
                addr: Address::new(tree),
            });
        } else {
            match program.properties.get("result") {
                Some(value) => {
                    let result = self.alloc();
                    self.compile_property(value, result)?;
                    self.emit(Kind::Return {
                        addr: Address::new(result),
                    });
                }
                None => {
                    self.emit(Kind::ReturnUnit);
                }
            }
        }

        let size = self.next_slot;
        self.unit
            .replace_instruction(prologue, Inst::new(Kind::Allocate { size }));

        self.patch_jumps();

        Ok(self.unit)
    }

    /// Build one protocol element and, recursively, its children.
    fn compile_render_element(
        &mut self,
        object: &ObjectNode,
        type_name: &str,
        out: usize,
    ) -> Result<(), CompileError> {
        let props = self.alloc();
        self.compile_render_props(object, props)?;
        self.compile_render_data(object, props)?;

        let children = self.alloc();
        self.compile_render_children(object, children)?;

        let values = self.alloc_n(4);
        self.load_literal(&LiteralKind::String("element".to_owned()), values);
        self.load_literal(&LiteralKind::String(type_name.to_owned()), values + 1);
        self.emit(Kind::Copy {
            addr: Address::new(props),
            out: Output::keep(Address::new(values + 2)),
        });
        self.emit(Kind::Copy {
            addr: Address::new(children),
            out: Output::keep(Address::new(values + 3)),
        });

        let keys = self.unit.insert_object_keys(vec![
            "kind".to_owned(),
            "type".to_owned(),
            "props".to_owned(),
            "children".to_owned(),
        ]);
        self.emit(Kind::Object {
            addr: Address::new(values),
            slot: keys,
            out: Output::keep(Address::new(out)),
        });

        Ok(())
    }

    fn compile_render_item(
        &mut self,
        item: &ObjectNode,
        out_list: usize,
    ) -> Result<(), CompileError> {
        if item.name == "Foreach" {
            return self.compile_render_foreach(item, out_list);
        }

        if item.name == "ComponentUse" {
            let name = item
                .properties
                .get("name")
                .and_then(|value| match &value.kind {
                    PropertyValueKind::Literal(LiteralKind::String(name)) => Some(name.clone()),
                    _ => None,
                })
                .ok_or_else(|| {
                    CompileError::new("ComponentUse.name must be a string literal")
                        .at(item.name_span_or_whole(), item.span)
                })?;

            let Some((_, component)) = self
                .components
                .iter()
                .find(|(candidate, _)| candidate == &name)
                .cloned()
            else {
                return Err(CompileError::new(format!("no Component named `{name}`"))
                    .at(item.name_span_or_whole(), item.span));
            };

            return self.compile_render_children(&component, out_list);
        }

        let visible = match item.properties.get("visible") {
            Some(value) => match &value.kind {
                PropertyValueKind::Expression(expression) => Some(expression.clone()),
                PropertyValueKind::Literal(LiteralKind::Bool(value)) => {
                    if !*value {
                        return Ok(());
                    }
                    None
                }
                _ => None,
            },
            None => None,
        };

        let mut skip = None;

        if let Some(expression) = visible {
            let condition = self.alloc();
            self.compile_expr(&expression, condition)?;
            let label = self.fresh_label();
            self.jump_if_not_to(condition, label);
            skip = Some(label);
        }

        let child = self.alloc();
        self.compile_render_element(item, &item.name, child)?;
        self.emit(Kind::VecPush {
            target: Address::new(out_list),
            value: Address::new(child),
        });

        if let Some(skip) = skip {
            self.place_label(skip);
        }

        Ok(())
    }

    /// `Foreach.model` runs a Query, then its children render once per row with
    /// `it` and `it_index` bound (`page.md` §2.1).
    fn compile_render_foreach(
        &mut self,
        item: &ObjectNode,
        out_list: usize,
    ) -> Result<(), CompileError> {
        let Some(model) = item.properties.get("model") else {
            return Err(CompileError::new("Foreach.model is required")
                .at(item.name_span_or_whole(), item.span));
        };
        let PropertyValueKind::Object(query) = &model.kind else {
            return Err(CompileError::new("Foreach.model must be a Query object")
                .at(model.span, model.span));
        };
        if query.name != "Query" {
            return Err(CompileError::new("Foreach.model must be a Query object")
                .at(query.name_span_or_whole(), query.span));
        }

        let mut query = query.clone();
        query.properties.insert_at(
            "into",
            ParserSpan::empty(),
            PropertyValue::new(
                PropertyValueKind::Literal(LiteralKind::String("__render_rows".to_owned())),
                query.span,
            ),
        );
        let rows = self.compile_query(&query)?.ok_or_else(|| {
            CompileError::new("Foreach.model could not be compiled").at(query.span, query.span)
        })?;

        let iter = self.alloc();
        self.emit(Kind::IterNew {
            source: Address::new(rows),
            out: Output::keep(Address::new(iter)),
        });

        let it_slot = self.alloc();
        let index_slot = self.alloc();
        self.store_int(0, index_slot);

        let loop_start = self.fresh_label();
        let done = self.fresh_label();

        self.place_label(loop_start);
        let next = self.emit(Kind::IterNext {
            addr: Address::new(iter),
            jump: usize::MAX,
            out: Output::keep(Address::new(it_slot)),
        });
        self.pending_jumps.push((next, done));

        let saved_it = self.it_slot;
        let saved_index = self.it_index_slot;
        self.it_slot = Some(it_slot);
        self.it_index_slot = Some(index_slot);

        for child in &item.children {
            self.compile_render_item(child, out_list)?;
        }

        self.it_slot = saved_it;
        self.it_index_slot = saved_index;

        let one = self.alloc();
        self.store_int(1, one);
        let incremented = self.alloc();
        self.arith(
            InstArithmeticOp::Add,
            index_slot,
            one,
            Output::keep(Address::new(incremented)),
        );
        self.emit(Kind::Copy {
            addr: Address::new(incremented),
            out: Output::keep(Address::new(index_slot)),
        });
        self.jump_to(loop_start);
        self.place_label(done);

        Ok(())
    }

    /// `DataTable.data: Query` runs on the server and lands in `props.rows`
    /// (`page.md` §2.1).
    fn compile_render_data(
        &mut self,
        object: &ObjectNode,
        props: usize,
    ) -> Result<(), CompileError> {
        let Some(data) = object.properties.get("data") else {
            return Ok(());
        };
        let PropertyValueKind::Object(query) = &data.kind else {
            return Ok(());
        };
        if query.name != "Query" {
            return Ok(());
        }

        let mut query = query.clone();
        query.properties.insert_at(
            "into",
            ParserSpan::empty(),
            PropertyValue::new(
                PropertyValueKind::Literal(LiteralKind::String("__render_data".to_owned())),
                query.span,
            ),
        );
        let rows = self.compile_query(&query)?.ok_or_else(|| {
            CompileError::new("DataTable.data could not be compiled").at(query.span, query.span)
        })?;

        let key = self.alloc();
        let key_string = self.unit.insert_string("rows");
        self.emit(Kind::String {
            slot: key_string,
            out: Output::keep(Address::new(key)),
        });
        self.emit(Kind::IndexSet {
            target: Address::new(props),
            index: Address::new(key),
            value: Address::new(rows),
        });

        Ok(())
    }

    /// Evaluate the attributes which are sent as `props`.
    fn compile_render_props(
        &mut self,
        object: &ObjectNode,
        out: usize,
    ) -> Result<(), CompileError> {
        const STRUCTURAL: &[&str] = &[
            "route",
            "locals",
            "hooks",
            "events",
            "handlers",
            "permissions",
            "on_error",
            "render",
            "model",
            "data",
            "visible",
        ];

        let mut props = Properties::new();
        for property in &object.properties {
            if STRUCTURAL.contains(&property.key.as_str()) {
                continue;
            }
            props.insert(property.clone());
        }

        self.compile_object(&props, object.span, &[], out)
    }

    /// Direct child objects, in document order.
    ///
    /// Child objects are syntax, not a property: `Column { Card { … } }`.
    /// `elements` was the input-list spelling used before that became the
    /// default; it is rejected now, so there is one way to write a UI tree.
    fn compile_render_children(
        &mut self,
        object: &ObjectNode,
        out: usize,
    ) -> Result<(), CompileError> {
        self.emit(Kind::Vec {
            addr: Address::ZERO,
            count: 0,
            out: Output::keep(Address::new(out)),
        });

        if object.properties.get("elements").is_some() {
            return Err(CompileError::new(
                "`elements` is not a UI property; write child objects directly",
            )
            .at(object.name_span_or_whole(), object.span));
        }

        for child in &object.children {
            if child.name == "Routine" {
                continue;
            }
            self.compile_render_item(child, out)?;
        }

        Ok(())
    }

    fn install_memory(&mut self) {
        for def in &self.memory {
            let slot = self.unit.declare_global(
                Hash::type_hash([def.name.as_str()]),
                Some(def.initial.clone()),
            );
            self.globals.insert(def.name.clone(), slot);
        }

        self.id_slot = self
            .unit
            .declare_global(Hash::type_hash(["_ho_id_seq"]), Some(ConstValue::Signed(0)));

        self.logout_slot = self.unit.declare_global(
            Hash::type_hash(["_ho_logout"]),
            Some(ConstValue::Bool(false)),
        );

        let mut user = std::collections::BTreeMap::new();
        user.insert("anonymous".to_owned(), ConstValue::Bool(true));
        user.insert("id".to_owned(), ConstValue::Null);
        user.insert("name".to_owned(), ConstValue::Null);
        user.insert("roles".to_owned(), ConstValue::Vec(Vec::new()));
        self.user_slot = self
            .unit
            .declare_global(Hash::type_hash(["user"]), Some(ConstValue::Object(user)));

        let mut event = std::collections::BTreeMap::new();
        event.insert("meta".to_owned(), ConstValue::Null);
        event.insert("values".to_owned(), ConstValue::Null);
        event.insert("name".to_owned(), ConstValue::Null);
        event.insert("event".to_owned(), ConstValue::Null);
        self.event_slot = self
            .unit
            .declare_global(Hash::type_hash(["event"]), Some(ConstValue::Object(event)));

        self.effects_slot = self.unit.declare_global(
            Hash::type_hash(["_ho_effects"]),
            Some(ConstValue::Vec(Vec::new())),
        );

        self.idempotency_slot = self.unit.declare_global(
            Hash::type_hash(["_ho_idempotency"]),
            Some(ConstValue::Object(std::collections::BTreeMap::new())),
        );
    }

    fn compile_function(&mut self, function: &FunctionDef) -> Result<(), CompileError> {
        let file = function.file;

        self.compile_function_inner(function)
            .map_err(|error| error.with_file(file))
    }

    fn compile_function_inner(&mut self, function: &FunctionDef) -> Result<(), CompileError> {
        let saved = self.save_state();
        self.file = function.file;

        self.path = vec!["Function".to_owned(), function.name.clone()];
        self.span = function.span;
        self.next_slot = function.keys.len();
        self.locals_slot = self.alloc();
        self.it_slot = None;
        self.it_index_slot = None;
        self.error_slot = None;
        self.routines.clear();
        self.routine_stack.clear();
        self.pending_jumps.clear();
        self.labels.clear();

        let offset = self.unit.instructions_len();
        let hash = Hash::type_hash(function.path.as_slice());

        self.unit.insert_function(
            hash,
            UnitFn::Offset {
                offset,
                call: Call::Immediate,
                args: function.keys.len(),
                captures: None,
            },
        );
        self.unit.set_name(hash, function.name.clone());

        let prologue = self.emit(Kind::Allocate { size: 0 });

        // Arguments arrive in slots 0..N; `locals` is the object built from
        // them, so an expression reads `locals.first` exactly as in a Program.
        let keys = self.unit.insert_object_keys(function.keys.clone());
        self.emit(Kind::Object {
            addr: Address::ZERO,
            slot: keys,
            out: Output::keep(Address::new(self.locals_slot)),
        });

        let result = self.alloc();

        if let Some(fallback) = &function.on_error {
            let error_slot = self.alloc();
            let handler_label = self.fresh_label();
            let done = self.fresh_label();

            let push = self.emit(Kind::PushHandler {
                label: usize::MAX,
                out: Address::new(error_slot),
            });
            self.pending_jumps.push((push, handler_label));

            self.compile_property(&function.result, result)?;
            self.emit(Kind::PopHandler);
            self.jump_to(done);

            self.place_label(handler_label);
            let saved_error = self.error_slot;
            self.error_slot = Some(error_slot);
            self.compile_property(fallback, result)?;
            self.error_slot = saved_error;
            self.place_label(done);
        } else {
            self.compile_property(&function.result, result)?;
        }

        self.emit(Kind::Return {
            addr: Address::new(result),
        });

        let size = self.next_slot;
        self.unit
            .replace_instruction(prologue, Inst::new(Kind::Allocate { size }));

        self.patch_jumps();
        self.restore_state(saved);

        Ok(())
    }

    fn compile_action(&mut self, action: &ActionDef) -> Result<(), CompileError> {
        let file = action.file;

        self.compile_action_inner(action)
            .map_err(|error| error.with_file(file))
    }

    fn compile_action_inner(&mut self, action: &ActionDef) -> Result<(), CompileError> {
        let saved = self.save_state();
        self.file = action.file;

        self.path = vec!["Action".to_owned(), action.name.clone()];
        self.span = action.span;
        self.next_slot = action.keys.len();
        self.locals_slot = self.alloc();
        self.it_slot = None;
        self.it_index_slot = None;
        self.error_slot = None;
        self.routines = extract_routines(&action.children)?;
        self.routine_stack.clear();
        self.pending_jumps.clear();
        self.labels.clear();

        let offset = self.unit.instructions_len();
        let hash = Hash::type_hash([action.name.as_str()]);

        self.unit.insert_function(
            hash,
            UnitFn::Offset {
                offset,
                call: Call::Immediate,
                args: action.keys.len(),
                captures: None,
            },
        );
        self.unit.set_name(hash, action.name.clone());

        let prologue = self.emit(Kind::Allocate { size: 0 });

        let keys = self.unit.insert_object_keys(action.keys.clone());
        self.emit(Kind::Object {
            addr: Address::ZERO,
            slot: keys,
            out: Output::keep(Address::new(self.locals_slot)),
        });

        let commands = action
            .children
            .iter()
            .filter(|child| child.name != "Routine")
            .cloned()
            .collect::<Vec<_>>();

        if let Some(handler) = &action.on_error {
            let end = self.fresh_label();
            self.compile_protected(&commands, handler, end)?;
            self.place_label(end);
            self.emit(Kind::ReturnUnit);
        } else {
            let last = self.compile_commands(&commands)?;

            match last {
                Some(last) => self.emit(Kind::Return {
                    addr: Address::new(last),
                }),
                None => self.emit(Kind::ReturnUnit),
            };
        }

        let size = self.next_slot;
        self.unit
            .replace_instruction(prologue, Inst::new(Kind::Allocate { size }));

        self.patch_jumps();
        self.restore_state(saved);

        Ok(())
    }

    fn save_state(&mut self) -> CompilerState {
        CompilerState {
            next_slot: self.next_slot,
            path: std::mem::take(&mut self.path),
            pending_jumps: std::mem::take(&mut self.pending_jumps),
            labels: std::mem::take(&mut self.labels),
            next_label: self.next_label,
            span: self.span,
            locals_slot: self.locals_slot,
            it_slot: self.it_slot,
            it_index_slot: self.it_index_slot,
            error_slot: self.error_slot,
            routines: std::mem::take(&mut self.routines),
            routine_stack: std::mem::take(&mut self.routine_stack),
        }
    }

    fn restore_state(&mut self, state: CompilerState) {
        self.next_slot = state.next_slot;
        self.path = state.path;
        self.pending_jumps = state.pending_jumps;
        self.labels = state.labels;
        self.next_label = state.next_label;
        self.span = state.span;
        self.locals_slot = state.locals_slot;
        self.it_slot = state.it_slot;
        self.it_index_slot = state.it_index_slot;
        self.error_slot = state.error_slot;
        self.routines = state.routines;
        self.routine_stack = state.routine_stack;
    }

    fn compile_commands(&mut self, nodes: &[ObjectNode]) -> Result<Option<usize>, CompileError> {
        let mut last = None;

        for node in nodes {
            last = self.compile_command(node)?;
        }

        Ok(last)
    }

    fn compile_command(&mut self, node: &ObjectNode) -> Result<Option<usize>, CompileError> {
        let name = node.name.clone();
        self.with_span(node.span, |compiler| {
            compiler.with_path(name, |compiler| compiler.compile_command_inner(node))
        })
    }

    fn compile_command_inner(&mut self, node: &ObjectNode) -> Result<Option<usize>, CompileError> {
        match node.name.as_str() {
            "Branch" => return self.compile_branch(node),
            "Each" => return self.compile_each(node),
            "Query" => return self.compile_query(node),
            "Aggregate" => return self.compile_aggregate(node),
            "Validate" | "ValidateLocals" => return self.compile_validate(node),
            "ClearSession" | "Logout" => return self.compile_clear_session(node),
            "LocalValue" => {
                let out = self.alloc();
                self.compile_local_value(node, out)?;
                return Ok(Some(out));
            }
            "ShowAlert"
            | "RouteTo"
            | "Refresh"
            | "ShowModal"
            | "CloseModal"
            | "Subscribe"
            | "Unsubscribe"
            | "Publish" => {
                return self.compile_effect(node);
            }
            "Transaction" => return self.compile_transaction(node),
            "ConditionCheck" => return self.compile_condition_check(node),
            "SetSession" => return self.compile_set_session(node),
            "InvokeFunction" => return self.compile_invoke_function(node),
            "InvokeAction" | "ExecuteAction" => return self.compile_invoke_action(node),
            "InvokeRoutine" => return self.compile_invoke_routine(node),
            "Match" => {
                return Err(CompileError::new(
                    "Match selects a value; use `?:` or Branch in a command position",
                )
                .at(node.name_span_or_whole(), node.span))
            }
            "Routine" => {
                return Err(CompileError::new(
                    "Routine must be declared directly inside Program/Action/Page, not in a command list",
                )
                .at(node.name_span_or_whole(), node.span))
            }
            "Function" | "Action" | "Program" => {
                return Err(CompileError::new(format!(
                    "`{}` is a top-level declaration, not a command",
                    node.name
                ))
                .at(node.name_span_or_whole(), node.span))
            }
            _ => {}
        }

        // A tombstone for a construct which was removed: a file written before
        // that deserves a pointed message rather than the generic one below.
        // It can go once no such file is expected to exist.
        if node.name == "DataProcess" {
            return Err(CompileError::new(
                "`DataProcess` was removed: commands already run in document order, so write them as siblings",
            )
            .at(node.name_span_or_whole(), node.span));
        }

        // A generic command is one call with one argument object. Its children
        // used to be skipped in silence; containers (`Branch`, `Each`) are
        // handled above, so anything left with a child is a mistake.
        if let Some(child) = node.children.first() {
            return Err(CompileError::new(format!(
                "`{}` is a command and cannot contain `{}` here; commands run in document order as siblings",
                node.name, child.name
            ))
            .at(child.name_span_or_whole(), child.span));
        }

        if matches!(
            node.name.as_str(),
            "Load" | "Save" | "Update" | "CreateObject" | "UpdateObject" | "DeleteObject"
        ) && self.data_slot_for(node).is_none()
        {
            let key = match node.name.as_str() {
                "Load" => "from",
                "Save" | "Update" => "to",
                _ => "name",
            };

            let address = node
                .properties
                .get(key)
                .and_then(|value| match &value.kind {
                    PropertyValueKind::Literal(LiteralKind::String(address)) => {
                        Some(address.as_str())
                    }
                    _ => None,
                })
                .unwrap_or("<missing>");

            return Err(CompileError::new(format!(
                "`{address}` is not a declared Memory/Session/Store slot"
            ))
            .at(node.name_span_or_whole(), node.span));
        }

        let when = self.compile_condition(node)?;
        let skip = when.map(|condition| {
            let label = self.fresh_label();
            self.jump_if_not_to(condition, label);
            label
        });

        let into = self.compile_into_name(node)?;
        let on_error = node.properties.get("on_error").cloned();

        // A command receives exactly one argument: the object built from its
        // properties. `when` and `on_error` are language-level and stripped.
        let args_slot = self.alloc();
        self.compile_object(
            &node.properties,
            node.span,
            COMMAND_RESERVED_KEYS,
            args_slot,
        )?;

        if let Some(slot) = self.data_slot_for(node) {
            self.add_hidden_slot(args_slot, "__slot", slot);

            // `HostCtx::global_get` sees the machine's slot, not the unit's
            // initializer; a `GlobalGet` installs the initial value first.
            let warm = self.alloc();
            self.emit(Kind::GlobalGet {
                slot,
                out: Output::keep(Address::new(warm)),
            });

            if matches!(
                node.name.as_str(),
                "CreateObject" | "UpdateObject" | "DeleteObject"
            ) {
                self.add_hidden_slot(args_slot, "__id_slot", self.id_slot);

                let warm = self.alloc();
                self.emit(Kind::GlobalGet {
                    slot: self.id_slot,
                    out: Output::keep(Address::new(warm)),
                });
            }

            if let Some(def) = self.data_def_for(node) {
                let def = def.clone();
                self.add_hidden_fields(args_slot, &def);
            }
        }

        let result = self.alloc();
        self.resolve(&node.name, node.name_span_or_whole())?;

        let hash = Hash::type_hash([node.name.as_str()]);
        self.unit.set_name(hash, node.name.clone());

        let handler = on_error.map(|handler| {
            let error_slot = self.alloc();
            let handler_label = self.fresh_label();
            let done = self.fresh_label();

            let push = self.emit(Kind::PushHandler {
                label: usize::MAX,
                out: Address::new(error_slot),
            });
            self.pending_jumps.push((push, handler_label));

            (handler, error_slot, handler_label, done)
        });

        self.emit(Kind::Call {
            hash,
            addr: Address::new(args_slot),
            args: 1,
            out: Output::keep(Address::new(result)),
        });

        // Every command may be asynchronous — HOLA has no `async` syntax, so the
        // wait is implicit (`docs/hola/vm-async.md` §3). `Await` means "wait if
        // it is not ready": a command which returned a plain value costs one
        // instruction, one which returned a `Future` suspends here.
        self.emit(Kind::Await {
            addr: Address::new(result),
            out: Output::keep(Address::new(result)),
        });

        if let Some(name) = &into {
            self.emit_into(name, result)?;
        }

        if let Some((handler, error_slot, handler_label, done)) = handler {
            self.emit(Kind::PopHandler);
            self.jump_to(done);

            self.place_label(handler_label);
            self.compile_handler(&handler, error_slot)?;
            self.place_label(done);
        }

        if let Some(skip) = skip {
            let end = self.fresh_label();
            self.jump_to(end);
            self.place_label(skip);

            if let Some(name) = &into {
                let null = self.emit_null();
                self.emit_into(name, null)?;
            }

            self.place_label(end);
        }

        Ok(Some(result))
    }

    fn compile_condition(&mut self, node: &ObjectNode) -> Result<Option<usize>, CompileError> {
        let Some(value) = node.properties.get("when") else {
            return Ok(None);
        };

        let slot = self.alloc();
        self.compile_property(value, slot)?;
        Ok(Some(slot))
    }

    fn compile_into_name(&self, node: &ObjectNode) -> Result<Option<String>, CompileError> {
        let Some(value) = node.properties.get("into") else {
            return Ok(None);
        };

        let PropertyValueKind::Literal(LiteralKind::String(name)) = &value.kind else {
            return Err(
                CompileError::new(format!("{}.into must be a string literal", node.name))
                    .at(value.span, value.span),
            );
        };

        if !is_identifier(name) {
            return Err(CompileError::new(format!(
                "{}.into must be a single identifier, found `{name}`",
                node.name
            ))
            .at(value.span, value.span));
        }

        Ok(Some(name.clone()))
    }

    fn emit_builtin(&mut self, name: &str, args: &[usize], out_slot: usize) {
        let hash = Hash::type_hash([name]);
        self.unit.set_name(hash, name.to_owned());

        self.emit(Kind::Call {
            hash,
            addr: Address::new(args[0]),
            args: args.len(),
            out: Output::keep(Address::new(out_slot)),
        });
    }

    fn emit_into(&mut self, name: &str, value: usize) -> Result<(), CompileError> {
        let key = self.alloc();
        let slot = self.unit.insert_string(name);

        self.emit(Kind::String {
            slot,
            out: Output::keep(Address::new(key)),
        });

        self.emit(Kind::IndexSet {
            target: Address::new(self.locals_slot),
            index: Address::new(key),
            value: Address::new(value),
        });

        Ok(())
    }

    fn emit_null(&mut self) -> usize {
        let slot = self.alloc();

        self.emit(Kind::Store {
            value: InstValue::Null,
            out: Output::keep(Address::new(slot)),
        });

        slot
    }

    fn compile_handler(
        &mut self,
        value: &PropertyValue,
        error_slot: usize,
    ) -> Result<(), CompileError> {
        let saved = self.error_slot;
        self.error_slot = Some(error_slot);

        let result = (|| match &value.kind {
            PropertyValueKind::Object(object) if object.name == "OnError" => {
                let rethrow = match object.properties.get("rethrow") {
                    None => false,
                    Some(value) => match &value.kind {
                        PropertyValueKind::Literal(LiteralKind::Bool(value)) => *value,
                        _ => {
                            return Err(CompileError::new(
                                "OnError.rethrow must be a boolean literal",
                            )
                            .at(value.span, value.span))
                        }
                    },
                };

                let rethrow_label = self.fresh_label();
                let end = self.fresh_label();

                if let Some(condition) = object.properties.get("when") {
                    let condition_slot = self.alloc();
                    self.compile_property(condition, condition_slot)?;
                    self.jump_if_not_to(condition_slot, rethrow_label);
                }

                self.compile_commands(&object.children)?;

                if rethrow {
                    self.emit(Kind::Raise {
                        addr: Address::new(error_slot),
                    });
                } else {
                    self.jump_to(end);
                }

                self.place_label(rethrow_label);
                self.emit(Kind::Raise {
                    addr: Address::new(error_slot),
                });
                self.place_label(end);
                Ok(())
            }
            PropertyValueKind::Object(object) => {
                self.compile_command(object)?;
                Ok(())
            }
            PropertyValueKind::List(items) => {
                for item in items {
                    let PropertyValueKind::Object(command) = &item.kind else {
                        return Err(CompileError::new(
                            "on_error list entries must be command objects",
                        )
                        .at(item.span, item.span));
                    };

                    self.compile_command(command)?;
                }
                Ok(())
            }
            _ => Err(
                CompileError::new("on_error must be a command, a command list, or OnError")
                    .at(value.span, value.span),
            ),
        })();

        self.error_slot = saved;
        result
    }

    fn compile_protected(
        &mut self,
        nodes: &[ObjectNode],
        handler: &PropertyValue,
        exit: u32,
    ) -> Result<(), CompileError> {
        let error_slot = self.alloc();
        let handler_label = self.fresh_label();

        let push = self.emit(Kind::PushHandler {
            label: usize::MAX,
            out: Address::new(error_slot),
        });
        self.pending_jumps.push((push, handler_label));

        self.compile_commands(nodes)?;

        self.emit(Kind::PopHandler);
        self.jump_to(exit);

        self.place_label(handler_label);
        self.compile_handler(handler, error_slot)?;
        self.jump_to(exit);

        Ok(())
    }

    /// `ConditionCheck` is the compatibility spelling of a conditional command
    /// body: `condition` true runs the children, false runs `on_false`.
    fn compile_condition_check(
        &mut self,
        node: &ObjectNode,
    ) -> Result<Option<usize>, CompileError> {
        let Some(condition) = node.properties.get("condition") else {
            return Err(CompileError::new("ConditionCheck.condition is required")
                .at(node.name_span_or_whole(), node.span));
        };
        let slot = self.alloc();
        self.compile_property(condition, slot)?;

        let otherwise = self.fresh_label();
        let end = self.fresh_label();
        self.jump_if_not_to(slot, otherwise);
        self.compile_commands(&node.children)?;
        self.jump_to(end);
        self.place_label(otherwise);

        if let Some(value) = node.properties.get("on_false") {
            match &value.kind {
                PropertyValueKind::Object(command) => {
                    self.compile_command(command)?;
                }
                PropertyValueKind::List(items) => {
                    for item in items {
                        let PropertyValueKind::Object(command) = &item.kind else {
                            return Err(CompileError::new("on_false entries must be commands")
                                .at(item.span, item.span));
                        };
                        self.compile_command(command)?;
                    }
                }
                _ => {
                    return Err(CompileError::new(
                        "ConditionCheck.on_false must be a command or a list of commands",
                    )
                    .at(value.span, value.span))
                }
            }
        }

        self.place_label(end);
        Ok(None)
    }

    /// `SetSession { session: { name: value } }` writes declared `session.*`
    /// slots directly. Setting `user` is deliberately not available: identity
    /// is authenticated by the host, not assigned by a document.
    fn compile_set_session(&mut self, node: &ObjectNode) -> Result<Option<usize>, CompileError> {
        if let Some(value) = node.properties.get("user") {
            return Err(CompileError::new(
                "SetSession.user is not supported: authentication is the host's job",
            )
            .at(value.span, value.span));
        }
        let Some(value) = node.properties.get("session") else {
            return Err(CompileError::new("SetSession.session is required")
                .at(node.name_span_or_whole(), node.span));
        };
        let PropertyValueKind::Object(session) = &value.kind else {
            return Err(CompileError::new("SetSession.session must be an object")
                .at(value.span, value.span));
        };

        for property in &session.properties {
            let address = format!("session.{}", property.key);
            let Some(slot) = self.globals.get(&address).copied() else {
                return Err(CompileError::new(format!(
                    "SetSession names undeclared session slot `{address}`"
                ))
                .at(property.value.span, property.value.span));
            };
            let value_slot = self.alloc();
            self.compile_property(&property.value, value_slot)?;
            self.emit(Kind::GlobalSet {
                slot,
                value: Address::new(value_slot),
            });
        }

        Ok(None)
    }

    fn compile_transaction(&mut self, node: &ObjectNode) -> Result<Option<usize>, CompileError> {
        let mut steps = node.children.clone();

        if let Some(value) = node.properties.get("steps") {
            if !steps.is_empty() {
                return Err(CompileError::new(
                    "Transaction accepts either child steps or `steps:`, not both",
                )
                .at(value.span, value.span));
            }

            let PropertyValueKind::List(items) = &value.kind else {
                return Err(CompileError::new("Transaction.steps must be a list")
                    .at(value.span, value.span));
            };

            for item in items {
                let PropertyValueKind::Object(step) = &item.kind else {
                    return Err(
                        CompileError::new("Transaction.steps entries must be commands")
                            .at(item.span, item.span),
                    );
                };

                steps.push(step.clone());
            }
        }

        for step in &steps {
            if !matches!(
                step.name.as_str(),
                "Query" | "CreateObject" | "UpdateObject" | "DeleteObject" | "LocalValue"
            ) {
                return Err(CompileError::new(format!(
                    "a transaction may only contain data operations; `{}` cannot be rolled back",
                    step.name
                ))
                .at(step.name_span_or_whole(), step.span));
            }

            for key in ["when", "on_error", "into"] {
                if let Some(value) = step.properties.get(key) {
                    return Err(CompileError::new(format!(
                        "Transaction steps cannot have `{key}`: the whole step list is evaluated before the transaction starts"
                    ))
                    .at(value.span, value.span));
                }
            }
        }

        let into = self.compile_into_name(node)?;
        let when = self.compile_condition(node)?;
        let end = self.fresh_label();

        if let Some(condition) = when {
            self.jump_if_not_to(condition, end);
        }

        // An idempotency key is checked and committed through a host-persisted
        // table. The value is the result object, so a retry returns exactly the
        // first attempt's answer without running the steps again.
        let idempotency = if let Some(value) = node.properties.get("idempotency_key") {
            let key = self.alloc();
            self.compile_property(value, key)?;
            let table = self.alloc();
            self.emit(Kind::GlobalGet {
                slot: self.idempotency_slot,
                out: Output::keep(Address::new(table)),
            });
            let cached = self.alloc();
            self.emit(Kind::IndexGet {
                target: Address::new(table),
                index: Address::new(key),
                out: Output::keep(Address::new(cached)),
            });
            let run = self.fresh_label();
            self.jump_if_null_to(cached, run);
            let object = self.alloc();
            self.emit(Kind::Copy {
                addr: Address::new(cached),
                out: Output::keep(Address::new(object)),
            });
            if let Some(name) = &into {
                self.emit_into(name, object)?;
            }
            self.jump_to(end);
            self.place_label(run);
            Some((key, table))
        } else {
            None
        };

        self.emit(Kind::BeginTransaction);

        let error_slot = self.alloc();
        let handler_label = self.fresh_label();
        let done = self.fresh_label();

        let push = self.emit(Kind::PushHandler {
            label: usize::MAX,
            out: Address::new(error_slot),
        });
        self.pending_jumps.push((push, handler_label));

        let results = self.alloc();
        self.emit(Kind::Vec {
            addr: Address::ZERO,
            count: 0,
            out: Output::keep(Address::new(results)),
        });

        for step in &steps {
            if let Some(result) = self.compile_command(step)? {
                self.emit(Kind::VecPush {
                    target: Address::new(results),
                    value: Address::new(result),
                });
            }
        }

        self.emit(Kind::PopHandler);
        self.emit(Kind::CommitTransaction);
        self.jump_to(done);

        self.place_label(handler_label);
        self.emit(Kind::RollbackTransaction);

        match node.properties.get("on_error") {
            Some(handler) => self.compile_handler(handler, error_slot)?,
            None => {
                self.emit(Kind::Raise {
                    addr: Address::new(error_slot),
                });
            }
        }

        self.place_label(done);

        let object = self.alloc();
        let keys = self.unit.insert_object_keys(vec!["results".to_owned()]);
        self.emit(Kind::Object {
            addr: Address::new(results),
            slot: keys,
            out: Output::keep(Address::new(object)),
        });

        if let Some(name) = &into {
            self.emit_into(name, object)?;
        }

        if let Some((key, table)) = idempotency {
            self.emit(Kind::IndexSet {
                target: Address::new(table),
                index: Address::new(key),
                value: Address::new(object),
            });
            self.emit(Kind::GlobalSet {
                slot: self.idempotency_slot,
                value: Address::new(table),
            });
        }

        self.place_label(end);

        Ok(Some(object))
    }

    /// `Validate`: turn `locals` into a `{ field: code }` error object.
    ///
    /// Every field reports only its first failing rule. `shape:` contributes
    /// its `required` rules first; rules written on the command follow and win
    /// only in the sense that they are checked after the baseline.
    fn compile_validate(&mut self, node: &ObjectNode) -> Result<Option<usize>, CompileError> {
        let into = self.compile_into_name(node)?.ok_or_else(|| {
            CompileError::new("Validate.into is required").at(node.name_span_or_whole(), node.span)
        })?;

        let mut rules: Vec<(String, Vec<ValidateRule>)> = Vec::new();

        if let Some(shape) = node.properties.get("shape") {
            let PropertyValueKind::Literal(LiteralKind::String(name)) = &shape.kind else {
                return Err(CompileError::new("Validate.shape must be a string literal")
                    .at(shape.span, shape.span));
            };
            let address = format!("memory.{name}");
            let Some(def) = self.memory.iter().find(|def| def.name == address) else {
                return Err(CompileError::new(format!(
                    "Validate.shape `{name}` is not a declared Shape"
                ))
                .at(shape.span, shape.span));
            };

            for field in &def.fields {
                if field.required {
                    push_rule(&mut rules, &field.name, ValidateRule::Required);
                }
                if let Some(value) = &field.min_length {
                    if let Some(value) = validate_property(value) {
                        push_rule(&mut rules, &field.name, ValidateRule::MinLength(value));
                    }
                }
                if let Some(value) = &field.max_length {
                    if let Some(value) = validate_property(value) {
                        push_rule(&mut rules, &field.name, ValidateRule::MaxLength(value));
                    }
                }
                if let Some(value) = &field.min {
                    if let Some(value) = validate_property(value) {
                        push_rule(&mut rules, &field.name, ValidateRule::Min(value));
                    }
                }
                if let Some(value) = &field.max {
                    if let Some(value) = validate_property(value) {
                        push_rule(&mut rules, &field.name, ValidateRule::Max(value));
                    }
                }
                if let Some(pattern) = &field.pattern {
                    push_rule(
                        &mut rules,
                        &field.name,
                        ValidateRule::Pattern(pattern.clone()),
                    );
                }
                if let Some(format) = &field.format {
                    if let Some(pattern) = hola_bytecode::regex::format_pattern(format) {
                        push_rule(
                            &mut rules,
                            &field.name,
                            ValidateRule::Format(format.clone(), pattern.to_owned()),
                        );
                    }
                }
                if let Some(validate) = &field.validate {
                    push_rule(
                        &mut rules,
                        &field.name,
                        ValidateRule::Function(validate.clone()),
                    );
                }
            }
        }

        for property in &node.properties {
            if property.key == "into" || property.key == "shape" {
                continue;
            }

            let PropertyValueKind::Object(object) = &property.value.kind else {
                return Err(CompileError::new(format!(
                    "Validate.{} must be an object of rules",
                    property.key
                ))
                .at(property.value.span, property.value.span));
            };

            for rule in &object.properties {
                let key = rule.key.as_str();
                let value = &rule.value;
                let rule = match key {
                    "required" => match &value.kind {
                        PropertyValueKind::Literal(LiteralKind::Bool(true)) => {
                            ValidateRule::Required
                        }
                        PropertyValueKind::Literal(LiteralKind::Bool(false)) => continue,
                        _ => {
                            return Err(CompileError::new(
                                "Validate.required must be true or false",
                            )
                            .at(value.span, value.span))
                        }
                    },
                    "min_length" => ValidateRule::MinLength(value.clone()),
                    "max_length" => ValidateRule::MaxLength(value.clone()),
                    "min" => ValidateRule::Min(value.clone()),
                    "max" => ValidateRule::Max(value.clone()),
                    "equals" => match &value.kind {
                        PropertyValueKind::Literal(LiteralKind::String(other)) => {
                            ValidateRule::Equals(other.clone())
                        }
                        _ => {
                            return Err(CompileError::new("Validate.equals must be a field name")
                                .at(value.span, value.span))
                        }
                    },
                    "required_if" => match &value.kind {
                        PropertyValueKind::Expression(expression) => {
                            ValidateRule::RequiredIf(expression.clone())
                        }
                        _ => {
                            return Err(CompileError::new(
                                "Validate.required_if must be a `{{ }}` expression",
                            )
                            .at(value.span, value.span))
                        }
                    },
                    "format" => match &value.kind {
                        PropertyValueKind::Literal(LiteralKind::String(format)) => {
                            let pattern = hola_bytecode::regex::format_pattern(format).ok_or_else(|| {
                                CompileError::new(format!(
                                    "unknown Validate.format `{format}`; expected email, url, uuid, ipv4, date, time or datetime"
                                ))
                                .at(value.span, value.span)
                            })?;
                            if let Err(error) = hola_bytecode::regex::validate(pattern) {
                                return Err(CompileError::new(format!(
                                    "invalid format pattern ({})",
                                    error.code()
                                ))
                                .at(value.span, value.span));
                            }
                            ValidateRule::Format(format.clone(), pattern.to_owned())
                        }
                        _ => {
                            return Err(CompileError::new(
                                "Validate.format must be a string literal",
                            )
                            .at(value.span, value.span))
                        }
                    },
                    "pattern" => match &value.kind {
                        PropertyValueKind::Literal(LiteralKind::String(pattern)) => {
                            if let Err(error) = hola_bytecode::regex::validate(pattern) {
                                return Err(CompileError::new(format!(
                                    "invalid pattern ({})",
                                    error.code()
                                ))
                                .at(value.span, value.span));
                            }
                            ValidateRule::Pattern(pattern.clone())
                        }
                        _ => {
                            return Err(CompileError::new(
                                "Validate.pattern must be a string literal",
                            )
                            .at(value.span, value.span))
                        }
                    },
                    "validate" => match &value.kind {
                        PropertyValueKind::Literal(LiteralKind::String(name)) => {
                            ValidateRule::Function(name.clone())
                        }
                        _ => {
                            return Err(CompileError::new(
                                "Validate.validate must be a Function name",
                            )
                            .at(value.span, value.span))
                        }
                    },
                    other => {
                        return Err(
                            CompileError::new(format!("unknown Validate rule `{other}`"))
                                .at(rule.value.span, rule.value.span),
                        )
                    }
                };

                push_rule(&mut rules, &property.key, rule);
            }
        }

        let when = self.compile_condition(node)?;
        let end = self.fresh_label();
        let errors = self.alloc();

        if let Some(condition) = when {
            self.jump_if_not_to(condition, end);
        }

        let keys = self.unit.insert_object_keys(Vec::new());
        self.emit(Kind::Object {
            addr: Address::ZERO,
            slot: keys,
            out: Output::keep(Address::new(errors)),
        });

        for (field, field_rules) in &rules {
            let field_done = self.fresh_label();

            for rule in field_rules {
                self.compile_validate_rule(errors, field, rule, field_done)?;
            }

            self.place_label(field_done);
        }

        self.emit_into(&into, errors)?;
        self.place_label(end);

        Ok(Some(errors))
    }

    fn compile_validate_rule(
        &mut self,
        errors: usize,
        field: &str,
        rule: &ValidateRule,
        field_done: u32,
    ) -> Result<(), CompileError> {
        let current = self.alloc();
        self.emit_object_field(self.locals_slot, field, current);

        match rule {
            ValidateRule::Required => {
                self.validate_fail_if_eq_null(errors, current, field, field_done);
            }
            ValidateRule::RequiredIf(expression) => {
                let ok = self.fresh_label();
                let condition = self.alloc();
                self.compile_expr(expression, condition)?;
                self.jump_if_not_to(condition, ok);
                self.validate_fail_if_eq_null(errors, current, field, field_done);
                self.place_label(ok);
            }
            ValidateRule::MinLength(limit) => {
                self.validate_length(errors, current, field, limit, field_done, false)?;
            }
            ValidateRule::MaxLength(limit) => {
                self.validate_length(errors, current, field, limit, field_done, true)?;
            }
            ValidateRule::Min(limit) => {
                self.validate_bound(errors, current, field, limit, field_done, false)?;
            }
            ValidateRule::Max(limit) => {
                self.validate_bound(errors, current, field, limit, field_done, true)?;
            }
            ValidateRule::Equals(other) => {
                let pass = self.fresh_label();
                let other_value = self.alloc();
                self.emit_object_field(self.locals_slot, other, other_value);
                let equal = self.alloc();
                self.emit(Kind::Op {
                    op: InstOp::Eq,
                    a: Address::new(current),
                    b: Address::new(other_value),
                    out: Output::keep(Address::new(equal)),
                });
                self.jump_if_to(equal, pass);
                self.emit_validate_error(errors, field, "equals");
                self.jump_to(field_done);
                self.place_label(pass);
            }
            ValidateRule::Format(format, pattern) => {
                self.validate_pattern(
                    errors,
                    current,
                    field,
                    pattern,
                    &format!("{format}_format"),
                    field_done,
                );
            }
            ValidateRule::Pattern(pattern) => {
                self.validate_pattern(errors, current, field, pattern, "pattern", field_done);
            }
            ValidateRule::Function(name) => {
                let function = self
                    .functions
                    .iter()
                    .find(|function| function.name == *name)
                    .cloned()
                    .ok_or_else(|| {
                        CompileError::new(format!(
                            "Validate.validate names unknown Function `{name}`"
                        ))
                    })?;
                if function.keys.len() != 1 {
                    return Err(CompileError::new(format!(
                        "validation Function `{name}` must take exactly one parameter"
                    )));
                }

                let pass = self.fresh_label();
                let args = self.alloc_n(1);
                self.emit(Kind::Copy {
                    addr: Address::new(current),
                    out: Output::keep(Address::new(args)),
                });
                let result = self.alloc();
                let hash = Hash::type_hash(function.path.as_slice());
                self.emit(Kind::Call {
                    hash,
                    addr: Address::new(args),
                    args: 1,
                    out: Output::keep(Address::new(result)),
                });
                self.emit(Kind::Await {
                    addr: Address::new(result),
                    out: Output::keep(Address::new(result)),
                });
                self.jump_if_to(result, pass);
                self.emit_validate_error(errors, field, "validate");
                self.jump_to(field_done);
                self.place_label(pass);
            }
        }

        Ok(())
    }

    fn validate_pattern(
        &mut self,
        errors: usize,
        current: usize,
        field: &str,
        pattern: &str,
        code: &str,
        field_done: u32,
    ) {
        let pass = self.fresh_label();
        let missing = self.fresh_label();
        self.jump_if_null_to(current, missing);

        let args = self.alloc_n(2);
        self.emit(Kind::Copy {
            addr: Address::new(current),
            out: Output::keep(Address::new(args)),
        });
        let text = self.unit.insert_string(pattern);
        self.emit(Kind::String {
            slot: text,
            out: Output::keep(Address::new(args + 1)),
        });
        let matched = self.alloc();
        self.emit_builtin("matches", &[args, args + 1], matched);
        self.jump_if_to(matched, pass);

        self.emit_validate_error(errors, field, code);
        self.jump_to(field_done);

        self.place_label(pass);
        self.place_label(missing);
    }

    fn validate_fail_if_eq_null(&mut self, errors: usize, current: usize, field: &str, done: u32) {
        let pass = self.fresh_label();
        let null = self.alloc();
        self.emit(Kind::Store {
            value: InstValue::Null,
            out: Output::keep(Address::new(null)),
        });
        let equal = self.alloc();
        self.emit(Kind::Op {
            op: InstOp::Eq,
            a: Address::new(current),
            b: Address::new(null),
            out: Output::keep(Address::new(equal)),
        });
        self.jump_if_not_to(equal, pass);
        self.emit_validate_error(errors, field, "required");
        self.jump_to(done);
        self.place_label(pass);
    }

    fn validate_length(
        &mut self,
        errors: usize,
        current: usize,
        field: &str,
        limit: &PropertyValue,
        done: u32,
        maximum: bool,
    ) -> Result<(), CompileError> {
        let pass = self.fresh_label();
        let missing = self.fresh_label();
        self.jump_if_null_to(current, missing);

        let length = self.alloc();
        self.emit_builtin("len", &[current], length);
        let bound = self.alloc();
        self.compile_property(limit, bound)?;
        let condition = self.alloc();
        self.emit(Kind::Op {
            op: if maximum { InstOp::Gt } else { InstOp::Lt },
            a: Address::new(length),
            b: Address::new(bound),
            out: Output::keep(Address::new(condition)),
        });
        self.jump_if_not_to(condition, pass);
        self.emit_validate_error(
            errors,
            field,
            if maximum { "max_length" } else { "min_length" },
        );
        self.jump_to(done);
        self.place_label(pass);
        self.place_label(missing);
        Ok(())
    }

    fn validate_bound(
        &mut self,
        errors: usize,
        current: usize,
        field: &str,
        limit: &PropertyValue,
        done: u32,
        maximum: bool,
    ) -> Result<(), CompileError> {
        let pass = self.fresh_label();
        let missing = self.fresh_label();
        self.jump_if_null_to(current, missing);

        let bound = self.alloc();
        self.compile_property(limit, bound)?;
        let condition = self.alloc();
        self.emit(Kind::Op {
            op: if maximum { InstOp::Gt } else { InstOp::Lt },
            a: Address::new(current),
            b: Address::new(bound),
            out: Output::keep(Address::new(condition)),
        });
        self.jump_if_not_to(condition, pass);
        self.emit_validate_error(errors, field, if maximum { "max" } else { "min" });
        self.jump_to(done);
        self.place_label(pass);
        self.place_label(missing);
        Ok(())
    }

    fn emit_validate_error(&mut self, errors: usize, field: &str, code: &str) {
        let key = self.unit.insert_string(field);
        let key_slot = self.alloc();
        self.emit(Kind::String {
            slot: key,
            out: Output::keep(Address::new(key_slot)),
        });
        let code_slot = self.alloc();
        let code_hash = self.unit.insert_string(code);
        self.emit(Kind::String {
            slot: code_hash,
            out: Output::keep(Address::new(code_slot)),
        });
        self.emit(Kind::IndexSet {
            target: Address::new(errors),
            index: Address::new(key_slot),
            value: Address::new(code_slot),
        });
    }

    /// UI commands become entries in the response's `effects` list
    /// (`page.md` §6); the client performs them, the server never does.
    fn compile_effect(&mut self, node: &ObjectNode) -> Result<Option<usize>, CompileError> {
        let when = self.compile_condition(node)?;
        let end = self.fresh_label();

        if let Some(condition) = when {
            self.jump_if_not_to(condition, end);
        }

        let op = match node.name.as_str() {
            "ShowAlert" => "alert",
            "RouteTo" => "navigate",
            "Refresh" => "refresh",
            "ShowModal" => "open_modal",
            "CloseModal" => "close_modal",
            "Subscribe" => "subscribe",
            "Unsubscribe" => "unsubscribe",
            "Publish" => "publish",
            _ => unreachable!(),
        };

        let mut properties = node.properties.clone();
        properties.insert_at(
            "op",
            ParserSpan::empty(),
            PropertyValue::new(
                PropertyValueKind::Literal(LiteralKind::String(op.to_owned())),
                node.span,
            ),
        );

        let effect = self.alloc();
        self.compile_object(&properties, node.span, COMMAND_RESERVED_KEYS, effect)?;

        // A `ShowAlert` can carry buttons as child objects. The wire format
        // keeps calling that field `elements` (the client already understands
        // it), while the language uses the same child-object syntax as every
        // other UI container.
        if node.name == "ShowAlert" {
            if node.properties.get("elements").is_some() {
                return Err(CompileError::new(
                    "`elements` is not a ShowAlert property; write child objects directly",
                )
                .at(node.name_span_or_whole(), node.span));
            }

            if !node.children.is_empty() {
                let children = self.alloc();
                self.compile_render_children(node, children)?;

                let key = self.alloc();
                let key_slot = self.unit.insert_string("elements");
                self.emit(Kind::String {
                    slot: key_slot,
                    out: Output::keep(Address::new(key)),
                });
                self.emit(Kind::IndexSet {
                    target: Address::new(effect),
                    index: Address::new(key),
                    value: Address::new(children),
                });
            }
        }

        let effects = self.alloc();
        self.emit(Kind::GlobalGet {
            slot: self.effects_slot,
            out: Output::keep(Address::new(effects)),
        });
        self.emit(Kind::VecPush {
            target: Address::new(effects),
            value: Address::new(effect),
        });

        self.place_label(end);
        Ok(Some(effect))
    }

    /// `ClearSession` / `Logout`: reset every `Session` slot to its declared
    /// initial value. Until `user` identity exists the two differ only in the
    /// host's cookie handling, so the language-level part is the same.
    fn compile_clear_session(&mut self, node: &ObjectNode) -> Result<Option<usize>, CompileError> {
        let when = self.compile_condition(node)?;
        let end = self.fresh_label();

        if let Some(condition) = when {
            self.jump_if_not_to(condition, end);
        }

        let session_defs = self
            .memory
            .iter()
            .filter(|def| def.name.starts_with("session."))
            .cloned()
            .collect::<Vec<_>>();

        for def in &session_defs {
            let slot = *self
                .globals
                .get(&def.name)
                .expect("every declaration has a global slot");
            let hash = self.unit.insert_constant(def.initial.clone());
            let value = self.alloc();
            self.emit(Kind::Constant {
                hash,
                out: Output::keep(Address::new(value)),
            });
            self.emit(Kind::GlobalSet {
                slot,
                value: Address::new(value),
            });
        }

        if node.name == "Logout" {
            let value = self.alloc();
            self.emit(Kind::Store {
                value: InstValue::Bool(true),
                out: Output::keep(Address::new(value)),
            });
            self.emit(Kind::GlobalSet {
                slot: self.logout_slot,
                value: Address::new(value),
            });
        }

        let out = self.emit_null();

        self.place_label(end);
        Ok(Some(out))
    }

    /// `Aggregate`: group the filtered rows and compute count/sum/min/max/avg.
    ///
    /// The result is built as one object per group; an empty input is `[]` even
    /// without `group_by` (query.md §7). Group keys are compared by a
    /// separator-joined string, which is enough for in-memory rows.
    fn compile_aggregate(&mut self, node: &ObjectNode) -> Result<Option<usize>, CompileError> {
        let into = self.compile_into_name(node)?.ok_or_else(|| {
            CompileError::new("Aggregate.into is required").at(node.name_span_or_whole(), node.span)
        })?;

        let Some(from) = node.properties.get("from") else {
            return Err(CompileError::new("Aggregate.from is required")
                .at(node.name_span_or_whole(), node.span));
        };
        let PropertyValueKind::Literal(LiteralKind::String(address)) = &from.kind else {
            return Err(CompileError::new("Aggregate.from must be a string literal")
                .at(from.span, from.span));
        };

        let Some(slot) = self.globals.get(address).copied() else {
            return Err(CompileError::new(format!(
                "Aggregate.from `{address}` is not a declared data Schema"
            ))
            .at(from.span, from.span));
        };

        let filter = match node.properties.get("filter") {
            None => None,
            Some(value) => match &value.kind {
                PropertyValueKind::Expression(expression) => Some(expression.clone()),
                _ => {
                    return Err(
                        CompileError::new("Aggregate.filter must be a `{{ }}` expression")
                            .at(value.span, value.span),
                    )
                }
            },
        };

        let group_by = match node.properties.get("group_by") {
            None => Vec::new(),
            Some(value) => match &value.kind {
                PropertyValueKind::Literal(LiteralKind::String(field)) => vec![field.clone()],
                PropertyValueKind::List(items) => {
                    let mut fields = Vec::new();
                    for item in items {
                        let PropertyValueKind::Literal(LiteralKind::String(field)) = &item.kind
                        else {
                            return Err(CompileError::new(
                                "Aggregate.group_by must be a string or a list of strings",
                            )
                            .at(item.span, item.span));
                        };
                        fields.push(field.clone());
                    }
                    fields
                }
                _ => {
                    return Err(CompileError::new(
                        "Aggregate.group_by must be a string or a list of strings",
                    )
                    .at(value.span, value.span))
                }
            },
        };

        let count_name = match node.properties.get("count") {
            None => None,
            Some(value) => match &value.kind {
                PropertyValueKind::Literal(LiteralKind::String(name)) => Some(name.clone()),
                _ => {
                    return Err(CompileError::new("Aggregate.count must be a name")
                        .at(value.span, value.span))
                }
            },
        };

        let mut aggregates: Vec<(String, String, Expr)> = Vec::new();
        for kind in ["sum", "min", "max", "avg"] {
            let Some(value) = node.properties.get(kind) else {
                continue;
            };
            let PropertyValueKind::Object(object) = &value.kind else {
                return Err(CompileError::new(format!(
                    "Aggregate.{kind} must be an object of name/expression pairs"
                ))
                .at(value.span, value.span));
            };
            for property in &object.properties {
                let name = &property.key;
                let item = &property.value;
                let PropertyValueKind::Expression(expression) = &item.kind else {
                    return Err(CompileError::new(format!(
                        "Aggregate.{kind}.{name} must be a `{{ }}` expression"
                    ))
                    .at(item.span, item.span));
                };
                aggregates.push((kind.to_owned(), name.clone(), expression.clone()));
            }
        }

        let when = self.compile_condition(node)?;
        let end = self.fresh_label();
        let result = self.alloc();

        if let Some(condition) = when {
            self.jump_if_not_to(condition, end);
        }

        self.emit(Kind::Vec {
            addr: Address::ZERO,
            count: 0,
            out: Output::keep(Address::new(result)),
        });

        let source = self.alloc();
        self.emit(Kind::GlobalGet {
            slot,
            out: Output::keep(Address::new(source)),
        });

        let groups = self.alloc();
        let empty_keys = self.unit.insert_object_keys(Vec::new());
        self.emit(Kind::Object {
            addr: Address::ZERO,
            slot: empty_keys,
            out: Output::keep(Address::new(groups)),
        });

        let buckets = self.alloc();
        self.emit(Kind::Vec {
            addr: Address::ZERO,
            count: 0,
            out: Output::keep(Address::new(buckets)),
        });

        let rows = self.alloc();
        self.emit(Kind::IterNew {
            source: Address::new(source),
            out: Output::keep(Address::new(rows)),
        });

        let it_slot = self.alloc();
        let loop_start = self.fresh_label();
        let next = self.fresh_label();
        let done = self.fresh_label();

        self.place_label(loop_start);

        let iter_next = self.emit(Kind::IterNext {
            addr: Address::new(rows),
            jump: usize::MAX,
            out: Output::keep(Address::new(it_slot)),
        });
        self.pending_jumps.push((iter_next, done));

        let saved_it = self.it_slot;
        self.it_slot = Some(it_slot);

        if let Some(filter) = filter {
            let condition = self.alloc();
            self.compile_expr(&filter, condition)?;
            self.jump_if_not_to(condition, next);
        }

        // A key is the group fields joined by a separator; a missing field is
        // `null`, and `str` keeps its text stable across runs.
        let separator = self.unit.insert_string("\u{1f}");
        let key = self.alloc();
        self.emit(Kind::String {
            slot: separator,
            out: Output::keep(Address::new(key)),
        });

        for field in &group_by {
            let value = self.alloc();
            self.emit_object_field(it_slot, field, value);
            let text = self.alloc();
            self.emit_builtin("str", &[value], text);

            let parts = self.alloc_n(3);
            self.emit(Kind::Copy {
                addr: Address::new(key),
                out: Output::keep(Address::new(parts)),
            });
            self.emit(Kind::String {
                slot: separator,
                out: Output::keep(Address::new(parts + 1)),
            });
            self.emit(Kind::Copy {
                addr: Address::new(text),
                out: Output::keep(Address::new(parts + 2)),
            });
            self.emit(Kind::StringConcat {
                addr: Address::new(parts),
                len: 3,
                size_hint: 8,
                out: Output::keep(Address::new(key)),
            });
        }

        let bucket = self.alloc();
        let existing = self.alloc();
        let has_group = self.fresh_label();
        let new_group = self.fresh_label();

        self.emit(Kind::IndexGet {
            target: Address::new(groups),
            index: Address::new(key),
            out: Output::keep(Address::new(existing)),
        });
        self.jump_if_null_to(existing, new_group);
        self.jump_to(has_group);

        self.place_label(new_group);
        let empty = self.alloc();
        self.emit(Kind::Vec {
            addr: Address::ZERO,
            count: 0,
            out: Output::keep(Address::new(empty)),
        });
        let index = self.alloc();
        self.emit_builtin("len", &[buckets], index);
        self.emit(Kind::VecPush {
            target: Address::new(buckets),
            value: Address::new(empty),
        });
        self.emit(Kind::IndexSet {
            target: Address::new(groups),
            index: Address::new(key),
            value: Address::new(index),
        });

        self.place_label(has_group);

        let index = self.alloc();
        self.emit(Kind::IndexGet {
            target: Address::new(groups),
            index: Address::new(key),
            out: Output::keep(Address::new(index)),
        });
        self.emit(Kind::IndexGet {
            target: Address::new(buckets),
            index: Address::new(index),
            out: Output::keep(Address::new(bucket)),
        });
        self.emit(Kind::VecPush {
            target: Address::new(bucket),
            value: Address::new(it_slot),
        });

        self.place_label(next);
        self.jump_to(loop_start);
        self.place_label(done);
        self.it_slot = saved_it;

        let result = self.aggregate_result(
            result,
            &buckets,
            &group_by,
            count_name.as_deref(),
            &aggregates,
        )?;

        if let Some(order_by) = node.properties.get("order_by") {
            let keys = match &order_by.kind {
                PropertyValueKind::Literal(LiteralKind::String(_)) => vec![order_by.clone()],
                PropertyValueKind::List(items) => items.clone(),
                _ => {
                    return Err(CompileError::new(
                        "Aggregate.order_by must be a string or a list of strings",
                    )
                    .at(order_by.span, order_by.span))
                }
            };

            for key in keys.into_iter().rev() {
                let first = self.alloc_n(2);
                self.emit(Kind::Copy {
                    addr: Address::new(result),
                    out: Output::keep(Address::new(first)),
                });
                self.compile_property(&key, first + 1)?;

                let sorted = self.alloc();
                self.emit_builtin("sort", &[first, first + 1], sorted);
                self.emit(Kind::Copy {
                    addr: Address::new(sorted),
                    out: Output::keep(Address::new(result)),
                });
            }
        }

        self.emit_into(&into, result)?;
        self.place_label(end);

        Ok(Some(result))
    }

    fn aggregate_result(
        &mut self,
        result: usize,
        buckets: &usize,
        group_by: &[String],
        count_name: Option<&str>,
        aggregates: &[(String, String, Expr)],
    ) -> Result<usize, CompileError> {
        let mut names = group_by.to_vec();
        if let Some(name) = count_name {
            names.push(name.to_owned());
        }
        names.extend(aggregates.iter().map(|(_, name, _)| name.clone()));

        let bucket_iter = self.alloc();
        self.emit(Kind::IterNew {
            source: Address::new(*buckets),
            out: Output::keep(Address::new(bucket_iter)),
        });

        let bucket = self.alloc();
        let loop_start = self.fresh_label();
        let done = self.fresh_label();

        self.place_label(loop_start);
        let iter_next = self.emit(Kind::IterNext {
            addr: Address::new(bucket_iter),
            jump: usize::MAX,
            out: Output::keep(Address::new(bucket)),
        });
        self.pending_jumps.push((iter_next, done));

        let first = self.alloc();
        let zero = self.alloc();
        self.store_int(0, zero);
        self.emit(Kind::IndexGet {
            target: Address::new(bucket),
            index: Address::new(zero),
            out: Output::keep(Address::new(first)),
        });

        let values = self.alloc_n(names.len().max(1));
        let mut cursor = values;

        for field in group_by {
            self.emit_object_field(first, field, cursor);
            cursor += 1;
        }

        if count_name.is_some() {
            self.emit_builtin("len", &[bucket], cursor);
            cursor += 1;
        }

        let saved_it = self.it_slot;
        for (kind, _, expression) in aggregates {
            let collected = self.alloc();
            self.emit(Kind::Vec {
                addr: Address::ZERO,
                count: 0,
                out: Output::keep(Address::new(collected)),
            });

            let row_iter = self.alloc();
            self.emit(Kind::IterNew {
                source: Address::new(bucket),
                out: Output::keep(Address::new(row_iter)),
            });

            let row = self.alloc();
            let collect_start = self.fresh_label();
            let collect_done = self.fresh_label();
            self.place_label(collect_start);
            let next = self.emit(Kind::IterNext {
                addr: Address::new(row_iter),
                jump: usize::MAX,
                out: Output::keep(Address::new(row)),
            });
            self.pending_jumps.push((next, collect_done));

            self.it_slot = Some(row);
            let value = self.alloc();
            self.compile_expr(expression, value)?;
            self.emit(Kind::VecPush {
                target: Address::new(collected),
                value: Address::new(value),
            });

            self.jump_to(collect_start);
            self.place_label(collect_done);

            self.it_slot = saved_it;
            self.emit_builtin(kind, &[collected], cursor);
            cursor += 1;
        }

        let row = self.alloc();
        let keys = self.unit.insert_object_keys(names);
        self.emit(Kind::Object {
            addr: Address::new(values),
            slot: keys,
            out: Output::keep(Address::new(row)),
        });
        self.emit(Kind::VecPush {
            target: Address::new(result),
            value: Address::new(row),
        });

        self.jump_to(loop_start);
        self.place_label(done);

        Ok(result)
    }

    fn emit_object_field(&mut self, object: usize, field: &str, out: usize) {
        let slot = self.unit.insert_object_keys(vec![field.to_owned()]);
        self.emit(Kind::ObjectIndexGetAt {
            addr: Address::new(object),
            slot,
            index: 0,
            out: Output::keep(Address::new(out)),
        });
    }

    fn compile_query(&mut self, node: &ObjectNode) -> Result<Option<usize>, CompileError> {
        let into = self.compile_into_name(node)?.ok_or_else(|| {
            CompileError::new("Query.into is required").at(node.name_span_or_whole(), node.span)
        })?;

        let total_into = match node.properties.get("total_into") {
            None => None,
            Some(value) => {
                let PropertyValueKind::Literal(LiteralKind::String(name)) = &value.kind else {
                    return Err(
                        CompileError::new("Query.total_into must be a string literal")
                            .at(value.span, value.span),
                    );
                };
                if !is_identifier(name) {
                    return Err(CompileError::new(format!(
                        "Query.total_into must be a single identifier, found `{name}`"
                    ))
                    .at(value.span, value.span));
                }
                Some(name.clone())
            }
        };

        let Some(from) = node.properties.get("from") else {
            return Err(CompileError::new("Query.from is required")
                .at(node.name_span_or_whole(), node.span));
        };
        let PropertyValueKind::Literal(LiteralKind::String(address)) = &from.kind else {
            return Err(
                CompileError::new("Query.from must be a string literal").at(from.span, from.span)
            );
        };

        let Some(slot) = self.globals.get(address).copied() else {
            return Err(CompileError::new(format!(
                "Query.from `{address}` is not a declared data Schema"
            ))
            .at(from.span, from.span));
        };

        let filter = match node.properties.get("filter") {
            None => None,
            Some(value) => match &value.kind {
                PropertyValueKind::Expression(expression) => Some(expression.clone()),
                _ => {
                    return Err(
                        CompileError::new("Query.filter must be a `{{ }}` expression")
                            .at(value.span, value.span),
                    )
                }
            },
        };

        let when = self.compile_condition(node)?;
        let end = self.fresh_label();
        let result = self.alloc();

        if let Some(condition) = when {
            self.jump_if_not_to(condition, end);
        }

        let source = self.alloc();
        self.emit(Kind::GlobalGet {
            slot,
            out: Output::keep(Address::new(source)),
        });

        self.emit(Kind::Vec {
            addr: Address::ZERO,
            count: 0,
            out: Output::keep(Address::new(result)),
        });

        let iter = self.alloc();
        self.emit(Kind::IterNew {
            source: Address::new(source),
            out: Output::keep(Address::new(iter)),
        });

        let it_slot = self.alloc();
        let loop_start = self.fresh_label();
        let next = self.fresh_label();
        let done = self.fresh_label();

        self.place_label(loop_start);

        let iter_next = self.emit(Kind::IterNext {
            addr: Address::new(iter),
            jump: usize::MAX,
            out: Output::keep(Address::new(it_slot)),
        });
        self.pending_jumps.push((iter_next, done));

        let saved_it = self.it_slot;
        self.it_slot = Some(it_slot);

        if let Some(filter) = filter {
            let condition = self.alloc();
            self.compile_expr(&filter, condition)?;
            self.jump_if_not_to(condition, next);
        }

        self.emit(Kind::VecPush {
            target: Address::new(result),
            value: Address::new(it_slot),
        });

        self.it_slot = saved_it;

        self.place_label(next);
        self.jump_to(loop_start);
        self.place_label(done);

        if let Some(name) = total_into {
            let args = self.alloc();
            self.emit(Kind::Copy {
                addr: Address::new(result),
                out: Output::keep(Address::new(args)),
            });
            let total = self.alloc();
            self.emit_builtin("len", &[args], total);
            self.emit_into(&name, total)?;
        }

        if let Some(order_by) = node.properties.get("order_by") {
            let keys = match &order_by.kind {
                PropertyValueKind::Literal(LiteralKind::String(_)) => vec![order_by.clone()],
                PropertyValueKind::List(items) => items.clone(),
                _ => {
                    return Err(CompileError::new(
                        "Query.order_by must be a string or a list of strings",
                    )
                    .at(order_by.span, order_by.span))
                }
            };

            // `_id` is the final, least-significant key so pagination never
            // repeats or drops a row when the requested keys tie (query.md §6).
            let tie = self.alloc_n(2);
            self.emit(Kind::Copy {
                addr: Address::new(result),
                out: Output::keep(Address::new(tie)),
            });
            let id = tie + 1;
            self.load_literal(&LiteralKind::String("_id".to_owned()), id);
            let sorted = self.alloc();
            self.emit_builtin("sort", &[tie, id], sorted);
            self.emit(Kind::Copy {
                addr: Address::new(sorted),
                out: Output::keep(Address::new(result)),
            });

            // Applied before the real keys: stable sorts make the last sort
            // the most significant one.
            // The builtin sort is stable, so applying the keys in reverse
            // gives the documented multi-key ordering.
            for key in keys.into_iter().rev() {
                let first = self.alloc_n(2);
                self.emit(Kind::Copy {
                    addr: Address::new(result),
                    out: Output::keep(Address::new(first)),
                });
                self.compile_property(&key, first + 1)?;

                let sorted = self.alloc();
                self.emit_builtin("sort", &[first, first + 1], sorted);
                self.emit(Kind::Copy {
                    addr: Address::new(sorted),
                    out: Output::keep(Address::new(result)),
                });
            }
        }

        if let Some(offset) = node.properties.get("offset") {
            if node.properties.get("order_by").is_none() {
                return Err(CompileError::new("Query.offset requires Query.order_by")
                    .at(offset.span, offset.span));
            }

            let first = self.alloc_n(2);
            self.emit(Kind::Copy {
                addr: Address::new(result),
                out: Output::keep(Address::new(first)),
            });
            self.compile_property(offset, first + 1)?;
            let skipped = self.alloc();
            self.emit_builtin("skip", &[first, first + 1], skipped);
            self.emit(Kind::Copy {
                addr: Address::new(skipped),
                out: Output::keep(Address::new(result)),
            });
        }

        if let Some(limit) = node.properties.get("limit") {
            let first = self.alloc_n(2);
            self.emit(Kind::Copy {
                addr: Address::new(result),
                out: Output::keep(Address::new(first)),
            });
            self.compile_property(limit, first + 1)?;
            let taken = self.alloc();
            self.emit_builtin("take", &[first, first + 1], taken);
            self.emit(Kind::Copy {
                addr: Address::new(taken),
                out: Output::keep(Address::new(result)),
            });
        }

        self.emit_into(&into, result)?;
        self.place_label(end);

        Ok(Some(result))
    }

    fn data_address<'a>(&self, node: &'a ObjectNode) -> Option<&'a str> {
        let key = match node.name.as_str() {
            "Load" => "from",
            "Save" | "Update" => "to",
            "CreateObject" | "UpdateObject" | "DeleteObject" => "name",
            "Query" => "from",
            _ => return None,
        };

        let value = node.properties.get(key)?;
        let PropertyValueKind::Literal(LiteralKind::String(address)) = &value.kind else {
            return None;
        };

        Some(address.as_str())
    }

    fn data_def_for(&self, node: &ObjectNode) -> Option<&MemoryDef> {
        let address = self.data_address(node)?;
        self.memory.iter().find(|def| def.name == address)
    }

    fn add_hidden_value(&mut self, args_slot: usize, key: &str, value_slot: usize) {
        let key_slot = self.alloc();
        let key_string = self.unit.insert_string(key);

        self.emit(Kind::String {
            slot: key_string,
            out: Output::keep(Address::new(key_slot)),
        });

        self.emit(Kind::IndexSet {
            target: Address::new(args_slot),
            index: Address::new(key_slot),
            value: Address::new(value_slot),
        });
    }

    fn add_hidden_fields(&mut self, args_slot: usize, def: &MemoryDef) {
        if def.fields.is_empty() {
            return;
        }

        let fields = def
            .fields
            .iter()
            .map(|field| {
                let mut object = std::collections::BTreeMap::new();
                object.insert("name".to_owned(), ConstValue::String(field.name.clone()));
                object.insert(
                    "type".to_owned(),
                    field
                        .data_type
                        .clone()
                        .map(ConstValue::String)
                        .unwrap_or(ConstValue::Null),
                );
                object.insert("required".to_owned(), ConstValue::Bool(field.required));
                object.insert(
                    "default".to_owned(),
                    field.default.clone().unwrap_or(ConstValue::Null),
                );
                object.insert("unique".to_owned(), ConstValue::Bool(field.unique));
                object.insert(
                    "values".to_owned(),
                    field
                        .values
                        .clone()
                        .map(|values| {
                            ConstValue::Vec(values.into_iter().map(ConstValue::String).collect())
                        })
                        .unwrap_or_else(|| ConstValue::Vec(Vec::new())),
                );
                for (key, value) in [
                    ("min_length", &field.min_length),
                    ("max_length", &field.max_length),
                    ("min", &field.min),
                    ("max", &field.max),
                ] {
                    object.insert(key.to_owned(), value.clone().unwrap_or(ConstValue::Null));
                }
                object.insert(
                    "pattern".to_owned(),
                    field
                        .pattern
                        .clone()
                        .map(ConstValue::String)
                        .unwrap_or(ConstValue::Null),
                );
                object.insert(
                    "format".to_owned(),
                    field
                        .format
                        .clone()
                        .map(ConstValue::String)
                        .unwrap_or(ConstValue::Null),
                );
                object.insert(
                    "validate".to_owned(),
                    field
                        .validate
                        .clone()
                        .map(ConstValue::String)
                        .unwrap_or(ConstValue::Null),
                );
                ConstValue::Object(object)
            })
            .collect::<Vec<_>>();

        let hash = self.unit.insert_constant(ConstValue::Vec(fields));
        let value = self.alloc();
        self.emit(Kind::Constant {
            hash,
            out: Output::keep(Address::new(value)),
        });

        self.add_hidden_value(args_slot, "__fields", value);

        if !def.unique_keys.is_empty() {
            let keys = def
                .unique_keys
                .iter()
                .map(|group| {
                    ConstValue::Vec(group.iter().cloned().map(ConstValue::String).collect())
                })
                .collect::<Vec<_>>();
            let hash = self.unit.insert_constant(ConstValue::Vec(keys));
            let slot = self.alloc();
            self.emit(Kind::Constant {
                hash,
                out: Output::keep(Address::new(slot)),
            });
            self.add_hidden_value(args_slot, "__unique_keys", slot);
        }
    }

    fn data_slot_for(&self, node: &ObjectNode) -> Option<usize> {
        let key = match node.name.as_str() {
            "Load" => "from",
            "Save" | "Update" => "to",
            "CreateObject" | "UpdateObject" | "DeleteObject" => "name",
            _ => return None,
        };

        let value = node.properties.get(key)?;
        let PropertyValueKind::Literal(LiteralKind::String(address)) = &value.kind else {
            return None;
        };

        self.globals.get(address).copied()
    }

    fn add_hidden_slot(&mut self, args_slot: usize, key: &str, slot: usize) {
        let key_slot = self.alloc();
        let key_string = self.unit.insert_string(key);

        self.emit(Kind::String {
            slot: key_string,
            out: Output::keep(Address::new(key_slot)),
        });

        let value_slot = self.alloc();
        self.store_int(slot as i64, value_slot);

        self.emit(Kind::IndexSet {
            target: Address::new(args_slot),
            index: Address::new(key_slot),
            value: Address::new(value_slot),
        });
    }

    fn compile_branch(&mut self, node: &ObjectNode) -> Result<Option<usize>, CompileError> {
        if node.properties.get("into").is_some() {
            return Err(
                CompileError::new("Branch does not produce a value; bind a leaf command")
                    .at(node.name_span_or_whole(), node.span),
            );
        }

        let Some(condition) = node.properties.get("when") else {
            return Err(CompileError::new("Branch.when is required")
                .at(node.name_span_or_whole(), node.span));
        };

        let Some(otherwise) = node.properties.get("otherwise") else {
            return Err(CompileError::new(
                "Branch.otherwise is required; a condition is not guaranteed to be pure",
            )
            .at(node.name_span_or_whole(), node.span));
        };

        let condition_slot = self.alloc();
        self.compile_property(condition, condition_slot)?;

        let otherwise_label = self.fresh_label();
        let end = self.fresh_label();

        self.jump_if_not_to(condition_slot, otherwise_label);

        if let Some(handler) = node.properties.get("on_error") {
            let body_end = self.fresh_label();
            self.compile_protected(&node.children, handler, body_end)?;
            self.place_label(body_end);
        } else {
            self.compile_commands(&node.children)?;
        }

        self.jump_to(end);

        self.place_label(otherwise_label);
        self.compile_command_list(otherwise, "Branch.otherwise")?;
        self.place_label(end);

        Ok(None)
    }

    fn compile_each(&mut self, node: &ObjectNode) -> Result<Option<usize>, CompileError> {
        if node.properties.get("into").is_some() {
            return Err(CompileError::new("Each does not produce a value")
                .at(node.name_span_or_whole(), node.span));
        }

        let Some(over) = node.properties.get("over") else {
            return Err(
                CompileError::new("Each.over is required").at(node.name_span_or_whole(), node.span)
            );
        };

        let index = match node.properties.get("index") {
            None => None,
            Some(value) => {
                let PropertyValueKind::Literal(LiteralKind::String(name)) = &value.kind else {
                    return Err(CompileError::new("Each.index must be a string literal")
                        .at(value.span, value.span));
                };

                if !is_identifier(name) {
                    return Err(CompileError::new(format!(
                        "Each.index must be a single identifier, found `{name}`"
                    ))
                    .at(value.span, value.span));
                }

                Some(name.clone())
            }
        };

        let when = self.compile_condition(node)?;
        let end = self.fresh_label();

        if let Some(condition) = when {
            self.jump_if_not_to(condition, end);
        }

        let source = self.alloc();
        self.compile_property(over, source)?;

        let iter = self.alloc();
        self.emit(Kind::IterNew {
            source: Address::new(source),
            out: Output::keep(Address::new(iter)),
        });

        let it_slot = self.alloc();
        let index_slot = index.as_ref().map(|_| {
            let slot = self.alloc();
            self.store_int(0, slot);
            slot
        });
        let index_key = index.as_ref().map(|name| {
            let key = self.alloc();
            let string = self.unit.insert_string(name);
            self.emit(Kind::String {
                slot: string,
                out: Output::keep(Address::new(key)),
            });
            key
        });

        // The first body iteration sees `index` as 0, not `null`.
        if let (Some(index_slot), Some(index_key)) = (index_slot, index_key) {
            self.emit(Kind::IndexSet {
                target: Address::new(self.locals_slot),
                index: Address::new(index_key),
                value: Address::new(index_slot),
            });
        }

        let body = self.fresh_label();
        let empty = self.fresh_label();
        let done = self.fresh_label();

        // The first `IterNext` decides whether the body runs at all. If it
        // exhausts immediately, `alt` is the path; otherwise the body runs and
        // its own `IterNext` either loops or finishes at `done`.
        let first = self.emit(Kind::IterNext {
            addr: Address::new(iter),
            jump: usize::MAX,
            out: Output::keep(Address::new(it_slot)),
        });
        self.pending_jumps.push((first, empty));

        self.place_label(body);

        let saved_it = self.it_slot;
        self.it_slot = Some(it_slot);

        if let Some(handler) = node.properties.get("on_error") {
            let body_end = self.fresh_label();
            self.compile_protected(&node.children, handler, body_end)?;
            self.place_label(body_end);
        } else {
            self.compile_commands(&node.children)?;
        }

        self.it_slot = saved_it;

        if let (Some(index_slot), Some(index_key)) = (index_slot, index_key) {
            let one = self.alloc();
            self.store_int(1, one);

            let next = self.alloc();
            self.arith(
                InstArithmeticOp::Add,
                index_slot,
                one,
                Output::keep(Address::new(next)),
            );

            self.emit(Kind::Copy {
                addr: Address::new(next),
                out: Output::keep(Address::new(index_slot)),
            });

            self.emit(Kind::IndexSet {
                target: Address::new(self.locals_slot),
                index: Address::new(index_key),
                value: Address::new(index_slot),
            });
        }

        let next = self.emit(Kind::IterNext {
            addr: Address::new(iter),
            jump: usize::MAX,
            out: Output::keep(Address::new(it_slot)),
        });
        self.pending_jumps.push((next, done));
        self.jump_to(body);

        self.place_label(empty);

        if let Some(alt) = node.properties.get("alt") {
            self.compile_command_list(alt, "Each.alt")?;
        }

        self.place_label(done);
        self.place_label(end);

        Ok(None)
    }

    fn compile_invoke_function(
        &mut self,
        node: &ObjectNode,
    ) -> Result<Option<usize>, CompileError> {
        let into = self.compile_into_name(node)?.ok_or_else(|| {
            CompileError::new("InvokeFunction.into is required")
                .at(node.name_span_or_whole(), node.span)
        })?;

        let name = string_property(node, "name", "InvokeFunction")?;
        let function = self
            .functions
            .iter()
            .find(|function| function.name == name)
            .cloned()
            .ok_or_else(|| {
                CompileError::new(format!("no Function named `{name}`"))
                    .at(node.name_span_or_whole(), node.span)
            })?;

        let when = self.compile_condition(node)?;
        let skip = when.map(|condition| {
            let label = self.fresh_label();
            self.jump_if_not_to(condition, label);
            label
        });

        let first = self.alloc_n(function.keys.len());
        self.compile_named_arguments(node, &function.keys, &function.defaults, first)?;

        let result = self.alloc();
        let hash = Hash::type_hash(function.path.as_slice());

        let handler = node.properties.get("on_error").cloned().map(|handler| {
            let error_slot = self.alloc();
            let handler_label = self.fresh_label();
            let done = self.fresh_label();
            let push = self.emit(Kind::PushHandler {
                label: usize::MAX,
                out: Address::new(error_slot),
            });
            self.pending_jumps.push((push, handler_label));
            (handler, error_slot, handler_label, done)
        });

        self.emit(Kind::Call {
            hash,
            addr: Address::new(first),
            args: function.keys.len(),
            out: Output::keep(Address::new(result)),
        });
        self.emit(Kind::Await {
            addr: Address::new(result),
            out: Output::keep(Address::new(result)),
        });

        self.emit_into(&into, result)?;

        if let Some((handler, error_slot, handler_label, done)) = handler {
            self.emit(Kind::PopHandler);
            self.jump_to(done);
            self.place_label(handler_label);
            self.compile_handler(&handler, error_slot)?;
            self.place_label(done);
        }

        if let Some(skip) = skip {
            let end = self.fresh_label();
            self.jump_to(end);
            self.place_label(skip);
            let null = self.emit_null();
            self.emit_into(&into, null)?;
            self.place_label(end);
        }

        Ok(Some(result))
    }

    fn compile_invoke_action(&mut self, node: &ObjectNode) -> Result<Option<usize>, CompileError> {
        let name = node
            .properties
            .get("name")
            .or_else(|| node.properties.get("action"))
            .and_then(|value| match &value.kind {
                PropertyValueKind::Literal(LiteralKind::String(name)) => Some(name.clone()),
                _ => None,
            })
            .ok_or_else(|| {
                CompileError::new(format!("{}.name is required", node.name))
                    .at(node.name_span_or_whole(), node.span)
            })?;
        let action = self
            .actions
            .iter()
            .find(|action| action.name == name)
            .cloned()
            .ok_or_else(|| {
                CompileError::new(format!("no Action named `{name}`"))
                    .at(node.name_span_or_whole(), node.span)
            })?;

        let into = self.compile_into_name(node)?;
        let when = self.compile_condition(node)?;
        let skip = when.map(|condition| {
            let label = self.fresh_label();
            self.jump_if_not_to(condition, label);
            label
        });

        let first = self.alloc_n(action.keys.len());
        self.compile_named_arguments(node, &action.keys, &action.defaults, first)?;

        let result = self.alloc();
        let hash = Hash::type_hash([action.name.as_str()]);

        let handler = node.properties.get("on_error").cloned().map(|handler| {
            let error_slot = self.alloc();
            let handler_label = self.fresh_label();
            let done = self.fresh_label();
            let push = self.emit(Kind::PushHandler {
                label: usize::MAX,
                out: Address::new(error_slot),
            });
            self.pending_jumps.push((push, handler_label));
            (handler, error_slot, handler_label, done)
        });

        self.emit(Kind::Call {
            hash,
            addr: Address::new(first),
            args: action.keys.len(),
            out: Output::keep(Address::new(result)),
        });
        self.emit(Kind::Await {
            addr: Address::new(result),
            out: Output::keep(Address::new(result)),
        });

        if let Some(name) = &into {
            self.emit_into(name, result)?;
        }

        if let Some((handler, error_slot, handler_label, done)) = handler {
            self.emit(Kind::PopHandler);
            self.jump_to(done);
            self.place_label(handler_label);
            self.compile_handler(&handler, error_slot)?;
            self.place_label(done);
        }

        if let Some(skip) = skip {
            let end = self.fresh_label();
            self.jump_to(end);
            self.place_label(skip);
            if let Some(name) = &into {
                let null = self.emit_null();
                self.emit_into(name, null)?;
            }
            self.place_label(end);
        }

        Ok(Some(result))
    }

    fn compile_invoke_routine(&mut self, node: &ObjectNode) -> Result<Option<usize>, CompileError> {
        if node.properties.get("into").is_some() {
            return Err(CompileError::new("InvokeRoutine does not produce a value")
                .at(node.name_span_or_whole(), node.span));
        }

        let name = string_property(node, "name", "InvokeRoutine")?;
        let routine = self
            .routines
            .iter()
            .find(|(routine, _)| routine == name)
            .map(|(_, body)| body.clone())
            .ok_or_else(|| {
                CompileError::new(format!("no Routine named `{name}` in this object"))
                    .at(node.name_span_or_whole(), node.span)
            })?;

        let body = routine.children.clone();
        let on_error = node
            .properties
            .get("on_error")
            .or_else(|| routine.properties.get("on_error"))
            .cloned();

        if self.routine_stack.iter().any(|routine| routine == name) {
            return Err(CompileError::new(format!(
                "Routine `{name}` calls itself (directly or indirectly)"
            ))
            .at(node.name_span_or_whole(), node.span));
        }

        let when = self.compile_condition(node)?;
        let end = self.fresh_label();

        if let Some(condition) = when {
            self.jump_if_not_to(condition, end);
        }

        self.routine_stack.push(name.to_owned());

        if let Some(handler) = on_error {
            let body_end = self.fresh_label();
            let result = self.compile_protected(&body, &handler, body_end);
            self.routine_stack.pop();
            result?;
            self.place_label(body_end);
        } else {
            let result = self.compile_commands(&body);
            self.routine_stack.pop();
            result?;
        }

        self.place_label(end);

        Ok(None)
    }

    fn compile_command_list(
        &mut self,
        value: &PropertyValue,
        _what: &str,
    ) -> Result<(), CompileError> {
        let PropertyValueKind::List(items) = &value.kind else {
            return Err(CompileError::new("expected a list of commands").at(value.span, value.span));
        };

        for item in items {
            let PropertyValueKind::Object(command) = &item.kind else {
                return Err(CompileError::new("expected a command object in the list")
                    .at(item.span, item.span));
            };

            self.compile_command(command)?;
        }

        Ok(())
    }

    fn compile_named_arguments(
        &mut self,
        node: &ObjectNode,
        keys: &[String],
        defaults: &[PropertyValue],
        first: usize,
    ) -> Result<(), CompileError> {
        let args = match node.properties.get("args") {
            None => None,
            Some(value) => match &value.kind {
                PropertyValueKind::Object(object) => Some(&object.properties),
                _ => {
                    return Err(
                        CompileError::new(format!("{}.args must be an object", node.name))
                            .at(value.span, value.span),
                    )
                }
            },
        };

        if let Some(args) = args {
            for key in args.keys() {
                if !keys.iter().any(|candidate| candidate == key) {
                    return Err(CompileError::new(format!(
                        "{} has no parameter named `{key}`",
                        node.name
                    ))
                    .at(node.span, node.span));
                }
            }
        }

        for (index, key) in keys.iter().enumerate() {
            let value = args
                .and_then(|args| args.get(key))
                .unwrap_or(&defaults[index]);

            self.compile_property(value, first + index)?;
        }

        Ok(())
    }
    fn compile_object(
        &mut self,
        properties: &Properties,
        span: ParserSpan,
        skip: &[&str],
        out: usize,
    ) -> Result<(), CompileError> {
        let mut entries = properties
            .iter()
            .filter(|property| !skip.contains(&property.key.as_str()))
            .collect::<Vec<_>>();
        entries.sort_by(|a, b| a.key.cmp(&b.key));

        let first = self.alloc_n(entries.len());

        for (index, property) in entries.iter().enumerate() {
            let key = property.key.clone();

            self.with_path(key, |compiler| {
                compiler.compile_property(&property.value, first + index)
            })?;
        }

        let keys = entries
            .iter()
            .map(|property| property.key.clone())
            .collect::<Vec<_>>();

        let slot = self.unit.insert_object_keys(keys);

        self.emit_at(
            span,
            Kind::Object {
                addr: Address::new(first),
                slot,
                out: Output::keep(Address::new(out)),
            },
        );

        Ok(())
    }

    fn compile_property(
        &mut self,
        value: &PropertyValue,
        out_slot: usize,
    ) -> Result<(), CompileError> {
        self.with_span(value.span, |compiler| {
            compiler.compile_property_inner(value, out_slot)
        })
    }

    fn compile_property_inner(
        &mut self,
        value: &PropertyValue,
        out_slot: usize,
    ) -> Result<(), CompileError> {
        match &value.kind {
            PropertyValueKind::Literal(literal) => {
                self.load_literal(literal, out_slot);
                Ok(())
            }
            PropertyValueKind::List(items) => self.compile_list(items, value.span, out_slot),
            PropertyValueKind::Object(object) => {
                if object.name == "Match" {
                    return self.compile_match(object, out_slot);
                }

                if object.name == "LocalValue" {
                    return self.compile_local_value(object, out_slot);
                }

                if object.name == "Expr" {
                    return self.compile_legacy_expr(object, out_slot);
                }

                if object.name == "Format" {
                    return self.compile_legacy_format(object, out_slot);
                }

                // A value is built from properties only, so children here are
                // not data the compiler can produce — they used to be dropped,
                // which made a nested block disappear without a word.
                if let Some(child) = object.children.first() {
                    return Err(CompileError::new(format!(
                        "an object used as a value cannot contain `{}`; put the commands in a command position or a list",
                        child.name
                    ))
                    .at(child.name_span_or_whole(), child.span));
                }

                self.compile_object(&object.properties, object.span, &[], out_slot)
            }
            PropertyValueKind::Expression(expr) => self.compile_expr(expr, out_slot),
        }
    }

    /// `Expr { expr: "it.done" }`: the string is parsed as the same expression
    /// syntax `{{ it.done }}` uses, then compiled by the one expression path.
    fn compile_legacy_expr(
        &mut self,
        object: &ObjectNode,
        out_slot: usize,
    ) -> Result<(), CompileError> {
        let Some(value) = object.properties.get("expr") else {
            return Err(CompileError::new("Expr.expr is required")
                .at(object.name_span_or_whole(), object.span));
        };
        let PropertyValueKind::Literal(LiteralKind::String(text)) = &value.kind else {
            return Err(
                CompileError::new("Expr.expr must be a string literal").at(value.span, value.span)
            );
        };

        let expression = parse_legacy_expression(text).map_err(|message| {
            CompileError::new(format!("Expr.expr is not a valid expression: {message}"))
                .at(value.span, value.span)
        })?;
        self.compile_expr(&expression, out_slot)
    }

    /// `Format { format: "Hello {it.name}" }`: named placeholders, expanded by
    /// concatenating the `str` of each value. `{{` and `}}` are literal braces.
    fn compile_legacy_format(
        &mut self,
        object: &ObjectNode,
        out_slot: usize,
    ) -> Result<(), CompileError> {
        let Some(value) = object.properties.get("format") else {
            return Err(CompileError::new("Format.format is required")
                .at(object.name_span_or_whole(), object.span));
        };
        let PropertyValueKind::Literal(LiteralKind::String(template)) = &value.kind else {
            return Err(CompileError::new("Format.format must be a string literal")
                .at(value.span, value.span));
        };

        let parts = parse_template(template).map_err(|message| {
            CompileError::new(format!("Format.format is invalid: {message}"))
                .at(value.span, value.span)
        })?;

        if parts.is_empty() {
            self.load_literal(&LiteralKind::String(std::string::String::new()), out_slot);
            return Ok(());
        }

        let count = parts.len();
        let slots = self.alloc_n(count);
        let mut size_hint = 0usize;
        for (index, part) in parts.into_iter().enumerate() {
            let slot = slots + index;
            match part {
                TemplatePart::Text(text) => {
                    size_hint += text.len();
                    let string = self.unit.insert_string(text);
                    self.emit(Kind::String {
                        slot: string,
                        out: Output::keep(Address::new(slot)),
                    });
                }
                TemplatePart::Path(path) => {
                    let expression = parse_legacy_expression(&path).map_err(|message| {
                        CompileError::new(format!(
                            "Format placeholder `{{{path}}}` is invalid: {message}"
                        ))
                        .at(value.span, value.span)
                    })?;
                    let raw = self.alloc();
                    self.compile_expr(&expression, raw)?;
                    self.emit_builtin("str", &[raw], slot);
                }
            }
        }

        self.emit(Kind::StringConcat {
            addr: Address::new(slots),
            len: count,
            size_hint,
            out: Output::keep(Address::new(out_slot)),
        });
        Ok(())
    }

    fn compile_local_value(
        &mut self,
        object: &ObjectNode,
        out_slot: usize,
    ) -> Result<(), CompileError> {
        let Some(field) = object.properties.get("field") else {
            return Err(CompileError::new("LocalValue.field is required")
                .at(object.name_span_or_whole(), object.span));
        };

        let PropertyValueKind::Literal(LiteralKind::String(path)) = &field.kind else {
            return Err(
                CompileError::new("LocalValue.field must be a string literal")
                    .at(field.span, field.span),
            );
        };

        let mut current = self.alloc();
        self.emit(Kind::Copy {
            addr: Address::new(self.locals_slot),
            out: Output::keep(Address::new(current)),
        });

        for segment in path.split('.') {
            let next = self.alloc();
            let keys = self.unit.insert_object_keys(vec![segment.to_owned()]);
            self.emit(Kind::ObjectIndexGetAt {
                addr: Address::new(current),
                slot: keys,
                index: 0,
                out: Output::keep(Address::new(next)),
            });
            current = next;
        }

        self.emit(Kind::Copy {
            addr: Address::new(current),
            out: Output::keep(Address::new(out_slot)),
        });

        Ok(())
    }

    fn compile_match(&mut self, object: &ObjectNode, out_slot: usize) -> Result<(), CompileError> {
        let Some(value) = object.properties.get("value") else {
            return Err(CompileError::new("Match.value is required")
                .at(object.name_span_or_whole(), object.span));
        };

        let selector = self.alloc();
        self.compile_property(value, selector)?;

        let end = self.fresh_label();

        for child in &object.children {
            if child.name != "CaseValue" {
                return Err(CompileError::new(format!(
                    "Match only contains CaseValue, found `{}`",
                    child.name
                ))
                .at(child.name_span_or_whole(), child.span));
            }

            let Some(case) = child.properties.get("case") else {
                return Err(CompileError::new("CaseValue.case is required")
                    .at(child.name_span_or_whole(), child.span));
            };
            let Some(result) = child.properties.get("value") else {
                return Err(CompileError::new("CaseValue.value is required")
                    .at(child.name_span_or_whole(), child.span));
            };

            let case_slot = self.alloc();
            self.compile_property(case, case_slot)?;

            let equal = self.alloc();
            self.op(
                InstOp::Eq,
                selector,
                case_slot,
                Output::keep(Address::new(equal)),
            );

            let next = self.fresh_label();
            self.jump_if_not_to(equal, next);

            self.compile_property(result, out_slot)?;
            self.jump_to(end);
            self.place_label(next);
        }

        match object.properties.get("default") {
            Some(default) => self.compile_property(default, out_slot)?,
            None => {
                let null = self.emit_null();
                self.emit(Kind::Copy {
                    addr: Address::new(null),
                    out: Output::keep(Address::new(out_slot)),
                });
            }
        }

        self.place_label(end);
        Ok(())
    }

    fn compile_list(
        &mut self,
        items: &[PropertyValue],
        span: ParserSpan,
        out_slot: usize,
    ) -> Result<(), CompileError> {
        let first = self.alloc_n(items.len());

        for (index, item) in items.iter().enumerate() {
            self.compile_property(item, first + index)?;
        }

        self.emit_at(
            span,
            Kind::Vec {
                addr: Address::new(first),
                count: items.len(),
                out: Output::keep(Address::new(out_slot)),
            },
        );

        Ok(())
    }

    fn compile_expr(&mut self, expr: &Expr, out_slot: usize) -> Result<(), CompileError> {
        self.with_span(expr.span, |compiler| {
            compiler.compile_expr_inner(expr, out_slot)
        })
    }

    fn compile_expr_inner(&mut self, expr: &Expr, out_slot: usize) -> Result<(), CompileError> {
        let out = Output::keep(Address::new(out_slot));

        match &expr.kind {
            ExprKind::Literal(literal) => {
                self.load_literal(literal, out_slot);
                Ok(())
            }
            ExprKind::Grouping(inner) => self.compile_expr(inner, out_slot),
            ExprKind::List(items) => {
                let first = self.alloc_n(items.len());

                for (index, item) in items.iter().enumerate() {
                    self.compile_expr(item, first + index)?;
                }

                self.emit_at(
                    expr.span,
                    Kind::Vec {
                        addr: Address::new(first),
                        count: items.len(),
                        out,
                    },
                );

                Ok(())
            }
            ExprKind::Variable(name) => match name.as_str() {
                "locals" => {
                    self.emit(Kind::Copy {
                        addr: Address::new(self.locals_slot),
                        out,
                    });
                    Ok(())
                }
                "error" => match self.error_slot {
                    Some(slot) => {
                        self.emit(Kind::Copy {
                            addr: Address::new(slot),
                            out,
                        });
                        Ok(())
                    }
                    None => Err(
                        CompileError::new("`error` is only available inside on_error")
                            .at(expr.span, expr.span),
                    ),
                },
                "user" => {
                    self.emit(Kind::GlobalGet {
                        slot: self.user_slot,
                        out,
                    });
                    Ok(())
                }
                "event" => {
                    self.emit(Kind::GlobalGet {
                        slot: self.event_slot,
                        out,
                    });
                    Ok(())
                }
                "effects" => {
                    self.emit(Kind::GlobalGet {
                        slot: self.effects_slot,
                        out,
                    });
                    Ok(())
                }
                "meta" | "values" => {
                    let event = self.alloc();
                    self.emit(Kind::GlobalGet {
                        slot: self.event_slot,
                        out: Output::keep(Address::new(event)),
                    });
                    let keys = self.unit.insert_object_keys(vec![name.to_owned()]);
                    self.emit(Kind::ObjectIndexGetAt {
                        addr: Address::new(event),
                        slot: keys,
                        index: 0,
                        out,
                    });
                    Ok(())
                }
                "it_index" => match self.it_index_slot {
                    Some(slot) => {
                        self.emit(Kind::Copy {
                            addr: Address::new(slot),
                            out,
                        });
                        Ok(())
                    }
                    None => Err(
                        CompileError::new("`it_index` is only available inside Foreach")
                            .at(expr.span, expr.span),
                    ),
                },
                "it" => match self.it_slot {
                    Some(slot) => {
                        self.emit(Kind::Copy {
                            addr: Address::new(slot),
                            out,
                        });
                        Ok(())
                    }
                    None => Err(CompileError::new(
                        "`it` is only available inside Each/Foreach/Query.filter",
                    )
                    .at(expr.span, expr.span)),
                },
                other => Err(CompileError::new(format!("unknown variable `{other}`"))
                    .at(expr.span, expr.span)),
            },
            ExprKind::Get(base, field) => {
                let base_slot = self.alloc();
                self.compile_expr(base, base_slot)?;

                let slot = self.unit.insert_object_keys(vec![field.clone()]);

                self.emit(Kind::ObjectIndexGetAt {
                    addr: Address::new(base_slot),
                    slot,
                    index: 0,
                    out,
                });

                Ok(())
            }
            ExprKind::ListGet(base, index) => {
                let base_slot = self.alloc();
                self.compile_expr(base, base_slot)?;

                let index_slot = self.alloc();
                self.compile_expr(index, index_slot)?;

                self.emit(Kind::IndexGet {
                    target: Address::new(base_slot),
                    index: Address::new(index_slot),
                    out,
                });

                Ok(())
            }
            ExprKind::Is(value, name) | ExprKind::As(value, name) => {
                // A type name which is not a type is a typo, not a runtime
                // question: `value is nope` would otherwise answer `false`
                // for ever.
                if !hola_bytecode::convert::is_type_name(name) {
                    return Err(CompileError::new(format!("unknown type name `{name}`"))
                        .at(expr.span, expr.span));
                }

                // `number` asks "is this numeric at all", which a conversion
                // cannot answer: `as number` used to mean `as float`, and
                // `str(1 as float)` is "1" — indistinguishable from an int.
                if matches!(expr.kind, ExprKind::As(..)) && name == "number" {
                    return Err(CompileError::new(
                        "`as` needs a concrete type: write `as int` or `as float` (`number` only asks whether a value is numeric)",
                    )
                    .at(expr.span, expr.span));
                }

                // The type name travels as a string value, which is what the
                // instruction compares against (`InstOp::Is`/`As` take it as an
                // ordinary operand, not as an immediate).
                let value_slot = self.alloc();
                self.compile_expr(value, value_slot)?;

                let name_slot = self.alloc();
                let slot = self.unit.insert_string(name.clone());

                self.emit(Kind::String {
                    slot,
                    out: Output::keep(Address::new(name_slot)),
                });

                let operator = match expr.kind {
                    ExprKind::Is(..) => InstOp::Is,
                    _ => InstOp::As,
                };

                self.op(operator, value_slot, name_slot, out);
                Ok(())
            }
            ExprKind::OptionalGet(base, field) => {
                // `base?.field` is `.` with a check: `null` base gives `null`
                // and the access is skipped (`expressions.md` §5.2). The slot is
                // filled with `null` first so the skipped path still has an
                // answer.
                let base_slot = self.alloc();
                self.compile_expr(base, base_slot)?;

                self.emit(Kind::Store {
                    value: InstValue::Null,
                    out,
                });

                let end = self.fresh_label();
                self.jump_if_null_to(base_slot, end);

                let slot = self.unit.insert_object_keys(vec![field.clone()]);

                self.emit(Kind::ObjectIndexGetAt {
                    addr: Address::new(base_slot),
                    slot,
                    index: 0,
                    out,
                });

                self.place_label(end);
                Ok(())
            }
            ExprKind::Slice(target, start, end) => {
                let target_slot = self.alloc();
                self.compile_expr(target, target_slot)?;

                let bound = |compiler: &mut Self,
                             bound: &Option<Box<Expr>>|
                 -> Result<Option<Address>, CompileError> {
                    let Some(bound) = bound else {
                        return Ok(None);
                    };

                    let slot = compiler.alloc();
                    compiler.compile_expr(bound, slot)?;
                    Ok(Some(Address::new(slot)))
                };

                let start = bound(self, start)?;
                let end = bound(self, end)?;

                self.emit(Kind::IndexSlice {
                    target: Address::new(target_slot),
                    start,
                    end,
                    out,
                });

                Ok(())
            }
            ExprKind::Unary(operator, inner) => {
                let value = self.alloc();
                self.compile_expr(inner, value)?;

                match operator {
                    UnaryOperator::Not => {
                        self.emit(Kind::Not {
                            addr: Address::new(value),
                            out,
                        });
                    }
                    UnaryOperator::Negate => {
                        self.emit(Kind::Neg {
                            addr: Address::new(value),
                            out,
                        });
                    }
                }

                Ok(())
            }
            ExprKind::Logical(left, operator, right) => {
                // `&&` / `||` short-circuit (`docs/hola/expressions.md` §5.4)
                // and always produce a boolean, so the right-hand side is only
                // compiled into the taken path.
                let lhs = self.alloc();
                self.compile_expr(left, lhs)?;

                let end = self.fresh_label();

                match operator {
                    LogicalOperator::And => {
                        let is_false = self.fresh_label();

                        self.jump_if_not_to(lhs, is_false);

                        let rhs = self.alloc();
                        self.compile_expr(right, rhs)?;
                        self.jump_if_not_to(rhs, is_false);

                        self.store_bool(true, out_slot);
                        self.jump_to(end);
                        self.place_label(is_false);
                        self.store_bool(false, out_slot);
                    }
                    LogicalOperator::Or => {
                        let is_true = self.fresh_label();

                        self.jump_if_to(lhs, is_true);

                        let rhs = self.alloc();
                        self.compile_expr(right, rhs)?;
                        self.jump_if_to(rhs, is_true);

                        self.store_bool(false, out_slot);
                        self.jump_to(end);
                        self.place_label(is_true);
                        self.store_bool(true, out_slot);
                    }
                }

                self.place_label(end);
                Ok(())
            }
            ExprKind::Binary(left, operator, right) => {
                let lhs = self.alloc();
                self.compile_expr(left, lhs)?;

                let rhs = self.alloc();
                self.compile_expr(right, rhs)?;

                match operator {
                    BinaryOperator::Add => self.arith(InstArithmeticOp::Add, lhs, rhs, out),
                    BinaryOperator::Subtract => self.arith(InstArithmeticOp::Sub, lhs, rhs, out),
                    BinaryOperator::Multiply => self.arith(InstArithmeticOp::Mul, lhs, rhs, out),
                    BinaryOperator::Divide => {
                        // `/` is true division. The VM decides the result
                        // representation: int/bigint/decimal divide to a
                        // decimal, float to a float (§9.2–§9.4).
                        self.arith(InstArithmeticOp::Div, lhs, rhs, out);
                    }
                    BinaryOperator::Modulo => {
                        self.arith(InstArithmeticOp::Rem, lhs, rhs, out);
                    }
                    BinaryOperator::Power => {
                        self.arith(InstArithmeticOp::Pow, lhs, rhs, out);
                    }
                    BinaryOperator::In => {
                        self.op(InstOp::In, lhs, rhs, out);
                    }
                    BinaryOperator::Equal => self.op(InstOp::Eq, lhs, rhs, out),
                    BinaryOperator::NotEqual => self.op(InstOp::Neq, lhs, rhs, out),
                    BinaryOperator::Less => self.op(InstOp::Lt, lhs, rhs, out),
                    BinaryOperator::LessEqual => self.op(InstOp::Le, lhs, rhs, out),
                    BinaryOperator::Greater => self.op(InstOp::Gt, lhs, rhs, out),
                    BinaryOperator::GreaterEqual => self.op(InstOp::Ge, lhs, rhs, out),
                }

                Ok(())
            }
            ExprKind::Conditional(condition, then, other) => {
                // Lazy: only the taken branch is evaluated.
                let cond = self.alloc();
                self.compile_expr(condition, cond)?;

                let other_label = self.fresh_label();
                let end = self.fresh_label();

                self.jump_if_not_to(cond, other_label);

                self.compile_expr(then, out_slot)?;
                self.jump_to(end);

                self.place_label(other_label);
                self.compile_expr(other, out_slot)?;

                self.place_label(end);
                Ok(())
            }
            ExprKind::Coalesce(left, right) => {
                // `left ?? right`: `left` unless it is `null`, and `right` is
                // only evaluated when it is.
                let lhs = self.alloc();
                self.compile_expr(left, lhs)?;

                let null_label = self.fresh_label();
                let end = self.fresh_label();

                self.jump_if_null_to(lhs, null_label);
                self.emit(Kind::Copy {
                    addr: Address::new(lhs),
                    out,
                });
                self.jump_to(end);

                self.place_label(null_label);
                self.compile_expr(right, out_slot)?;

                self.place_label(end);
                Ok(())
            }
            ExprKind::Call(callee, args) => {
                // A call is lowered like a command: the callee's dotted name is
                // hashed into a `Call`, and the runtime decides whether
                // anything answers to it. The compiler knows no function names,
                // so adding `fn.today` is a host change only.
                let path = call_path(callee).ok_or_else(|| {
                    CompileError::new(
                        "only a name or a dotted name can be called, such as `len(x)` or `fn.now()`",
                    )
                    .at(expr.span, expr.span)
                })?;

                let name = path.join(".");

                if matches!(
                    name.as_str(),
                    "map"
                        | "filter"
                        | "reduce"
                        | "any"
                        | "all"
                        | "fn.map"
                        | "fn.filter"
                        | "fn.reduce"
                        | "fn.any"
                        | "fn.all"
                ) {
                    return self.compile_higher_order(&name, args, out, expr.span);
                }

                if let Some(function) = self
                    .functions
                    .iter()
                    .find(|function| function.name == name)
                    .cloned()
                {
                    if args.len() > function.keys.len() {
                        return Err(CompileError::new(format!(
                            "`{name}` takes {} argument(s), found {}",
                            function.keys.len(),
                            args.len()
                        ))
                        .at(expr.span, expr.span));
                    }

                    let first = self.alloc_n(function.keys.len());

                    self.with_path(name.clone(), |compiler| {
                        for index in 0..function.keys.len() {
                            if let Some(argument) = args.get(index) {
                                compiler.compile_expr(argument, first + index)?;
                            } else {
                                compiler
                                    .compile_property(&function.defaults[index], first + index)?;
                            }
                        }

                        let hash = Hash::type_hash(function.path.as_slice());
                        compiler.unit.set_name(hash, function.name.clone());
                        compiler.emit(Kind::Call {
                            hash,
                            addr: Address::new(first),
                            args: function.keys.len(),
                            out,
                        });

                        Ok::<(), CompileError>(())
                    })?;

                    return Ok(());
                }

                self.resolve(&name, expr.span)?;

                // A literal pattern is checked here, where a line and column
                // exist. A dynamic pattern is checked by the handler and
                // reports the same stable code (`values.md` §7.5/§7.8).
                if matches!(path.as_slice(), ["matches"] | ["fn", "matches"]) {
                    if let Some(argument) = args.get(1) {
                        if let ExprKind::Literal(LiteralKind::String(pattern)) = &argument.kind {
                            hola_bytecode::regex::validate(pattern).map_err(|error| {
                                CompileError::new(error.code()).at(argument.span, argument.span)
                            })?;
                        }
                    }
                }

                let hash = Hash::type_hash(path.as_slice());

                // Recorded so a call to something absent reads
                // "no function named `fn.now`" instead of a hash.
                self.unit.set_name(hash, path.join("."));

                let first = self.alloc_n(args.len());

                // The whole call sits under the callee's name, so a failure
                // inside it reads `Program.body.ConsoleOut.text.len` rather
                // than stopping at the property which contained the call.
                self.with_path(path.join("."), |compiler| {
                    for (index, arg) in args.iter().enumerate() {
                        compiler.compile_expr(arg, first + index)?;
                    }

                    // HOLA has no `async` syntax, so a *command* is awaited
                    // implicitly; a call is a pure function returning a value,
                    // and awaiting it would only add an instruction
                    // (`vm-async.md` §3).
                    compiler.emit(Kind::Call {
                        hash,
                        addr: Address::new(first),
                        args: args.len(),
                        out,
                    });

                    Ok(())
                })
            }
        }
    }

    /// Lower `map` / `filter` / `reduce` / `any` / `all` over a named
    /// `Function` (values.md §4). The name is static, so the loop and the call
    /// are emitted here instead of looking the function up at run time.
    fn compile_higher_order(
        &mut self,
        name: &str,
        args: &[Expr],
        out: Output,
        span: hola_parser::ast::Span,
    ) -> Result<(), CompileError> {
        let bare = name.strip_prefix("fn.").unwrap_or(name);
        let reduce = bare == "reduce";
        let expected = if reduce { 3 } else { 2 };

        if args.len() != expected {
            return Err(CompileError::new(format!(
                "`{name}` takes {expected} argument(s), found {}",
                args.len()
            ))
            .at(span, span));
        }

        let function_name = match &args[1].kind {
            ExprKind::Literal(LiteralKind::String(name)) => name.clone(),
            _ => {
                return Err(CompileError::new(format!(
                    "`{name}` requires a Function name as its second argument"
                ))
                .at(args[1].span, args[1].span))
            }
        };

        let Some(function) = self
            .functions
            .iter()
            .find(|function| function.name == function_name)
            .cloned()
        else {
            return Err(
                CompileError::new(format!("no function named `{function_name}`"))
                    .at(args[1].span, args[1].span),
            );
        };

        let source = self.alloc();
        self.compile_expr(&args[0], source)?;

        let result = self.alloc();
        match bare {
            "map" | "filter" | "reduce" => {
                self.emit(Kind::Vec {
                    addr: Address::ZERO,
                    count: 0,
                    out: Output::keep(Address::new(result)),
                });
            }
            "any" => self.store_bool(false, result),
            "all" => self.store_bool(true, result),
            _ => unreachable!(),
        }

        let mut acc = None;
        if reduce {
            acc = Some(self.alloc());
            self.compile_expr(&args[2], acc.expect("just allocated"))?;
        }

        let iter = self.alloc();
        self.emit(Kind::IterNew {
            source: Address::new(source),
            out: Output::keep(Address::new(iter)),
        });

        let item = self.alloc();
        let index = self.alloc();
        self.store_int(0, index);

        let loop_start = self.fresh_label();
        let next = self.fresh_label();
        let done = self.fresh_label();

        self.place_label(loop_start);
        let iter_next = self.emit(Kind::IterNext {
            addr: Address::new(iter),
            jump: usize::MAX,
            out: Output::keep(Address::new(item)),
        });
        self.pending_jumps.push((iter_next, done));

        let first = self.alloc_n(function.keys.len());
        for (position, key) in function.keys.iter().enumerate() {
            let slot = first + position;
            match (key.as_str(), acc) {
                ("item", _) => {
                    self.emit(Kind::Copy {
                        addr: Address::new(item),
                        out: Output::keep(Address::new(slot)),
                    });
                }
                ("index", _) => {
                    self.emit(Kind::Copy {
                        addr: Address::new(index),
                        out: Output::keep(Address::new(slot)),
                    });
                }
                ("acc", Some(acc)) => {
                    self.emit(Kind::Copy {
                        addr: Address::new(acc),
                        out: Output::keep(Address::new(slot)),
                    });
                }
                _ => {
                    self.compile_property(&function.defaults[position], slot)?;
                }
            }
        }

        let hash = Hash::type_hash(function.path.as_slice());
        self.unit.set_name(hash, function.name.clone());
        let called = self.alloc();
        self.emit(Kind::Call {
            hash,
            addr: Address::new(first),
            args: function.keys.len(),
            out: Output::keep(Address::new(called)),
        });

        match bare {
            "map" => {
                self.emit(Kind::VecPush {
                    target: Address::new(result),
                    value: Address::new(called),
                });
            }
            "filter" => {
                self.jump_if_not_to(called, next);
                self.emit(Kind::VecPush {
                    target: Address::new(result),
                    value: Address::new(item),
                });
            }
            "reduce" => {
                self.emit(Kind::Copy {
                    addr: Address::new(called),
                    out: Output::keep(Address::new(acc.expect("reduce has an accumulator"))),
                });
            }
            "any" => {
                self.jump_if_not_to(called, next);
                self.store_bool(true, result);
                self.jump_to(done);
            }
            "all" => {
                self.jump_if_to(called, next);
                self.store_bool(false, result);
                self.jump_to(done);
            }
            _ => unreachable!(),
        }

        self.place_label(next);
        let one = self.alloc();
        self.store_int(1, one);
        let incremented = self.alloc();
        self.arith(
            InstArithmeticOp::Add,
            index,
            one,
            Output::keep(Address::new(incremented)),
        );
        self.emit(Kind::Copy {
            addr: Address::new(incremented),
            out: Output::keep(Address::new(index)),
        });
        self.jump_to(loop_start);

        self.place_label(done);

        if bare == "reduce" {
            self.emit(Kind::Copy {
                addr: Address::new(acc.expect("reduce has an accumulator")),
                out,
            });
        } else {
            self.emit(Kind::Copy {
                addr: Address::new(result),
                out,
            });
        }

        Ok(())
    }

    /// Check that `name` is something a program may call.
    ///
    /// The registry is what the host declared it installs, so `fn.nope` or a
    /// command nobody implements is reported here — where it is written, with a
    /// line and a column — instead of the first time that line runs.
    fn resolve(&self, name: &str, span: hola_parser::ast::Span) -> Result<(), CompileError> {
        resolve_name(self.registry, name, span)
    }

    fn arith(&mut self, op: InstArithmeticOp, a: usize, b: usize, out: Output) {
        self.emit(Kind::Arithmetic {
            op,
            a: Address::new(a),
            b: Address::new(b),
            out,
        });
    }

    fn op(&mut self, op: InstOp, a: usize, b: usize, out: Output) {
        self.emit(Kind::Op {
            op,
            a: Address::new(a),
            b: Address::new(b),
            out,
        });
    }

    // -- labels and forward jumps -----------------------------------------

    fn fresh_label(&mut self) -> u32 {
        let label = self.next_label;
        self.next_label += 1;
        label
    }

    fn place_label(&mut self, label: u32) {
        let ip = self.unit.instructions_len();
        self.labels.push((label, ip));
    }

    fn jump_to(&mut self, label: u32) {
        let ip = self.emit(Kind::Jump { jump: usize::MAX });
        self.pending_jumps.push((ip, label));
    }

    fn jump_if_to(&mut self, cond: usize, label: u32) {
        let ip = self.emit(Kind::JumpIf {
            cond: Address::new(cond),
            jump: usize::MAX,
        });
        self.pending_jumps.push((ip, label));
    }

    fn jump_if_null_to(&mut self, cond: usize, label: u32) {
        let ip = self.emit(Kind::JumpIfNull {
            cond: Address::new(cond),
            jump: usize::MAX,
        });
        self.pending_jumps.push((ip, label));
    }

    fn jump_if_not_to(&mut self, cond: usize, label: u32) {
        let ip = self.emit(Kind::JumpIfNot {
            cond: Address::new(cond),
            jump: usize::MAX,
        });
        self.pending_jumps.push((ip, label));
    }

    /// Resolve every pending jump to the instruction its label was placed at.
    fn patch_jumps(&mut self) {
        for (ip, label) in std::mem::take(&mut self.pending_jumps) {
            let target = self
                .labels
                .iter()
                .find(|(candidate, _)| *candidate == label)
                .map(|(_, ip)| *ip)
                .unwrap_or_else(|| panic!("label {label} was never placed"));

            let kind = match self.unit.instruction_at(ip).unwrap().unwrap().0.kind {
                Kind::Jump { .. } => Kind::Jump { jump: target },
                Kind::JumpIf { cond, .. } => Kind::JumpIf { cond, jump: target },
                Kind::JumpIfNot { cond, .. } => Kind::JumpIfNot { cond, jump: target },
                Kind::JumpIfNull { cond, .. } => Kind::JumpIfNull { cond, jump: target },
                Kind::IterNext { addr, out, .. } => Kind::IterNext {
                    addr,
                    jump: target,
                    out,
                },
                Kind::PushHandler { out, .. } => Kind::PushHandler { label: target, out },
                other => panic!("cannot patch a non-jump instruction: {other:?}"),
            };

            self.unit.replace_instruction(ip, Inst::new(kind));
        }

        self.labels.clear();
    }

    fn store_bool(&mut self, value: bool, out_slot: usize) {
        self.emit(Kind::Store {
            value: InstValue::Bool(value),
            out: Output::keep(Address::new(out_slot)),
        });
    }

    fn store_int(&mut self, value: i64, out_slot: usize) {
        self.emit(Kind::Store {
            value: InstValue::Signed(value),
            out: Output::keep(Address::new(out_slot)),
        });
    }

    fn alloc(&mut self) -> usize {
        let slot = self.next_slot;
        self.next_slot += 1;
        slot
    }

    /// Reserve `count` contiguous slots.
    fn alloc_n(&mut self, count: usize) -> usize {
        let first = self.next_slot;
        self.next_slot += count;
        first
    }

    /// Run `f` with the current span set, restoring it afterwards.
    ///
    /// Every AST boundary uses this, so an instruction emitted after a nested
    /// expression still points at the construct it belongs to rather than at
    /// the last leaf that was compiled.
    fn with_span<T>(&mut self, span: ParserSpan, f: impl FnOnce(&mut Self) -> T) -> T {
        let saved = self.span;
        self.span = span;
        let result = f(self);
        self.span = saved;
        result
    }

    fn emit(&mut self, kind: Kind) -> usize {
        self.emit_at(self.span, kind)
    }

    fn emit_at(&mut self, span: ParserSpan, kind: Kind) -> usize {
        let ip = self.unit.instructions_len();
        let location = self.path.join(".");

        self.unit.push_instruction(Inst::new(kind));
        self.unit.set_location(ip, location);
        self.unit.set_span_in(
            ip,
            self.file,
            CoreSpan::new(span.start.0 as usize, span.end.0 as usize),
        );
        ip
    }

    fn load_literal(&mut self, literal: &LiteralKind, out_slot: usize) {
        let out = Output::keep(Address::new(out_slot));

        let value = match literal {
            // A colour literal is carried as a string until the language has a
            // colour type; this matches the old compiler's behaviour.
            LiteralKind::String(value) | LiteralKind::Color(value) => {
                let slot = self.unit.insert_string(value);
                self.emit(Kind::String { slot, out });
                return;
            }
            LiteralKind::Number(NumberValue::Int(value)) => InstValue::Signed(*value),
            LiteralKind::Number(NumberValue::BigInt(value)) => {
                // Canonical text: `0001` and `1` are the same constant, and
                // display cannot show a leading zero the number does not have.
                let value = hola_bytecode::value::bigint::BigIntValue::parse(value)
                    .expect("the tokenizer produced digits")
                    .to_string();
                let hash = self.unit.insert_constant(ConstValue::BigInt(value));
                self.emit(Kind::Constant {
                    hash,
                    out: Output::keep(Address::new(out_slot)),
                });
                return;
            }
            LiteralKind::Number(NumberValue::Decimal(value)) => {
                // Parsing removes leading zeros but keeps the written scale:
                // `012.50` is the constant `12.50`.
                let value = hola_bytecode::value::decimal::DecimalValue::parse(value)
                    .expect("the tokenizer produced a decimal")
                    .to_string();
                let hash = self.unit.insert_constant(ConstValue::Decimal(value));
                self.emit(Kind::Constant {
                    hash,
                    out: Output::keep(Address::new(out_slot)),
                });
                return;
            }
            // A float value a host or test constructed directly; the language
            // has no float literal.
            LiteralKind::Number(NumberValue::Float(value)) => InstValue::Float(*value),
            LiteralKind::Bool(value) => InstValue::Bool(*value),
            LiteralKind::Null => InstValue::Null,
        };

        self.emit(Kind::Store { value, out });
    }
}

/// The shared call-site check used by the compiler and the editor's semantic
/// pass. Keeping one implementation means the squiggle and the compile error
/// cannot disagree.
pub(crate) fn resolve_name(
    registry: &FunctionRegistry,
    name: &str,
    span: hola_parser::ast::Span,
) -> Result<(), CompileError> {
    if registry.allows(name) {
        return Ok(());
    }

    // A name the language documents but the host does not install is a
    // different problem from a typo: say which one it is, and where the
    // missing half is defined. The registry is the one table both the
    // compiler and the status document are checked against.
    if let Some(object) = hola_bytecode::registry::find(name) {
        match object.status {
            hola_bytecode::registry::Status::Specified => {
                return Err(CompileError::new(format!(
                    "`{name}` is specified but not implemented yet ({} {})",
                    object.doc, object.section
                ))
                .at(span, span));
            }
            hola_bytecode::registry::Status::Undecided => {
                return Err(CompileError::new(format!(
                    "`{name}` is named in the design but not defined yet ({} {})",
                    object.doc, object.section
                ))
                .at(span, span));
            }
            hola_bytecode::registry::Status::Implemented => {}
        }
    }

    let known = registry.iter().collect::<Vec<_>>();

    // A message which lists everything is unreadable once a host has a
    // hundred objects; name the neighbours instead.
    let suggestions = known
        .iter()
        .filter(|candidate| candidate.starts_with(name) || name.starts_with(**candidate))
        .take(3)
        .copied()
        .collect::<Vec<_>>();

    let mut message = format!("no function named `{name}`");

    if !suggestions.is_empty() {
        message.push_str(&format!(" (did you mean {}?)", suggestions.join(", ")));
    }

    Err(CompileError::new(message).at(span, span))
}

/// The dotted name a call site refers to, e.g. `["fn", "len"]`.
///
/// `Get` is how the parser spells `fn.len` in a call position, so a chain of
/// them is a path rather than a field read.
fn call_path(callee: &Expr) -> Option<Vec<&str>> {
    match &callee.kind {
        ExprKind::Variable(name) => Some(vec![name.as_str()]),
        ExprKind::Get(base, field) => {
            let mut path = call_path(base)?;
            path.push(field.as_str());
            Some(path)
        }
        _ => None,
    }
}

fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();

    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }

    chars.all(|value| value.is_ascii_alphanumeric() || value == '_')
}

// The constant pool is part of the contract but the current lowering only needs
// inline literals and static strings; this keeps the import honest until a
// property needs a composite constant.
const _: fn(ConstValue) = |_| {};
