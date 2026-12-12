//! Running a Hola input: read, compile, select and execute a `Program`.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;
use std::sync::Arc;

use hola_bytecode::shared::Shared;
use hola_bytecode::value::Value;
use hola_system::{Console, ConsoleHost, StdConsole};
use hola_vm::CancelFlag;

use crate::app::App;
use crate::execute::{execute_with_data, Limits};

/// Options for one console execution.
pub struct RunOptions<'a> {
    pub file: &'a Path,
    /// Value of `--program`, when the file has multiple top-level Programs.
    pub program: Option<&'a str>,
    /// JSON file holding the session snapshot, if any.
    pub session: Option<&'a Path>,
    /// JSON file holding the store snapshot, if any.
    pub store: Option<&'a Path>,
}

/// What a [`RunError`] means, so a caller can fall back without matching text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunErrorKind {
    /// Parse, compile, entry-selection or usage errors.
    Compile,
    /// The input describes an application, so it should be served.
    Application,
    /// The program failed while executing.
    Runtime,
}

/// Error with the process exit code it should map to.
#[derive(Debug, Clone)]
pub struct RunError {
    pub code: i32,
    pub message: String,
    pub kind: RunErrorKind,
}

impl RunError {
    /// Compile, parse, entry-selection and usage errors.
    pub fn compile(message: impl Into<String>) -> Self {
        Self {
            code: 2,
            message: message.into(),
            kind: RunErrorKind::Compile,
        }
    }

    /// The input is an application, so serving it is the useful action.
    pub fn application(message: impl Into<String>) -> Self {
        Self {
            code: 2,
            message: message.into(),
            kind: RunErrorKind::Application,
        }
    }

    /// Errors raised while executing the program.
    pub fn runtime(message: impl Into<String>) -> Self {
        Self {
            code: 1,
            message: message.into(),
            kind: RunErrorKind::Runtime,
        }
    }

    /// Whether the input should be served instead of run on the console.
    #[inline]
    pub fn needs_server(&self) -> bool {
        self.kind == RunErrorKind::Application
    }
}

impl fmt::Display for RunError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for RunError {}

/// Run a file using the process stdin/stdout console.
///
/// This is `async` because a command may be asynchronous (a console read runs
/// off the worker, a network command waits): the execution is driven by the one
/// driver in [`crate::execute`].
pub async fn run_file(options: RunOptions<'_>) -> Result<i32, RunError> {
    run_file_with_console(options, Shared::new(StdConsole)).await
}

/// Run a file with an injected console. Useful for tests and embedding.
pub async fn run_file_with_console<C: Console + Send + Sync + 'static>(
    options: RunOptions<'_>,
    console: Shared<C>,
) -> Result<i32, RunError> {
    run_file_with_console_and_cancel(options, console, CancelFlag::new()).await
}

/// [`run_file_with_console`], with the caller owning the cancel flag.
///
/// A host that can show a Stop button (the desktop shell) needs the same flag
/// the machine checks, so it can end a run that is waiting on input or looping.
/// The flag is per execution, not per console: a rerun gets a fresh one.
pub async fn run_file_with_console_and_cancel<C: Console + Send + Sync + 'static>(
    options: RunOptions<'_>,
    console: Shared<C>,
    cancel: CancelFlag,
) -> Result<i32, RunError> {
    let display = options.file.display();

    // Checked against what this process can actually install, so a command
    // nobody implements fails here rather than when a request reaches it.
    // A v2 artifact already contains the units; source/v1 inputs compile here.
    let loaded = crate::artifact::load_compiled(options.file, &crate::functions::standard())
        .map_err(RunError::compile)?;
    let compiled = loaded.compiled;

    if !compiled.has_user_program() {
        if options.program.is_some() {
            return Err(RunError::compile(format!(
                "{display}: no Program entry found; --program can only select a declared Program"
            )));
        }

        if compiled.has_application() {
            return Err(RunError::application(format!(
                "{display}: this input declares an application; starting the server"
            )));
        }

        return Err(RunError::compile(format!(
            "{display}: no Program entry found; use `highorder migrate` for a migration-only input"
        )));
    }

    // An application is the default mode unless the author explicitly names a
    // console Program with --program. The flag is the override.
    if options.program.is_none() && compiled.has_application() {
        return Err(RunError::application(format!(
            "{display}: this input declares an application; starting the server"
        )));
    }

    for warning in &compiled.warnings {
        eprintln!("warning: {display}: {warning}");
    }

    // The app is assembled once: the unit is moved (not copied) into it and the
    // context is built here, so an execution only allocates a `Vm`.
    let app = App::from_file(compiled, options.program, |context| {
        ConsoleHost::new(console.clone()).install(context);
        hola_http::install(context);
    })
    .map_err(|error| RunError::compile(format!("{display}: {error}")))?;

    let _store_lock = options
        .store
        .map(crate::store::StoreLock::acquire)
        .transpose()
        .map_err(|error| RunError::runtime(error.to_string()))?;
    let _session_lock = options
        .session
        .filter(|session| Some(*session) != options.store)
        .map(crate::store::StoreLock::acquire)
        .transpose()
        .map_err(|error| RunError::runtime(error.to_string()))?;

    let session = load_snapshot(options.session)?;
    let store = load_snapshot(options.store)?;

    let (_, next_session, next_store) =
        execute_with_data(Arc::new(app), cancel, Limits::default(), &session, &store)
            .await
            .map_err(|error| match error {
                // A VM error already names the file it was compiled from; adding
                // `display` again would print the path twice.
                crate::execute::ExecError::Vm(error) => RunError::runtime(error.to_string()),
                other => RunError::runtime(format!("{display}: {other}")),
            })?;

    save_snapshot(options.session, &next_session)?;
    save_snapshot(options.store, &next_store)?;

    Ok(0)
}

pub fn load_snapshot(path: Option<&Path>) -> Result<BTreeMap<String, Value>, RunError> {
    let Some(path) = path else {
        return Ok(BTreeMap::new());
    };

    crate::store::load_json(path).map_err(|error| RunError::runtime(error.to_string()))
}

pub fn save_snapshot(
    path: Option<&Path>,
    snapshot: &BTreeMap<String, Value>,
) -> Result<(), RunError> {
    let Some(path) = path else {
        return Ok(());
    };

    crate::store::save_json(path, snapshot).map_err(|error| RunError::runtime(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    use hola_system::MemoryConsole;

    fn temp_file(name: &str, source: &str) -> std::path::PathBuf {
        let path =
            std::env::temp_dir().join(format!("highorder-{name}-{}.hola", std::process::id()));
        fs::write(&path, source).expect("temp file should be written");
        path
    }

    #[tokio::test]
    async fn an_application_without_a_program_is_reported_as_such() {
        let path = temp_file(
            "page-only",
            r#"
Page {
    name: "home"
    route: "/"
     PlainText { text: "hello" } 
}
"#,
        );
        let console = Shared::new(MemoryConsole::new());

        let error = run_file_with_console(
            RunOptions {
                file: &path,
                program: None,
                session: None,
                store: None,
            },
            console,
        )
        .await
        .expect_err("a Page-only input has no console entry");

        assert_eq!(error.kind, RunErrorKind::Application);
        assert!(error.needs_server());
        assert_eq!(error.code, 2);

        let _ = fs::remove_file(path);
    }

    #[tokio::test]
    async fn a_program_inside_an_application_is_served_not_run() {
        let path = temp_file(
            "program-and-page",
            r#"
Program { ConsoleOut { text: "console" } }

Page {
    name: "home"
    route: "/"
     PlainText { text: "page" } 
}
"#,
        );
        let console = Shared::new(MemoryConsole::new());

        let error = run_file_with_console(
            RunOptions {
                file: &path,
                program: None,
                session: None,
                store: None,
            },
            console,
        )
        .await
        .expect_err("an application is served, not run");

        assert_eq!(error.kind, RunErrorKind::Application);
        assert!(error.needs_server());

        let _ = fs::remove_file(path);
    }

    #[tokio::test]
    async fn program_flag_runs_a_program_inside_an_application() {
        let path = temp_file(
            "application-with-console-entry",
            r#"
Program {
    name: "console"
    ConsoleOut { text: "console" }
}

Page {
    name: "home"
    route: "/"
     PlainText { text: "page" } 
}
"#,
        );
        let console = Shared::new(MemoryConsole::new());

        let code = run_file_with_console(
            RunOptions {
                file: &path,
                program: Some("console"),
                session: None,
                store: None,
            },
            console.clone(),
        )
        .await
        .expect("--program explicitly selects the console entry");

        assert_eq!(code, 0);
        assert_eq!(console.borrow().unwrap().output(), "console\n");

        let _ = fs::remove_file(path);
    }

    #[tokio::test]
    async fn a_directory_with_an_application_is_served() {
        let directory = std::env::temp_dir().join(format!(
            "highorder-app-dir-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&directory).expect("temp directory");

        fs::write(
            directory.join("main.hola"),
            r#"Program { ConsoleOut { text: "console" } }"#,
        )
        .expect("program file");

        fs::write(
            directory.join("page.hola"),
            r#"
Page {
    name: "home"
    route: "/"
     PlainText { text: "page" } 
}
"#,
        )
        .expect("page file");

        let console = Shared::new(MemoryConsole::new());
        let error = run_file_with_console(
            RunOptions {
                file: &directory,
                program: None,
                session: None,
                store: None,
            },
            console,
        )
        .await
        .expect_err("one Page in the directory makes the input an application");

        assert_eq!(error.kind, RunErrorKind::Application);

        let _ = fs::remove_dir_all(directory);
    }

    #[tokio::test]
    async fn runs_a_single_program() {
        let path = temp_file("hello", r#"Program { ConsoleOut { text: "Hello" } }"#);
        let console = Shared::new(MemoryConsole::new());

        let code = run_file_with_console(
            RunOptions {
                file: &path,
                program: None,
                session: None,
                store: None,
            },
            console.clone(),
        )
        .await
        .expect("program should run");

        assert_eq!(code, 0);
        assert_eq!(console.borrow().unwrap().output(), "Hello\n");

        let _ = fs::remove_file(path);
    }

    #[tokio::test]
    async fn calls_a_builtin_function() {
        // A pure function needs no host capability, so `App::new` installs the
        // builtins itself and `run` need not know they exist.
        let path = temp_file(
            "builtin",
            r#"
Program {
    locals: { title: "héllo" }
    ConsoleOut { text: {{ str(len(locals.title)) + "/" + locals.title }} }
}
"#,
        );
        let console = Shared::new(MemoryConsole::new());

        let code = run_file_with_console(
            RunOptions {
                file: &path,
                program: None,
                session: None,
                store: None,
            },
            console.clone(),
        )
        .await
        .expect("a builtin call should run");

        assert_eq!(code, 0);
        assert_eq!(console.borrow().unwrap().output(), "5/héllo\n");

        let _ = fs::remove_file(path);
    }

    #[tokio::test]
    async fn a_compile_error_says_where() {
        // `file:line:column: message` — the parser records spans, so an author
        // does not have to hunt for the property a message names.
        let path = temp_file(
            "span",
            "Program {\n    locals: {\n        a: 1e3\n    }\n}\n",
        );

        let error = run_file_with_console(
            RunOptions {
                file: &path,
                program: None,
                session: None,
                store: None,
            },
            Shared::new(MemoryConsole::new()),
        )
        .await
        .expect_err("1e3 is not a number");

        let message = error.to_string();

        assert!(
            message.contains(":3:12: Unexpected token Unknown `1e3`"),
            "unexpected message: {message}"
        );

        let _ = fs::remove_file(path);
    }

    #[tokio::test]
    async fn slices_and_optional_access_run() {
        // One expression, so a failure names the piece which broke.
        let path = temp_file(
            "slice",
            r#"
Program {
    locals: {
        title: "héllo"
        tags: [1, 2, 3, 4]
        user: { name: "Hola" }
    }
    ConsoleOut {
        text: {{ locals.title[1:3] + "/" + str(locals.tags[1:3]) + "/" + locals.user?.name + "/" + str(locals.user?.missing) + "/" + str(locals.nothere?.name) }}
    }
}
"#,
        );
        let console = Shared::new(MemoryConsole::new());

        run_file_with_console(
            RunOptions {
                file: &path,
                program: None,
                session: None,
                store: None,
            },
            console.clone(),
        )
        .await
        .expect("slices and optional access should run");

        assert_eq!(
            console.borrow().unwrap().output(),
            "él/[2, 3]/Hola/null/null\n"
        );

        let _ = fs::remove_file(path);
    }

    #[tokio::test]
    async fn a_missing_function_names_itself() {
        let path = temp_file(
            "missing",
            r#"Program { ConsoleOut { text: {{ nope(1) }} } }"#,
        );
        let console = Shared::new(MemoryConsole::new());

        let error = run_file_with_console(
            RunOptions {
                file: &path,
                program: None,
                session: None,
                store: None,
            },
            console,
        )
        .await
        .expect_err("an unknown function is an error");

        assert!(
            error.to_string().contains("no function named `nope`"),
            "unexpected message: {error}"
        );

        let _ = fs::remove_file(path);
    }

    #[tokio::test]
    async fn selects_a_named_program() {
        let path = temp_file(
            "multi",
            r#"
Program {
    name: "hello"
    ConsoleOut { text: "hello" }
}

Program {
    name: "bye"
    ConsoleOut { text: "bye" }
}
"#,
        );
        let console = Shared::new(MemoryConsole::new());

        let code = run_file_with_console(
            RunOptions {
                file: &path,
                program: Some("bye"),
                session: None,
                store: None,
            },
            console.clone(),
        )
        .await
        .expect("program should run");

        assert_eq!(code, 0);
        assert_eq!(console.borrow().unwrap().output(), "bye\n");

        let _ = fs::remove_file(path);
    }

    #[tokio::test]
    async fn multiple_programs_without_a_selector_is_a_compile_error() {
        let path = temp_file(
            "multi-no-selector",
            r#"
Program {
    name: "hello"
    ConsoleOut { text: "hello" }
}

Program {
    name: "bye"
    ConsoleOut { text: "bye" }
}
"#,
        );
        let console = Shared::new(MemoryConsole::new());

        let error = run_file_with_console(
            RunOptions {
                file: &path,
                program: None,
                session: None,
                store: None,
            },
            console.clone(),
        )
        .await
        .unwrap_err();

        assert_eq!(error.code, 2);
        assert!(error.message.contains("use --program <name>"));

        let _ = fs::remove_file(path);
    }

    #[tokio::test]
    async fn runtime_errors_name_the_source_and_object_location() {
        let path = temp_file("boom", r#"Program { ConsoleOut { text: {{ 1 / 0 }} } }"#);
        let console = Shared::new(MemoryConsole::new());

        let error = run_file_with_console(
            RunOptions {
                file: &path,
                program: None,
                session: None,
                store: None,
            },
            console.clone(),
        )
        .await
        .unwrap_err();

        assert_eq!(error.code, 1);
        assert!(
            error.message.contains("divide by zero"),
            "message: {}",
            error.message
        );
        assert!(
            error.message.contains("Program.ConsoleOut.text"),
            "message: {}",
            error.message
        );
        // With a source name attached, the message leads with
        // `file:line:column`; the object-tree path is still there in parens.
        assert!(
            error.message.contains(&format!("{}:1:", path.display())),
            "message: {}",
            error.message
        );

        let _ = fs::remove_file(path);
    }

    #[tokio::test]
    async fn expression_operators_evaluate() {
        let source = r#"
Program {
    ConsoleOut { text: {{ 7 % 4 }} }
    ConsoleOut { text: {{ 2 ** 10 }} }
    ConsoleOut { text: {{ 2 ** -1 }} }
    ConsoleOut { text: {{ "b" in ["a", "b"] }} }
    ConsoleOut { text: {{ "ell" in "hello" }} }
    ConsoleOut { text: {{ null ?? "fallback" }} }
    ConsoleOut { text: {{ "value" ?? "fallback" }} }
    ConsoleOut { text: {{ false ? "then" : "other" }} }
    ConsoleOut { text: {{ true ? "then" : "other" }} }
}
"#;

        let path = temp_file("operators", source);
        let console = Shared::new(MemoryConsole::new());

        run_file_with_console(
            RunOptions {
                file: &path,
                program: None,
                session: None,
                store: None,
            },
            console.clone(),
        )
        .await
        .expect("operators should evaluate");

        assert_eq!(
            console.borrow().unwrap().output(),
            "3
1024
0.5
true
true
fallback
value
other
then
"
        );

        let _ = fs::remove_file(path);
    }

    #[tokio::test]
    async fn the_new_operators_are_lazy() {
        // `1 / 0` would fail if either branch were evaluated eagerly.
        let source = r#"
Program {
    ConsoleOut { text: {{ true ? "ok" : (1 / 0) }} }
    ConsoleOut { text: {{ "left" ?? (1 / 0) }} }
    ConsoleOut { text: {{ false && (1 / 0) }} }
}
"#;

        let path = temp_file("operators-lazy", source);
        let console = Shared::new(MemoryConsole::new());

        run_file_with_console(
            RunOptions {
                file: &path,
                program: None,
                session: None,
                store: None,
            },
            console.clone(),
        )
        .await
        .expect("lazy operators must not evaluate the untaken branch");

        assert_eq!(
            console.borrow().unwrap().output(),
            "ok
left
false
"
        );

        let _ = fs::remove_file(path);
    }

    #[tokio::test]
    async fn logical_operators_short_circuit() {
        // `1 / 0` would fail if it were evaluated, so the right-hand side must
        // not run when the left-hand side decides the result.
        let path = temp_file(
            "short-circuit-and",
            r#"Program { ConsoleOut { text: {{ false && (1 / 0) }} } }"#,
        );
        let console = Shared::new(MemoryConsole::new());

        run_file_with_console(
            RunOptions {
                file: &path,
                program: None,
                session: None,
                store: None,
            },
            console.clone(),
        )
        .await
        .expect("short-circuiting `&&` should not evaluate the right-hand side");

        assert_eq!(console.borrow().unwrap().output(), "false\n");
        let _ = fs::remove_file(path);

        let path = temp_file(
            "short-circuit-or",
            r#"Program { ConsoleOut { text: {{ true || (1 / 0) }} } }"#,
        );
        let console = Shared::new(MemoryConsole::new());

        run_file_with_console(
            RunOptions {
                file: &path,
                program: None,
                session: None,
                store: None,
            },
            console.clone(),
        )
        .await
        .expect("short-circuiting `||` should not evaluate the right-hand side");

        assert_eq!(console.borrow().unwrap().output(), "true\n");
        let _ = fs::remove_file(path);
    }

    #[tokio::test]
    async fn missing_file_is_a_compile_error() {
        let path = std::env::temp_dir().join("highorder-does-not-exist.hola");

        let error = run_file(RunOptions {
            file: &path,
            program: None,
            session: None,
            store: None,
        })
        .await
        .unwrap_err();

        assert_eq!(error.code, 2);
    }
    #[tokio::test]
    async fn store_snapshot_is_written_and_reloaded() {
        let path = temp_file(
            "store-snapshot",
            r#"
Store {
    Schema {
        name: "todo"
        Property { name: "title" data_type: "string" required: true }
    }
}

Program {
    Query { from: "object.todo" into: "before" }
    CreateObject { name: "object.todo" value: { title: "a" } }
    Query { from: "object.todo" into: "after" }
    ConsoleOut { text: {{ str(len(locals.before)) + "->" + str(len(locals.after)) }} }
}
"#,
        );
        let snapshot = std::env::temp_dir().join(format!(
            "highorder-store-snapshot-{}.json",
            std::process::id()
        ));
        let _ = fs::remove_file(&snapshot);

        let console = Shared::new(MemoryConsole::new());
        for _ in 0..2 {
            run_file_with_console(
                RunOptions {
                    file: &path,
                    program: None,
                    session: None,
                    store: Some(&snapshot),
                },
                console.clone(),
            )
            .await
            .expect("the program should run");
        }

        assert_eq!(console.borrow().unwrap().output(), "0->1\n1->2\n");
        let saved = fs::read_to_string(&snapshot).expect("the snapshot should be written");
        assert!(saved.contains("object.todo"), "{saved}");

        let _ = fs::remove_file(path);
        let _ = fs::remove_file(snapshot);
    }

    #[tokio::test]
    async fn a_console_run_is_refused_when_the_store_is_locked() {
        let path = temp_file("locked-store", r#"Program { }"#);
        let snapshot = std::env::temp_dir().join(format!(
            "highorder-locked-store-{}.json",
            std::process::id()
        ));
        let _ = fs::remove_file(&snapshot);

        let lock = crate::store::StoreLock::acquire(&snapshot).expect("first lock");
        let console = Shared::new(MemoryConsole::new());
        let error = run_file_with_console(
            RunOptions {
                file: &path,
                program: None,
                session: None,
                store: Some(&snapshot),
            },
            console.clone(),
        )
        .await
        .expect_err("a locked store must be refused");

        assert!(
            error.message.contains("already using this store"),
            "{}",
            error.message
        );

        drop(lock);
        run_file_with_console(
            RunOptions {
                file: &path,
                program: None,
                session: None,
                store: Some(&snapshot),
            },
            console,
        )
        .await
        .expect("dropping the lock allows the run");

        let _ = fs::remove_file(path);
        let _ = fs::remove_file(snapshot);
    }

    #[tokio::test]
    async fn session_snapshot_is_written_and_reloaded() {
        let path = temp_file(
            "session-snapshot",
            r#"
Session {
    Shape {
        name: "wizard"
        Property { name: "step" data_type: "int" default: 1 }
    }
}

Program {
    Load { from: "session.wizard" into: "w" }
    Update {
        to: "session.wizard"
        value: { step: {{ locals.w.step + 1 }} }
        into: "w"
    }
    ConsoleOut { text: {{ str(locals.w.step) }} }
}
"#,
        );
        let snapshot = std::env::temp_dir().join(format!(
            "highorder-session-snapshot-{}.json",
            std::process::id()
        ));
        let _ = fs::remove_file(&snapshot);

        let console = Shared::new(MemoryConsole::new());
        for _ in 0..2 {
            run_file_with_console(
                RunOptions {
                    file: &path,
                    program: None,
                    session: Some(&snapshot),
                    store: None,
                },
                console.clone(),
            )
            .await
            .expect("the program should run");
        }

        assert_eq!(console.borrow().unwrap().output(), "2\n3\n");
        let saved = fs::read_to_string(&snapshot).expect("the snapshot should be written");
        assert!(saved.contains("session.wizard"), "{saved}");

        let _ = fs::remove_file(path);
        let _ = fs::remove_file(snapshot);
    }
}
