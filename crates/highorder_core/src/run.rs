//! `highorder run`: read, compile, select and execute a Hola file.

use std::cell::RefCell;
use std::fmt;
use std::fs;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use hola_bytecode::handler::RuntimeContext;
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
    run_file_with_console(options, Rc::new(RefCell::new(StdConsole)))
}

/// Run a file with an injected console. Useful for tests and embedding.
pub fn run_file_with_console<C: Console + 'static>(
    options: RunOptions<'_>,
    console: Rc<RefCell<C>>,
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

    let mut context = RuntimeContext::new();
    ConsoleHost::new(Rc::clone(&console)).install(&mut context);

    let unit = Arc::new(program.unit.clone());
    let mut vm = Vm::new(Arc::new(context), unit);

    vm.execute([program.entry()], [])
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
        let console = Rc::new(RefCell::new(MemoryConsole::new()));

        let code = run_file_with_console(
            RunOptions {
                file: &path,
                program: None,
            },
            Rc::clone(&console),
        )
        .expect("program should run");

        assert_eq!(code, 0);
        assert_eq!(console.borrow().output(), "Hello\n");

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
        let console = Rc::new(RefCell::new(MemoryConsole::new()));

        let code = run_file_with_console(
            RunOptions {
                file: &path,
                program: Some("bye"),
            },
            Rc::clone(&console),
        )
        .expect("program should run");

        assert_eq!(code, 0);
        assert_eq!(console.borrow().output(), "bye\n");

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
        let console = Rc::new(RefCell::new(MemoryConsole::new()));

        let error = run_file_with_console(
            RunOptions {
                file: &path,
                program: None,
            },
            Rc::clone(&console),
        )
        .unwrap_err();

        assert_eq!(error.code, 2);
        assert!(error.message.contains("use --program <name>"));

        let _ = fs::remove_file(path);
    }

    #[test]
    fn runtime_errors_name_the_object_location() {
        let path = temp_file("boom", r#"Program { ConsoleOut { text: {{ 1 / 0 }} } }"#);
        let console = Rc::new(RefCell::new(MemoryConsole::new()));

        let error = run_file_with_console(
            RunOptions {
                file: &path,
                program: None,
            },
            Rc::clone(&console),
        )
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
        assert!(
            error.message.contains("instruction"),
            "message: {}",
            error.message
        );

        let _ = fs::remove_file(path);
    }

    #[test]
    fn expression_operators_evaluate() {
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
        let console = Rc::new(RefCell::new(MemoryConsole::new()));

        run_file_with_console(
            RunOptions {
                file: &path,
                program: None,
            },
            Rc::clone(&console),
        )
        .expect("operators should evaluate");

        assert_eq!(
            console.borrow().output(),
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

    #[test]
    fn the_new_operators_are_lazy() {
        // `1 / 0` would fail if either branch were evaluated eagerly.
        let source = r#"
Program {
    ConsoleOut { text: {{ true ? "ok" : (1 / 0) }} }
    ConsoleOut { text: {{ "left" ?? (1 / 0) }} }
    ConsoleOut { text: {{ false && (1 / 0) }} }
}
"#;

        let path = temp_file("operators-lazy", source);
        let console = Rc::new(RefCell::new(MemoryConsole::new()));

        run_file_with_console(
            RunOptions {
                file: &path,
                program: None,
            },
            Rc::clone(&console),
        )
        .expect("lazy operators must not evaluate the untaken branch");

        assert_eq!(
            console.borrow().output(),
            "ok
left
false
"
        );

        let _ = fs::remove_file(path);
    }

    #[test]
    fn logical_operators_short_circuit() {
        // `1 / 0` would fail if it were evaluated, so the right-hand side must
        // not run when the left-hand side decides the result.
        let path = temp_file(
            "short-circuit-and",
            r#"Program { ConsoleOut { text: {{ false && (1 / 0) }} } }"#,
        );
        let console = Rc::new(RefCell::new(MemoryConsole::new()));

        run_file_with_console(
            RunOptions {
                file: &path,
                program: None,
            },
            Rc::clone(&console),
        )
        .expect("short-circuiting `&&` should not evaluate the right-hand side");

        assert_eq!(console.borrow().output(), "false\n");
        let _ = fs::remove_file(path);

        let path = temp_file(
            "short-circuit-or",
            r#"Program { ConsoleOut { text: {{ true || (1 / 0) }} } }"#,
        );
        let console = Rc::new(RefCell::new(MemoryConsole::new()));

        run_file_with_console(
            RunOptions {
                file: &path,
                program: None,
            },
            Rc::clone(&console),
        )
        .expect("short-circuiting `||` should not evaluate the right-hand side");

        assert_eq!(console.borrow().output(), "true\n");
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
