use crate::position::{BytePos, Span};

#[derive(Debug, PartialEq, Clone)]
pub struct Token {
    pub kind: TokenKind,
    pub value: String,
    pub span: Span,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum TokenKind {
    // Hola structure tokens
    Identifier,    // Page
    PropertyName,  // name
    StringLiteral, // "hello"
    NumberLiteral, // 123
    ColorLiteral,  // #FF0000, #abc, rgb(255,0,0)
    BoolLiteral,   // true, false
    NullLiteral,   // null
    LBrace,        // {
    RBrace,        // }
    LBracket,      // [
    RBracket,      // ]
    Colon,         // :
    Comma,         // ,
    LineBreak,     // \n
    Comment,       // // ...

    // Expression-specific tokens
    Plus,        // +
    Minus,       // -
    Star,        // *
    Slash,       // /
    Percent,     // %
    StarStar,    // **
    Question,    // ?
    QuestionDot, // ?.
    Is,          // is
    As,          // as
    In,          // in
    Bang,        // !
    Equal,       // =
    LParen,      // (
    RParen,      // )
    Dot,         // .

    // Two-character tokens
    BangEqual,    // !=
    EqualEqual,   // ==
    Greater,      // >
    GreaterEqual, // >=
    Less,         // <
    LessEqual,    // <=
    AndAnd,       // &&
    OrOr,         // ||

    // State-switching tokens
    LBraceLBrace, // {{
    RBraceRBrace, // }}

    // Meta tokens
    Eof,
    Unknown,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum TokenizerState {
    Default,
    InExpression,
}

pub struct Tokenizer {
    /// The source as characters, with a cursor.
    ///
    /// Characters rather than a `Peekable<Chars>`, because reading a number
    /// needs to look one past the current character to tell `1.5` from `1.`
    /// and `1..2`, and a peekable iterator cannot look that far.
    chars: Vec<char>,
    cursor: usize,
    state: TokenizerState,
    current_pos: BytePos,
}

impl Iterator for Tokenizer {
    type Item = Token;

    fn next(&mut self) -> Option<Self::Item> {
        match self.state {
            TokenizerState::Default => self.next_default(),
            TokenizerState::InExpression => self.next_expression(),
        }
    }
}

impl Tokenizer {
    pub fn new(source: &str) -> Self {
        Tokenizer {
            chars: source.chars().collect(),
            cursor: 0,
            state: TokenizerState::Default,
            current_pos: BytePos(0),
        }
    }

    fn advance_char(&mut self) -> Option<char> {
        if let Some(&ch) = self.chars.get(self.cursor) {
            self.cursor += 1;
            self.current_pos = self.current_pos.shift(ch);
            Some(ch)
        } else {
            None
        }
    }

    fn peek_char(&self) -> Option<&char> {
        self.chars.get(self.cursor)
    }

    /// The character `offset` positions after the cursor.
    fn peek_char_at(&self, offset: usize) -> Option<&char> {
        self.chars.get(self.cursor + offset)
    }

    fn make_token(&self, kind: TokenKind, value: String, start_pos: BytePos) -> Token {
        Token {
            kind,
            value,
            span: Span::new(start_pos, self.current_pos),
        }
    }

    fn next_default(&mut self) -> Option<Token> {
        self.skip_whitespace();
        let start_pos = self.current_pos;
        let ch = self.advance_char()?;

        match ch {
            '{' => {
                if self.peek_char() == Some(&'{') {
                    self.advance_char(); // consume '{'
                    self.state = TokenizerState::InExpression;
                    Some(self.make_token(TokenKind::LBraceLBrace, "{{".to_string(), start_pos))
                } else {
                    Some(self.make_token(TokenKind::LBrace, "{".to_string(), start_pos))
                }
            }
            '}' => Some(self.make_token(TokenKind::RBrace, "}".to_string(), start_pos)),
            '[' => Some(self.make_token(TokenKind::LBracket, "[".to_string(), start_pos)),
            ']' => Some(self.make_token(TokenKind::RBracket, "]".to_string(), start_pos)),
            ':' => Some(self.make_token(TokenKind::Colon, ":".to_string(), start_pos)),
            ',' => Some(self.make_token(TokenKind::Comma, ",".to_string(), start_pos)),
            '\n' => Some(self.make_token(TokenKind::LineBreak, "\n".to_string(), start_pos)),
            '.' => Some(self.make_token(TokenKind::Dot, ".".to_string(), start_pos)),
            '/' => {
                match self.peek_char() {
                    Some('/') => self.read_comment(start_pos),
                    Some('*') => self.read_block_comment(start_pos),
                    _ => {
                        // Division operator in default mode
                        Some(self.make_token(TokenKind::Slash, "/".to_string(), start_pos))
                    }
                }
            }
            // Only a sign before a number, never an operator: the document
            // layer has no arithmetic, and `parse_value` rejects anything else
            // after it.
            '-' => Some(self.make_token(TokenKind::Minus, "-".to_string(), start_pos)),
            '#' => self.read_color(start_pos),
            '"' | '\'' => self.read_string(ch, start_pos),
            c if c.is_ascii_alphabetic() || c == '_' => self.read_identifier(c, start_pos),
            c if c.is_ascii_digit() => self.read_number(c, start_pos),
            _ => Some(self.make_token(TokenKind::Unknown, ch.to_string(), start_pos)),
        }
    }

    fn next_expression(&mut self) -> Option<Token> {
        self.skip_whitespace();
        let start_pos = self.current_pos;
        let ch = self.advance_char()?;

        match ch {
            '}' => {
                if self.peek_char() == Some(&'}') {
                    self.advance_char(); // consume '}'
                    self.state = TokenizerState::Default;
                    Some(self.make_token(TokenKind::RBraceRBrace, "}}".to_string(), start_pos))
                } else {
                    Some(self.make_token(TokenKind::RBrace, "}".to_string(), start_pos))
                }
            }
            '+' => Some(self.make_token(TokenKind::Plus, "+".to_string(), start_pos)),
            '-' => Some(self.make_token(TokenKind::Minus, "-".to_string(), start_pos)),
            '*' => {
                if self.peek_char() == Some(&'*') {
                    self.advance_char();
                    Some(self.make_token(TokenKind::StarStar, "**".to_string(), start_pos))
                } else {
                    Some(self.make_token(TokenKind::Star, "*".to_string(), start_pos))
                }
            }
            '/' => Some(self.make_token(TokenKind::Slash, "/".to_string(), start_pos)),
            '%' => Some(self.make_token(TokenKind::Percent, "%".to_string(), start_pos)),
            '?' => {
                // `?.` is optional chaining; a single `?` is `??` or `?:`,
                // which the parser decides from the token after it.
                if self.peek_char() == Some(&'.') {
                    self.advance_char();
                    Some(self.make_token(TokenKind::QuestionDot, "?.".to_string(), start_pos))
                } else {
                    Some(self.make_token(TokenKind::Question, "?".to_string(), start_pos))
                }
            }
            ':' => Some(self.make_token(TokenKind::Colon, ":".to_string(), start_pos)),
            '(' => Some(self.make_token(TokenKind::LParen, "(".to_string(), start_pos)),
            ')' => Some(self.make_token(TokenKind::RParen, ")".to_string(), start_pos)),
            '[' => Some(self.make_token(TokenKind::LBracket, "[".to_string(), start_pos)),
            ']' => Some(self.make_token(TokenKind::RBracket, "]".to_string(), start_pos)),
            ',' => Some(self.make_token(TokenKind::Comma, ",".to_string(), start_pos)),
            '.' => Some(self.make_token(TokenKind::Dot, ".".to_string(), start_pos)),
            '=' => self.one_or_two_char('=', TokenKind::EqualEqual, TokenKind::Equal, start_pos),
            '!' => self.one_or_two_char('=', TokenKind::BangEqual, TokenKind::Bang, start_pos),
            '>' => {
                self.one_or_two_char('=', TokenKind::GreaterEqual, TokenKind::Greater, start_pos)
            }
            '<' => self.one_or_two_char('=', TokenKind::LessEqual, TokenKind::Less, start_pos),
            '&' => {
                if self.peek_char() == Some(&'&') {
                    self.advance_char();
                    Some(self.make_token(TokenKind::AndAnd, "&&".to_string(), start_pos))
                } else {
                    Some(self.make_token(TokenKind::Unknown, "&".to_string(), start_pos))
                }
            }
            '|' => {
                if self.peek_char() == Some(&'|') {
                    self.advance_char();
                    Some(self.make_token(TokenKind::OrOr, "||".to_string(), start_pos))
                } else {
                    Some(self.make_token(TokenKind::Unknown, "|".to_string(), start_pos))
                }
            }
            '#' => self.read_color(start_pos),
            '"' | '\'' => self.read_string(ch, start_pos),
            c if c.is_ascii_alphabetic() || c == '_' => self.read_identifier(c, start_pos),
            c if c.is_ascii_digit() => self.read_number(c, start_pos),
            _ => Some(self.make_token(TokenKind::Unknown, ch.to_string(), start_pos)),
        }
    }

    fn skip_whitespace(&mut self) {
        while let Some(&c) = self.peek_char() {
            if c.is_whitespace() && c != '\n' {
                self.advance_char();
            } else {
                break;
            }
        }
    }

    fn read_string(&mut self, quote: char, start_pos: BytePos) -> Option<Token> {
        let mut value = String::new();
        while let Some(&c) = self.peek_char() {
            if c == quote {
                self.advance_char();
                return Some(self.make_token(TokenKind::StringLiteral, value, start_pos));
            }
            if c == '\\' {
                self.advance_char();
                if let Some(&n) = self.peek_char() {
                    let ch = match n {
                        'n' => '\n',
                        'r' => '\r',
                        't' => '\t',
                        'v' => '\u{000B}',
                        'b' => '\u{0008}',
                        'f' => '\u{000C}',
                        'a' => '\u{0007}',
                        '\\' => '\\',
                        '"' => '"',
                        '\'' => '\'',
                        other => other,
                    };
                    value.push(ch);
                    self.advance_char();
                    continue;
                } else {
                    break;
                }
            }
            value.push(self.advance_char().unwrap());
        }

        // Ran out of input before the closing quote: the whole run is what the
        // parser will report, so it keeps the opening quote and everything
        // after it.
        let mut raw = String::from(quote);
        raw.push_str(&value);

        Some(self.make_token(TokenKind::Unknown, raw, start_pos))
    }

    fn read_identifier(&mut self, first: char, start_pos: BytePos) -> Option<Token> {
        let mut value = String::new();
        value.push(first);
        while let Some(&c) = self.peek_char() {
            if c.is_ascii_alphanumeric() || c == '_' {
                value.push(self.advance_char().unwrap());
            } else {
                break;
            }
        }

        let kind = match value.as_str() {
            "true" | "false" => TokenKind::BoolLiteral,
            "null" => TokenKind::NullLiteral,
            // `in`, `is` and `as` are operators, but only inside an expression:
            // a property may still be called `in`, `is` or `as`.
            "in" if self.state == TokenizerState::InExpression => TokenKind::In,
            "is" if self.state == TokenizerState::InExpression => TokenKind::Is,
            "as" if self.state == TokenizerState::InExpression => TokenKind::As,
            _ => {
                if self.state == TokenizerState::Default && first.is_ascii_lowercase() {
                    TokenKind::PropertyName
                } else {
                    TokenKind::Identifier
                }
            }
        };
        Some(self.make_token(kind, value, start_pos))
    }

    fn read_number(&mut self, first: char, start_pos: BytePos) -> Option<Token> {
        let mut value = String::new();
        value.push(first);
        self.take_digits(&mut value);

        // A fraction only when the dot is followed by a digit. `1.` and `1..2`
        // therefore end the number at the dot, instead of building `1.` /
        // `1..2` and failing to parse them as a float further down.
        if self.peek_char() == Some(&'.')
            && self.peek_char_at(1).is_some_and(|c| c.is_ascii_digit())
        {
            value.push(self.advance_char().unwrap());
            self.take_digits(&mut value);
        }

        // A number glued to anything else (`1e3`, `0x10`, `1abc`) is not a
        // number we understand. Reporting it as one token is what makes it an
        // error: reading just the `1` would run the expression with a silently
        // wrong value.
        if self
            .peek_char()
            .is_some_and(|c| c.is_alphanumeric() || *c == '_')
        {
            let mut raw = value;

            while let Some(&c) = self.peek_char() {
                if c.is_alphanumeric() || c == '_' || c == '.' {
                    raw.push(self.advance_char().unwrap());
                } else {
                    break;
                }
            }

            return Some(self.make_token(TokenKind::Unknown, raw, start_pos));
        }

        Some(self.make_token(TokenKind::NumberLiteral, value, start_pos))
    }

    /// Consume digits, dropping the `_` separators.
    fn take_digits(&mut self, value: &mut String) {
        while let Some(&c) = self.peek_char() {
            if c == '_' {
                self.advance_char();
            } else if c.is_ascii_digit() {
                value.push(self.advance_char().unwrap());
            } else {
                break;
            }
        }
    }

    fn read_comment(&mut self, start_pos: BytePos) -> Option<Token> {
        let mut value = String::new();
        self.advance_char(); // consume second '/'
        while let Some(&c) = self.peek_char() {
            if c == '\n' {
                break;
            }
            value.push(self.advance_char().unwrap());
        }
        Some(self.make_token(TokenKind::Comment, value, start_pos))
    }

    fn read_block_comment(&mut self, start_pos: BytePos) -> Option<Token> {
        let mut value = String::new();
        self.advance_char(); // consume '*', now we've consumed '/*'

        while let Some(&c) = self.peek_char() {
            if c == '*' {
                self.advance_char(); // consume '*'
                if self.peek_char() == Some(&'/') {
                    self.advance_char(); // consume '/'
                    break;
                } else {
                    value.push('*');
                    continue;
                }
            }
            value.push(self.advance_char().unwrap());
        }

        Some(self.make_token(TokenKind::Comment, value, start_pos))
    }

    fn read_color(&mut self, start_pos: BytePos) -> Option<Token> {
        let mut value = String::new();
        value.push('#'); // Already consumed '#'

        // Check if it's a hex color: #RGB or #RRGGBB or #RRGGBBAA
        while let Some(&c) = self.peek_char() {
            if c.is_ascii_hexdigit() {
                value.push(self.advance_char().unwrap());
            } else {
                break;
            }
        }

        // Valid hex color lengths: 3, 4, 6, 8
        let hex_len = value.len() - 1; // -1 for '#'
        if hex_len == 3 || hex_len == 4 || hex_len == 6 || hex_len == 8 {
            return Some(self.make_token(TokenKind::ColorLiteral, value, start_pos));
        }

        // If not a valid hex color, return as unknown
        Some(self.make_token(TokenKind::Unknown, value, start_pos))
    }

    fn one_or_two_char(
        &mut self,
        next_char: char,
        two_kind: TokenKind,
        one_kind: TokenKind,
        start_pos: BytePos,
    ) -> Option<Token> {
        if self.peek_char() == Some(&next_char) {
            self.advance_char();
            Some(self.make_token(two_kind, format!("{}{}", next_char, next_char), start_pos))
        } else {
            Some(self.make_token(one_kind, next_char.to_string(), start_pos))
        }
    }
}
