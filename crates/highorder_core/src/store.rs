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
