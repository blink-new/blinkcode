//! Tools for testing Blink Code the way a person uses it.
//!
//! [`FakeModel`] is a real HTTP server that answers with scripted streams and records what
//! it was asked. [`Terminal`] runs the real binary in a real pseudo-terminal and reads the
//! screen a person would see.

mod destructive;
mod fake_model;
pub mod look;
#[cfg(target_os = "linux")]
mod opened;
mod pdf;
mod terminal;

pub use destructive::DESTRUCTIVE;
pub use fake_model::{FakeModel, RecordedRequest, Reply};
#[cfg(target_os = "linux")]
pub use opened::Opened;
pub use pdf::pdf;
pub use terminal::{Answers, Key, Terminal, TerminalOptions};

/// How long a test waits before it calls something a hang. CI's machines stand still for many seconds now
/// and then, and waiting costs time only when something is broken. How fast something is, the speed tests say.
pub const HANGS: std::time::Duration = std::time::Duration::from_secs(60);
