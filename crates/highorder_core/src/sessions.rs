//! Optional persistence for the server's session table (`docs/hola/session.md` §7).
//!
//! The language only requires that one session's reads and writes do not tear.
//! Where that table lives is a host choice: memory by default, a JSON sidecar or
//! a SQLite file for a single-node deployment, or an external backend
//! implementing [`SessionBackend`]. The same exclusive file lock used for the
//! Store guards a session file, because two writers would otherwise overwrite
//! each other.
//!
//! The backend follows the path, exactly like the Store (`store::backend_for`):
//! `*.sqlite` / `*.sqlite3` / `*.db` selects SQLite, everything else JSON.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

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

/// A SQLite file holding every session, one row per session.
///
/// Same contract as [`JsonSessionBackend`]: `load` reads the whole table and
/// `save` replaces it. The difference is the write path — one transaction and
/// row-level rows instead of rewriting a whole JSON document — so a large table
/// does not get slower on every request.
pub struct SqliteSessionBackend {
    path: PathBuf,
}

impl SqliteSessionBackend {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn connect(&self) -> Result<rusqlite::Connection, StoreError> {
        let connection = rusqlite::Connection::open(&self.path).map_err(|error| {
            StoreError(format!(
                "{}: cannot open SQLite session table: {error}",
                self.path.display()
            ))
        })?;
        connection
            .busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|error| {
                StoreError(format!(
                    "{}: cannot configure SQLite session table: {error}",
                    self.path.display()
                ))
            })?;
        connection
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 PRAGMA synchronous = FULL;
                 CREATE TABLE IF NOT EXISTS highorder_sessions (
                     id TEXT PRIMARY KEY,
                     identity TEXT,
                     data TEXT NOT NULL
                 );
                 PRAGMA user_version = 1;",
            )
            .map_err(|error| {
                StoreError(format!(
                    "{}: cannot prepare SQLite session table: {error}",
                    self.path.display()
                ))
            })?;
        Ok(connection)
    }
}

impl SessionBackend for SqliteSessionBackend {
    fn load(&self) -> Result<BTreeMap<String, SessionRecord>, StoreError> {
        // Opening the file creates it, so a first run is an empty table rather
        // than a special case at every call site.
        let connection = self.connect()?;
        let mut statement = connection
            .prepare("SELECT id, identity, data FROM highorder_sessions ORDER BY id")
            .map_err(|error| {
                StoreError(format!(
                    "{}: cannot read SQLite session table: {error}",
                    self.path.display()
                ))
            })?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(|error| {
                StoreError(format!(
                    "{}: cannot read SQLite session table: {error}",
                    self.path.display()
                ))
            })?;

        let mut sessions = BTreeMap::new();
        for row in rows {
            let (id, identity, data) = row.map_err(|error| {
                StoreError(format!(
                    "{}: cannot read a SQLite session row: {error}",
                    self.path.display()
                ))
            })?;
            let json = serde_json::from_str::<serde_json::Value>(&data).map_err(|error| {
                StoreError(format!(
                    "{}: invalid session JSON for {id}: {error}",
                    self.path.display()
                ))
            })?;
            let slots = match json {
                serde_json::Value::Object(slots) => slots,
                _ => {
                    return Err(StoreError(format!(
                        "{}: a session row's data must be a JSON object",
                        self.path.display()
                    )))
                }
            };
            let slots = slots
                .iter()
                .map(|(key, value)| (key.clone(), hola_http::json::to_value(value)))
                .collect();
            sessions.insert(
                id,
                SessionRecord {
                    data: slots,
                    identity,
                },
            );
        }

        Ok(sessions)
    }

    fn save(&self, sessions: &BTreeMap<String, SessionRecord>) -> Result<(), StoreError> {
        let mut connection = self.connect()?;
        let transaction = connection.transaction().map_err(|error| {
            StoreError(format!(
                "{}: cannot start SQLite session transaction: {error}",
                self.path.display()
            ))
        })?;

        // The map is the table: replace it inside one transaction, so a crash
        // leaves the previous table instead of half of the new one.
        transaction
            .execute("DELETE FROM highorder_sessions", [])
            .map_err(|error| {
                StoreError(format!(
                    "{}: cannot clear SQLite session table: {error}",
                    self.path.display()
                ))
            })?;

        for (id, record) in sessions {
            let mut slots = serde_json::Map::new();
            for (key, value) in &record.data {
                slots.insert(key.clone(), hola_http::json::to_json(value));
            }
            let data =
                serde_json::to_string(&serde_json::Value::Object(slots)).map_err(|error| {
                    StoreError(format!(
                        "{}: cannot encode session {id}: {error}",
                        self.path.display()
                    ))
                })?;
            transaction
                .execute(
                    "INSERT INTO highorder_sessions (id, identity, data) VALUES (?1, ?2, ?3)",
                    rusqlite::params![id, record.identity, data],
                )
                .map_err(|error| {
                    StoreError(format!(
                        "{}: cannot write session {id}: {error}",
                        self.path.display()
                    ))
                })?;
        }

        transaction.commit().map_err(|error| {
            StoreError(format!(
                "{}: cannot commit SQLite session table: {error}",
                self.path.display()
            ))
        })
    }
}

/// Pick a session backend from the path, exactly like `store::backend_for`.
///
/// The extension is the whole configuration: a `--session-store` ending in
/// `.sqlite` / `.sqlite3` / `.db` is a SQLite file, anything else JSON.  Keeping
/// one rule for both snapshots means a deployment never has to remember two.
pub fn backend_for(path: &Path) -> Arc<dyn SessionBackend> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match extension.as_str() {
        "sqlite" | "sqlite3" | "db" => Arc::new(SqliteSessionBackend::new(path)),
        _ => Arc::new(JsonSessionBackend::new(path)),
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

    fn temp_sqlite(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "highorder-sessions-{name}-{}-{}.sqlite",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    fn sample() -> BTreeMap<String, SessionRecord> {
        let mut sessions = BTreeMap::new();
        let mut data = BTreeMap::new();
        data.insert("session.step".to_owned(), Value::integer(2));
        data.insert("session.filter".to_owned(), Value::string("open"));
        sessions.insert(
            "s1".to_owned(),
            SessionRecord {
                data,
                identity: Some("u_1".to_owned()),
            },
        );
        sessions.insert(
            "s2".to_owned(),
            SessionRecord {
                data: BTreeMap::new(),
                identity: None,
            },
        );
        sessions
    }

    #[test]
    fn a_sqlite_session_table_round_trips() {
        let path = temp_sqlite("roundtrip");
        let backend = SqliteSessionBackend::new(&path);
        let sessions = sample();

        backend.save(&sessions).unwrap();
        assert_eq!(backend.load().unwrap(), sessions);

        // A second handle on the same file sees the same table: the table is
        // the file, not the process.
        let reopened = SqliteSessionBackend::new(&path);
        assert_eq!(reopened.load().unwrap(), sessions);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_sqlite_session_table_replaces_the_previous_table() {
        let path = temp_sqlite("replace");
        let backend = SqliteSessionBackend::new(&path);

        backend.save(&sample()).unwrap();

        let mut sessions = BTreeMap::new();
        let mut data = BTreeMap::new();
        data.insert("session.step".to_owned(), Value::integer(9));
        sessions.insert(
            "s1".to_owned(),
            SessionRecord {
                data,
                identity: None,
            },
        );
        backend.save(&sessions).unwrap();

        assert_eq!(backend.load().unwrap(), sessions);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_missing_sqlite_file_is_an_empty_table() {
        let path = temp_sqlite("missing");
        assert!(SqliteSessionBackend::new(&path).load().unwrap().is_empty());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn the_extension_selects_the_backend() {
        // Both backends answer the same trait; the file on disk is what proves
        // which one was chosen.
        let mut sessions = BTreeMap::new();
        sessions.insert("s1".to_owned(), SessionRecord::default());
        let path = temp_sqlite("selected");
        let backend = backend_for(&path);
        backend.save(&sessions).unwrap();
        assert_eq!(backend.load().unwrap(), sessions);
        // SQLite files start with the format header; the JSON backend writes
        // a `{`.
        let head = std::fs::read(&path).unwrap();
        assert!(head.starts_with(b"SQLite format 3\0"));
        let _ = std::fs::remove_file(path);
    }
}
