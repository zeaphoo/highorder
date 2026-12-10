//! The document parser: source → [`AstRoot`].
//!
//! Every node it builds carries a [`Span`], because two later consumers need
//! one and neither can recover it: a diagnostic which says *where*, and the
//! editor's syntax tree, whose nodes must cover the text they came from.

use crate::ast::{
    AstRoot, LiteralKind, NumberValue, ObjectNode, Properties, Property, PropertyValue,
    PropertyValueKind, Span,
};
use crate::error::SyntaxError;
use crate::expression_parser;
use crate::tokenizer::{Token, TokenKind, Tokenizer};
use std::iter::Peekable;

pub struct Parser {
    tokens: Peekable<Tokenizer>,
}

impl Parser {
    pub fn new(source: &str) -> Self {
        Parser {
            tokens: Tokenizer::new(source).peekable(),
        }
    }

    pub fn parse(&mut self) -> Result<AstRoot, SyntaxError> {
        let mut objects = Vec::new();

        while self.tokens.peek().is_some() {
            self.consume_breaks();

            if self.tokens.peek().is_none() {
                break;
            }

            objects.push(self.parse_object()?);
            self.consume_breaks();
        }

        Ok(AstRoot { objects })
    }

    fn parse_object(&mut self) -> Result<ObjectNode, SyntaxError> {
        let (name, name_span) = self.parse_type_name()?;
        let start = name_span.map(|span| span.start).unwrap_or_else(|| {
            // Anonymous: the span starts at the brace, which is the next token.
            self.tokens
                .peek()
                .map(|token| token.span.start)
                .unwrap_or_default()
        });

        self.expect(TokenKind::LBrace, "Expect '{' to start an object block.")?;
        self.consume_breaks();

        let mut properties = Properties::new();
        let mut children = Vec::new();

        while let Some(token) = self.tokens.peek() {
            if token.kind == TokenKind::RBrace {
                break;
            }

            match token.kind {
                TokenKind::PropertyName | TokenKind::StringLiteral => {
                    let property = self.parse_property()?;

                    // A repeated key would silently keep one of the two values,
                    // which is the kind of mistake a reader cannot see.
                    if properties.contains(&property.key) {
                        return Err(SyntaxError::new(
                            format!("duplicate property `{}`", property.key),
                            property.key_span,
                        ));
                    }

                    properties.insert(property);
                }
                TokenKind::Identifier | TokenKind::LBrace => children.push(self.parse_object()?),
                _ => return Err(unexpected(token, "in an object")),
            }

            self.consume_separators();
        }

        let end = self
            .expect(TokenKind::RBrace, "Expect '}' to close an object block.")?
            .span
            .end;

        Ok(ObjectNode {
            file: 0,
            name,
            name_span,
            span: Span::new(start, end),
            properties,
            children,
        })
    }

    /// The optional dotted name of an object.
    fn parse_type_name(&mut self) -> Result<(String, Option<Span>), SyntaxError> {
        let Some(first) = self.peek_if(TokenKind::Identifier) else {
            return Ok((String::new(), None));
        };

        self.tokens.next();
        let mut name = first.value;
        let mut span = first.span;

        while let Some(token) = self.tokens.peek() {
            if token.kind != TokenKind::Dot {
                break;
            }

            let dot = self.tokens.next().unwrap();

            let Some(next) = self.tokens.peek() else {
                return Err(SyntaxError::new(
                    "Expect an identifier after '.' in a type name.".to_owned(),
                    dot.span,
                ));
            };

            if next.kind != TokenKind::Identifier {
                return Err(unexpected(next, "after '.' in a type name"));
            }

            let next = self.tokens.next().unwrap();
            name.push('.');
            name.push_str(&next.value);
            span = Span::union_span(span, next.span);
        }

        Ok((name, Some(span)))
    }

    fn parse_property(&mut self) -> Result<Property, SyntaxError> {
        // A key is a bare property name or a quoted string.
        let key = match self.tokens.peek() {
            Some(token) if token.kind == TokenKind::PropertyName => self.tokens.next().unwrap(),
            Some(token) if token.kind == TokenKind::StringLiteral => self.tokens.next().unwrap(),
            Some(token) => return Err(unexpected(token, "where a property name belongs")),
            None => {
                return Err(SyntaxError::new(
                    "Unexpected end of input, expected a property name.".to_owned(),
                    Span::empty(),
                ))
            }
        };

        self.expect(TokenKind::Colon, "Expect ':' after property name.")?;
        let value = self.parse_value()?;

        Ok(Property {
            span: Span::new(key.span.start, value.span.end),
            key: key.value,
            key_span: key.span,
            value,
        })
    }

    fn parse_value(&mut self) -> Result<PropertyValue, SyntaxError> {
        // A negative number is a value, not arithmetic: `offset: -1` should not
        // need an expression block. Only a number may follow the sign, so this
        // stays a literal rather than the start of an expression.
        if let Some(minus) = self.peek_if(TokenKind::Minus) {
            self.tokens.next();

            let Some(number) = self.tokens.next() else {
                return Err(SyntaxError::new(
                    "Expect a number after '-' in a value.".to_owned(),
                    minus.span,
                ));
            };

            if number.kind != TokenKind::NumberLiteral {
                return Err(unexpected(&number, "after '-' in a value"));
            }

            let span = Span::new(minus.span.start, number.span.end);
            let value = parse_number(&format!("-{}", number.value), span)?;

            return Ok(PropertyValue::new(
                PropertyValueKind::Literal(LiteralKind::Number(value)),
                span,
            ));
        }

        let Some(token) = self.tokens.peek() else {
            return Err(SyntaxError::new(
                "Unexpected end of input, expected a value.".to_owned(),
                Span::empty(),
            ));
        };

        match token.kind {
            TokenKind::StringLiteral => {
                let token = self.tokens.next().unwrap();

                Ok(literal(LiteralKind::String(token.value), token.span))
            }
            TokenKind::NumberLiteral => {
                let token = self.tokens.next().unwrap();
                let number = parse_number(&token.value, token.span)?;

                Ok(literal(LiteralKind::Number(number), token.span))
            }
            TokenKind::ColorLiteral => {
                let token = self.tokens.next().unwrap();

                Ok(literal(LiteralKind::Color(token.value), token.span))
            }
            TokenKind::BoolLiteral => {
                let token = self.tokens.next().unwrap();

                Ok(literal(
                    LiteralKind::Bool(token.value == "true"),
                    token.span,
                ))
            }
            TokenKind::NullLiteral => {
                let token = self.tokens.next().unwrap();

                Ok(literal(LiteralKind::Null, token.span))
            }
            TokenKind::LBracket => self.parse_list(),
            TokenKind::LBrace | TokenKind::Identifier => {
                let object = self.parse_object()?;
                let span = object.span;

                Ok(PropertyValue::new(PropertyValueKind::Object(object), span))
            }
            TokenKind::LBraceLBrace => self.parse_expression_block(),
            _ => Err(unexpected(token, "as a value")),
        }
    }

    fn parse_list(&mut self) -> Result<PropertyValue, SyntaxError> {
        let open = self.expect(TokenKind::LBracket, "Expect '[' to start a list.")?;
        let mut items = Vec::new();
        // At the start a comma means a leading hole.
        let mut last_was_separator = true;

        loop {
            let mut had_break = false;

            while let Some(token) = self.tokens.peek() {
                if token.kind == TokenKind::LineBreak {
                    self.tokens.next();
                    had_break = true;
                } else {
                    break;
                }
            }

            if had_break {
                last_was_separator = true;
            }

            if self.peek_if(TokenKind::RBracket).is_some() {
                break;
            }

            if self.peek_if(TokenKind::Comma).is_some() {
                let comma = self.tokens.next().unwrap();

                if last_was_separator {
                    // A missing element is `null`, and its span is the
                    // punctuation which stood in for it.
                    items.push(literal(
                        LiteralKind::Null,
                        Span::new(comma.span.start, comma.span.start),
                    ));
                }

                last_was_separator = true;
                continue;
            }

            items.push(self.parse_value()?);
            last_was_separator = false;
        }

        let close = self.expect(TokenKind::RBracket, "Expect ']' to close a list.")?;

        Ok(PropertyValue::new(
            PropertyValueKind::List(items),
            Span::new(open.span.start, close.span.end),
        ))
    }

    fn parse_expression_block(&mut self) -> Result<PropertyValue, SyntaxError> {
        let open = self.expect(
            TokenKind::LBraceLBrace,
            "Expect '{{' to start an expression.",
        )?;

        let mut expr_tokens = Vec::new();

        while let Some(token) = self.tokens.peek() {
            if token.kind == TokenKind::RBraceRBrace {
                break;
            }

            // A token the lexer refused is reported here rather than as a
            // missing `}}`: an unterminated string swallows the rest of the
            // line, `}}` included, and "expect `}}`" would point at the wrong
            // thing.
            if token.kind == TokenKind::Unknown {
                return Err(unexpected(token, "in an expression"));
            }

            expr_tokens.push(self.tokens.next().unwrap());
        }

        let close = self.expect(
            TokenKind::RBraceRBrace,
            "Expect '}}' to close an expression.",
        )?;

        let expression = expression_parser::parse_expression(&expr_tokens)?;

        Ok(PropertyValue::new(
            PropertyValueKind::Expression(expression),
            Span::new(open.span.start, close.span.end),
        ))
    }

    // --- Utility Functions ---

    fn expect(&mut self, kind: TokenKind, message: &str) -> Result<Token, SyntaxError> {
        let span = self
            .tokens
            .peek()
            .map(|token| token.span)
            .unwrap_or_else(Span::empty);

        match self.tokens.next() {
            Some(token) if token.kind == kind => Ok(token),
            Some(token) => Err(SyntaxError::new(
                format!("{message} Found {:?} instead.", token.kind),
                token.span,
            )),
            None => Err(SyntaxError::new(message.to_owned(), span)),
        }
    }

    fn peek_if(&mut self, kind: TokenKind) -> Option<Token> {
        self.tokens.peek().filter(|t| t.kind == kind).cloned()
    }

    fn consume_breaks(&mut self) {
        while let Some(token) = self.tokens.peek() {
            if token.kind == TokenKind::LineBreak || token.kind == TokenKind::Comment {
                self.tokens.next();
            } else {
                break;
            }
        }
    }

    fn consume_separators(&mut self) {
        while let Some(token) = self.tokens.peek() {
            if token.kind == TokenKind::LineBreak
                || token.kind == TokenKind::Comma
                || token.kind == TokenKind::Comment
            {
                self.tokens.next();
            } else {
                break;
            }
        }
    }
}

fn literal(kind: LiteralKind, span: Span) -> PropertyValue {
    PropertyValue::new(PropertyValueKind::Literal(kind), span)
}

/// Parse the text of a number literal, sign included when there was one.
///
/// A fraction is a `decimal` with the scale the source wrote; an integer which
/// does not fit in `i64` becomes a `bigint` rather than an error
/// (`docs/hola/types.md` §9.1–§9.2).
pub(crate) fn parse_number(text: &str, _span: Span) -> Result<NumberValue, SyntaxError> {
    if text.contains('.') {
        // The tokenizer only builds digits and one dot, so this cannot fail;
        // keeping the text, not a parsed value, preserves the scale.
        return Ok(NumberValue::Decimal(text.to_owned()));
    }

    match text.parse::<i64>() {
        Ok(value) => Ok(NumberValue::Int(value)),
        Err(_) => Ok(NumberValue::BigInt(text.to_owned())),
    }
}

/// A message which quotes the token, so a lexer accident is visible.
///
/// `Unknown` carries the text the tokenizer refused (`1e3`, `0x10`, an
/// unterminated string), and a message without it would hide what the program
/// actually said.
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
