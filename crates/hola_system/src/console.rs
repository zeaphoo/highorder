//! Console abstraction used by `ConsoleOut` / `ConsoleInput`.
//!
//! The host decides what "console" means. The CLI uses [`StdConsole`]; tests
//! and future embedded hosts can provide their own [`Console`].

use std::collections::VecDeque;
use std::io::{self, BufRead, Write};

/// Minimal console surface required by the v0 system host.
pub trait Console {
    /// Write text exactly as given. No newline is added by the system host.
    fn write(&mut self, text: &str) -> io::Result<()>;

    /// Read one line without the trailing newline.
    ///
    /// Returns `Ok(None)` on EOF.
    fn read_line(&mut self) -> io::Result<Option<String>>;
}

/// Process stdin / stdout.
#[derive(Debug, Default, Clone, Copy)]
pub struct StdConsole;

impl Console for StdConsole {
    fn write(&mut self, text: &str) -> io::Result<()> {
        let mut out = io::stdout().lock();
        out.write_all(text.as_bytes())?;
        out.flush()
    }

    fn read_line(&mut self) -> io::Result<Option<String>> {
        let mut line = String::new();
        let read = io::stdin().lock().read_line(&mut line)?;

        if read == 0 {
            return Ok(None);
        }

        if line.ends_with('\n') {
            line.pop();

            if line.ends_with('\r') {
                line.pop();
            }
        }

        Ok(Some(line))
    }
}

/// In-memory console for tests and embedded use.
#[derive(Debug, Default, Clone)]
pub struct MemoryConsole {
    input: VecDeque<String>,
    output: String,
}

impl MemoryConsole {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_input<I, S>(lines: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            input: lines.into_iter().map(Into::into).collect(),
            output: String::new(),
        }
    }

    pub fn push_input(&mut self, line: impl Into<String>) {
        self.input.push_back(line.into());
    }

    pub fn output(&self) -> &str {
        &self.output
    }

    pub fn take_output(&mut self) -> String {
        std::mem::take(&mut self.output)
    }
}

impl Console for MemoryConsole {
    fn write(&mut self, text: &str) -> io::Result<()> {
        self.output.push_str(text);
        Ok(())
    }

    fn read_line(&mut self) -> io::Result<Option<String>> {
        Ok(self.input.pop_front())
    }
}
