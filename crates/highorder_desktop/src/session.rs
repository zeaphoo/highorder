//! One session's status, without Tauri or tokio.
//!
//! `docs/desktop.md` §4: one launch = one session = one window. The window title
//! shows what the session is doing, and Stop must be idempotent because closing
//! a window and pressing Stop can race. Both are pure logic, so they live here
//! with tests instead of inside an event handler that only a human can exercise.

/// Where a session is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Bound, compiled or queued, but not producing output yet.
    Starting,
    /// Serving or executing.
    Running,
    /// Finished on its own, with the exit code the CLI would return.
    Exited { code: i32 },
    /// Refused before it could run (compile error, bad usage, port taken).
    Failed,
}

impl Status {
    /// A short label for the window title and the console footer.
    pub fn label(self) -> String {
        match self {
            Self::Starting => "starting".to_owned(),
            Self::Running => "running".to_owned(),
            Self::Exited { code: 0 } => "done".to_owned(),
            Self::Exited { code } => format!("exit {code}"),
            Self::Failed => "failed".to_owned(),
        }
    }

    /// Whether nothing more will happen.
    #[inline]
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Exited { .. } | Self::Failed)
    }
}

/// The status of one window's work.
#[derive(Debug)]
pub struct Session {
    label: String,
    input: String,
    status: Status,
    detail: Option<String>,
    stop_requested: bool,
}

impl Session {
    pub fn new(label: impl Into<String>, input: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            input: input.into(),
            status: Status::Starting,
            detail: None,
            stop_requested: false,
        }
    }

    #[inline]
    pub fn label(&self) -> &str {
        &self.label
    }

    #[inline]
    pub fn status(&self) -> Status {
        self.status
    }

    /// The compiler/runtime message shown under the status, when there is one.
    #[inline]
    pub fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }

    /// Mark the work as started. `false` when it was already past that point,
    /// which is what makes a late event harmless.
    pub fn mark_running(&mut self) -> bool {
        if self.status != Status::Starting {
            return false;
        }
        self.status = Status::Running;
        true
    }

    /// Ask for the work to stop. `true` only the first time, so a window close
    /// followed by a Stop button (or the reverse) sends one signal.
    pub fn request_stop(&mut self) -> bool {
        if self.stop_requested {
            return false;
        }
        self.stop_requested = true;
        true
    }

    /// Record the natural end. A terminal status is never overwritten: the first
    /// outcome is the one the user is told about.
    pub fn mark_exited(&mut self, code: i32) -> bool {
        if self.status.is_terminal() {
            return false;
        }
        self.status = Status::Exited { code };
        true
    }

    /// Record a refusal, with the message the terminal would have printed.
    pub fn mark_failed(&mut self, detail: impl Into<String>) -> bool {
        if self.status.is_terminal() {
            return false;
        }
        self.status = Status::Failed;
        self.detail = Some(detail.into());
        true
    }

    /// `HighOrder — app.hola — running`, the window title.
    pub fn title(&self) -> String {
        format!("HighOrder — {} — {}", self.input, self.status.label())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_starts_pending_and_becomes_running_once() {
        let mut session = Session::new("session-1", "app.hola");
        assert_eq!(session.status(), Status::Starting);
        assert_eq!(session.title(), "HighOrder — app.hola — starting");

        assert!(session.mark_running());
        assert!(!session.mark_running());
        assert_eq!(session.status(), Status::Running);
        assert_eq!(session.title(), "HighOrder — app.hola — running");
    }

    #[test]
    fn stopping_is_idempotent() {
        let mut session = Session::new("session-1", "app.hola");
        assert!(session.request_stop());
        assert!(!session.request_stop());
        assert!(!session.request_stop());
    }

    #[test]
    fn the_first_outcome_wins() {
        let mut session = Session::new("session-1", "app.hola");
        session.mark_running();

        assert!(session.mark_exited(3));
        assert!(!session.mark_exited(0));
        assert!(!session.mark_failed("late"));
        assert_eq!(session.status(), Status::Exited { code: 3 });
        assert_eq!(session.detail(), None);
    }

    #[test]
    fn a_failure_keeps_its_message() {
        let mut session = Session::new("session-1", "broken.hola");
        assert!(session.mark_failed("broken.hola:3:1: expected `}`"));

        assert_eq!(session.status(), Status::Failed);
        assert_eq!(session.status().label(), "failed");
        assert!(session.detail().unwrap().contains("expected `}`"));

        // A late "started" event cannot resurrect a failed session.
        assert!(!session.mark_running());
        assert_eq!(session.status(), Status::Failed);
    }

    #[test]
    fn a_late_start_does_not_erase_an_exit() {
        let mut session = Session::new("session-1", "hello.hola");
        assert!(session.mark_exited(0));
        assert!(!session.mark_running());
        assert_eq!(session.status(), Status::Exited { code: 0 });
        assert_eq!(session.status().label(), "done");
    }

    #[test]
    fn terminal_statuses_say_so() {
        assert!(!Status::Starting.is_terminal());
        assert!(!Status::Running.is_terminal());
        assert!(Status::Exited { code: 0 }.is_terminal());
        assert!(Status::Failed.is_terminal());
        assert_eq!(Status::Exited { code: 2 }.label(), "exit 2");
    }
}
