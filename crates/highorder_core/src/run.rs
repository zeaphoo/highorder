//! `highorder run`: read, compile, select and execute a Hola file.

use std::fmt;
use std::fs;
use std::path::Path;

use hola_compiler::compile_source;
use hola_system::{Console, ConsoleHost, StdConsole};
use hola_vm::Vm;

/// Options for one `highorder run` invocation.
pub struct RunOptions<'a> {
    pub file: &'a Path,
    /// Value of `--program`, when the file has multiple top-level Programs.
    pub program: Option<&'a str>,
}

/// Error with the process exit code it should map to.
#[derive(Debug, Clone)]
pub struct RunError {
    pub code: i32,
    pub message: String,
}

impl RunError {
    /// Compile, parse, entry-selection and usage errors.
    pub fn compile(message: impl Into<String>) -> Self {
        Self {
            code: 2,
            message: message.into(),
        }
    }

    /// Errors raised while executing the program.
    pub fn runtime(message: impl Into<String>) -> Self {
        Self {
            code: 1,
            message: message.into(),
        }
    }
}

impl fmt::Display for RunError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for RunError {}

/// Run a file using the process stdin/stdout console.
pub fn run_file(options: RunOptions<'_>) -> Result<i32, RunError> {
    run_file_with_console(options, &mut StdConsole)
}

/// Run a file with an injected console. Useful for tests and embedding.
pub fn run_file_with_console<C: Console>(
    options: RunOptions<'_>,
    console: &mut C,
) -> Result<i32, RunError> {
    let display = options.file.display();

    let source = fs::read_to_string(options.file)
        .map_err(|error| RunError::compile(format!("{display}: {error}")))?;

    let compiled = compile_source(&source)
        .map_err(|error| RunError::compile(format!("{display}: {error}")))?;

    for warning in &compiled.warnings {
        eprintln!("warning: {display}: {warning}");
    }

    let program = compiled
        .select(options.program)
        .map_err(|error| RunError::compile(format!("{display}: {error}")))?;

    let mut host = ConsoleHost::new(console);
    let mut vm = Vm::new(program.module.clone());
    vm.execute_with_host(&mut host)
        .map_err(|error| RunError::runtime(format!("{display}: {error}")))?;

    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hola_system::MemoryConsole;

    fn temp_file(name: &str, source: &str) -> std::path::PathBuf {
        let path =
            std::env::temp_dir().join(format!("highorder-{name}-{}.hola", std::process::id()));
        fs::write(&path, source).expect("temp file should be written");
        path
    }

    #[test]
    fn runs_a_single_program() {
        let path = temp_file("hello", r#"Program { ConsoleOut { text: "Hello" } }"#);
        let mut console = MemoryConsole::new();

        let code = run_file_with_console(
            RunOptions {
                file: &path,
                program: None,
            },
            &mut console,
        )
        .expect("program should run");

        assert_eq!(code, 0);
        assert_eq!(console.output(), "Hello\n");

        let _ = fs::remove_file(path);
    }

    #[test]
    fn selects_a_named_program() {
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
        let mut console = MemoryConsole::new();

        let code = run_file_with_console(
            RunOptions {
                file: &path,
                program: Some("bye"),
            },
            &mut console,
        )
        .expect("program should run");

        assert_eq!(code, 0);
        assert_eq!(console.output(), "bye\n");

        let _ = fs::remove_file(path);
    }

    #[test]
    fn multiple_programs_without_a_selector_is_a_compile_error() {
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
        let mut console = MemoryConsole::new();

        let error = run_file_with_console(
            RunOptions {
                file: &path,
                program: None,
            },
            &mut console,
        )
        .unwrap_err();

        assert_eq!(error.code, 2);
        assert!(error.message.contains("use --program <name>"));

        let _ = fs::remove_file(path);
    }

    #[test]
    fn missing_file_is_a_compile_error() {
        let path = std::env::temp_dir().join("highorder-does-not-exist.hola");

        let error = run_file(RunOptions {
            file: &path,
            program: None,
        })
        .unwrap_err();

        assert_eq!(error.code, 2);
    }
}
