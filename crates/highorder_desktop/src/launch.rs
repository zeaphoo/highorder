//! Which window an invocation opens.
//!
//! `highorder_cli::decide` says what the *arguments* mean; this module adds the
//! one thing only a host can know: whether the input actually has a console
//! `Program` to run. The rules mirror `highorder_core::run` exactly — a Program
//! is run even when the same input also declares Pages, and an application-only
//! input is served — because `docs/desktop.md` §1 promises the two hosts agree.
//!
//! Kept free of Tauri so the decisions can be tested: an input that compiles to
//! a Page must open a Serve window without a single window existing.

use std::path::{Path, PathBuf};

use highorder_cli::{Cli, Mode};

/// What this invocation opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// No input and no subcommand: pick something in the launcher.
    Launcher,
    /// Serve an input. `None` is the CLI's "serve, load nothing".
    Serve {
        input: Option<PathBuf>,
        /// `--watch`: restart the server and reload the window on change.
        watch: bool,
    },
    /// Run a console `Program` in a window.
    Run {
        input: PathBuf,
        program: Option<String>,
        /// `--watch`: re-run in the same window on change.
        watch: bool,
    },
    Build {
        input: PathBuf,
        output: Option<PathBuf>,
    },
    Migrate {
        file: PathBuf,
        store: PathBuf,
    },
    /// Refused before anything could start; the console window shows why.
    Failure {
        input: Option<PathBuf>,
        message: String,
        /// The exit code the CLI would return (1 usage, 2 compile).
        code: i32,
    },
}

impl Plan {
    /// The name a window title starts with.
    pub fn input_name(&self) -> String {
        match self {
            Self::Launcher => "no input".to_owned(),
            Self::Serve {
                input: Some(path), ..
            }
            | Self::Run { input: path, .. }
            | Self::Build { input: path, .. } => file_name(path),
            Self::Serve { input: None, .. } => "empty server".to_owned(),
            Self::Migrate { file, .. } => file_name(file),
            Self::Failure {
                input: Some(path), ..
            } => file_name(path),
            Self::Failure { input: None, .. } => "error".to_owned(),
        }
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// Turn an invocation into a window.
pub fn plan(cli: &Cli) -> Plan {
    let mode = match highorder_cli::decide(cli) {
        Ok(mode) => mode,
        Err(message) => {
            return Plan::Failure {
                input: cli.input.clone(),
                message,
                code: 1,
            }
        }
    };

    match mode {
        Mode::Serve { input, watch } => match input {
            // The CLI serves an empty server here (`/health` only); a window
            // showing nothing is worse than the picker.
            None => Plan::Launcher,
            Some(input) => Plan::Serve {
                input: Some(input.to_path_buf()),
                watch,
            },
        },
        Mode::Run {
            input,
            program,
            watch,
        } => {
            let summary = match highorder_core::describe(input) {
                Ok(summary) => summary,
                // A compile error is a run that failed, not a usage error: the
                // window shows what the terminal would have printed.
                Err(message) => {
                    return Plan::Failure {
                        input: Some(input.to_path_buf()),
                        message,
                        code: 2,
                    }
                }
            };

            // Mirrors `run_file`: a declared Program wins over the Pages next to
            // it; an application without one is served; anything else is the
            // CLI's own "no Program entry" message.
            if !summary.runnable() {
                if program.is_some() {
                    return Plan::Failure {
                        input: Some(input.to_path_buf()),
                        message: format!(
                            "{}: no Program entry found; --program can only select a declared Program",
                            input.display()
                        ),
                        code: 2,
                    };
                }
                if summary.servable() {
                    return Plan::Serve {
                        input: Some(input.to_path_buf()),
                        watch,
                    };
                }
                return Plan::Failure {
                    input: Some(input.to_path_buf()),
                    message: format!(
                        "{}: no Program entry found; use `highorder migrate` for a migration-only input",
                        input.display()
                    ),
                    code: 2,
                };
            }

            Plan::Run {
                input: input.to_path_buf(),
                program: program.map(str::to_owned),
                watch,
            }
        }
        Mode::Build { input, output } => Plan::Build {
            input: input.to_path_buf(),
            output: output.map(Path::to_path_buf),
        },
        Mode::Migrate { file, store } => Plan::Migrate {
            file: file.to_path_buf(),
            store: store.to_path_buf(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use highorder_cli::{Cli, Parser};

    fn parse(args: &[&str]) -> Cli {
        Cli::try_parse_from(args).expect("args should parse")
    }

    fn example(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples")
            .join(name)
    }

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../highorder_core/tests/http")
            .join(name)
    }

    fn temp_dir(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "highorder-desktop-plan-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn no_input_opens_the_launcher() {
        assert_eq!(plan(&parse(&["highorder-desktop"])), Plan::Launcher);
    }

    #[test]
    fn a_program_opens_a_run_window() {
        let input = example("hello.hola");
        assert_eq!(
            plan(&parse(&["highorder-desktop", input.to_str().unwrap()])),
            Plan::Run {
                input: input.clone(),
                program: None,
                watch: false
            }
        );
    }

    #[test]
    fn a_named_program_is_carried_into_the_window() {
        let input = example("multi.hola");
        assert_eq!(
            plan(&parse(&[
                "highorder-desktop",
                input.to_str().unwrap(),
                "--program",
                "bye"
            ])),
            Plan::Run {
                input,
                program: Some("bye".to_owned()),
                watch: false
            }
        );
    }

    #[test]
    fn an_application_input_opens_a_serve_window() {
        let input = fixture("plain_text.hola");
        assert_eq!(
            plan(&parse(&["highorder-desktop", input.to_str().unwrap()])),
            Plan::Serve {
                input: Some(input),
                watch: false
            }
        );
    }

    #[test]
    fn a_program_beside_pages_still_runs() {
        // The CLI runs the Program; serving here would be a different app.
        let directory = temp_dir("both");
        let file = directory.join("app.hola");
        std::fs::write(
            &file,
            "Program {\n    name: \"main\"\n    ConsoleOut { text: \"hi\" }\n}\nPage {\n    name: \"home\"\n    route: \"/\"\n    PlainText { text: \"hi\" }\n}\n",
        )
        .unwrap();

        assert_eq!(
            plan(&parse(&["highorder-desktop", file.to_str().unwrap()])),
            Plan::Run {
                input: file.clone(),
                program: None,
                watch: false
            }
        );
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn program_on_an_application_input_keeps_the_cli_message() {
        let input = fixture("plain_text.hola");
        let plan = plan(&parse(&[
            "highorder-desktop",
            input.to_str().unwrap(),
            "--program",
            "home",
        ]));
        let Plan::Failure { message, .. } = plan else {
            panic!("expected a failure, got {plan:?}");
        };
        assert!(
            message.contains("--program can only select a declared Program"),
            "{message}"
        );
    }

    #[test]
    fn serve_switch_opens_a_serve_window_even_for_a_program() {
        let input = example("hello.hola");
        assert_eq!(
            plan(&parse(&[
                "highorder-desktop",
                input.to_str().unwrap(),
                "--serve"
            ])),
            Plan::Serve {
                input: Some(input),
                watch: false
            }
        );
    }

    #[test]
    fn a_compile_error_becomes_a_failure_window() {
        let directory = temp_dir("broken");
        let file = directory.join("broken.hola");
        std::fs::write(&file, "Page {").unwrap();

        let plan = plan(&parse(&["highorder-desktop", file.to_str().unwrap()]));
        let Plan::Failure { message, .. } = plan else {
            panic!("expected a failure, got {plan:?}");
        };
        assert!(message.contains("broken.hola"), "{message}");
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn migrations_only_is_the_migrate_message() {
        let directory = temp_dir("migrations");
        let file = directory.join("app.hola");
        std::fs::write(
            &file,
            "Store { Schema { name: \"todo\" Property { name: \"title\" data_type: \"string\" } } }\nMigration {\n    name: \"first\"\n    pending: Query { from: \"object.todo\" }\n    UpdateObject { name: \"object.todo\" object_id: {{ it._id }} value: { title: {{ it.title }} } }\n}\n",
        )
        .unwrap();

        let plan = plan(&parse(&["highorder-desktop", file.to_str().unwrap()]));
        let Plan::Failure { message, .. } = plan else {
            panic!("expected a failure, got {plan:?}");
        };
        assert!(message.contains("highorder migrate"), "{message}");
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn usage_errors_are_printed_not_thrown() {
        let plan = plan(&parse(&["highorder-desktop", "--program", "x"]));
        let Plan::Failure { input, message, .. } = plan else {
            panic!("expected a failure, got {plan:?}");
        };
        assert_eq!(input, None);
        assert_eq!(message, "--program needs an INPUT file or directory");
    }

    #[test]
    fn the_subcommands_become_task_windows() {
        assert_eq!(
            plan(&parse(&["highorder-desktop", "build", "app.hola"])),
            Plan::Build {
                input: PathBuf::from("app.hola"),
                output: None
            }
        );
        assert_eq!(
            plan(&parse(&[
                "highorder-desktop",
                "migrate",
                "app.hola",
                "--store",
                "data.json"
            ])),
            Plan::Migrate {
                file: PathBuf::from("app.hola"),
                store: PathBuf::from("data.json")
            }
        );
    }

    #[test]
    fn watch_is_carried_into_the_window() {
        let input = example("hello.hola");
        assert_eq!(
            plan(&parse(&[
                "highorder-desktop",
                input.to_str().unwrap(),
                "--watch"
            ])),
            Plan::Run {
                input: input.clone(),
                program: None,
                watch: true
            }
        );

        // Serving under watch reloads instead of re-running. `--serve` needs no
        // compile, so a path that only exists in the test is fine here.
        assert_eq!(
            plan(&parse(&[
                "highorder-desktop",
                "app.hola",
                "--serve",
                "--watch"
            ])),
            Plan::Serve {
                input: Some(PathBuf::from("app.hola")),
                watch: true
            }
        );
    }

    #[test]
    fn titles_are_file_names_not_paths() {
        let plan = plan(&parse(&["highorder-desktop", "shop/app.hola"]));
        assert_eq!(plan.input_name(), "app.hola");
        assert_eq!(Plan::Launcher.input_name(), "no input");
    }
}
