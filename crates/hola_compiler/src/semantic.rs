//! Semantic checks that do not need an entry point.
//!
//! `compile_sources` checks the same calls while it lowers, but it also
//! requires a `Program`/Page and builds bytecode. The editor has neither: it
//! has a half-written document and wants squiggles. This pass walks the AST and
//! reuses the compiler's call-site check, so a name the editor accepts is a
//! name the compiler accepts.
//!
//! Scope: calls in `{{ ... }}`, application-declared `Function` names,
//! unknown top-level declarations, command names in command position, and
//! properties of objects whose shape is closed ([`crate::schema`]). UI object
//! types are open by design, so they are never checked for an unknown name or
//! property here.

use std::collections::BTreeMap;

use hola_parser::ast::{AstRoot, Expr, ExprKind, ObjectNode, PropertyValue, PropertyValueKind};

use crate::compiler::resolve_name;
use crate::schema;
use crate::{CompileError, FunctionRegistry};

/// Names the compiler lowers itself instead of dispatching to a host function.
const COMPILER_LOWERED_CALLS: &[&str] = &[
    "map",
    "fn.map",
    "filter",
    "fn.filter",
    "reduce",
    "fn.reduce",
    "any",
    "fn.any",
    "all",
    "fn.all",
];

/// Check calls, object names in command position, and closed property lists.
///
/// `Function` declarations in the document are added to the allowed set, since
/// their call target exists only in this compilation.
pub fn check(root: &AstRoot, registry: &FunctionRegistry) -> Vec<CompileError> {
    let mut functions = BTreeMap::new();

    for object in &root.objects {
        if object.name != "Function" {
            continue;
        }

        let Some(PropertyValue {
            kind: PropertyValueKind::Literal(hola_parser::ast::LiteralKind::String(name)),
            ..
        }) = object.properties.get("name")
        else {
            continue;
        };

        let parameters = object
            .properties
            .get("locals")
            .and_then(|value| match &value.kind {
                PropertyValueKind::Object(locals) => Some(locals.properties.len()),
                _ => None,
            })
            .unwrap_or(0);

        functions.insert(name.clone(), parameters);
    }

    let mut checker = Checker {
        registry,
        functions: &functions,
        errors: Vec::new(),
    };

    for object in &root.objects {
        checker.top_level(object);
    }

    checker.errors
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Context {
    /// A command position: the name must be callable by the standard host.
    Command,
    /// A UI/declaration position: object types are open, so no name check.
    Ui,
}

struct Checker<'a> {
    registry: &'a FunctionRegistry,
    functions: &'a BTreeMap<String, usize>,
    errors: Vec<CompileError>,
}

impl Checker<'_> {
    fn top_level(&mut self, object: &ObjectNode) {
        if !object.name.is_empty()
            && !object.name.contains('.')
            && hola_bytecode::registry::find(&object.name).is_none()
        {
            self.errors.push(
                CompileError::new(format!("unknown top-level object `{}`", object.name))
                    .at(object.name_span_or_whole(), object.span)
                    .with_file(object.file),
            );
        }

        self.properties(object);
        let context = match object.name.as_str() {
            "Program" | "Action" | "Routine" | "Service" | "Migration" => Context::Command,
            _ => Context::Ui,
        };

        for child in &object.children {
            self.object(child, context);
        }
    }

    fn object(&mut self, object: &ObjectNode, context: Context) {
        if context == Context::Command && !object.name.is_empty() {
            if object.name == "DataProcess" {
                self.errors.push(
                    CompileError::new(
                        "`DataProcess` was removed: commands already run in document order, so write them as siblings",
                    )
                    .at(object.name_span_or_whole(), object.span)
                    .with_file(object.file),
                );
            } else if !hola_bytecode::registry::is_compiler_lowered(&object.name) {
                // `registry::find` includes declarations too, so it is not the
                // installed set. Ask the same resolver the compiler asks: a UI
                // object or a `Shape` in command position is not callable.
                match resolve_name(self.registry, &object.name, object.name_span_or_whole()) {
                    Ok(()) => {}
                    Err(error) => self.errors.push(error.with_file(object.file)),
                }
            }
        }

        self.properties(object);

        let child_context = match object.name.as_str() {
            // These containers hold commands. Match/CaseValue hold values, so
            // they keep the UI/open treatment.
            "Program" | "Action" | "Routine" | "Service" | "Migration" | "Branch" | "Each"
            | "OnError" | "Transaction" => Context::Command,
            _ => Context::Ui,
        };

        for child in &object.children {
            self.object(child, child_context);
        }
    }

    fn properties(&mut self, object: &ObjectNode) {
        if let Some(schema) = schema::find(&object.name) {
            for property in object.properties.iter() {
                if !schema.allows(&property.key) {
                    let known = schema.properties.join(", ");
                    self.errors.push(
                        CompileError::new(format!(
                            "`{}` has no property `{}` (known: {known})",
                            object.name, property.key
                        ))
                        .at(property.key_span, property.span)
                        .with_file(object.file),
                    );
                }
            }
        }

        for property in object.properties.iter() {
            self.value(&property.value, object.file);
        }
    }

    fn value(&mut self, value: &PropertyValue, file: u32) {
        match &value.kind {
            PropertyValueKind::Object(object) => self.object(object, Context::Ui),
            PropertyValueKind::List(items) => {
                for item in items {
                    self.value(item, file);
                }
            }
            PropertyValueKind::Expression(expression) => self.expression(expression, file),
            PropertyValueKind::Literal(_) => {}
        }
    }

    /// The static-function contract of `map`/`filter`/`reduce`/`any`/`all`.
    ///
    /// The compiler lowers these instead of calling a host function, so the
    /// registry cannot answer for them; check the shape here with the same
    /// messages the lowering uses.
    fn higher_order(&mut self, name: &str, args: &[Expr], span: hola_parser::ast::Span, file: u32) {
        let bare = name.strip_prefix("fn.").unwrap_or(name);
        let expected = if bare == "reduce" { 3 } else { 2 };

        if args.len() != expected {
            self.errors.push(
                CompileError::new(format!(
                    "`{name}` takes {expected} argument(s), found {}",
                    args.len()
                ))
                .at(span, span)
                .with_file(file),
            );
            return;
        }

        let function = match &args[1].kind {
            ExprKind::Literal(hola_parser::ast::LiteralKind::String(name)) => name.as_str(),
            _ => {
                self.errors.push(
                    CompileError::new(format!(
                        "`{name}` requires a Function name as its second argument"
                    ))
                    .at(args[1].span, args[1].span)
                    .with_file(file),
                );
                return;
            }
        };

        if !self.functions.contains_key(function) {
            self.errors.push(
                CompileError::new(format!("no function named `{function}`"))
                    .at(args[1].span, args[1].span)
                    .with_file(file),
            );
        }
    }

    fn expression(&mut self, expression: &Expr, file: u32) {
        match &expression.kind {
            ExprKind::Call(callee, args) => {
                match call_path(callee) {
                    Some(path) => {
                        let name = path.join(".");

                        if COMPILER_LOWERED_CALLS.contains(&name.as_str()) {
                            self.higher_order(&name, args, expression.span, file);
                        } else if let Some(parameters) = self.functions.get(&name) {
                            if args.len() > *parameters {
                                self.errors.push(
                                    CompileError::new(format!(
                                        "`{name}` takes {parameters} argument(s), found {}",
                                        args.len()
                                    ))
                                    .at(expression.span, expression.span)
                                    .with_file(file),
                                );
                            }
                        } else if !self.registry.allows(&name) {
                            match resolve_name(self.registry, &name, expression.span) {
                                Ok(()) => {}
                                Err(error) => {
                                    self.errors.push(error.with_file(file));
                                }
                            }
                        }
                    }
                    None => {
                        self.errors.push(
                            CompileError::new(
                                "only a name or a dotted name can be called, such as `len(x)` or `fn.now()`",
                            )
                            .at(expression.span, expression.span)
                            .with_file(file),
                        );
                    }
                }

                self.expression(callee, file);

                for argument in args {
                    self.expression(argument, file);
                }
            }
            ExprKind::Binary(left, _, right)
            | ExprKind::Logical(left, _, right)
            | ExprKind::Coalesce(left, right)
            | ExprKind::ListGet(left, right) => {
                self.expression(left, file);
                self.expression(right, file);
            }
            ExprKind::Unary(_, operand)
            | ExprKind::Grouping(operand)
            | ExprKind::Get(operand, _)
            | ExprKind::OptionalGet(operand, _)
            | ExprKind::Is(operand, _)
            | ExprKind::As(operand, _) => self.expression(operand, file),
            ExprKind::List(items) => {
                for item in items {
                    self.expression(item, file);
                }
            }
            ExprKind::Slice(base, start, end) => {
                self.expression(base, file);

                if let Some(start) = start {
                    self.expression(start, file);
                }
                if let Some(end) = end {
                    self.expression(end, file);
                }
            }
            ExprKind::Conditional(condition, then, other) => {
                self.expression(condition, file);
                self.expression(then, file);
                self.expression(other, file);
            }
            ExprKind::Variable(_) | ExprKind::Literal(_) => {}
        }
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use hola_parser::parser::Parser;

    fn check(source: &str) -> Vec<CompileError> {
        let root = Parser::new(source).parse().expect("source should parse");
        let registry = FunctionRegistry::new()
            .allow_all(hola_bytecode::registry::implemented_callables())
            .allow("ConsoleOut");

        super::check(&root, &registry)
    }

    #[test]
    fn an_unknown_call_is_reported_at_its_span() {
        let errors = check(r#"Program { a: {{ fn.nope(1) }} }"#);

        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("no function named `fn.nope`"));
        assert!(errors[0].span.is_some());
    }

    #[test]
    fn known_builtins_and_compiler_lowered_calls_are_allowed() {
        assert!(check(r#"Program { a: {{ len("x") }} }"#).is_empty());

        let source = r#"
Function {
    name: "f"
    locals: { item: 0 }
    result: {{ item }}
}
Program { a: {{ map([1], "f") }} }
"#;
        assert!(check(source).is_empty());
    }

    #[test]
    fn an_unknown_command_object_is_reported() {
        let errors = check("Program { Frobnicator { text: \"x\" } }");

        assert_eq!(errors.len(), 1);
        assert!(errors[0]
            .message
            .contains("no function named `Frobnicator`"));
    }

    #[test]
    fn an_unknown_top_level_object_is_reported_but_dotted_types_are_not() {
        assert_eq!(
            check("Program { }\nFrobnicator { }").len(),
            1,
            "a top-level typo is a declaration error"
        );
        assert!(
            check("System.String { value: \"x\" }\nProgram { }").is_empty(),
            "dotted type names are syntax-level constructs, not declarations"
        );
    }

    #[test]
    fn a_closed_object_rejects_an_unknown_property() {
        let errors = check(r#"Program { ConsoleOut { nope: 1 text: "x" } }"#);

        assert_eq!(errors.len(), 1);
        assert!(errors[0]
            .message
            .contains("`ConsoleOut` has no property `nope`"));
        assert!(errors[0].message.contains("text"));
    }

    #[test]
    fn open_ui_objects_and_anonymous_objects_are_not_property_checked() {
        let page = r#"
Page {
    name: "home"
    route: "/"
    elements: [
        Frobnicator { totally_custom: 1 }
        Card { custom_property: true }
    ]
}
"#;

        assert!(check(page).is_empty(), "UI object types are open");
        assert!(
            check(r#"Program { ConsoleOut { text: "x" } }"#).is_empty(),
            "known properties on a closed object are fine"
        );
    }

    #[test]
    fn match_cases_are_not_checked_as_commands() {
        let source = r#"
Program {
    Match {
        value: {{ 1 }}
        CaseValue { case: "x" value: "X" }
        default: "D"
    }
}
"#;

        assert!(check(source).is_empty());
    }

    #[test]
    fn function_arity_and_higher_order_arguments_are_checked() {
        let source = r#"
Function {
    name: "one"
    locals: { x: 0 }
    result: {{ x }}
}
Program {
    a: {{ one(1, 2) }}
    b: {{ map([1], "nope") }}
    c: {{ map([1], 2) }}
}
"#;

        let errors = check(source);

        assert_eq!(errors.len(), 3, "{errors:?}");
        assert!(errors[0]
            .message
            .contains("`one` takes 1 argument(s), found 2"));
        assert!(errors[1].message.contains("no function named `nope`"));
        assert!(errors[2].message.contains("requires a Function name"));
    }

    #[test]
    fn a_declared_function_is_callable() {
        let source = r#"
Function {
    name: "double"
    locals: { x: 0 }
    result: {{ x * 2 }}
}
Program { a: {{ double(2) }} }
"#;

        assert!(check(source).is_empty());
    }
}
