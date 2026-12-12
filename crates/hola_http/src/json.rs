//! `serde_json` values as HOLA values.
//!
//! A response body is a string until something decides what it means. `Fetch`
//! can be told to read one as JSON (`as: "json"`), and what a document then
//! holds is an ordinary HOLA value: objects are `locals`-shaped, arrays are
//! lists, numbers are numbers. Nothing about the shape is special, so a
//! document indexes it with the syntax it already has.

use hola_bytecode::value::bigint::BigIntValue;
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
            // `arbitrary_precision` keeps the JSON text, which is the only way
            // to read `1.50` as a decimal with scale 2 instead of an `f64`.
            let text = number.to_string();

            if text.contains(['.', 'e', 'E']) {
                Value::decimal(&text)
            } else if let Some(value) = number.as_i64() {
                Value::integer(value)
            } else if let Some(value) = number.as_u64() {
                Value::from_bigint(BigIntValue::from_u64(value))
            } else {
                Value::bigint(&text)
            }
        }
        Json::String(value) => Value::string(value.clone()),
        Json::Array(values) => Value::vec(values.iter().map(to_value).collect()),
        Json::Object(entries) => {
            // Date/time are tagged so a JSON snapshot round-trips their type;
            // plain strings remain strings (`types.md` §9.5).
            if entries.len() == 1 {
                if let Some(text) = entries.get("$date").and_then(Json::as_str) {
                    if let Some(date) = hola_bytecode::value::date::DateValue::parse(text) {
                        return Value::date_value(date);
                    }
                }
                if let Some(text) = entries.get("$datetime").and_then(Json::as_str) {
                    if let Some(instant) = hola_bytecode::value::date::DateTimeValue::parse(text) {
                        return Value::datetime_value(instant);
                    }
                }
            }

            let mut object = Object::new();

            for (key, value) in entries {
                object.insert(key.clone(), to_value(value));
            }

            Value::object(object)
        }
    }
}

/// Convert a HOLA value back into JSON, for snapshots and diagnostics.
///
/// Only the documented data-model shapes are numbers/strings/lists/objects;
/// anything else is written as its display string rather than failing a save.
pub fn to_json(value: &Value) -> Json {
    if value.is_null() {
        return Json::Null;
    }
    if let Some(value) = value.as_bool() {
        return Json::Bool(value);
    }
    if let Some(value) = value.as_signed() {
        return Json::from(value);
    }
    if let Some(value) = value.as_unsigned() {
        return Json::from(value);
    }
    if let Some(value) = value.as_float() {
        return Json::from(value);
    }
    if value.is_bigint() || value.is_decimal() {
        return serde_json::from_str(&value.to_string()).unwrap_or(Json::Null);
    }
    if let Some(value) = value.as_date() {
        return serde_json::json!({ "$date": value.as_str() });
    }
    if let Some(value) = value.as_datetime() {
        return serde_json::json!({ "$datetime": value.as_str() });
    }
    if let Some(value) = value.as_string() {
        return Json::String(value.as_str().to_owned());
    }
    if let Some(values) = value.as_vec() {
        return Json::Array(values.iter().map(to_json).collect());
    }
    if let Some(values) = value.as_tuple() {
        return Json::Array(values.iter().map(to_json).collect());
    }
    if let Some(object) = value.as_object() {
        let mut map = serde_json::Map::new();
        for (key, value) in object.iter() {
            map.insert(key.to_string(), to_json(value));
        }
        return Json::Object(map);
    }

    Json::String(value.to_string())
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
        assert_eq!(parse("1.5").to_string(), "1.5");
        assert!(parse("1.5").is_decimal());
        assert_eq!(parse("1.50").to_string(), "1.50");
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
    fn a_number_too_large_for_i64_becomes_a_bigint() {
        let value = parse("18446744073709551615");
        assert!(value.is_bigint());
        assert_eq!(value.to_string(), "18446744073709551615");
    }

    #[test]
    fn dates_round_trip_with_their_type() {
        let date = Value::date("2024-05-06");
        let json = to_json(&date);
        assert_eq!(json, serde_json::json!({ "$date": "2024-05-06" }));
        let back = to_value(&json);
        assert!(back.is_date());
        assert_eq!(back.to_string(), "2024-05-06");

        let instant = Value::datetime("2024-05-06T07:08:09Z");
        let back = to_value(&to_json(&instant));
        assert!(back.is_datetime());
        assert_eq!(back.to_string(), "2024-05-06T07:08:09Z");
    }

    #[test]
    fn a_fraction_keeps_the_json_text() {
        assert_eq!(parse("0.10").to_string(), "0.10");
        assert_eq!(parse("1e3").to_string(), "1000");
    }
}
