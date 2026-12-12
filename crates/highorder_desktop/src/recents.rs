//! The launcher's own bookkeeping: what the user opened last.
//!
//! `docs/desktop.md` §3.4: this is **not** the language's `session` or `Store`.
//! It lives next to the app (`<app_data>/desktop.sqlite`) and exists so the
//! picker can start in the last directory and the launcher can offer the last
//! few inputs without the user finding them again.
//!
//! SQLite for the same reason the runtime uses it: a timestamped, ordered list
//! that is read and written often, and whose file name a user can point at.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// One entry the launcher can re-open.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Recent {
    pub input: String,
    pub kind: String,
    pub opened_at: i64,
}

/// The recents table, behind one connection.
pub struct Recents {
    connection: Mutex<rusqlite::Connection>,
}

impl Recents {
    /// Open (or create) the database at `path`.
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| {
                format!(
                    "{}: cannot create the data directory: {error}",
                    parent.display()
                )
            })?;
        }

        let connection = rusqlite::Connection::open(path)
            .map_err(|error| format!("{}: cannot open recents: {error}", path.display()))?;
        connection
            .busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|error| format!("{}: cannot configure recents: {error}", path.display()))?;
        connection
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 PRAGMA synchronous = FULL;
                 CREATE TABLE IF NOT EXISTS recents (
                     path TEXT PRIMARY KEY,
                     kind TEXT NOT NULL,
                     opened_at INTEGER NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS recents_opened_at ON recents (opened_at DESC);",
            )
            .map_err(|error| format!("{}: cannot prepare recents: {error}", path.display()))?;

        Ok(Self {
            connection: Mutex::new(connection),
        })
    }

    /// Remember an input, moving it to the top if it was already there.
    pub fn record(&self, input: &Path, kind: &str) -> Result<(), String> {
        self.record_at(input, kind, unix_now())
    }

    /// The testable half of [`Recents::record`]: the caller says when.
    pub fn record_at(&self, input: &Path, kind: &str, opened_at: i64) -> Result<(), String> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| "the recents connection was poisoned".to_owned())?;
        connection
            .execute(
                "INSERT INTO recents (path, kind, opened_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(path) DO UPDATE SET kind = excluded.kind, opened_at = excluded.opened_at",
                rusqlite::params![input.display().to_string(), kind, opened_at],
            )
            .map_err(|error| format!("cannot record {}: {error}", input.display()))?;
        Ok(())
    }

    /// The newest `limit` entries.
    pub fn list(&self, limit: usize) -> Result<Vec<Recent>, String> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| "the recents connection was poisoned".to_owned())?;

        let mut statement = connection
            .prepare(
                "SELECT path, kind, opened_at FROM recents ORDER BY opened_at DESC, path LIMIT ?1",
            )
            .map_err(|error| format!("cannot read recents: {error}"))?;
        let rows = statement
            .query_map([limit as i64], |row| {
                Ok(Recent {
                    input: row.get(0)?,
                    kind: row.get(1)?,
                    opened_at: row.get(2)?,
                })
            })
            .map_err(|error| format!("cannot read recents: {error}"))?;

        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("cannot read recents: {error}"))
    }

    /// Where a picker should start: the newest input, or its directory.
    ///
    /// Uses the recorded `kind`, not the filesystem: a directory that was
    /// renamed since is still the place the user liked to start in, and a
    /// deleted file should not turn "last directory" into "nowhere".
    pub fn last_directory(&self) -> Option<PathBuf> {
        let recent = self.list(1).ok()?.into_iter().next()?;
        let path = PathBuf::from(recent.input);
        if recent.kind == "directory" {
            Some(path)
        } else {
            path.parent().map(Path::to_path_buf)
        }
    }

    /// Forget everything (the launcher's "清空" action).
    pub fn clear(&self) -> Result<(), String> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| "the recents connection was poisoned".to_owned())?;
        connection
            .execute("DELETE FROM recents", [])
            .map_err(|error| format!("cannot clear recents: {error}"))?;
        Ok(())
    }
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!(
            "highorder-recents-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        directory.join("desktop.sqlite")
    }

    #[test]
    fn the_newest_entry_comes_first() {
        let path = temp("order");
        let recents = Recents::open(&path).unwrap();

        recents.record_at(Path::new("/a.hola"), "file", 1).unwrap();
        recents.record_at(Path::new("/b"), "directory", 2).unwrap();

        let list = recents.list(10).unwrap();
        assert_eq!(
            list.iter().map(|r| r.input.as_str()).collect::<Vec<_>>(),
            ["/b", "/a.hola"]
        );

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn reopening_an_entry_moves_it_up_without_duplicating_it() {
        let path = temp("dedupe");
        let recents = Recents::open(&path).unwrap();

        recents.record_at(Path::new("/a.hola"), "file", 1).unwrap();
        recents.record_at(Path::new("/b"), "directory", 2).unwrap();
        recents.record_at(Path::new("/a.hola"), "file", 3).unwrap();

        let list = recents.list(10).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].input, "/a.hola");
        assert_eq!(list[0].opened_at, 3);

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn the_limit_is_honoured() {
        let path = temp("limit");
        let recents = Recents::open(&path).unwrap();

        for index in 0..5 {
            recents
                .record_at(&PathBuf::from(format!("/{index}.hola")), "file", index)
                .unwrap();
        }

        assert_eq!(recents.list(2).unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn the_last_directory_prefers_a_directory_entry() {
        let path = temp("lastdir");
        let recents = Recents::open(&path).unwrap();

        recents
            .record_at(Path::new("/tmp/examples/app.hola"), "file", 1)
            .unwrap();
        assert_eq!(
            recents.last_directory(),
            Some(PathBuf::from("/tmp/examples"))
        );

        // A directory entry is used as-is, not as its parent.
        recents
            .record_at(Path::new("/tmp/examples"), "directory", 2)
            .unwrap();
        assert_eq!(
            recents.last_directory(),
            Some(PathBuf::from("/tmp/examples"))
        );

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_fresh_database_is_empty_and_clear_empties_it() {
        let path = temp("empty");
        let recents = Recents::open(&path).unwrap();

        assert!(recents.list(10).unwrap().is_empty());
        assert_eq!(recents.last_directory(), None);

        recents.record(Path::new("/a.hola"), "file").unwrap();
        assert_eq!(recents.list(10).unwrap().len(), 1);

        recents.clear().unwrap();
        assert!(recents.list(10).unwrap().is_empty());

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn recording_creates_the_data_directory() {
        let root = temp("mkdir").parent().unwrap().join("nested/data");
        let path = root.join("desktop.sqlite");
        let recents = Recents::open(&path).unwrap();

        recents.record(Path::new("/a.hola"), "file").unwrap();
        assert!(path.is_file());

        let _ = std::fs::remove_dir_all(root.parent().unwrap());
    }
}
