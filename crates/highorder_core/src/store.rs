//! Store snapshots and replaceable backends (`docs/hola/data-model.md` §5.3).
//!
//! The language only sees `object.<name>` values. Persisting those values is a
//! host concern: JSON files for `highorder run`/`migrate`, an in-memory map for
//! tests and a server without a configured backend, and later SQLite or a
//! remote store.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use hola_bytecode::value::Value;

/// A backend failed to read or write a snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreError(pub String);

impl std::fmt::Display for StoreError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for StoreError {}

/// Read and write the whole `Store` snapshot.
pub trait StoreBackend: Send + Sync {
    fn load(&self) -> Result<BTreeMap<String, Value>, StoreError>;
    fn save(&self, snapshot: &BTreeMap<String, Value>) -> Result<(), StoreError>;
}

/// A process-local snapshot, used when no persistent backend is configured.
#[derive(Default)]
pub struct MemoryStore {
    data: Mutex<BTreeMap<String, Value>>,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl StoreBackend for MemoryStore {
    fn load(&self) -> Result<BTreeMap<String, Value>, StoreError> {
        Ok(self
            .data
            .lock()
            .map_err(|_| StoreError("store lock poisoned".to_owned()))?
            .clone())
    }

    fn save(&self, snapshot: &BTreeMap<String, Value>) -> Result<(), StoreError> {
        *self
            .data
            .lock()
            .map_err(|_| StoreError("store lock poisoned".to_owned()))? = snapshot.clone();
        Ok(())
    }
}

/// A JSON file holding the snapshot. Writes are atomic (temp + rename).
pub struct JsonStore {
    path: PathBuf,
}

impl JsonStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl StoreBackend for JsonStore {
    fn load(&self) -> Result<BTreeMap<String, Value>, StoreError> {
        load_json(&self.path)
    }

    fn save(&self, snapshot: &BTreeMap<String, Value>) -> Result<(), StoreError> {
        save_json(&self.path, snapshot)
    }
}

/// Read a JSON object snapshot; a missing file is an empty snapshot.
pub fn load_json(path: &Path) -> Result<BTreeMap<String, Value>, StoreError> {
    if !path.exists() {
        return Ok(BTreeMap::new());
    }

    let text = std::fs::read_to_string(path).map_err(|error| {
        StoreError(format!("{}: cannot read snapshot: {error}", path.display()))
    })?;
    let json = serde_json::from_str::<serde_json::Value>(&text).map_err(|error| {
        StoreError(format!(
            "{}: invalid JSON snapshot: {error}",
            path.display()
        ))
    })?;
    let serde_json::Value::Object(entries) = json else {
        return Err(StoreError(format!(
            "{}: a snapshot must be a JSON object",
            path.display()
        )));
    };

    Ok(entries
        .iter()
        .map(|(key, value)| (key.clone(), hola_http::json::to_value(value)))
        .collect())
}

/// Write a JSON object snapshot atomically.
pub fn save_json(path: &Path, snapshot: &BTreeMap<String, Value>) -> Result<(), StoreError> {
    let mut entries = serde_json::Map::new();
    for (key, value) in snapshot {
        entries.insert(key.clone(), hola_http::json::to_json(value));
    }

    let text =
        serde_json::to_string_pretty(&serde_json::Value::Object(entries)).map_err(|error| {
            StoreError(format!(
                "{}: cannot encode snapshot: {error}",
                path.display()
            ))
        })?;

    let temporary = path.with_extension("tmp");
    std::fs::write(&temporary, text).map_err(|error| {
        StoreError(format!(
            "{}: cannot write snapshot: {error}",
            temporary.display()
        ))
    })?;
    std::fs::rename(&temporary, path).map_err(|error| {
        StoreError(format!(
            "{}: cannot replace snapshot: {error}",
            path.display()
        ))
    })?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot() -> BTreeMap<String, Value> {
        let mut map = BTreeMap::new();
        map.insert("object.todo".to_owned(), Value::vec(Vec::new()));
        map
    }

    #[test]
    fn memory_store_round_trips() {
        let store = MemoryStore::new();
        store.save(&snapshot()).unwrap();
        assert_eq!(store.load().unwrap(), snapshot());
    }

    #[test]
    fn json_store_round_trips_and_tolerates_a_missing_file() {
        let path = std::env::temp_dir().join(format!(
            "highorder-store-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let store = JsonStore::new(&path);

        assert!(store.load().unwrap().is_empty());
        store.save(&snapshot()).unwrap();
        assert_eq!(store.load().unwrap(), snapshot());

        let _ = std::fs::remove_file(path);
    }
}
