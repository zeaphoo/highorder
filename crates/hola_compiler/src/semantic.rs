//! Semantic checks that do not need an entry point.
//!
//! `compile_sources` checks the same calls while it lowers, but it also
//! requires a `Program`/Page and builds bytecode. The editor has neither: it
//! has a half-written document and wants squiggles. This pass walks the AST and
//! reuses the compiler's call-site check, so a name the editor accepts is a
//! name the compiler accepts.
//!
//! Scope is intentionally small: function calls in `{{ ... }}` and
//! application-declared `Function` names. Object/property schemas are a later
//! table; guessing them here would produce false errors on UI trees.

use std::collections::BTreeSet;

use hola_parser::ast::{AstRoot, Expr, ExprKind, ObjectNode, PropertyValue, PropertyValueKind};

use crate::compiler::resolve_name;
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

/// Check every call in `root`, using `registry` as the installed set.
///
/// `Function` declarations in the document are added to the allowed set, since
/// their call target exists only in this compilation.
pub fn check_calls(root: &AstRoot, registry: &FunctionRegistry) -> Vec<CompileError> {
    let mut functions = BTreeSet::new();

    for object in &root.objects {
        if object.name != "Function" {
            continue;
        }

        if let Some(PropertyValue {
            kind: PropertyValueKind::Literal(hola_parser::ast::LiteralKind::String(name)),
            ..
        }) = object.properties.get("name")
        {
            functions.insert(name.clone());
        }
    }

    let mut checker = Checker {
        registry,
        functions: &functions,
        errors: Vec::new(),
    };

    for object in &root.objects {
        checker.object(object);
    }

    checker.errors
}

struct Checker<'a> {
    registry: &'a FunctionRegistry,
    functions: &'a BTreeSet<String>,
    errors: Vec<CompileError>,
}

impl Checker<'_> {
    fn object(&mut self, object: &ObjectNode) {
        for property in object.properties.iter() {
            self.value(&property.value, object.file);
        }

        for child in &object.children {
            self.object(child);
        }
    }

    fn value(&mut self, value: &PropertyValue, file: u32) {
        match &value.kind {
            PropertyValueKind::Object(object) => self.object(object),
            PropertyValueKind::List(items) => {
                for item in items {
                    self.value(item, file);
                }
            }
            PropertyValueKind::Expression(expression) => self.expression(expression, file),
            PropertyValueKind::Literal(_) => {}
        }
    }

    fn expression(&mut self, expression: &Expr, file: u32) {
        match &expression.kind {
            ExprKind::Call(callee, args) => {
                match call_path(callee) {
                    Some(path) => {
                        let name = path.join(".");

                        let allowed = COMPILER_LOWERED_CALLS.contains(&name.as_str())
                            || self.functions.contains(&name)
                            || self.registry.allows(&name);

                        if !allowed {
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

        check_calls(&root, &registry)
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
        assert!(check(r#"Program { a: {{ map([1], "f") }} }"#).is_empty());
    }

    #[test]
    fn a_declared_function_is_callable() {
        let source = r#"
Function {
    name: "double"
    x: 1
    result: {{ x * 2 }}
}
Program { a: {{ double(2) }} }
"#;

        assert!(check(source).is_empty());
    }
}
