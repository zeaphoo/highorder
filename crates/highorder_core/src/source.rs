//! The compilation input: one `.hola` file or a directory of them.
//!
//! `docs/hola/modules.md` §2 defines the rules: recursive, `.hola` only, skip
//! dot files and directories, do not follow symlinks, and an empty directory is
//! an error rather than an empty app. The order is sorted so a build is
//! reproducible; semantics never depend on it.

use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

/// Read one file or a directory into `(file name, source)` pairs.
pub fn load_input(path: &Path) -> Result<Vec<(String, String)>, String> {
    if crate::artifact::is_artifact(path) {
        return crate::artifact::load_sources(path);
    }

    let metadata = fs::metadata(path).map_err(|error| format!("{}: {error}", path.display()))?;

    if metadata.is_file() {
        let source =
            fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;

        return Ok(vec![(path.display().to_string(), source)]);
    }

    if !metadata.is_dir() {
        return Err(format!("{}: not a file or directory", path.display()));
    }

    let mut files = Vec::new();
    collect(path, &mut files)?;
    files.sort();

    if files.is_empty() {
        return Err(format!("{}: no .hola files", path.display()));
    }

    files
        .into_iter()
        .map(|file| {
            let source = fs::read_to_string(&file)
                .map_err(|error| format!("{}: {error}", file.display()))?;
            Ok((file.display().to_string(), source))
        })
        .collect()
}

/// The files a watch loop must observe for this input.
///
/// An artifact is one file even though it contains many sources; a source file
/// is itself; a directory is every `.hola` file [`load_input`] would read.
pub fn watch_files(path: &Path) -> Result<Vec<PathBuf>, String> {
    if crate::artifact::is_artifact(path) {
        return Ok(vec![path.to_path_buf()]);
    }

    let metadata = fs::metadata(path).map_err(|error| format!("{}: {error}", path.display()))?;

    if metadata.is_file() {
        return Ok(vec![path.to_path_buf()]);
    }

    if !metadata.is_dir() {
        return Err(format!("{}: not a file or directory", path.display()));
    }

    let mut files = Vec::new();
    collect(path, &mut files)?;
    files.sort();
    Ok(files)
}

/// Poll an input until its content fingerprint changes, then return the new one.
///
/// The one watcher in the tree (`docs/desktop.md` §4): the CLI's `--watch` loop
/// and the desktop's watch session both call this, so "terminal re-runs, window
/// does not" cannot happen. A half-written file, a deleted directory or an
/// editor's rename must not stop the loop: the next poll sees the settled state.
pub async fn wait_for_change(input: &Path, previous: u64) -> u64 {
    loop {
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;

        match fingerprint(input) {
            Ok(next) if next != previous => return next,
            Ok(_) => {}
            Err(_) => {}
        }
    }
}

/// A content fingerprint of every file [`watch_files`] returns.
///
/// Paths are hashed together with bytes, so adding, deleting or renaming a
/// source changes the value even when two files have identical contents.
pub fn fingerprint(path: &Path) -> Result<u64, String> {
    let files = watch_files(path)?;
    let mut hasher = DefaultHasher::new();

    for file in files {
        file.hash(&mut hasher);
        let bytes = fs::read(&file).map_err(|error| format!("{}: {error}", file.display()))?;
        bytes.hash(&mut hasher);
    }

    Ok(hasher.finish())
}

/// The directory relative `Serve` paths use for a source or artifact input.
pub fn input_base(path: &Path) -> Result<PathBuf, String> {
    if crate::artifact::is_artifact(path) {
        return crate::artifact::load_base(path);
    }

    Ok(crate::artifact::base_of(path))
}

fn collect(directory: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries =
        fs::read_dir(directory).map_err(|error| format!("{}: {error}", directory.display()))?;

    for entry in entries {
        let entry = entry.map_err(|error| format!("{}: {error}", directory.display()))?;
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();

        if name.starts_with('.') {
            continue;
        }

        let file_type = entry
            .file_type()
            .map_err(|error| format!("{}: {error}", path.display()))?;

        if file_type.is_symlink() {
            continue;
        }

        if file_type.is_dir() {
            collect(&path, files)?;
        } else if file_type.is_file()
            && path
                .extension()
                .is_some_and(|extension| extension == "hola")
        {
            files.push(path);
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fingerprint_changes_when_a_source_changes() {
        let directory = std::env::temp_dir().join(format!(
            "highorder-fingerprint-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&directory).unwrap();
        let file = directory.join("app.hola");
        fs::write(&file, "Program { }").unwrap();

        let first = fingerprint(&directory).unwrap();
        fs::write(&file, "Program { ConsoleOut { text: \"x\" } }").unwrap();
        let second = fingerprint(&directory).unwrap();
        assert_ne!(first, second);

        fs::write(directory.join("second.hola"), "Program { }").unwrap();
        let third = fingerprint(&directory).unwrap();
        assert_ne!(second, third);

        fs::remove_dir_all(directory).unwrap();
    }

    #[tokio::test]
    async fn a_change_wakes_the_watcher() {
        let directory = std::env::temp_dir().join(format!(
            "highorder-watch-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&directory).unwrap();
        let file = directory.join("app.hola");
        fs::write(&file, "Program { }").unwrap();

        let first = fingerprint(&directory).unwrap();
        let writer = directory.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(400));
            fs::write(
                writer.join("app.hola"),
                "Program { ConsoleOut { text: \"x\" } }",
            )
            .unwrap();
        });

        let next = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            wait_for_change(&directory, first),
        )
        .await
        .expect("the watcher should notice the write");

        assert_ne!(next, first);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn an_empty_directory_is_an_error() {
        let directory = std::env::temp_dir().join(format!(
            "highorder-empty-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&directory).unwrap();

        let error = load_input(&directory).unwrap_err();
        assert!(error.contains("no .hola files"), "{error}");

        fs::remove_dir_all(directory).unwrap();
    }
}
