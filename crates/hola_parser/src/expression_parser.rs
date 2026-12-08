use crate::ast::{BinaryOperator, Expr, LiteralKind, LogicalOperator, UnaryOperator};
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
pub fn parse_expression(tokens: &[Token]) -> Result<Expr, String> {
    let mut parser = ExpressionParser::new(tokens);
    parser.parse_precedence(Precedence::Assignment)
}

struct ExpressionParser<'a> {
    tokens: &'a [Token],
    cursor: usize,
}

impl<'a> ExpressionParser<'a> {
    fn new(tokens: &'a [Token]) -> Self {
        Self { tokens, cursor: 0 }
    }

    fn parse_precedence(&mut self, precedence: Precedence) -> Result<Expr, String> {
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
                _ => {
                    expr = self.parse_infix(expr)?;
                }
            }
        }

        Ok(expr)
    }

    fn parse_prefix(&mut self) -> Result<Expr, String> {
        if self.cursor >= self.tokens.len() {
            return Err("Unexpected end of expression".to_string());
        }

        let token = self.advance();
        match token.kind {
            TokenKind::NumberLiteral => {
                // The tokenizer only produces well-formed numbers, so this is
                // the second half of the same rule: a literal which does not fit
                // is an error, never a silently different value (an integer too
                // large for `i64` used to become a float).
                let number = if token.value.contains('.') {
                    token
                        .value
                        .parse::<f64>()
                        .map(crate::ast::NumberValue::Float)
                        .map_err(|_| format!("invalid number literal `{}`", token.value))?
                } else {
                    token
                        .value
                        .parse::<i64>()
                        .map(crate::ast::NumberValue::Int)
                        .map_err(|_| {
                            format!("integer literal `{}` does not fit in 64 bits", token.value)
                        })?
                };

                Ok(Expr::Literal(LiteralKind::Number(number)))
            }
            TokenKind::StringLiteral => Ok(Expr::Literal(LiteralKind::String(token.value.clone()))),
            TokenKind::ColorLiteral => Ok(Expr::Literal(LiteralKind::Color(token.value.clone()))),
            TokenKind::BoolLiteral => Ok(Expr::Literal(LiteralKind::Bool(
                token.value.parse().unwrap(),
            ))),
            TokenKind::NullLiteral => Ok(Expr::Literal(LiteralKind::Null)),
            TokenKind::Identifier => Ok(Expr::Variable(token.value.clone())),
            TokenKind::Minus | TokenKind::Bang => {
                let op = if token.kind == TokenKind::Minus {
                    UnaryOperator::Negate
                } else {
                    UnaryOperator::Not
                };
                let right = self.parse_precedence(Precedence::Unary)?;
                Ok(Expr::Unary(op, Box::new(right)))
            }
            TokenKind::LParen => {
                let expr = self.parse_precedence(Precedence::Assignment)?;
                self.consume(TokenKind::RParen, "Expect ')' after expression.")?;
                Ok(Expr::Grouping(Box::new(expr)))
            }
            TokenKind::LBracket => {
                self.cursor -= 1; // Step back to re-process the bracket
                self.parse_list()
            }
            _ => Err(describe_unexpected(token, "in an expression")),
        }
    }

    fn parse_infix(&mut self, left: Expr) -> Result<Expr, String> {
        let token = self.peek();
        let precedence = self.get_precedence(token.kind);

        self.advance(); // Consume operator

        // `**` is right associative: its right-hand side is parsed below the
        // operator's own precedence, so `2 ** 3 ** 2` groups to the right.
        if token.kind == TokenKind::StarStar {
            let right = self.parse_precedence(Precedence::Unary)?;
            return Ok(Expr::Binary(
                Box::new(left),
                BinaryOperator::Power,
                Box::new(right),
            ));
        }

        let right = self.parse_precedence(precedence)?;

        // Check if this is a logical operator
        match token.kind {
            TokenKind::AndAnd => Ok(Expr::Logical(
                Box::new(left),
                LogicalOperator::And,
                Box::new(right),
            )),
            TokenKind::OrOr => Ok(Expr::Logical(
                Box::new(left),
                LogicalOperator::Or,
                Box::new(right),
            )),
            _ => {
                let operator = self.get_binary_operator(token.kind)?;
                Ok(Expr::Binary(Box::new(left), operator, Box::new(right)))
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
            _ => Precedence::None,
        }
    }

    fn get_binary_operator(&self, kind: TokenKind) -> Result<BinaryOperator, String> {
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
            _ => Err(format!("Not a binary operator: {:?}", kind)),
        }
    }

    fn advance(&mut self) -> &'a Token {
        let token = &self.tokens[self.cursor];
        self.cursor += 1;
        token
    }

    fn peek(&self) -> &'a Token {
        &self.tokens[self.cursor]
    }

    /// Advance, or report `message` when the expression ended.
    ///
    /// `advance` indexes the token slice directly, so anything which consumes a
    /// token without peeking first has to go through this — `{{ 1. }}` ends
    /// right after the dot.
    fn expect_token(&mut self, message: &str) -> Result<&'a Token, String> {
        if self.cursor >= self.tokens.len() {
            return Err(message.to_string());
        }

        Ok(self.advance())
    }

    fn consume(&mut self, kind: TokenKind, message: &str) -> Result<(), String> {
        if self.peek().kind == kind {
            self.advance();
            Ok(())
        } else {
            Err(message.to_string())
        }
    }

    /// Parse `condition ? then : other` or `left ?? right`.
    ///
    /// Both start with `?`; the second `?` decides which one it is.
    fn parse_question(&mut self, condition: Expr) -> Result<Expr, String> {
        self.advance(); // consume '?'

        if self.cursor < self.tokens.len() && self.peek().kind == TokenKind::Question {
            self.advance(); // consume the second '?'

            let right = self.parse_precedence(Precedence::Coalesce)?;
            return Ok(Expr::Coalesce(Box::new(condition), Box::new(right)));
        }

        let then = self.parse_precedence(Precedence::Assignment)?;
        self.consume(
            TokenKind::Colon,
            "Expect ':' after the then-branch of `?:`.",
        )?;

        // Parsed at the lowest level so a nested `?:` belongs to this branch:
        // `a ? b : c ? d : e` is `a ? b : (c ? d : e)`.
        let other = self.parse_precedence(Precedence::Assignment)?;

        Ok(Expr::Conditional(
            Box::new(condition),
            Box::new(then),
            Box::new(other),
        ))
    }

    fn parse_get_expression(&mut self, left: Expr) -> Result<Expr, String> {
        self.advance(); // Consume dot
        let token = self.expect_token("Expect property name after '.'.")?;
        if token.kind == TokenKind::Identifier {
            Ok(Expr::Get(Box::new(left), token.value.clone()))
        } else {
            Err(describe_unexpected(token, "after '.'"))
        }
    }

    fn parse_call_expression(&mut self, callee: Expr) -> Result<Expr, String> {
        // current token is '('
        self.advance();
        let mut args: Vec<Expr> = Vec::new();
        // handle empty argument list
        if self.cursor < self.tokens.len() && self.peek().kind == TokenKind::RParen {
            self.advance();
            return Ok(Expr::Call(Box::new(callee), args));
        }
        loop {
            let arg = self.parse_precedence(Precedence::Assignment)?;
            args.push(arg);
            if self.cursor >= self.tokens.len() {
                return Err("Unterminated call, missing ')'".to_string());
            }
            match self.peek().kind {
                TokenKind::Comma => {
                    self.advance();
                }
                TokenKind::RParen => {
                    self.advance();
                    break;
                }
                _ => return Err("Expected ',' or ')' in argument list".to_string()),
            }
        }
        Ok(Expr::Call(Box::new(callee), args))
    }

    fn parse_list(&mut self) -> Result<Expr, String> {
        self.advance(); // consume '['
        let mut items: Vec<Expr> = Vec::new();

        // Handle empty list
        if self.peek().kind == TokenKind::RBracket {
            self.advance(); // consume ']'
            return Ok(Expr::List(items));
        }

        // Parse list items
        loop {
            let item = self.parse_precedence(Precedence::Assignment)?;
            items.push(item);

            if self.cursor >= self.tokens.len() {
                return Err("Unterminated list, missing ']".to_string());
            }

            match self.peek().kind {
                TokenKind::Comma => {
                    self.advance();
                    // Allow trailing comma
                    if self.peek().kind == TokenKind::RBracket {
                        self.advance(); // consume ']'
                        return Ok(Expr::List(items));
                    }
                }
                TokenKind::RBracket => {
                    self.advance(); // consume ']'
                    break;
                }
                _ => return Err("Expected ',' or ']' in list".to_string()),
            }
        }

        Ok(Expr::List(items))
    }

    /// `base?.field`, the checked form of `.`.
    fn parse_optional_get(&mut self, left: Expr) -> Result<Expr, String> {
        self.advance(); // consume '?.'
        let token = self.expect_token("Expect property name after '?.'.")?;
        if token.kind == TokenKind::Identifier {
            Ok(Expr::OptionalGet(Box::new(left), token.value.clone()))
        } else {
            Err(describe_unexpected(token, "after '?.'"))
        }
    }

    /// `list[index]` or a slice `list[start:end]`.
    ///
    /// A `:` anywhere inside the brackets makes it a slice; either bound may be
    /// left out, so `[:2]`, `[1:]` and `[:]` are all slices.
    fn parse_list_get(&mut self, left: Expr) -> Result<Expr, String> {
        self.advance(); // consume '['

        if self.peek().kind == TokenKind::Colon {
            self.advance(); // consume ':'
            let end = self.parse_optional_bound()?;
            self.consume(TokenKind::RBracket, "Expect ']' after slice.")?;
            return Ok(Expr::Slice(Box::new(left), None, end));
        }

        let first = self.parse_precedence(Precedence::Assignment)?;

        if self.peek().kind == TokenKind::Colon {
            self.advance(); // consume ':'
            let end = self.parse_optional_bound()?;
            self.consume(TokenKind::RBracket, "Expect ']' after slice.")?;
            return Ok(Expr::Slice(Box::new(left), Some(Box::new(first)), end));
        }

        self.consume(TokenKind::RBracket, "Expect ']' after index.")?;
        Ok(Expr::ListGet(Box::new(left), Box::new(first)))
    }

    /// The `end` of a slice, which is omitted by a `]`.
    fn parse_optional_bound(&mut self) -> Result<Option<Box<Expr>>, String> {
        if self.peek().kind == TokenKind::RBracket {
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
fn describe_unexpected(token: &Token, where_: &str) -> String {
    if token.value.is_empty() {
        format!("Unexpected token {:?} {where_}.", token.kind)
    } else {
        format!(
            "Unexpected token {:?} `{}` {where_}.",
            token.kind, token.value
        )
    }
}
