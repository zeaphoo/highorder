//! Closed property lists for the objects whose shape is known.
//!
//! The language keeps object types open: a client or plugin may render an
//! object this compiler has never heard of, and a UI object's properties are
//! deliberately not exhaustive. A diagnostic must not turn that openness into
//! false errors. So this table only describes objects whose properties are
//! closed in the current implementation; everything else returns `None` and is
//! left alone.
//!
//! The lists are the properties the compiler and the standard hosts read. They
//! are not a second language spec: when a loader starts reading a new key, add
//! it here and to the document paragraph that defines it.

/// The allowed properties of one object.
#[derive(Debug, Clone, Copy)]
pub struct Schema {
    pub properties: &'static [&'static str],
}

impl Schema {
    pub fn allows(&self, key: &str) -> bool {
        self.properties.contains(&key)
    }
}

/// The schema for `name`, or `None` when the object is open/unknown.
pub fn find(name: &str) -> Option<&'static Schema> {
    const CONSOLE_OUT: Schema = Schema {
        properties: &["text", "end", "mode", "into", "when", "on_error"],
    };
    const CONSOLE_INPUT: Schema = Schema {
        properties: &["into", "prompt", "when", "on_error"],
    };
    const PAGE: Schema = Schema {
        properties: &[
            "name",
            "route",
            "valid",
            "refresh",
            "permissions",
            "locals",
            "events",
            "hooks",
        ],
    };
    const MODAL: Schema = Schema {
        properties: &[
            "name", "title", "style", "locals", "confirm", "cancel", "events",
        ],
    };
    const COMPONENT: Schema = Schema {
        properties: &["name"],
    };
    const COMPONENT_USE: Schema = Schema {
        properties: &["name"],
    };
    const SERVE: Schema = Schema {
        properties: &["website", "static", "websocket"],
    };
    const SERVICE: Schema = Schema {
        properties: &[
            "method", "path", "auth", "args", "locals", "result", "on_error",
        ],
    };
    const MIGRATION: Schema = Schema {
        properties: &["name", "pause_ms", "pending", "on_error"],
    };
    const FETCH: Schema = Schema {
        properties: &["sources", "into", "timeout_ms", "when", "on_error"],
    };
    const LOAD: Schema = Schema {
        properties: &["from", "into", "when", "on_error"],
    };
    const SAVE_UPDATE: Schema = Schema {
        properties: &["to", "value", "unset", "into", "when", "on_error"],
    };
    const CREATE_OBJECT: Schema = Schema {
        properties: &["name", "value", "into", "when", "on_error"],
    };
    const UPDATE_OBJECT: Schema = Schema {
        properties: &[
            "name",
            "object_id",
            "value",
            "unset",
            "if_version",
            "into",
            "when",
            "on_error",
        ],
    };
    const DELETE_OBJECT: Schema = Schema {
        properties: &[
            "name",
            "object_id",
            "confirm",
            "if_version",
            "into",
            "when",
            "on_error",
        ],
    };
    const QUERY: Schema = Schema {
        properties: &[
            "from",
            "filter",
            "order_by",
            "limit",
            "offset",
            "total_into",
            "into",
            "when",
            "on_error",
        ],
    };
    const AGGREGATE: Schema = Schema {
        properties: &[
            "from", "filter", "group_by", "count", "sum", "min", "max", "avg", "order_by", "into",
            "when", "on_error",
        ],
    };
    const TRANSACTION: Schema = Schema {
        properties: &["steps", "idempotency_key", "into", "when", "on_error"],
    };
    const BRANCH: Schema = Schema {
        properties: &["when", "otherwise", "on_error"],
    };
    const EACH: Schema = Schema {
        properties: &["over", "alt", "index", "when", "on_error"],
    };
    const MATCH: Schema = Schema {
        properties: &["value", "default", "elements", "when", "on_error"],
    };
    const CASE_VALUE: Schema = Schema {
        properties: &["case", "value"],
    };
    const ON_ERROR: Schema = Schema {
        properties: &["when", "rethrow"],
    };
    const ASSERT: Schema = Schema {
        properties: &[
            "condition",
            "message",
            "code",
            "details",
            "when",
            "on_error",
        ],
    };
    const INVOKE_FUNCTION: Schema = Schema {
        properties: &["name", "args", "into", "when", "on_error"],
    };
    const INVOKE_ACTION: Schema = Schema {
        properties: &["name", "action", "args", "when", "on_error"],
    };
    const INVOKE_ROUTINE: Schema = Schema {
        properties: &["name", "when", "on_error"],
    };
    const LOGOUT: Schema = Schema {
        properties: &["when", "on_error"],
    };
    const CONDITION_CHECK: Schema = Schema {
        properties: &["condition", "on_false", "when", "on_error"],
    };
    const SET_SESSION: Schema = Schema {
        properties: &["session", "when", "on_error"],
    };

    Some(match name {
        "ConsoleOut" => &CONSOLE_OUT,
        "ConsoleInput" => &CONSOLE_INPUT,
        "Page" => &PAGE,
        "Modal" => &MODAL,
        "Component" => &COMPONENT,
        "ComponentUse" => &COMPONENT_USE,
        "Serve" => &SERVE,
        "Service" => &SERVICE,
        "Migration" => &MIGRATION,
        "Fetch" => &FETCH,
        "Load" => &LOAD,
        "Save" | "Update" => &SAVE_UPDATE,
        "CreateObject" => &CREATE_OBJECT,
        "UpdateObject" => &UPDATE_OBJECT,
        "DeleteObject" => &DELETE_OBJECT,
        "Query" => &QUERY,
        "Aggregate" => &AGGREGATE,
        "Transaction" => &TRANSACTION,
        "Branch" => &BRANCH,
        "Each" => &EACH,
        "Match" => &MATCH,
        "CaseValue" => &CASE_VALUE,
        "OnError" => &ON_ERROR,
        "Assert" => &ASSERT,
        "InvokeFunction" => &INVOKE_FUNCTION,
        "InvokeAction" | "ExecuteAction" => &INVOKE_ACTION,
        "InvokeRoutine" => &INVOKE_ROUTINE,
        "ConditionCheck" => &CONDITION_CHECK,
        "SetSession" => &SET_SESSION,
        "Logout" | "ClearSession" => &LOGOUT,
        _ => return None,
    })
}
