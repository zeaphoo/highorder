//! The desktop console: VM writes become window events, window lines become stdin.
//!
//! `hola_system::Console` is the only contract the VM knows about. Implementing
//! it here — instead of parsing a child process's stdout — is what makes the
//! "one output stream, two hosts" promise in `docs/desktop.md` cheap: the text
//! the terminal prints and the text the window shows are the same bytes from the
//! same call.
//!
//! This module deliberately knows nothing about Tauri: [`Sink`] is the seam, so
//! the blocking-read behaviour below is testable without a window.

use std::io;
use std::sync::{mpsc, Arc, Mutex};

use hola_system::Console;

/// Where console text goes.
///
/// The window implements it by emitting events; tests implement it by recording.
pub trait Sink: Send + Sync {
    /// Text the program wrote, exactly as given (no newline is added).
    fn output(&self, text: &str);

    /// The program is about to block on `read_line`.
    ///
    /// Emitted *before* blocking so the window can enable its input row; without
    /// it the user sees a prompt and an input field that looks disabled (or an
    /// enabled field that swallows what they type).
    fn wanting_input(&self);
}

/// A [`Console`] backed by a channel from the window.
pub struct EventConsole {
    sink: Arc<dyn Sink>,
    lines: Mutex<mpsc::Receiver<String>>,
}

impl EventConsole {
    pub fn new(sink: Arc<dyn Sink>, lines: mpsc::Receiver<String>) -> Self {
        Self {
            sink,
            lines: Mutex::new(lines),
        }
    }
}

impl Console for EventConsole {
    fn write(&mut self, text: &str) -> io::Result<()> {
        self.sink.output(text);
        Ok(())
    }

    fn read_line(&mut self) -> io::Result<Option<String>> {
        // The VM runs console reads on a blocking worker
        // (`docs/hola/vm-async.md`), so blocking here is the intended semantic.
        // A dropped sender (window gone) is EOF, not an error: the program sees
        // the same thing as a terminal whose input was closed.
        self.sink.wanting_input();
        let lines = self
            .lines
            .lock()
            .map_err(|_| io::Error::other("the console input channel was poisoned"))?;
        Ok(lines.recv().ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[derive(Default)]
    struct Recorder {
        text: Mutex<String>,
        wanting: AtomicBool,
    }

    impl Sink for Recorder {
        fn output(&self, text: &str) {
            self.text.lock().unwrap().push_str(text);
        }

        fn wanting_input(&self) {
            self.wanting.store(true, Ordering::SeqCst);
        }
    }

    fn console() -> (EventConsole, Arc<Recorder>, mpsc::Sender<String>) {
        let recorder = Arc::new(Recorder::default());
        let (tx, rx) = mpsc::channel();
        (EventConsole::new(recorder.clone(), rx), recorder, tx)
    }

    #[test]
    fn writes_reach_the_sink_verbatim() {
        let (mut console, recorder, _lines) = console();
        Console::write(&mut console, "hello ").unwrap();
        Console::write(&mut console, "world\n").unwrap();

        assert_eq!(recorder.text.lock().unwrap().as_str(), "hello world\n");
        assert!(!recorder.wanting.load(Ordering::SeqCst));
    }

    #[test]
    fn a_queued_line_is_read_and_announced_first() {
        let (mut console, recorder, lines) = console();
        lines.send("42".to_owned()).unwrap();

        assert_eq!(Console::read_line(&mut console).unwrap(), Some("42".into()));
        // The window learned it was allowed to type before the read returned.
        assert!(recorder.wanting.load(Ordering::SeqCst));
    }

    #[test]
    fn a_dropped_window_is_eof() {
        let (mut console, _recorder, lines) = console();
        drop(lines);

        assert_eq!(Console::read_line(&mut console).unwrap(), None);
    }

    #[test]
    fn reads_and_writes_interleave_in_program_order() {
        let (mut console, recorder, lines) = console();
        Console::write(&mut console, "name? ").unwrap();
        lines.send("ada".to_owned()).unwrap();
        assert_eq!(
            Console::read_line(&mut console).unwrap(),
            Some("ada".to_owned())
        );
        Console::write(&mut console, "hi ada\n").unwrap();

        assert_eq!(recorder.text.lock().unwrap().as_str(), "name? hi ada\n");
    }
}
