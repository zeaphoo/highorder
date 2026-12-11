//! The `Memory` data commands.
//!
//! A `Memory` declaration is a global slot on the machine (`hola_vm::Globals`),
//! so the handler only needs the slot number the compiler put in `__slot`.
//! `Store`/`Session` will use the same shapes later; this module deliberately
//! talks in values, not in a backend.

use hola_bytecode::convert::{patch, unset};
use hola_bytecode::error::{VmError, VmErrorKind};
use hola_bytecode::handler::{FunctionHandler, RuntimeContext};
use hola_bytecode::host::HostCtx;
use hola_bytecode::inst::Address;
use hola_bytecode::stack::Stack;
use hola_bytecode::value::{Object, Value};

pub const NAMES: &[&str] = &[
    "Load",
    "Save",
    "Update",
    "CreateObject",
    "UpdateObject",
    "DeleteObject",
];

pub fn install(context: &mut RuntimeContext) {
    context.function(["Load"], FunctionHandler::new("Load", 1, load));
    context.function(["Save"], FunctionHandler::new("Save", 1, save));
    context.function(["Update"], FunctionHandler::new("Update", 1, update));
    context.function(
        ["CreateObject"],
        FunctionHandler::new("CreateObject", 1, create_object),
    );
    context.function(
        ["UpdateObject"],
        FunctionHandler::new("UpdateObject", 1, update_object),
    );
    context.function(
        ["DeleteObject"],
        FunctionHandler::new("DeleteObject", 1, delete_object),
    );
}

fn object_argument<'a>(
    stack: &'a Stack,
    addr: Address,
) -> Result<hola_bytecode::shared::Ref<'a, Object>, VmError> {
    let value = stack.at(addr);

    value.as_object().ok_or_else(|| {
        VmError::new(VmErrorKind::ExpectedType {
            expected: "object",
            actual: value.type_info(),
        })
    })
}

fn slot(argument: &Object) -> Result<usize, VmError> {
    argument
        .get("__slot")
        .and_then(Value::as_signed)
        .and_then(|slot| usize::try_from(slot).ok())
        .ok_or_else(|| VmError::host_code("host", "data command has no slot"))
}

fn id_slot(argument: &Object) -> Result<usize, VmError> {
    argument
        .get("__id_slot")
        .and_then(Value::as_signed)
        .and_then(|slot| usize::try_from(slot).ok())
        .ok_or_else(|| VmError::host_code("host", "data command has no id slot"))
}

#[derive(Clone)]
struct Field {
    name: String,
    data_type: Option<String>,
    required: bool,
    default: Option<Value>,
    values: Vec<String>,
    unique: bool,
    min_length: Option<Value>,
    max_length: Option<Value>,
    min: Option<Value>,
    max: Option<Value>,
    pattern: Option<String>,
    format: Option<String>,
}

fn schema(argument: &Object) -> Result<Vec<Field>, VmError> {
    let Some(fields) = argument.get("__fields") else {
        return Ok(Vec::new());
    };

    let Some(fields) = fields.as_vec() else {
        return Err(VmError::host_code("host", "__fields must be a list"));
    };

    let mut result = Vec::new();

    for field in fields.iter() {
        let Some(field) = field.as_object() else {
            return Err(VmError::host_code(
                "host",
                "__fields entries must be objects",
            ));
        };

        let name = field
            .get("name")
            .and_then(|value| value.as_string().map(|value| value.as_str().to_owned()))
            .ok_or_else(|| VmError::host_code("host", "__fields.name must be a string"))?;

        let data_type = field.get("type").and_then(|value| {
            if value.is_null() {
                None
            } else {
                value.as_string().map(|value| value.as_str().to_owned())
            }
        });

        let required = field
            .get("required")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let unique = field
            .get("unique")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let default = field
            .get("default")
            .filter(|value| !value.is_null())
            .cloned();

        let values = field
            .get("values")
            .and_then(Value::as_vec)
            .map(|values| {
                values
                    .iter()
                    .filter_map(|value| value.as_string().map(|value| value.as_str().to_owned()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        let constraint = |key: &str| field.get(key).filter(|value| !value.is_null()).cloned();

        let pattern = field.get("pattern").and_then(|value| {
            if value.is_null() {
                None
            } else {
                value.as_string().map(|value| value.as_str().to_owned())
            }
        });
        let format = field.get("format").and_then(|value| {
            if value.is_null() {
                None
            } else {
                value.as_string().map(|value| value.as_str().to_owned())
            }
        });

        result.push(Field {
            name,
            data_type,
            required,
            default,
            values,
            unique,
            min_length: constraint("min_length"),
            max_length: constraint("max_length"),
            min: constraint("min"),
            max: constraint("max"),
            pattern,
            format,
        });
    }

    Ok(result)
}

fn unique_keys(argument: &Object) -> Result<Vec<Vec<String>>, VmError> {
    let Some(keys) = argument.get("__unique_keys") else {
        return Ok(Vec::new());
    };

    let Some(keys) = keys.as_vec() else {
        return Err(VmError::host_code("host", "__unique_keys must be a list"));
    };

    let mut result = Vec::new();
    for group in keys.iter() {
        let Some(group) = group.as_vec() else {
            return Err(VmError::host_code(
                "host",
                "__unique_keys entries must be lists",
            ));
        };

        let mut names = Vec::new();
        for key in group.iter() {
            let Some(key) = key.as_string() else {
                return Err(VmError::host_code(
                    "host",
                    "__unique_keys entries must be strings",
                ));
            };
            names.push(key.as_str().to_owned());
        }
        result.push(names);
    }

    Ok(result)
}

fn all_unique_keys(fields: &[Field], mut keys: Vec<Vec<String>>) -> Vec<Vec<String>> {
    for field in fields {
        if field.unique {
            let key = vec![field.name.clone()];
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    keys
}

fn unique_conflict(field: &str) -> VmError {
    validation(field, "unique")
}

fn check_unique(
    rows: &[Value],
    candidate: &Value,
    keys: &[Vec<String>],
    skip: Option<usize>,
) -> Result<(), VmError> {
    if keys.is_empty() {
        return Ok(());
    }

    let Some(candidate) = candidate.as_object() else {
        return Ok(());
    };

    for (index, row) in rows.iter().enumerate() {
        if skip == Some(index) {
            continue;
        }

        let Some(row) = row.as_object() else {
            continue;
        };

        for group in keys {
            let mut same = true;
            let mut complete = true;
            for key in group {
                let left = candidate.get(key).cloned().unwrap_or_else(Value::null);
                let right = row.get(key).cloned().unwrap_or_else(Value::null);

                if left.is_null() || right.is_null() {
                    complete = false;
                    break;
                }

                if !left.equal(&right) {
                    same = false;
                    break;
                }
            }

            if complete && same {
                return Err(unique_conflict(
                    group.first().map(String::as_str).unwrap_or(""),
                ));
            }
        }
    }

    Ok(())
}

fn validation(field: &str, code: &str) -> VmError {
    let mut details = Object::new();
    details.insert("field", Value::string(field));
    details.insert("code", Value::string(code));

    VmError::host_code("validation", "validation failed").with_details(Value::object(details))
}

fn check_field(value: &Value, field: &Field) -> Result<(), VmError> {
    if value.is_null() {
        return Ok(());
    }

    if !field.values.is_empty() {
        let Some(text) = value.as_string() else {
            return Err(validation(&field.name, "type"));
        };

        if !field
            .values
            .iter()
            .any(|candidate| candidate == text.as_str())
        {
            return Err(validation(&field.name, "enum"));
        }

        return Ok(());
    }

    let Some(data_type) = &field.data_type else {
        return Ok(());
    };

    let matches = match data_type.as_str() {
        "string" => value.is_string(),
        "int" | "integer" => value.is_integer(),
        "float" => value.is_float(),
        "bigint" => value.is_bigint(),
        "decimal" => value.is_decimal(),
        "number" => value.is_number(),
        "bool" | "boolean" => value.is_bool(),
        "date" => value.is_date(),
        "datetime" => value.is_datetime(),
        "list" | "array" => value.is_vec(),
        "object" => value.is_object(),
        _ => true,
    };

    if !matches {
        return Err(validation(&field.name, "type"));
    }

    if let Some(min) = &field.min_length {
        if let (Some(length), Some(min)) = (hola_bytecode::convert::length(value), min.as_signed())
        {
            if (length as i64) < min {
                return Err(validation(&field.name, "min_length"));
            }
        }
    }

    if let Some(max) = &field.max_length {
        if let (Some(length), Some(max)) = (hola_bytecode::convert::length(value), max.as_signed())
        {
            if (length as i64) > max {
                return Err(validation(&field.name, "max_length"));
            }
        }
    }

    if let Some(min) = &field.min {
        if value.is_number() {
            if let Some(std::cmp::Ordering::Less) = hola_bytecode::convert::numeric_cmp(value, min)
            {
                return Err(validation(&field.name, "min"));
            }
        } else {
            return Err(validation(&field.name, "type"));
        }
    }

    if let Some(max) = &field.max {
        if value.is_number() {
            if let Some(std::cmp::Ordering::Greater) =
                hola_bytecode::convert::numeric_cmp(value, max)
            {
                return Err(validation(&field.name, "max"));
            }
        } else {
            return Err(validation(&field.name, "type"));
        }
    }

    if let Some(pattern) = &field.pattern {
        let Some(text) = value.as_string() else {
            return Err(validation(&field.name, "type"));
        };
        match hola_bytecode::regex::is_match(pattern, text.as_str()) {
            Ok(true) => {}
            Ok(false) => return Err(validation(&field.name, "pattern")),
            Err(error) => return Err(validation(&field.name, error.code())),
        }
    }

    if let Some(format) = &field.format {
        let Some(text) = value.as_string() else {
            return Err(validation(&field.name, "type"));
        };
        let pattern =
            hola_bytecode::regex::format_pattern(format).expect("the compiler checked the format");
        match hola_bytecode::regex::is_match(pattern, text.as_str()) {
            Ok(true) => {}
            Ok(false) => return Err(validation(&field.name, &format!("{format}_format"))),
            Err(error) => return Err(validation(&field.name, error.code())),
        }
    }

    Ok(())
}

/// Fill declared fields which are absent from a stored document.
///
/// Reads synthesize `default`, or `null` when there is no default; the write is
/// not persisted (data-model.md §4.1).
fn synthesize(value: Value, fields: &[Field]) -> Value {
    let Some(object) = value.as_object() else {
        return value;
    };

    let mut result = object.clone();
    for field in fields {
        if !result.contains_key(&field.name) {
            result.insert(
                field.name.clone(),
                field.default.clone().unwrap_or_else(Value::null),
            );
        }
    }

    Value::object(result)
}

fn validate_create(value: Value, fields: &[Field]) -> Result<Value, VmError> {
    let Some(object) = value.as_object() else {
        return Err(validation("", "type"));
    };

    let mut result = Object::new();
    for (key, value) in object.iter() {
        result.insert(key.to_string(), value.clone());
    }

    for key in object.keys() {
        if !fields.iter().any(|field| field.name == key.as_ref()) {
            return Err(validation(key, "unknown"));
        }
    }

    for field in fields {
        let current = result.get(&field.name).cloned();

        match current {
            Some(value) if !value.is_null() => check_field(&value, field)?,
            _ => {
                if let Some(default) = &field.default {
                    result.insert(field.name.clone(), default.clone());
                } else if field.required {
                    return Err(validation(&field.name, "required"));
                } else {
                    result.insert(field.name.clone(), Value::null());
                }
            }
        }
    }

    Ok(Value::object(result))
}

fn validate_update(value: &Value, fields: &[Field]) -> Result<(), VmError> {
    let Some(object) = value.as_object() else {
        return Err(validation("", "type"));
    };

    for (key, value) in object.iter() {
        if let Some(field) = fields.iter().find(|field| field.name == key.as_ref()) {
            check_field(value, field)?;
        }
    }

    Ok(())
}

fn paths(argument: &Object) -> Result<Vec<String>, VmError> {
    let Some(value) = argument.get("unset") else {
        return Ok(Vec::new());
    };

    let Some(values) = value.as_vec() else {
        return Err(VmError::host_code("host", "unset must be a list"));
    };

    let mut paths = Vec::new();

    for value in values.iter() {
        let Some(path) = value.as_string() else {
            return Err(VmError::host_code("host", "unset entries must be strings"));
        };

        paths.push(path.as_str().to_owned());
    }

    Ok(paths)
}

fn global(host: &dyn HostCtx, slot: usize) -> Value {
    host.global_get(slot).unwrap_or_else(Value::null)
}

fn set_global(host: &dyn HostCtx, slot: usize, value: Value) -> Result<(), VmError> {
    if host.global_set(slot, value) {
        Ok(())
    } else {
        Err(VmError::host_code(
            "host",
            "the global slot cannot be written",
        ))
    }
}

fn load(
    stack: &mut Stack,
    addr: Address,
    _: usize,
    out: hola_bytecode::inst::Output,
    host: &dyn HostCtx,
) -> Result<(), VmError> {
    let argument = object_argument(stack, addr)?;
    let slot = slot(&argument)?;
    let fields = schema(&argument)?;
    let value = synthesize(global(host, slot), &fields);
    drop(argument);

    stack.store(out, value).map_err(VmError::from)
}

fn save(
    stack: &mut Stack,
    addr: Address,
    _: usize,
    out: hola_bytecode::inst::Output,
    host: &dyn HostCtx,
) -> Result<(), VmError> {
    let (slot, value) = {
        let argument = object_argument(stack, addr)?;
        let slot = slot(&argument)?;
        let value = argument.get("value").cloned().unwrap_or_else(Value::null);
        let fields = schema(&argument)?;
        (slot, validate_create(value, &fields)?)
    };

    set_global(host, slot, value.clone())?;
    stack.store(out, value).map_err(VmError::from)
}

fn update(
    stack: &mut Stack,
    addr: Address,
    _: usize,
    out: hola_bytecode::inst::Output,
    host: &dyn HostCtx,
) -> Result<(), VmError> {
    let (slot, value, unset_paths, fields) = {
        let argument = object_argument(stack, addr)?;
        let slot = slot(&argument)?;
        let value = argument.get("value").cloned().unwrap_or_else(Value::null);
        let fields = schema(&argument)?;
        validate_update(&value, &fields)?;
        (slot, value, paths(&argument)?, fields)
    };

    let mut result = patch(&global(host, slot), &value);
    if !unset_paths.is_empty() {
        result = unset(&result, &unset_paths);
    }
    result = synthesize(result, &fields);

    set_global(host, slot, result.clone())?;
    stack.store(out, result).map_err(VmError::from)
}

fn create_object(
    stack: &mut Stack,
    addr: Address,
    _: usize,
    out: hola_bytecode::inst::Output,
    host: &dyn HostCtx,
) -> Result<(), VmError> {
    let (slot, seq_slot, value, keys) = {
        let argument = object_argument(stack, addr)?;
        let slot = slot(&argument)?;
        let seq_slot = id_slot(&argument)?;
        let value = argument.get("value").cloned().unwrap_or_else(Value::null);
        let fields = schema(&argument)?;
        let keys = unique_keys(&argument)?;
        let keys = all_unique_keys(&fields, keys);
        (slot, seq_slot, validate_create(value, &fields)?, keys)
    };

    let seq = global(host, seq_slot).as_signed().unwrap_or(0);
    let mut row = patch(&Value::object(Object::new()), &value);
    let Some(mut object) = row.as_object().map(|object| object.clone()) else {
        return Err(VmError::host_code("validation", "a row must be an object"));
    };

    let mut rows = global(host, slot)
        .as_vec()
        .map(|rows| rows.as_slice().to_vec())
        .unwrap_or_default();

    // Session rows outlive the machine's counter, so the next id is the larger
    // of the counter and the highest id already stored in this table.
    let existing = rows
        .iter()
        .filter_map(|row| {
            row.as_object()
                .and_then(|object| object.get("_id").cloned())
                .and_then(|value| value.as_signed())
        })
        .max()
        .map_or(0, |id| id + 1);
    let id = seq.max(existing);

    object.insert("_id", Value::integer(id));
    object.insert("_version", Value::integer(1));
    row = Value::object(object);

    check_unique(&rows, &row, &keys, None)?;
    rows.push(row.clone());
    set_global(host, slot, Value::vec(rows))?;
    set_global(host, seq_slot, Value::integer(id + 1))?;

    stack.store(out, row).map_err(VmError::from)
}

fn update_object(
    stack: &mut Stack,
    addr: Address,
    _: usize,
    out: hola_bytecode::inst::Output,
    host: &dyn HostCtx,
) -> Result<(), VmError> {
    let (slot, value, unset_paths, id, if_version, keys, fields) = {
        let argument = object_argument(stack, addr)?;
        let slot = slot(&argument)?;
        let value = argument.get("value").cloned().unwrap_or_else(Value::null);
        let fields = schema(&argument)?;
        validate_update(&value, &fields)?;
        let keys = unique_keys(&argument)?;
        let unset_paths = paths(&argument)?;
        let id = argument
            .get("object_id")
            .cloned()
            .unwrap_or_else(Value::null);
        let if_version = argument.get("if_version").and_then(Value::as_signed);
        let keys = all_unique_keys(&fields, keys);
        (slot, value, unset_paths, id, if_version, keys, fields)
    };

    let mut rows = global(host, slot)
        .as_vec()
        .map(|rows| rows.as_slice().to_vec())
        .unwrap_or_default();

    let Some(index) = rows.iter().position(|row| {
        row.as_object()
            .and_then(|object| object.get("_id").cloned())
            .is_some_and(|candidate| candidate.equal(&id))
    }) else {
        return Err(VmError::host_code("not_found", "the row does not exist"));
    };

    let current = rows[index].clone();
    let current_version = current
        .as_object()
        .and_then(|object| object.get("_version").and_then(Value::as_signed))
        .unwrap_or(0);

    if let Some(expected) = if_version {
        if expected != current_version {
            return Err(VmError::host_code(
                "version_conflict",
                "the row was changed by someone else",
            ));
        }
    }

    let mut updated = patch(&current, &value);
    if !unset_paths.is_empty() {
        updated = unset(&updated, &unset_paths);
    }

    let Some(mut object) = updated.as_object().map(|object| object.clone()) else {
        return Err(VmError::host_code("validation", "a row must be an object"));
    };

    object.insert("_version", Value::integer(current_version + 1));
    updated = synthesize(Value::object(object), &fields);
    check_unique(&rows, &updated, &keys, Some(index))?;

    rows[index] = updated.clone();

    set_global(host, slot, Value::vec(rows))?;
    stack.store(out, updated).map_err(VmError::from)
}

fn delete_object(
    stack: &mut Stack,
    addr: Address,
    _: usize,
    out: hola_bytecode::inst::Output,
    host: &dyn HostCtx,
) -> Result<(), VmError> {
    let (slot, id) = {
        let argument = object_argument(stack, addr)?;
        let slot = slot(&argument)?;
        let id = argument
            .get("object_id")
            .cloned()
            .unwrap_or_else(Value::null);
        (slot, id)
    };

    let mut rows = global(host, slot)
        .as_vec()
        .map(|rows| rows.as_slice().to_vec())
        .unwrap_or_default();

    let Some(index) = rows.iter().position(|row| {
        row.as_object()
            .and_then(|object| object.get("_id").cloned())
            .is_some_and(|candidate| candidate.equal(&id))
    }) else {
        return Err(VmError::host_code("not_found", "the row does not exist"));
    };

    let removed = rows.remove(index);
    set_global(host, slot, Value::vec(rows))?;

    stack.store(out, removed).map_err(VmError::from)
}
