//! Tools for testing Blink Code the way a person uses it.
//!
//! [`FakeModel`] is a real HTTP server that answers with scripted streams and records what
//! it was asked. [`Terminal`] runs the real binary in a real pseudo-terminal and reads the
//! screen a person would see.

mod destructive;
mod fake_model;
pub mod look;
mod pdf;
mod terminal;

pub use destructive::DESTRUCTIVE;
pub use fake_model::{FakeModel, RecordedRequest, Reply};
pub use pdf::pdf;
pub use terminal::{Answers, Key, Terminal, TerminalOptions};
