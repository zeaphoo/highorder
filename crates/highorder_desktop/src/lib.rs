//! The desktop shell's decisions, without Tauri.
//!
//! `docs/desktop.md` §4/§9: everything that can be decided (which window an
//! invocation opens, what a session's status is, how console text and input
//! cross the boundary) lives here, so it is covered by `cargo test -p
//! highorder_desktop --lib` instead of by clicking. `main.rs` is the window and
//! the event plumbing on top.

pub mod assets;
pub mod console;
pub mod launch;
pub mod launcher;
pub mod recents;
pub mod session;
