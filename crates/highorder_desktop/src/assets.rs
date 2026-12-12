//! Where the window's web client comes from.
//!
//! `docs/desktop.md` §6: the client is a directory with an `index.html`, and the
//! server is told about it with `ServerConfig::with_assets` — the same contract
//! `highorder --assets DIR` has always had. Three places can provide it, and the
//! order is deliberate:
//!
//! ```text
//! HIGHORDER_ASSETS   a client built somewhere else (CI, a skin, a demo)
//! resource           the copy inside the installed app (`bundle.resources`)
//! workspace          `apps/webapp/dist`, so `cargo run -p highorder_desktop`
//!                    needs no packaging step
//! ```
//!
//! A directory without `index.html` is not a candidate: pointing the server at
//! half a build produces a window that can only 404.

use std::path::PathBuf;

/// The first candidate that actually contains `index.html`.
pub fn pick(
    from_env: Option<PathBuf>,
    resource: Option<PathBuf>,
    workspace: Option<PathBuf>,
) -> Option<PathBuf> {
    [from_env, resource, workspace]
        .into_iter()
        .flatten()
        .find(|directory| directory.join("index.html").is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(name: &str, with_index: bool) -> PathBuf {
        let directory = std::env::temp_dir().join(format!(
            "highorder-assets-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        if with_index {
            std::fs::write(directory.join("index.html"), "<!doctype html>").unwrap();
        }
        directory
    }

    #[test]
    fn the_environment_wins_over_everything() {
        let env = client("env", true);
        let resource = client("resource", true);

        assert_eq!(
            pick(Some(env.clone()), Some(resource.clone()), None),
            Some(env.clone())
        );

        let _ = std::fs::remove_dir_all(env);
        let _ = std::fs::remove_dir_all(resource);
    }

    #[test]
    fn the_resource_beats_the_workspace() {
        let resource = client("resource2", true);
        let workspace = client("workspace", true);

        assert_eq!(
            pick(None, Some(resource.clone()), Some(workspace.clone())),
            Some(resource.clone())
        );

        let _ = std::fs::remove_dir_all(resource);
        let _ = std::fs::remove_dir_all(workspace);
    }

    #[test]
    fn the_workspace_is_the_development_fallback() {
        let workspace = client("workspace2", true);
        assert_eq!(
            pick(None, None, Some(workspace.clone())),
            Some(workspace.clone())
        );
        let _ = std::fs::remove_dir_all(workspace);
    }

    #[test]
    fn a_directory_without_index_is_skipped() {
        let empty = client("empty", false);
        let workspace = client("workspace3", true);

        assert_eq!(
            pick(Some(empty.clone()), None, Some(workspace.clone())),
            Some(workspace.clone())
        );

        let _ = std::fs::remove_dir_all(empty);
        let _ = std::fs::remove_dir_all(workspace);
    }

    #[test]
    fn nothing_configured_is_none() {
        assert_eq!(pick(None, None, None), None);
    }
}
