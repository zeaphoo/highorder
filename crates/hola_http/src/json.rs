//! `serde_json` values as HOLA values.
//!
//! A response body is a string until something decides what it means. `Fetch`
//! can be told to read one as JSON (`as: "json"`), and what a document then
//! holds is an ordinary HOLA value: objects are `locals`-shaped, arrays are
//! lists, numbers are numbers. Nothing about the shape is special, so a
//! document indexes it with the syntax it already has.

use hola_bytecode::value::{Object, Value};
use serde_json::Value as Json;

/// Convert a JSON value into a HOLA value.
///
/// `null` becomes `Value::null()`, which is what a missing field already reads
/// as, so `{{ body.user.name }}` behaves the same whether a field is `null` or
/// absent.
pub fn to_value(value: &Json) -> Value {
    match value {
        Json::Null => Value::null(),
        Json::Bool(value) => Value::bool(*value),
        Json::Number(number) => {
            if let Some(value) = number.as_i64() {
                Value::integer(value)
            } else if let Some(value) = number.as_u64() {
                // A positive integer which does not fit `i64`: the machine has
                // one integer type, so a value this large is a float rather
                // than an error. Documents do not carry 64-bit ids with the top
                // bit set on purpose.
                Value::float(value as f64)
            } else {
                Value::float(number.as_f64().unwrap_or(f64::NAN))
            }
        }
        Json::String(value) => Value::string(value.clone()),
        Json::Array(values) => Value::vec(values.iter().map(to_value).collect()),
        Json::Object(entries) => {
            let mut object = Object::new();

            for (key, value) in entries {
                object.insert(key.clone(), to_value(value));
            }

            Value::object(object)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Value {
        to_value(&serde_json::from_str::<Json>(text).expect("valid json"))
    }

    #[test]
    fn scalars_keep_their_kind() {
        assert!(parse("null").is_null());
        assert_eq!(parse("true"), Value::bool(true));
        assert_eq!(parse("42"), Value::integer(42));
        assert_eq!(parse("1.5"), Value::float(1.5));
        assert_eq!(parse("\"hola\""), Value::string("hola"));
    }

    #[test]
    fn containers_are_the_documents_own_shapes() {
        let value = parse(r#"{"user":{"name":"ada"},"ids":[1,2,3]}"#);

        let object = value.borrow_ref::<Object>().expect("an object");
        let user = object.get("user").expect("user").clone();
        let user = user.borrow_ref::<Object>().expect("user is an object");

        let name = user.get("name").and_then(|name| name.as_string()).unwrap();
        assert_eq!(name.as_str(), "ada");

        let ids = object.get("ids").expect("ids").clone();
        let ids = ids
            .borrow_ref::<hola_bytecode::value::Vec>()
            .expect("a list");

        assert_eq!(ids.get(0), Some(&Value::integer(1)));
        assert_eq!(ids.get(2), Some(&Value::integer(3)));
    }

    #[test]
    fn a_number_too_large_for_i64_becomes_a_float() {
        assert_eq!(
            parse("18446744073709551615"),
            Value::float(1.8446744073709552e19)
        );
    }
}
