//! The regular-expression subset (`docs/hola/values.md` §7).
//!
//! The engine is Rust's `regex`: it is linear in the input, which is the
//! guarantee the language makes. The specification is a **subset** of that
//! engine (POSIX character classes are refused even though `regex` accepts
//! them), so this module is also the place where "specified" and "accepted"
//! are kept equal.
//!
//! Compiled patterns are cached by their text. The cache is small and fixed:
//! a program with many distinct patterns evicts old entries rather than growing
//! without a bound.

use std::sync::LazyLock;

use parking_lot::Mutex;
use regex::Regex;

/// A pattern literal may not be longer than this (`values.md` §7.1).
pub const MAX_PATTERN_BYTES: usize = 4 * 1024;

/// One match may not look at more than this many input bytes.
pub const MAX_INPUT_BYTES: usize = 1024 * 1024;

/// How many compiled patterns are kept.
const CACHE_CAPACITY: usize = 64;

/// The implementation-defined, deterministic compiled-size bound.
const COMPILED_SIZE_LIMIT: usize = 10 * 1024 * 1024;

/// The stable reason a pattern was refused. Never contains the engine's own
/// message: that text changes between versions (`values.md` §7.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternError {
    /// The pattern is not in the accepted subset or does not compile.
    Syntax,
    /// The pattern literal is longer than [`MAX_PATTERN_BYTES`].
    TooLong,
}

impl PatternError {
    /// The error code the compiler or a host reports.
    pub const fn code(self) -> &'static str {
        match self {
            PatternError::Syntax => "pattern_syntax",
            PatternError::TooLong => "pattern_too_long",
        }
    }
}

/// The error a match reports when the input is too large.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchError {
    Pattern(PatternError),
    InputTooLong,
}

impl MatchError {
    pub const fn code(self) -> &'static str {
        match self {
            MatchError::Pattern(error) => error.code(),
            MatchError::InputTooLong => "input_too_long",
        }
    }
}

/// The closed `format` vocabulary of `values.md` §7 / `data-model.md` §2.
///
/// The pattern is anchored, so a format describes the whole value.
pub fn format_pattern(format: &str) -> Option<&'static str> {
    Some(match format {
        "email" => r"^[^@\s]+@[^@\s]+\.[^@\s]+$",
        "url" => r"^[A-Za-z][A-Za-z0-9+.-]*://[^\s]+$",
        "uuid" => r"^[0-9A-Fa-f]{8}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{12}$",
        "ipv4" => r"^(25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)(\.(25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)){3}$",
        "date" => r"^\d{4}-\d{2}-\d{2}$",
        "time" => r"^\d{2}:\d{2}:\d{2}$",
        "datetime" => r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}$",
        _ => return None,
    })
}

/// Validate a pattern without running it. Used at compile time for a literal.
pub fn validate(pattern: &str) -> Result<(), PatternError> {
    compile(pattern).map(|_| ())
}

/// Search `input` for `pattern` (leftmost-first, as `regex` does).
pub fn is_match(pattern: &str, input: &str) -> Result<bool, MatchError> {
    if input.len() > MAX_INPUT_BYTES {
        return Err(MatchError::InputTooLong);
    }

    let regex = cached(pattern).map_err(MatchError::Pattern)?;
    Ok(regex.is_match(input))
}

fn cached(pattern: &str) -> Result<Regex, PatternError> {
    static CACHE: LazyLock<Mutex<Vec<(String, Regex)>>> = LazyLock::new(|| Mutex::new(Vec::new()));

    let mut cache = CACHE.lock();

    if let Some(index) = cache.iter().position(|(text, _)| text == pattern) {
        let entry = cache.remove(index);
        let regex = entry.1.clone();
        cache.insert(0, entry);
        return Ok(regex);
    }

    let regex = compile(pattern)?;
    cache.insert(0, (pattern.to_owned(), regex.clone()));

    if cache.len() > CACHE_CAPACITY {
        cache.pop();
    }

    Ok(regex)
}

fn compile(pattern: &str) -> Result<Regex, PatternError> {
    if pattern.len() > MAX_PATTERN_BYTES {
        return Err(PatternError::TooLong);
    }

    if is_forbidden(pattern) {
        return Err(PatternError::Syntax);
    }

    regex::RegexBuilder::new(pattern)
        .size_limit(COMPILED_SIZE_LIMIT)
        .build()
        .map_err(|_| PatternError::Syntax)
}

/// The constructs the engine accepts but the language does not
/// (`values.md` §7.3). The rest of the forbidden list is rejected by `regex`
/// itself; these are the two which it would otherwise allow.
fn is_forbidden(pattern: &str) -> bool {
    // POSIX classes are locale-dependent, which is why the specification
    // replaces them with `\p{…}`.
    if pattern.contains("[[:") {
        return true;
    }

    // Named capture groups are outside the §7.2 list (`(?P<name>…)` and
    // `(?<name>…)`); lookbehind is rejected by the engine anyway.
    if pattern.contains("(?P<") || pattern.contains("(?<") {
        return true;
    }

    // `\C` matches a byte and `\G` anchors at the previous match; neither is
    // in the accepted subset.
    let mut characters = pattern.chars().peekable();

    while let Some(character) = characters.next() {
        if character == '\\' {
            match characters.next() {
                Some('C' | 'G') => return true,
                // An escaped backslash does not start the escape; the
                // character after it has already been consumed either way.
                Some(_) | None => {}
            }
        }
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_specified_subset_compiles_and_matches() {
        for pattern in [
            "abc",
            ".",
            "[abc]",
            "[^abc]",
            "[a-z]",
            r"\d",
            r"\p{L}",
            "a*",
            "a+?",
            "a{2,4}",
            "(a|b)",
            "(?:a)",
            "^a$",
            r"\bword\b",
            "(?i)abc",
        ] {
            assert!(validate(pattern).is_ok(), "`{pattern}` should compile");
        }

        assert!(is_match("b", "abc").unwrap());
        assert!(!is_match("^b$", "abc").unwrap());
        assert!(is_match(r"\p{L}+", "héllo").unwrap());
        assert!(is_match(r"\d+", "123").unwrap());
        assert!(is_match("(?m)^b$", "a\nb").unwrap());
        assert!(is_match("(?i)abc", "ABC").unwrap());
    }

    #[test]
    fn forbidden_constructs_report_a_code_not_an_engine_message() {
        for pattern in [
            "[[:alpha:]]",
            r"\C",
            r"\G",
            r"(?=a)",
            r"(?<=a)",
            r"(?<name>a)",
            r"(?P<name>a)",
            r"(a)\1",
        ] {
            assert_eq!(validate(pattern), Err(PatternError::Syntax), "{pattern}");
        }

        // `\p{…}` is the specified replacement for a POSIX class.
        assert!(validate(r"\p{Alphabetic}").is_ok());
    }

    #[test]
    fn limits_are_checked_before_the_engine_runs() {
        let too_long = "a".repeat(MAX_PATTERN_BYTES + 1);
        assert_eq!(validate(&too_long), Err(PatternError::TooLong));

        let input = "a".repeat(MAX_INPUT_BYTES + 1);
        assert_eq!(is_match("a", &input).unwrap_err(), MatchError::InputTooLong);
    }

    #[test]
    fn the_cache_keeps_working_after_eviction() {
        for index in 0..(CACHE_CAPACITY + 4) {
            let pattern = format!("a{{{index}}}");
            assert!(validate(&pattern).is_ok());
        }

        assert!(is_match("a{4}", "aaaa").unwrap());
    }
}
