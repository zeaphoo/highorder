use hola_parser::tokenizer::{TokenKind, Tokenizer};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_color_tokenization_hex3() {
        let source = "color: #abc";
        let mut tokenizer = Tokenizer::new(source);

        let tokens: Vec<_> = tokenizer.collect();

        assert!(tokens
            .iter()
            .any(|t| t.kind == TokenKind::ColorLiteral && t.value == "#abc"));
    }

    #[test]
    fn test_color_tokenization_hex6() {
        let source = "color: #FF0000";
        let mut tokenizer = Tokenizer::new(source);

        let tokens: Vec<_> = tokenizer.collect();

        assert!(tokens
            .iter()
            .any(|t| t.kind == TokenKind::ColorLiteral && t.value == "#FF0000"));
    }

    #[test]
    fn test_color_tokenization_hex8() {
        let source = "color: #FF0000FF";
        let mut tokenizer = Tokenizer::new(source);

        let tokens: Vec<_> = tokenizer.collect();

        assert!(tokens
            .iter()
            .any(|t| t.kind == TokenKind::ColorLiteral && t.value == "#FF0000FF"));
    }

    #[test]
    fn test_division_operator_in_default_mode() {
        let source = "value: 10 / 2";
        let mut tokenizer = Tokenizer::new(source);

        let tokens: Vec<_> = tokenizer.collect();

        // Should have Slash token, not Unknown
        assert!(tokens
            .iter()
            .any(|t| t.kind == TokenKind::Slash && t.value == "/"));
    }

    #[test]
    fn test_comment_vs_division() {
        let source = r#"
Page {
    // This is a comment
    value: 10 / 2
}
"#;
        let mut tokenizer = Tokenizer::new(source);
        let tokens: Vec<_> = tokenizer.collect();

        // Should have both Comment and Slash tokens
        assert!(tokens.iter().any(|t| t.kind == TokenKind::Comment));
        assert!(tokens.iter().any(|t| t.kind == TokenKind::Slash));
    }

    #[test]
    fn test_invalid_color_format() {
        // Colors with invalid lengths should be treated as unknown
        let source = "color: #12";
        let mut tokenizer = Tokenizer::new(source);

        let tokens: Vec<_> = tokenizer.collect();

        // Should be Unknown, not ColorLiteral
        assert!(tokens
            .iter()
            .any(|t| t.kind == TokenKind::Unknown && t.value == "#12"));
    }
}
