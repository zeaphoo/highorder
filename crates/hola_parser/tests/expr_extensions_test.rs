#[cfg(test)]
mod tests {
    use hola_parser::ast::{Expr, ExprKind, LiteralKind, NumberValue};
    use hola_parser::expression_parser::parse_expression;
    use hola_parser::tokenizer::{TokenKind, Tokenizer};

    #[test]
    fn test_grouping_expression() {
        let source = "{{ (1 + 2) }}";
        let tokens: Vec<_> = Tokenizer::new(source).collect();
        // Extract only the expression tokens (between {{ and }})
        let expr_tokens: Vec<_> = tokens
            .into_iter()
            .skip(1)
            .take_while(|t| t.kind != TokenKind::RBraceRBrace)
            .collect();
        let expr = parse_expression(&expr_tokens).unwrap();

        // Should be a Grouping expression containing a Binary expression
        match expr.kind {
            ExprKind::Grouping(boxed_expr) => {
                match boxed_expr.kind {
                    ExprKind::Binary(_, _, _) => {} // Correct
                    _ => panic!("Expected Binary expression inside grouping"),
                }
            }
            _ => panic!("Expected Grouping expression"),
        }
    }

    #[test]
    fn test_list_literal() {
        let source = "{{ [1, 2, 3] }}";
        let tokens: Vec<_> = Tokenizer::new(source).collect();
        // Extract only the expression tokens (between {{ and }})
        let expr_tokens: Vec<_> = tokens
            .into_iter()
            .skip(1)
            .take_while(|t| t.kind != TokenKind::RBraceRBrace)
            .collect();
        let expr = parse_expression(&expr_tokens).unwrap();

        match expr.kind {
            ExprKind::List(items) => {
                assert_eq!(items.len(), 3);
                // Check first item is a literal 1
                match &items[0].kind {
                    ExprKind::Literal(LiteralKind::Number(NumberValue::Int(1))) => {}
                    _ => panic!("First item should be literal 1"),
                }
            }
            _ => panic!("Expected List expression"),
        }
    }

    #[test]
    fn test_empty_list() {
        let source = "{{ [] }}";
        let tokens: Vec<_> = Tokenizer::new(source).collect();
        // Extract only the expression tokens (between {{ and }})
        let expr_tokens: Vec<_> = tokens
            .into_iter()
            .skip(1)
            .take_while(|t| t.kind != TokenKind::RBraceRBrace)
            .collect();
        let expr = parse_expression(&expr_tokens).unwrap();

        match expr.kind {
            ExprKind::List(items) => {
                assert_eq!(items.len(), 0);
            }
            _ => panic!("Expected List expression"),
        }
    }

    #[test]
    fn test_list_access() {
        let source = "{{ arr[0] }}";
        let tokens: Vec<_> = Tokenizer::new(source).collect();
        // Extract only the expression tokens (between {{ and }})
        let expr_tokens: Vec<_> = tokens
            .into_iter()
            .skip(1)
            .take_while(|t| t.kind != TokenKind::RBraceRBrace)
            .collect();
        let expr = parse_expression(&expr_tokens).unwrap();

        match expr.kind {
            ExprKind::ListGet(_, _) => {} // Correct
            _ => panic!("Expected ListGet expression"),
        }
    }

    fn parse(source: &str) -> Expr {
        let tokens: Vec<_> = Tokenizer::new(source).collect();
        let expr_tokens: Vec<_> = tokens
            .into_iter()
            .skip(1)
            .take_while(|token| token.kind != TokenKind::RBraceRBrace)
            .collect();

        parse_expression(&expr_tokens).unwrap()
    }

    #[test]
    fn optional_get_is_its_own_token() {
        // `?.` is one token, so `a?.b` is not `a ? .b` and `a ?? b` stays two
        // questions.
        let kinds: Vec<TokenKind> = Tokenizer::new("{{ a?.b }}")
            .map(|token| token.kind)
            .collect();
        assert!(kinds.contains(&TokenKind::QuestionDot));

        let kinds: Vec<TokenKind> = Tokenizer::new("{{ a ?? b }}")
            .map(|token| token.kind)
            .collect();
        assert_eq!(
            kinds
                .iter()
                .filter(|kind| **kind == TokenKind::Question)
                .count(),
            2
        );
        assert!(!kinds.contains(&TokenKind::QuestionDot));

        assert!(matches!(
            parse("{{ a?.b }}").kind,
            ExprKind::OptionalGet(..)
        ));
    }

    #[test]
    fn slices_take_either_bound_or_none() {
        match parse("{{ list[1:3] }}").kind {
            ExprKind::Slice(target, Some(start), Some(end)) => {
                assert!(matches!(target.kind, ExprKind::Variable(_)));
                assert!(matches!(
                    start.kind,
                    ExprKind::Literal(LiteralKind::Number(_))
                ));
                assert!(matches!(
                    end.kind,
                    ExprKind::Literal(LiteralKind::Number(_))
                ));
            }
            other => panic!("expected a slice with both bounds, got {other:?}"),
        }

        for (source, want_start, want_end) in [
            ("{{ list[1:] }}", true, false),
            ("{{ list[:3] }}", false, true),
            ("{{ list[:] }}", false, false),
        ] {
            match parse(source).kind {
                ExprKind::Slice(_, start, end) => {
                    assert_eq!(start.is_some(), want_start, "{source}");
                    assert_eq!(end.is_some(), want_end, "{source}");
                }
                other => panic!("expected a slice for {source}, got {other:?}"),
            }
        }
    }

    #[test]
    fn a_plain_index_is_not_a_slice() {
        assert!(matches!(parse("{{ list[1] }}").kind, ExprKind::ListGet(..)));
        assert!(matches!(
            parse("{{ list[1 + 1] }}").kind,
            ExprKind::ListGet(..)
        ));
    }
}
