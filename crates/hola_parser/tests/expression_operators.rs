//! Parser coverage for the operators added with the expression work:
//! `%`, `**`, `in`, `??` and `?:`.
//!
//! The parser is tested directly (tokens in, AST out) so a lowering bug is
//! distinguishable from a parsing bug; the compiler and VM behaviour is covered
//! by `highorder_core`'s end-to-end tests.

use hola_parser::ast::{BinaryOperator, Expr, ExprKind, LiteralKind, LogicalOperator, NumberValue};
use hola_parser::expression_parser::parse_expression;
use hola_parser::tokenizer::{TokenKind, Tokenizer};

fn parse(source: &str) -> Expr {
    let tokens = Tokenizer::new(source).collect::<Vec<_>>();

    let expression = tokens
        .into_iter()
        .skip(1)
        .take_while(|token| token.kind != TokenKind::RBraceRBrace)
        .collect::<Vec<_>>();

    parse_expression(&expression).unwrap_or_else(|error| panic!("{source}: {error}"))
}

#[test]
fn modulo_is_a_factor_operator() {
    match parse("{{ 7 % 4 * 2 }}").kind {
        ExprKind::Binary(left, BinaryOperator::Multiply, right) => {
            assert!(matches!(
                left.kind,
                ExprKind::Binary(_, BinaryOperator::Modulo, _)
            ));
            assert!(matches!(
                right.kind,
                ExprKind::Literal(LiteralKind::Number(_))
            ));
        }
        other => panic!("expected (7 % 4) * 2, got {other:?}"),
    }
}

#[test]
fn power_is_right_associative() {
    // 2 ** 3 ** 2 == 2 ** (3 ** 2)
    match parse("{{ 2 ** 3 ** 2 }}").kind {
        ExprKind::Binary(left, BinaryOperator::Power, right) => {
            assert!(matches!(left.kind, ExprKind::Literal(_)));
            assert!(matches!(
                right.kind,
                ExprKind::Binary(_, BinaryOperator::Power, _)
            ));
        }
        other => panic!("expected a right-associative power, got {other:?}"),
    }
}

#[test]
fn unary_minus_binds_looser_than_power() {
    // -2 ** 2 == -(2 ** 2)
    match parse("{{ -2 ** 2 }}").kind {
        ExprKind::Unary(_, inner) => {
            assert!(matches!(
                inner.kind,
                ExprKind::Binary(_, BinaryOperator::Power, _)
            ))
        }
        other => panic!("expected -(2 ** 2), got {other:?}"),
    }
}

#[test]
fn membership_is_an_operator() {
    match parse("{{ \"a\" in [\"a\", \"b\"] }}").kind {
        ExprKind::Binary(left, BinaryOperator::In, right) => {
            assert!(matches!(
                left.kind,
                ExprKind::Literal(LiteralKind::String(_))
            ));
            assert!(matches!(right.kind, ExprKind::List(_)));
        }
        other => panic!("expected `in`, got {other:?}"),
    }
}

#[test]
fn coalesce_takes_a_question_question() {
    match parse("{{ null ?? \"fallback\" }}").kind {
        ExprKind::Coalesce(left, right) => {
            assert!(matches!(left.kind, ExprKind::Literal(LiteralKind::Null)));
            assert!(matches!(
                right.kind,
                ExprKind::Literal(LiteralKind::String(_))
            ));
        }
        other => panic!("expected `??`, got {other:?}"),
    }
}

#[test]
fn conditional_is_right_associative_and_lazy_on_the_other_branch() {
    // a ? b : c ? d : e == a ? b : (c ? d : e)
    match parse("{{ true ? 1 : false ? 2 : 3 }}").kind {
        ExprKind::Conditional(condition, then, other) => {
            assert!(matches!(
                condition.kind,
                ExprKind::Literal(LiteralKind::Bool(true))
            ));
            assert!(matches!(
                then.kind,
                ExprKind::Literal(LiteralKind::Number(NumberValue::Int(1)))
            ));
            assert!(matches!(other.kind, ExprKind::Conditional(_, _, _)));
        }
        other => panic!("expected a conditional, got {other:?}"),
    }
}

#[test]
fn operators_compose_with_logical_and_comparison() {
    // `a % 2 == 0 && b in list`
    match parse("{{ 4 % 2 == 0 && 1 in [1] }}").kind {
        ExprKind::Logical(left, LogicalOperator::And, right) => {
            assert!(matches!(
                left.kind,
                ExprKind::Binary(_, BinaryOperator::Equal, _)
            ));
            assert!(matches!(
                right.kind,
                ExprKind::Binary(_, BinaryOperator::In, _)
            ));
        }
        other => panic!("expected `&&` of comparisons, got {other:?}"),
    }
}

#[test]
fn question_marks_do_not_disturb_properties_named_in() {
    // `in` is only an operator inside an expression; an object property may
    // still be called `in`.
    let mut parser = hola_parser::parser::Parser::new("Program { in: 1 }");
    let root = parser.parse().expect("a property named `in` should parse");
    assert_eq!(root.objects.len(), 1);
    assert!(root.objects[0].properties.contains("in"));
}
