use crate::ast::{
    BinaryOperator, Expr, ExprKind, LiteralKind, LogicalOperator, Span, UnaryOperator,
};
use crate::error::SyntaxError;
use crate::tokenizer::{Token, TokenKind};

// Pratt parser implementation for expressions.

// Precedence levels for operators
#[derive(PartialEq, PartialOrd)]
enum Precedence {
    None,
    Assignment,  // =
    Conditional, // ?:
    Coalesce,    // ??
    Or,          // or
    And,         // and
    In,          // in
    Equality,    // == !=
    Comparison,  // < > <= >=
    Term,        // + -
    Factor,      // * / %
    Unary,       // ! -
    Power,       // ** (right associative)
    Call,        // . ()
    Index,       // []
}

// The main function to parse an expression.
pub fn parse_expression(tokens: &[Token]) -> Result<Expr, SyntaxError> {
    let mut parser = ExpressionParser::new(tokens);
    let expression = parser.parse_precedence(Precedence::Assignment)?;

    // Leftover tokens used to be dropped silently, so `{{ 1 2 }}` evaluated to
    // 1 and `{{ 1 is int }}` evaluated to 1 (before `is` existed): a missing
    // operator is a mistake, not whitespace.
    if let Some(token) = tokens.get(parser.cursor) {
        return Err(SyntaxError::new(
            format!(
                "Unexpected token {:?} `{}` after the expression.",
                token.kind, token.value
            ),
            token.span,
        ));
    }

    Ok(expression)
}

struct ExpressionParser<'a> {
    tokens: &'a [Token],
    cursor: usize,
    /// Returned by `peek` after the last token, so a construct which looks one
    /// token ahead cannot index past the slice.
    eof: Token,
}

impl<'a> ExpressionParser<'a> {
    fn new(tokens: &'a [Token]) -> Self {
        let span = tokens
            .last()
            .map(|token| Span::new(token.span.end, token.span.end))
            .unwrap_or_else(Span::empty);
        Self {
            tokens,
            cursor: 0,
            eof: Token {
                kind: TokenKind::Unknown,
                value: String::new(),
                span,
            },
        }
    }

    fn parse_precedence(&mut self, precedence: Precedence) -> Result<Expr, SyntaxError> {
        let mut expr = self.parse_prefix()?;

        while self.cursor < self.tokens.len() {
            let token = self.peek();
            let next_precedence = self.get_precedence(token.kind);
            if precedence >= next_precedence {
                break;
            }

            match token.kind {
                TokenKind::Question => {
                    expr = self.parse_question(expr)?;
                }
                TokenKind::Dot => {
                    expr = self.parse_get_expression(expr)?;
                }
                TokenKind::QuestionDot => {
                    expr = self.parse_optional_get(expr)?;
                }
                TokenKind::LParen => {
                    expr = self.parse_call_expression(expr)?;
                }
                TokenKind::LBracket => {
                    expr = self.parse_list_get(expr)?;
                }
                TokenKind::Is | TokenKind::As => {
                    expr = self.parse_type_operator(expr)?;
                }
                _ => {
                    expr = self.parse_infix(expr)?;
                }
            }
        }

        Ok(expr)
    }

    fn parse_prefix(&mut self) -> Result<Expr, SyntaxError> {
        if self.cursor >= self.tokens.len() {
            // The end of the expression is the end of the last token, which is
            // where a reader would put the missing operand.
            return Err(SyntaxError::new(
                "Unexpected end of expression.".to_owned(),
                self.end_span(),
            ));
        }

        let token = self.advance();
        let span = token.span;

        match token.kind {
            TokenKind::NumberLiteral => {
                // One parser for structure and expressions: the distinction
                // between int, bigint and decimal cannot drift between them.
                let number = crate::parser::parse_number(&token.value, span)?;

                Ok(Expr::new(
                    ExprKind::Literal(LiteralKind::Number(number)),
                    span,
                ))
            }
            TokenKind::StringLiteral => Ok(Expr::new(
                ExprKind::Literal(LiteralKind::String(token.value.clone())),
                span,
            )),
            TokenKind::ColorLiteral => Ok(Expr::new(
                ExprKind::Literal(LiteralKind::Color(token.value.clone())),
                span,
            )),
            TokenKind::BoolLiteral => Ok(Expr::new(
                ExprKind::Literal(LiteralKind::Bool(token.value == "true")),
                span,
            )),
            TokenKind::NullLiteral => Ok(Expr::new(ExprKind::Literal(LiteralKind::Null), span)),
            TokenKind::Identifier => Ok(Expr::new(ExprKind::Variable(token.value.clone()), span)),
            TokenKind::Minus | TokenKind::Bang => {
                let operator = if token.kind == TokenKind::Minus {
                    UnaryOperator::Negate
                } else {
                    UnaryOperator::Not
                };

                let operand = self.parse_precedence(Precedence::Unary)?;
                let span = Span::union_span(span, operand.span);

                Ok(Expr::new(
                    ExprKind::Unary(operator, Box::new(operand)),
                    span,
                ))
            }
            TokenKind::LParen => {
                let inner = self.parse_precedence(Precedence::Assignment)?;
                let close = self.expect(TokenKind::RParen, "Expect ')' after expression.")?;
                let span = Span::new(span.start, close.span.end);

                Ok(Expr::new(ExprKind::Grouping(Box::new(inner)), span))
            }
            TokenKind::LBracket => {
                self.cursor -= 1; // Step back to re-process the bracket
                self.parse_list()
            }
            _ => Err(unexpected(token, "in an expression")),
        }
    }

    fn parse_infix(&mut self, left: Expr) -> Result<Expr, SyntaxError> {
        let kind = self.peek().kind;
        let precedence = self.get_precedence(kind);

        self.advance(); // Consume operator

        // `**` is right associative: its right-hand side is parsed below the
        // operator's own precedence, so `2 ** 3 ** 2` groups to the right.
        if kind == TokenKind::StarStar {
            let right = self.parse_precedence(Precedence::Unary)?;

            return Ok(Expr::binary(left, BinaryOperator::Power, right));
        }

        let right = self.parse_precedence(precedence)?;

        // Check if this is a logical operator
        match kind {
            TokenKind::AndAnd => {
                let span = Span::union_span(left.span, right.span);

                Ok(Expr::new(
                    ExprKind::Logical(Box::new(left), LogicalOperator::And, Box::new(right)),
                    span,
                ))
            }
            TokenKind::OrOr => {
                let span = Span::union_span(left.span, right.span);

                Ok(Expr::new(
                    ExprKind::Logical(Box::new(left), LogicalOperator::Or, Box::new(right)),
                    span,
                ))
            }
            _ => {
                let operator = self.get_binary_operator(kind)?;

                Ok(Expr::binary(left, operator, right))
            }
        }
    }

    fn get_precedence(&self, kind: TokenKind) -> Precedence {
        match kind {
            TokenKind::Plus | TokenKind::Minus => Precedence::Term,
            TokenKind::Star | TokenKind::Slash | TokenKind::Percent => Precedence::Factor,
            TokenKind::StarStar => Precedence::Power,
            TokenKind::In => Precedence::In,
            TokenKind::Question => Precedence::Conditional,
            TokenKind::EqualEqual | TokenKind::BangEqual => Precedence::Equality,
            TokenKind::Less
            | TokenKind::LessEqual
            | TokenKind::Greater
            | TokenKind::GreaterEqual => Precedence::Comparison,
            TokenKind::AndAnd => Precedence::And,
            TokenKind::OrOr => Precedence::Or,
            TokenKind::Dot | TokenKind::QuestionDot | TokenKind::LParen => Precedence::Call,
            TokenKind::LBracket => Precedence::Index,
            TokenKind::Is => Precedence::In,
            TokenKind::As => Precedence::Unary,
            _ => Precedence::None,
        }
    }

    fn get_binary_operator(&self, kind: TokenKind) -> Result<BinaryOperator, SyntaxError> {
        match kind {
            TokenKind::Plus => Ok(BinaryOperator::Add),
            TokenKind::Minus => Ok(BinaryOperator::Subtract),
            TokenKind::Star => Ok(BinaryOperator::Multiply),
            TokenKind::Slash => Ok(BinaryOperator::Divide),
            TokenKind::Percent => Ok(BinaryOperator::Modulo),
            TokenKind::StarStar => Ok(BinaryOperator::Power),
            TokenKind::In => Ok(BinaryOperator::In),
            TokenKind::EqualEqual => Ok(BinaryOperator::Equal),
            TokenKind::BangEqual => Ok(BinaryOperator::NotEqual),
            TokenKind::Less => Ok(BinaryOperator::Less),
            TokenKind::LessEqual => Ok(BinaryOperator::LessEqual),
            TokenKind::Greater => Ok(BinaryOperator::Greater),
            TokenKind::GreaterEqual => Ok(BinaryOperator::GreaterEqual),
            _ => Err(SyntaxError::new(
                format!("Not a binary operator: {:?}", kind),
                self.peek().span,
            )),
        }
    }

    fn advance(&mut self) -> &'a Token {
        let token = &self.tokens[self.cursor];
        self.cursor += 1;
        token
    }

    fn peek(&self) -> &Token {
        self.tokens.get(self.cursor).unwrap_or(&self.eof)
    }

    /// The span to report an end-of-expression problem with.
    fn end_span(&self) -> Span {
        self.tokens
            .last()
            .map(|token| Span::new(token.span.end, token.span.end))
            .unwrap_or_else(Span::empty)
    }

    /// Advance, or report `message` when the expression ended.
    ///
    /// `advance` indexes the token slice directly, so anything which consumes a
    /// token without peeking first has to go through this — `{{ 1. }}` ends
    /// right after the dot.
    fn expect_token(&mut self, message: &str) -> Result<&'a Token, SyntaxError> {
        if self.cursor >= self.tokens.len() {
            return Err(SyntaxError::new(message.to_owned(), self.end_span()));
        }

        Ok(self.advance())
    }

    fn expect(&mut self, kind: TokenKind, message: &str) -> Result<&'a Token, SyntaxError> {
        if self.cursor >= self.tokens.len() {
            return Err(SyntaxError::new(message.to_owned(), self.end_span()));
        }

        let token = self.peek();

        if token.kind != kind {
            return Err(SyntaxError::new(
                format!("{message} Found {:?} instead.", token.kind),
                token.span,
            ));
        }

        Ok(self.advance())
    }

    /// Parse `condition ? then : other` or `left ?? right`.
    ///
    /// Both start with `?`; the second `?` decides which one it is.
    fn parse_question(&mut self, condition: Expr) -> Result<Expr, SyntaxError> {
        self.advance(); // consume '?'

        if self.cursor < self.tokens.len() && self.peek().kind == TokenKind::Question {
            self.advance(); // consume the second '?'

            let right = self.parse_precedence(Precedence::Coalesce)?;
            let span = Span::union_span(condition.span, right.span);

            return Ok(Expr::new(
                ExprKind::Coalesce(Box::new(condition), Box::new(right)),
                span,
            ));
        }

        let then = self.parse_precedence(Precedence::Assignment)?;
        self.expect(
            TokenKind::Colon,
            "Expect ':' after the then-branch of `?:`.",
        )?;

        // Parsed at the lowest level so a nested `?:` belongs to this branch:
        // `a ? b : c ? d : e` is `a ? b : (c ? d : e)`.
        let other = self.parse_precedence(Precedence::Assignment)?;
        let span = Span::union_span(condition.span, other.span);

        Ok(Expr::new(
            ExprKind::Conditional(Box::new(condition), Box::new(then), Box::new(other)),
            span,
        ))
    }

    fn parse_get_expression(&mut self, left: Expr) -> Result<Expr, SyntaxError> {
        self.advance(); // Consume dot
        let token = self.expect_token("Expect property name after '.'.")?;

        if token.kind != TokenKind::Identifier {
            return Err(unexpected(token, "after '.'"));
        }

        let span = Span::union_span(left.span, token.span);

        Ok(Expr::new(
            ExprKind::Get(Box::new(left), token.value.clone()),
            span,
        ))
    }

    /// `value is int` and `value as int`.
    ///
    /// The right-hand side is a type name, so it is consumed as one rather than
    /// parsed as an expression — `int` would otherwise be an unknown variable.
    fn parse_type_operator(&mut self, value: Expr) -> Result<Expr, SyntaxError> {
        let operator = self.advance();

        let name = self.expect_token("Expect a type name after `is`/`as`.")?;

        // `null` is a type name as well as a literal, so `is null` is spelled
        // with the keyword the lexer already knows.
        if name.kind != TokenKind::Identifier && name.kind != TokenKind::NullLiteral {
            return Err(unexpected(name, "where a type name belongs"));
        }

        let span = Span::union_span(value.span, name.span);
        let kind = if operator.kind == TokenKind::Is {
            ExprKind::Is(Box::new(value), name.value.clone())
        } else {
            ExprKind::As(Box::new(value), name.value.clone())
        };

        Ok(Expr::new(kind, span))
    }

    /// `base?.field`, the checked form of `.`.
    fn parse_optional_get(&mut self, left: Expr) -> Result<Expr, SyntaxError> {
        self.advance(); // consume '?.'
        let token = self.expect_token("Expect property name after '?.'.")?;

        if token.kind != TokenKind::Identifier {
            return Err(unexpected(token, "after '?.'"));
        }

        let span = Span::union_span(left.span, token.span);

        Ok(Expr::new(
            ExprKind::OptionalGet(Box::new(left), token.value.clone()),
            span,
        ))
    }

    fn parse_call_expression(&mut self, callee: Expr) -> Result<Expr, SyntaxError> {
        // current token is '('
        self.advance();
        let mut args: Vec<Expr> = Vec::new();

        // handle empty argument list
        if self.cursor < self.tokens.len() && self.peek().kind == TokenKind::RParen {
            let close = self.advance();
            let span = Span::new(callee.span.start, close.span.end);

            return Ok(Expr::new(ExprKind::Call(Box::new(callee), args), span));
        }

        loop {
            args.push(self.parse_precedence(Precedence::Assignment)?);

            if self.cursor >= self.tokens.len() {
                return Err(SyntaxError::new(
                    "Unterminated call, missing ')'.".to_owned(),
                    self.end_span(),
                ));
            }

            match self.peek().kind {
                TokenKind::Comma => {
                    self.advance();
                }
                TokenKind::RParen => {
                    self.advance();
                    break;
                }
                _ => {
                    return Err(SyntaxError::new(
                        "Expect ',' or ')' in an argument list.".to_owned(),
                        self.peek().span,
                    ))
                }
            }
        }

        let close = self.tokens[self.cursor - 1].span;
        let span = Span::new(callee.span.start, close.end);

        Ok(Expr::new(ExprKind::Call(Box::new(callee), args), span))
    }

    fn parse_list(&mut self) -> Result<Expr, SyntaxError> {
        let open = self.advance(); // consume '['
        let mut items: Vec<Expr> = Vec::new();

        // Handle empty list
        if self.peek().kind == TokenKind::RBracket {
            let close = self.advance(); // consume ']'

            return Ok(Expr::new(
                ExprKind::List(items),
                Span::new(open.span.start, close.span.end),
            ));
        }

        // Parse list items
        loop {
            items.push(self.parse_precedence(Precedence::Assignment)?);

            if self.cursor >= self.tokens.len() {
                return Err(SyntaxError::new(
                    "Unterminated list, missing ']'.".to_owned(),
                    self.end_span(),
                ));
            }

            match self.peek().kind {
                TokenKind::Comma => {
                    self.advance();
                    // Allow trailing comma
                    if self.peek().kind == TokenKind::RBracket {
                        let close = self.advance(); // consume ']'

                        return Ok(Expr::new(
                            ExprKind::List(items),
                            Span::new(open.span.start, close.span.end),
                        ));
                    }
                }
                TokenKind::RBracket => {
                    let close = self.advance(); // consume ']'

                    return Ok(Expr::new(
                        ExprKind::List(items),
                        Span::new(open.span.start, close.span.end),
                    ));
                }
                _ => {
                    return Err(SyntaxError::new(
                        "Expect ',' or ']' in a list.".to_owned(),
                        self.peek().span,
                    ))
                }
            }
        }
    }

    /// `list[index]` or a slice `list[start:end]`.
    ///
    /// A `:` anywhere inside the brackets makes it a slice; either bound may be
    /// left out, so `[:2]`, `[1:]` and `[:]` are all slices.
    fn parse_list_get(&mut self, left: Expr) -> Result<Expr, SyntaxError> {
        self.advance(); // consume '['

        if self.peek().kind == TokenKind::Colon {
            self.advance(); // consume ':'
            let end = self.parse_optional_bound()?;
            let close = self.expect(TokenKind::RBracket, "Expect ']' after a slice.")?;
            let span = Span::new(left.span.start, close.span.end);

            return Ok(Expr::new(ExprKind::Slice(Box::new(left), None, end), span));
        }

        let first = self.parse_precedence(Precedence::Assignment)?;

        if self.peek().kind == TokenKind::Colon {
            self.advance(); // consume ':'
            let end = self.parse_optional_bound()?;
            let close = self.expect(TokenKind::RBracket, "Expect ']' after a slice.")?;
            let span = Span::new(left.span.start, close.span.end);

            return Ok(Expr::new(
                ExprKind::Slice(Box::new(left), Some(Box::new(first)), end),
                span,
            ));
        }

        let close = self.expect(TokenKind::RBracket, "Expect ']' after an index.")?;
        let span = Span::new(left.span.start, close.span.end);

        Ok(Expr::new(
            ExprKind::ListGet(Box::new(left), Box::new(first)),
            span,
        ))
    }

    /// The `end` of a slice, which is omitted by a `]`.
    fn parse_optional_bound(&mut self) -> Result<Option<Box<Expr>>, SyntaxError> {
        if self.cursor < self.tokens.len() && self.peek().kind == TokenKind::RBracket {
            return Ok(None);
        }

        Ok(Some(Box::new(
            self.parse_precedence(Precedence::Assignment)?,
        )))
    }
}

/// A message which quotes the token, so a lexer accident is visible.
///
/// `Unknown` carries the text the tokenizer refused (`1e3`, `0x10`, an
/// unterminated string), and a bare `Unknown` in a message would hide it.
fn unexpected(token: &Token, where_: &str) -> SyntaxError {
    let message = if token.value.is_empty() {
        format!("Unexpected token {:?} {where_}.", token.kind)
    } else {
        format!(
            "Unexpected token {:?} `{}` {where_}.",
            token.kind, token.value
        )
    };

    SyntaxError::new(message, token.span)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokenizer::Tokenizer;

    fn expression(source: &str) -> Result<Expr, SyntaxError> {
        let wrapped = format!("{{{{ {source} }}}}");
        let tokens = Tokenizer::new(&wrapped)
            .filter(|token| {
                !matches!(
                    token.kind,
                    TokenKind::LBraceLBrace | TokenKind::RBraceRBrace
                )
            })
            .collect::<Vec<_>>();
        parse_expression(&tokens)
    }

    #[test]
    fn an_unclosed_index_is_a_syntax_error_not_a_panic() {
        for source in ["a[", "a[1", "a[:", "a[1:", "a[1:2"] {
            assert!(expression(source).is_err(), "{source}");
        }
    }
}
