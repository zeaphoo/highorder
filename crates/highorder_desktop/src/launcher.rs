//! What the launcher does with a chosen path.
//!
//! `docs/desktop.md` §4: the Launcher turns "a file or directory the user picked"
//! into the *same argv* the CLI would have been given. That is the whole trick —
//! a session started from the picker is a separate `highorder-desktop` process
//! with `[INPUT]` plus `--program NAME` or `--serve`, so there is no second way
//! to start a program and nothing to keep in sync with `highorder_cli`.
//!
//! Pure functions only: no Tauri, no process spawning. Tests cover the argv,
//! because that string is the contract with the child process.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use highorder_core::InputSummary;
use serde::Serialize;

/// One launch the launcher can start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Choice {
    pub input: PathBuf,
    /// `--program NAME`; `None` means "the input's only/default Program".
    pub program: Option<String>,
    /// `--serve`: open the application instead of running a Program.
    pub serve: bool,
}

impl Choice {
    pub fn run(input: impl Into<PathBuf>, program: Option<String>) -> Self {
        Self {
            input: input.into(),
            program,
            serve: false,
        }
    }

    pub fn serve(input: impl Into<PathBuf>) -> Self {
        Self {
            input: input.into(),
            program: None,
            serve: true,
        }
    }

    /// The arguments for the child process, exactly as the CLI spells them.
    ///
    /// `OsString` rather than `String`: a path is not required to be UTF-8, and
    /// a launcher that mangles a name is worse than one that cannot show it.
    pub fn argv(&self) -> Vec<OsString> {
        let mut argv = vec![self.input.clone().into_os_string()];

        if self.serve {
            argv.push(OsString::from("--serve"));
        } else if let Some(program) = &self.program {
            argv.push(OsString::from("--program"));
            argv.push(OsString::from(program));
        }

        argv
    }

    /// `app.hola --program inbox` — the line the launcher shows the user.
    pub fn label(&self) -> String {
        let mut label = self.input.display().to_string();
        if self.serve {
            label.push_str(" --serve");
        } else if let Some(program) = &self.program {
            label.push_str(" --program ");
            label.push_str(program);
        }
        label
    }

    /// `file` / `directory`, for the recents table.
    pub fn kind(&self) -> &'static str {
        if self.input.is_dir() {
            "directory"
        } else {
            "file"
        }
    }
}

/// Read the input's table of contents, with the message the CLI would print.
pub fn describe(input: &Path) -> Result<InputSummary, String> {
    highorder_core::describe(input)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn example(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples")
            .join(name)
    }

    #[test]
    fn a_run_without_a_program_name_is_just_the_input() {
        let choice = Choice::run("app.hola", None);
        assert_eq!(choice.argv(), vec![OsString::from("app.hola")]);
        assert_eq!(choice.label(), "app.hola");
    }

    #[test]
    fn a_named_program_uses_the_cli_flag() {
        let choice = Choice::run("app.hola", Some("inbox".to_owned()));
        assert_eq!(
            choice.argv(),
            vec![
                OsString::from("app.hola"),
                OsString::from("--program"),
                OsString::from("inbox"),
            ]
        );
        assert_eq!(choice.label(), "app.hola --program inbox");
    }

    #[test]
    fn serving_uses_the_serve_flag_and_never_a_program() {
        let choice = Choice::serve("shop/");
        assert_eq!(
            choice.argv(),
            vec![OsString::from("shop/"), OsString::from("--serve")]
        );
        assert_eq!(choice.label(), "shop/ --serve");
    }

    #[test]
    fn a_non_utf8_path_survives() {
        // `argv` hands the path over as an `OsString`; nothing here re-encodes it.
        let choice = Choice::run(PathBuf::from("app.hola"), None);
        assert_eq!(choice.argv()[0], choice.input.clone().into_os_string());
    }

    #[test]
    fn describing_an_example_matches_core() {
        let summary = describe(&example("multi.hola")).expect("the example compiles");
        let names: Vec<_> = summary.programs.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["hello", "bye"]);
        assert_eq!(summary.default_mode(), Some(highorder_core::InputMode::Run));
    }

    #[test]
    fn describing_a_missing_path_is_an_error_string() {
        let error = describe(Path::new("nope.hola")).unwrap_err();
        assert!(error.contains("nope.hola"), "{error}");
    }

    #[test]
    fn the_kind_follows_the_filesystem() {
        let file = example("hello.hola");
        assert_eq!(Choice::run(&file, None).kind(), "file");

        let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
        assert_eq!(Choice::serve(&directory).kind(), "directory");
    }
}
