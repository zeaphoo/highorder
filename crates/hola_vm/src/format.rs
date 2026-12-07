//! Formatting for `Kind::Format`.
//!
//! HOLA's `Format`/`{{ }}` text supports `{}` placeholders with an optional
//! numeric precision (`{:.2}`), which is the one place it goes beyond rune's
//! plain `{}`. The value formatting itself lives in [`crate::vm::ops`] so that
//! there is a single implementation of "how a value reads as text".

use hola_bytecode::error::{VmError, VmErrorKind};
use hola_bytecode::value::Value;

use crate::vm::ops;

/// Expand a template with the given values.
///
/// `{{` and `}}` are literal braces. A placeholder without a matching value is
/// an error rather than a silent empty string, so a typo in a template does not
/// produce output which is quietly wrong.
pub fn format(template: &str, values: &[Value]) -> Result<String, VmError> {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    let mut index = 0;

    while let Some(position) = rest.find('{') {
        out.push_str(&rest[..position]);
        rest = &rest[position..];

        if let Some(after) = rest.strip_prefix("{{") {
            out.push('{');
            rest = after;
            continue;
        }

        let Some(end) = rest.find('}') else {
            out.push_str(rest);
            return Ok(out);
        };

        let spec = &rest[..=end];
        let value = values.get(index).ok_or_else(|| {
            VmError::new(VmErrorKind::FormatError {
                message: format!(
                    "placeholder {} has no value ({} given)",
                    index + 1,
                    values.len()
                ),
            })
        })?;

        out.push_str(&ops::format_value(value, spec)?);
        index += 1;
        rest = &rest[end + 1..];
    }

    // An escaped closing brace outside a placeholder.
    out.push_str(&rest.replace("}}", "}"));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_placeholders_in_order() {
        assert_eq!(
            format("a={} b={}", &[Value::integer(1), Value::string("x")]).unwrap(),
            "a=1 b=x"
        );
    }

    #[test]
    fn supports_precision() {
        assert_eq!(format("{:.2}%", &[Value::float(12.345)]).unwrap(), "12.35%");
    }

    #[test]
    fn escapes_braces() {
        assert_eq!(format("{{}}", &[]).unwrap(), "{}");
        assert_eq!(format("a}}", &[]).unwrap(), "a}");
    }

    #[test]
    fn missing_value_is_an_error() {
        let error = format("{} {}", &[Value::integer(1)]).unwrap_err();
        assert!(error.to_string().contains("placeholder 2 has no value"));
    }

    #[test]
    fn plain_text_is_unchanged() {
        assert_eq!(format("hello", &[]).unwrap(), "hello");
    }
}
