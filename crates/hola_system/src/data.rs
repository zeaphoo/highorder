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
    let value = global(host, slot);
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
        (slot, value)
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
    let (slot, value, unset_paths) = {
        let argument = object_argument(stack, addr)?;
        let slot = slot(&argument)?;
        let value = argument.get("value").cloned().unwrap_or_else(Value::null);
        (slot, value, paths(&argument)?)
    };

    let mut result = patch(&global(host, slot), &value);
    if !unset_paths.is_empty() {
        result = unset(&result, &unset_paths);
    }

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
    let (slot, seq_slot, value) = {
        let argument = object_argument(stack, addr)?;
        let slot = slot(&argument)?;
        let seq_slot = id_slot(&argument)?;
        let value = argument.get("value").cloned().unwrap_or_else(Value::null);
        (slot, seq_slot, value)
    };

    let seq = global(host, seq_slot).as_signed().unwrap_or(0);
    let mut row = patch(&Value::object(Object::new()), &value);
    let Some(mut object) = row.as_object().map(|object| object.clone()) else {
        return Err(VmError::host_code("validation", "a row must be an object"));
    };

    object.insert("_id", Value::integer(seq));
    object.insert("_version", Value::integer(1));
    row = Value::object(object);

    let mut rows = global(host, slot)
        .as_vec()
        .map(|rows| rows.as_slice().to_vec())
        .unwrap_or_default();
    rows.push(row.clone());
    set_global(host, slot, Value::vec(rows))?;
    set_global(host, seq_slot, Value::integer(seq + 1))?;

    stack.store(out, row).map_err(VmError::from)
}

fn update_object(
    stack: &mut Stack,
    addr: Address,
    _: usize,
    out: hola_bytecode::inst::Output,
    host: &dyn HostCtx,
) -> Result<(), VmError> {
    let (slot, value, unset_paths, id, if_version) = {
        let argument = object_argument(stack, addr)?;
        let slot = slot(&argument)?;
        let value = argument.get("value").cloned().unwrap_or_else(Value::null);
        let unset_paths = paths(&argument)?;
        let id = argument
            .get("object_id")
            .cloned()
            .unwrap_or_else(Value::null);
        let if_version = argument.get("if_version").and_then(Value::as_signed);
        (slot, value, unset_paths, id, if_version)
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
    updated = Value::object(object);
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
