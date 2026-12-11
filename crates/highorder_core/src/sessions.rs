//! Optional persistence for the server's session table (`docs/hola/session.md` §7).
//!
//! The language only requires that one session's reads and writes do not tear.
//! Where that table lives is a host choice: memory by default, a JSON sidecar
//! for a single-node deployment, or an external backend implementing
//! [`SessionBackend`]. The same exclusive file lock used for the Store guards a
//! JSON session file, because two writers would otherwise overwrite each other.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use hola_bytecode::value::Value;

use crate::store::StoreError;

/// One persisted session: its language-visible slots and the identity last
/// bound to it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SessionRecord {
    pub data: BTreeMap<String, Value>,
    pub identity: Option<String>,
}

/// Read and write the whole session table.
pub trait SessionBackend: Send + Sync {
    fn load(&self) -> Result<BTreeMap<String, SessionRecord>, StoreError>;
    fn save(&self, sessions: &BTreeMap<String, SessionRecord>) -> Result<(), StoreError>;
}

/// A JSON file holding every session.
pub struct JsonSessionBackend {
    path: PathBuf,
}

impl JsonSessionBackend {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl SessionBackend for JsonSessionBackend {
    fn load(&self) -> Result<BTreeMap<String, SessionRecord>, StoreError> {
        if !self.path.exists() {
            return Ok(BTreeMap::new());
        }

        let text = std::fs::read_to_string(&self.path).map_err(|error| {
            StoreError(format!(
                "{}: cannot read session snapshot: {error}",
                self.path.display()
            ))
        })?;
        let json = serde_json::from_str::<serde_json::Value>(&text).map_err(|error| {
            StoreError(format!(
                "{}: invalid session JSON: {error}",
                self.path.display()
            ))
        })?;
        let serde_json::Value::Object(entries) = json else {
            return Err(StoreError(format!(
                "{}: a session snapshot must be a JSON object",
                self.path.display()
            )));
        };

        let mut sessions = BTreeMap::new();
        for (id, value) in entries {
            let serde_json::Value::Object(entry) = value else {
                continue;
            };
            let identity = entry
                .get("identity")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned);
            let data = entry
                .get("data")
                .and_then(serde_json::Value::as_object)
                .map(|data| {
                    data.iter()
                        .map(|(key, value)| (key.clone(), hola_http::json::to_value(value)))
                        .collect()
                })
                .unwrap_or_default();
            sessions.insert(id, SessionRecord { data, identity });
        }

        Ok(sessions)
    }

    fn save(&self, sessions: &BTreeMap<String, SessionRecord>) -> Result<(), StoreError> {
        let mut entries = serde_json::Map::new();
        for (id, record) in sessions {
            let mut data = serde_json::Map::new();
            for (key, value) in &record.data {
                data.insert(key.clone(), hola_http::json::to_json(value));
            }
            let mut entry = serde_json::Map::new();
            entry.insert("data".to_owned(), serde_json::Value::Object(data));
            if let Some(identity) = &record.identity {
                entry.insert(
                    "identity".to_owned(),
                    serde_json::Value::String(identity.clone()),
                );
            }
            entries.insert(id.clone(), serde_json::Value::Object(entry));
        }

        let text = serde_json::to_string_pretty(&serde_json::Value::Object(entries))
            .map_err(|error| StoreError(format!("cannot encode sessions: {error}")))?;
        let temporary = self.path.with_extension("tmp");
        std::fs::write(&temporary, text).map_err(|error| {
            StoreError(format!(
                "{}: cannot write session snapshot: {error}",
                temporary.display()
            ))
        })?;
        std::fs::rename(&temporary, &self.path).map_err(|error| {
            StoreError(format!(
                "{}: cannot replace session snapshot: {error}",
                self.path.display()
            ))
        })?;
        Ok(())
    }
}

/// Serialize a table through the same JSON shape the file backend writes.
pub fn to_json(sessions: &BTreeMap<String, SessionRecord>) -> serde_json::Value {
    let mut entries = serde_json::Map::new();
    for (id, record) in sessions {
        let mut data = serde_json::Map::new();
        for (key, value) in &record.data {
            data.insert(key.clone(), hola_http::json::to_json(value));
        }
        let mut entry = serde_json::Map::new();
        entry.insert("data".to_owned(), serde_json::Value::Object(data));
        if let Some(identity) = &record.identity {
            entry.insert(
                "identity".to_owned(),
                serde_json::Value::String(identity.clone()),
            );
        }
        entries.insert(id.clone(), serde_json::Value::Object(entry));
    }
    serde_json::Value::Object(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hola_bytecode::value::Value;

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "highorder-sessions-{name}-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn a_json_session_snapshot_round_trips() {
        let path = temp("roundtrip");
        let backend = JsonSessionBackend::new(&path);
        let mut sessions = BTreeMap::new();
        let mut data = BTreeMap::new();
        data.insert("session.step".to_owned(), Value::integer(2));
        sessions.insert(
            "s1".to_owned(),
            SessionRecord {
                data,
                identity: Some("u_1".to_owned()),
            },
        );

        backend.save(&sessions).unwrap();
        assert_eq!(backend.load().unwrap(), sessions);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_missing_file_is_an_empty_table() {
        let path = temp("missing");
        assert!(JsonSessionBackend::new(path).load().unwrap().is_empty());
    }
}
