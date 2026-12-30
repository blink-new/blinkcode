//! The screen of Blink Code.
//!
//! [`App`] is all of its state: give it [`Event`](blinkcode_protocol::Event)s, draw it on a
//! [`Screen`], and turn that into bytes with a [`Theme`]. Nothing in it blocks or reads a
//! clock, so every screen can be tested as text.

mod app;
mod choices;
mod code;
mod diff;
mod format;
mod input;
mod markdown;
mod meter;
pub mod picture;
mod question;
mod receipt;
mod screen;
mod style;
mod takeover;
mod text;
mod theme;
mod transcript;
mod undo;

pub use app::{App, Options};
pub use input::{Code, Input, Key};
pub use screen::{Abilities, Screen};
pub use theme::{Depth, Ground, Rgb, Theme};
