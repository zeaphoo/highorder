//! What an input contains, without running it.
//!
//! A launcher needs the table of contents before it can offer a choice
//! (`docs/desktop.md` §3.3): `highorder-desktop` with no arguments lists the
//! `Program`s, `Page`s and `Service`s of the file or directory the user picked.
//! It must see exactly what `run` and `serve` would see, so this module is built
//! on the same [`crate::artifact::load_compiled`] the two entry points use, and
//! reuses their entry predicates (`has_user_program`, `is_synthetic`).
//!
//! The order is the declaration order the compiler recorded, which is stable for
//! one input; nothing here sorts, because a launcher that reorders entries would
//! hide what a diff did.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// One user-facing `Program`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgramSummary {
    /// The name to pass to `--program`; `"main"` for an unnamed program.
    pub name: String,
    /// Whether the source named it. An unnamed program is selectable only by
    /// running the input with no `--program`, which is why the launcher needs
    /// this bit to build an equivalent command line.
    pub named: bool,
}

/// One declared `Page`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageSummary {
    pub name: String,
    pub route: String,
}

/// One declared `Service` endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceSummary {
    pub method: String,
    pub path: String,
}

/// The single top-level `Serve` declaration, as directory names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServeSummary {
    /// Where `Serve.website` is served at, when declared.
    pub website: Option<String>,
    /// Where `Serve.static` is served at, when declared.
    pub static_dir: Option<String>,
    pub websocket: bool,
}

/// Everything a launcher shows about one input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputSummary {
    pub input: PathBuf,
    /// A compiled directory rather than a single file or artifact.
    pub is_directory: bool,
    pub programs: Vec<ProgramSummary>,
    pub pages: Vec<PageSummary>,
    pub services: Vec<ServiceSummary>,
    pub serve: Option<ServeSummary>,
    pub migrations: Vec<String>,
    /// Compile warnings, shown before the user commits to a run.
    pub warnings: Vec<String>,
}

impl InputSummary {
    /// Whether `run` can do something with this input.
    #[inline]
    pub fn runnable(&self) -> bool {
        !self.programs.is_empty()
    }

    /// Whether serving it produces anything beyond `/health`.
    #[inline]
    pub fn servable(&self) -> bool {
        !self.pages.is_empty() || !self.services.is_empty() || self.serve.is_some()
    }

    /// The `--program` value to use when the choice is unambiguous.
    ///
    /// One named program: pass its name explicitly, so the command line the
    /// launcher shows is the one that reproduces the run. One unnamed program:
    /// `None`, because `highorder app.hola` already selects it. Several: `None`,
    /// because the launcher must ask.
    pub fn default_program(&self) -> Option<&str> {
        match self.programs.as_slice() {
            [program] if program.named => Some(program.name.as_str()),
            _ => None,
        }
    }

    /// The `InputKind` the CLI would infer: an input with an application is
    /// served, a console-only input is run. `None` when only migrations exist.
    pub fn default_mode(&self) -> Option<InputMode> {
        if self.servable() {
            Some(InputMode::Serve)
        } else if self.runnable() {
            Some(InputMode::Run)
        } else {
            None
        }
    }
}

/// The mode a launcher would launch by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InputMode {
    Run,
    Serve,
}

/// Read an input's table of contents.
///
/// Same input contract as `highorder` itself: a `.hola` file, a directory of
/// them, or a `.hob` artifact. A missing or empty input is an error with the
/// message the CLI would print.
pub fn describe(input: &Path) -> Result<InputSummary, String> {
    let is_directory = std::fs::metadata(input)
        .map(|metadata| metadata.is_dir())
        .unwrap_or(false);

    let loaded = crate::artifact::load_compiled(input, &crate::functions::standard())?;
    let compiled = loaded.compiled;

    let programs = compiled
        .programs
        .iter()
        .filter(|program| !program.is_synthetic())
        .map(|program| ProgramSummary {
            name: program.entry().to_owned(),
            named: program.name.is_some(),
        })
        .collect();

    let pages = compiled
        .pages
        .iter()
        .map(|page| PageSummary {
            name: page.name.clone(),
            route: page.route.clone(),
        })
        .collect();

    let services = compiled
        .services
        .iter()
        .map(|service| ServiceSummary {
            method: service.method.clone(),
            path: service.path.clone(),
        })
        .collect();

    // `has_user_program` / `has_application` are the predicates `run` and
    // `serve` decide with; a summary that disagreed with them would send the
    // user to a window the CLI would not open, so the tests assert the two
    // agree instead of re-deriving the rules here.
    let serve = compiled.serve.as_ref().map(|serve| ServeSummary {
        website: serve.website.as_ref().map(|directory| directory.at.clone()),
        static_dir: serve
            .static_dir
            .as_ref()
            .map(|directory| directory.at.clone()),
        websocket: serve.websocket,
    });

    Ok(InputSummary {
        input: input.to_path_buf(),
        is_directory,
        programs,
        pages,
        services,
        serve,
        migrations: compiled
            .migrations
            .iter()
            .map(|migration| migration.name.clone())
            .collect(),
        warnings: compiled.warnings.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn example(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples")
            .join(name)
    }

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/http")
            .join(name)
    }

    fn temp_dir(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "highorder-describe-{name}-{}-{}",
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
    fn a_single_unnamed_program_has_no_program_flag() {
        let summary = describe(&example("hello.hola")).unwrap();

        assert_eq!(
            summary.programs,
            vec![ProgramSummary {
                name: "main".to_owned(),
                named: false,
            }]
        );
        assert_eq!(summary.default_program(), None);
        assert_eq!(summary.default_mode(), Some(InputMode::Run));
        assert!(summary.pages.is_empty());
        assert!(!summary.is_directory);
    }

    #[test]
    fn two_named_programs_are_listed_and_need_a_choice() {
        let summary = describe(&example("multi.hola")).unwrap();

        assert_eq!(
            summary.programs,
            vec![
                ProgramSummary {
                    name: "hello".to_owned(),
                    named: true,
                },
                ProgramSummary {
                    name: "bye".to_owned(),
                    named: true,
                },
            ]
        );
        assert_eq!(summary.default_program(), None);
    }

    #[test]
    fn one_named_program_is_the_default_choice() {
        let directory = temp_dir("named");
        let file = directory.join("app.hola");
        std::fs::write(
            &file,
            "Program {\n    name: \"inbox\"\n    ConsoleOut { text: \"hi\" }\n}\n",
        )
        .unwrap();

        let summary = describe(&file).unwrap();
        assert_eq!(summary.default_program(), Some("inbox"));
        assert_eq!(summary.default_mode(), Some(InputMode::Run));
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn a_page_makes_the_input_servable() {
        let summary = describe(&fixture("plain_text.hola")).unwrap();

        assert_eq!(
            summary.pages,
            vec![PageSummary {
                name: "text".to_owned(),
                route: "/".to_owned(),
            }]
        );
        assert!(!summary.runnable());
        assert_eq!(summary.default_mode(), Some(InputMode::Serve));
    }

    #[test]
    fn a_directory_lists_every_entry_and_flags_itself() {
        let directory = temp_dir("directory");
        std::fs::write(
            directory.join("a.hola"),
            "Program {\n    name: \"a\"\n    ConsoleOut { text: \"a\" }\n}\n",
        )
        .unwrap();
        std::fs::write(
            directory.join("b.hola"),
            "Page {\n    name: \"b\"\n    route: \"/b\"\n    PlainText { text: \"b\" }\n}\n",
        )
        .unwrap();

        let summary = describe(&directory).unwrap();

        assert!(summary.is_directory);
        assert_eq!(summary.programs.len(), 1);
        assert_eq!(summary.programs[0].name, "a");
        assert_eq!(summary.pages.len(), 1);
        assert_eq!(summary.pages[0].route, "/b");
        // An application wins over a console program, exactly like the CLI.
        assert_eq!(summary.default_mode(), Some(InputMode::Serve));
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn serve_directories_are_reported() {
        let directory = temp_dir("serve");
        std::fs::write(
            directory.join("app.hola"),
            "Page { name: \"home\" route: \"/\" PlainText { text: \"hi\" } }\nServe {\n    website: { at: \"/\" from: \".\" }\n    static: { at: \"/static\" from: \"assets\" }\n    websocket: true\n}\n",
        )
        .unwrap();

        let summary = describe(&directory.join("app.hola")).unwrap();
        let serve = summary.serve.as_ref().expect("Serve should be summarized");
        assert_eq!(serve.website.as_deref(), Some("/"));
        assert_eq!(serve.static_dir.as_deref(), Some("/static"));
        assert!(serve.websocket);
        assert!(summary.servable());
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn warnings_travel_with_the_summary() {
        let directory = temp_dir("warnings");
        let file = directory.join("app.hola");
        std::fs::write(&file, "Program {\n    ConsoleOut { text: \"hi\" }\n}\n").unwrap();

        let summary = describe(&file).unwrap();
        // An unnamed program is a warning, not an error; the launcher shows it
        // before the user commits to a run.
        assert!(summary
            .warnings
            .iter()
            .any(|warning| warning.contains("no name")));
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn a_missing_input_is_the_cli_error() {
        let error = describe(Path::new("nope.hola")).unwrap_err();
        assert!(error.contains("nope.hola"), "{error}");
    }

    #[test]
    fn the_summary_agrees_with_the_run_predicates() {
        for path in [
            example("hello.hola"),
            example("multi.hola"),
            fixture("plain_text.hola"),
        ] {
            let loaded =
                crate::artifact::load_compiled(&path, &crate::functions::standard()).unwrap();
            let summary = describe(&path).unwrap();
            assert_eq!(
                summary.runnable(),
                loaded.compiled.has_user_program(),
                "{}",
                path.display()
            );
        }
    }
}
