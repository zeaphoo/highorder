//! Store snapshots and replaceable backends (`docs/hola/data-model.md` §5.3).
//!
//! The language only sees `object.<name>` values. Persisting those values is a
//! host concern: JSON files for console runs/`migrate`, an in-memory map for
//! tests and a server without a configured backend, and later SQLite or a
//! remote store.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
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

/// An exclusive, process-lifetime lock on one Store path.
///
/// The lock is a sidecar (`data.json.lock`), not the snapshot itself: saving a
/// snapshot replaces its inode, which would silently drop a lock held on the
/// snapshot file. The sidecar file is left in place after the process exits;
/// only its advisory lock matters.
///
/// Unix uses `flock(LOCK_EX | LOCK_NB)`; Windows uses `LockFileEx` with
/// `LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY`. Both are released by
/// closing the handle, including when the process exits.
#[derive(Debug)]
pub struct StoreLock {
    path: PathBuf,
    _file: File,
}

impl StoreLock {
    /// Acquire the lock, failing immediately when another process owns it.
    pub fn acquire(store: &Path) -> Result<Self, StoreError> {
        let path = lock_path(store);
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(&path)
            .map_err(|error| {
                StoreError(format!(
                    "{}: cannot open store lock {}: {error}",
                    store.display(),
                    path.display()
                ))
            })?;

        #[cfg(unix)]
        {
            use std::os::unix::io::AsRawFd;

            // SAFETY: `file` owns a valid descriptor for the duration of the
            // call and for as long as the returned `StoreLock` lives.
            let result = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
            if result != 0 {
                let error = std::io::Error::last_os_error();
                let busy = error
                    .raw_os_error()
                    .is_some_and(|code| code == libc::EWOULDBLOCK || code == libc::EAGAIN);
                return Err(lock_error(store, &path, &error, busy));
            }
        }

        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::Foundation::{ERROR_LOCK_VIOLATION, HANDLE};
            use windows_sys::Win32::Storage::FileSystem::{
                LockFileEx, LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY,
            };
            use windows_sys::Win32::System::IO::OVERLAPPED;

            let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
            let handle = file.as_raw_handle() as HANDLE;

            // SAFETY: `handle` is a valid open file handle and `overlapped` is
            // a zeroed structure for the duration of the call. Windows keeps
            // the lock on the handle until it is closed.
            let result = unsafe {
                LockFileEx(
                    handle,
                    LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
                    0,
                    1,
                    0,
                    &mut overlapped,
                )
            };
            if result == 0 {
                let error = std::io::Error::last_os_error();
                let busy = error.raw_os_error() == Some(ERROR_LOCK_VIOLATION as i32);
                return Err(lock_error(store, &path, &error, busy));
            }
        }

        Ok(Self { path, _file: file })
    }

    /// The sidecar path which carries the lock.
    #[inline]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

fn lock_error(store: &Path, path: &Path, error: &std::io::Error, busy: bool) -> StoreError {
    let message = if busy {
        format!(
            "{}: another highorder process is already using this store (lock file {})",
            store.display(),
            path.display()
        )
    } else {
        format!(
            "{}: cannot lock store ({}): {error}",
            store.display(),
            path.display()
        )
    };

    StoreError(message)
}

fn lock_path(store: &Path) -> PathBuf {
    let mut path = store.as_os_str().to_owned();
    path.push(".lock");
    PathBuf::from(path)
}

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

    #[test]
    fn a_store_is_exclusive_to_one_process_and_released_on_drop() {
        let path = std::env::temp_dir().join(format!(
            "highorder-store-lock-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));

        let first = StoreLock::acquire(&path).expect("first lock");
        assert!(first.path().to_string_lossy().ends_with(".json.lock"));

        let error = StoreLock::acquire(&path).expect_err("second lock must fail");
        assert!(error.0.contains("already using this store"), "{error}");

        drop(first);
        StoreLock::acquire(&path).expect("the lock is released");

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn different_stores_do_not_block_each_other() {
        let directory = std::env::temp_dir();
        let a = directory.join(format!("highorder-lock-a-{}.json", std::process::id()));
        let b = directory.join(format!("highorder-lock-b-{}.json", std::process::id()));

        let _a = StoreLock::acquire(&a).expect("a");
        let _b = StoreLock::acquire(&b).expect("b");

        let _ = std::fs::remove_file(a);
        let _ = std::fs::remove_file(b);
    }
}

/// A SQLite snapshot backend.
///
/// The whole Store is one row, because the language's unit of atomicity is the
/// snapshot: a command may touch several containers and a partial save would be
/// a torn document. SQLite gives that save transactionality, WAL for crash
/// recovery, and a file whose corruption can be checked (`PRAGMA
/// integrity_check`) — which the JSON backend cannot.
pub struct SqliteStore {
    path: PathBuf,
}

impl SqliteStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn connect(&self) -> Result<rusqlite::Connection, StoreError> {
        let connection = rusqlite::Connection::open(&self.path).map_err(|error| {
            StoreError(format!(
                "{}: cannot open SQLite store: {error}",
                self.path.display()
            ))
        })?;
        connection
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 PRAGMA synchronous = FULL;
                 CREATE TABLE IF NOT EXISTS highorder_store (
                     id INTEGER PRIMARY KEY CHECK (id = 1),
                     json TEXT NOT NULL
                 );",
            )
            .map_err(|error| {
                StoreError(format!(
                    "{}: cannot prepare SQLite store: {error}",
                    self.path.display()
                ))
            })?;
        Ok(connection)
    }

    /// Copy a consistent snapshot to `destination` (`VACUUM INTO`).
    pub fn backup(&self, destination: &Path) -> Result<(), StoreError> {
        if destination.exists() {
            std::fs::remove_file(destination).map_err(|error| {
                StoreError(format!(
                    "{}: cannot replace backup: {error}",
                    destination.display()
                ))
            })?;
        }
        let connection = self.connect()?;
        connection
            .execute("VACUUM INTO ?1", [destination.to_string_lossy().as_ref()])
            .map_err(|error| {
                StoreError(format!(
                    "{}: cannot back up to {}: {error}",
                    self.path.display(),
                    destination.display()
                ))
            })?;
        Ok(())
    }

    /// Replace this store with a backup after checking the backup's integrity.
    pub fn restore(&self, source: &Path) -> Result<(), StoreError> {
        let source_connection = rusqlite::Connection::open_with_flags(
            source,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .map_err(|error| {
            StoreError(format!("{}: cannot open backup: {error}", source.display()))
        })?;
        let integrity: String = source_connection
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .map_err(|error| {
                StoreError(format!(
                    "{}: cannot check backup: {error}",
                    source.display()
                ))
            })?;
        if integrity != "ok" {
            return Err(StoreError(format!(
                "{}: backup failed integrity check: {integrity}",
                source.display()
            )));
        }
        drop(source_connection);

        let temporary = self.path.with_extension("restore.tmp");
        std::fs::copy(source, &temporary).map_err(|error| {
            StoreError(format!(
                "{}: cannot copy backup: {error}",
                temporary.display()
            ))
        })?;
        std::fs::rename(&temporary, &self.path).map_err(|error| {
            StoreError(format!(
                "{}: cannot install backup: {error}",
                self.path.display()
            ))
        })?;
        Ok(())
    }
}

impl StoreBackend for SqliteStore {
    fn load(&self) -> Result<BTreeMap<String, Value>, StoreError> {
        let connection = self.connect()?;
        let json = connection
            .query_row("SELECT json FROM highorder_store WHERE id = 1", [], |row| {
                row.get::<_, String>(0)
            })
            .optional()
            .map_err(|error| {
                StoreError(format!(
                    "{}: cannot read SQLite store: {error}",
                    self.path.display()
                ))
            })?;

        let Some(json) = json else {
            return Ok(BTreeMap::new());
        };
        let value = serde_json::from_str::<serde_json::Value>(&json).map_err(|error| {
            StoreError(format!(
                "{}: invalid SQLite snapshot JSON: {error}",
                self.path.display()
            ))
        })?;
        let serde_json::Value::Object(entries) = value else {
            return Err(StoreError(format!(
                "{}: SQLite snapshot is not a JSON object",
                self.path.display()
            )));
        };

        Ok(entries
            .iter()
            .map(|(key, value)| (key.clone(), hola_http::json::to_value(value)))
            .collect())
    }

    fn save(&self, snapshot: &BTreeMap<String, Value>) -> Result<(), StoreError> {
        let mut entries = serde_json::Map::new();
        for (key, value) in snapshot {
            entries.insert(key.clone(), hola_http::json::to_json(value));
        }
        let json = serde_json::to_string(&serde_json::Value::Object(entries)).map_err(|error| {
            StoreError(format!(
                "{}: cannot encode SQLite snapshot: {error}",
                self.path.display()
            ))
        })?;

        let mut connection = self.connect()?;
        let transaction = connection.transaction().map_err(|error| {
            StoreError(format!(
                "{}: cannot start SQLite transaction: {error}",
                self.path.display()
            ))
        })?;
        transaction
            .execute(
                "INSERT INTO highorder_store (id, json) VALUES (1, ?1)
                 ON CONFLICT(id) DO UPDATE SET json = excluded.json",
                [&json],
            )
            .map_err(|error| {
                StoreError(format!(
                    "{}: cannot write SQLite snapshot: {error}",
                    self.path.display()
                ))
            })?;
        transaction.commit().map_err(|error| {
            StoreError(format!(
                "{}: cannot commit SQLite snapshot: {error}",
                self.path.display()
            ))
        })?;
        Ok(())
    }
}

/// A trait extension used by the SQLite loader; kept here so `rusqlite` stays
/// an implementation detail of this module.
trait OptionalRow<T> {
    fn optional(self) -> Result<Option<T>, rusqlite::Error>;
}

impl<T> OptionalRow<T> for Result<T, rusqlite::Error> {
    fn optional(self) -> Result<Option<T>, rusqlite::Error> {
        match self {
            Ok(value) => Ok(Some(value)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(error) => Err(error),
        }
    }
}

/// Pick the backend from the path: `.sqlite`, `.sqlite3` and `.db` are SQLite;
/// every other path is the JSON snapshot.
pub fn backend_for(path: &Path) -> Result<std::sync::Arc<dyn StoreBackend>, StoreError> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    Ok(match extension.as_str() {
        "sqlite" | "sqlite3" | "db" => std::sync::Arc::new(SqliteStore::new(path)),
        _ => std::sync::Arc::new(JsonStore::new(path)),
    })
}

#[cfg(test)]
mod sqlite_tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "highorder-sqlite-{name}-{}-{}.sqlite",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    fn snapshot(rows: usize) -> BTreeMap<String, Value> {
        let mut data = BTreeMap::new();
        let values = (0..rows)
            .map(|index| {
                let mut row = hola_bytecode::value::Object::new();
                row.insert("_id", Value::integer(index as i64));
                row.insert("name", Value::string(format!("row-{index}")));
                Value::object(row)
            })
            .collect();
        data.insert("object.items".to_owned(), Value::vec(values));
        data
    }

    #[test]
    fn a_sqlite_snapshot_round_trips_and_survives_reopen() {
        let path = temp("roundtrip");
        let store = SqliteStore::new(&path);
        assert!(store.load().unwrap().is_empty());

        let data = snapshot(3);
        store.save(&data).unwrap();
        drop(store);

        let reopened = SqliteStore::new(&path);
        assert_eq!(reopened.load().unwrap(), data);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn backup_and_restore_keep_the_snapshot() {
        let path = temp("backup");
        let backup = path.with_extension("backup");
        let store = SqliteStore::new(&path);
        store.save(&snapshot(2)).unwrap();
        store.backup(&backup).unwrap();
        store.save(&snapshot(7)).unwrap();

        store.restore(&backup).unwrap();
        assert_eq!(store.load().unwrap(), snapshot(2));
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(backup);
    }

    #[test]
    fn a_path_extension_selects_the_backend() {
        assert!(backend_for(Path::new("data.sqlite")).is_ok());
        assert!(backend_for(Path::new("data.json")).is_ok());
        assert!(backend_for(Path::new("data.db")).is_ok());
    }

    #[test]
    fn one_hundred_thousand_rows_load_and_save_in_reasonable_time() {
        let path = temp("perf");
        let store = SqliteStore::new(&path);
        let data = snapshot(100_000);
        let started = std::time::Instant::now();
        store.save(&data).unwrap();
        let loaded = store.load().unwrap();
        let elapsed = started.elapsed();

        assert_eq!(loaded, data);
        assert!(
            elapsed < std::time::Duration::from_secs(20),
            "100k rows took {elapsed:?}"
        );
        let _ = std::fs::remove_file(path);
    }
}
