//! The screen of Blink Code.
//!
//! [`App`] is all of its state: give it [`Event`](blinkcode_protocol::Event)s, draw it on a
//! [`Screen`], and turn that into bytes with a [`Theme`]. Nothing in it blocks or reads a
//! clock, so every screen can be tested as text. [`run`] connects it to the real terminal:
//! put events into an [`Inbox`], and get the person's commands back.

mod agents;
mod ansi;
mod app;
mod areas;
mod ask;
mod attach;
mod changes;
mod choices;
mod code;
mod commands;
mod composer;
mod connect;
mod diff;
mod field;
mod format;
mod fuzzy;
mod history;
mod input;
mod markdown;
mod menu;
mod meter;
mod payer;
mod pick;
pub mod picture;
mod plain;
mod plan;
mod question;
mod receipt;
mod screen;
mod search;
mod shortcuts;
mod style;
mod takeover;
mod terminal;
mod text;
mod theme;
mod transcript;
mod trust;
mod undo;
mod whole;

pub use app::{App, Effect, Look, Options};
pub use changes::Since;
pub use commands::{Choice, CustomCommand};
pub use connect::{Page, Step};
pub use history::{count as count_prompts, forget as forget_prompts};
pub use input::{Code, Input, Key, Mouse, MouseKind};
pub use payer::{Help, SignedIn};
pub use pick::Entry;
pub use plain::run_plain;
pub use screen::{Abilities, Screen};
pub use terminal::{Ended, Host, Inbox, Setup, end_by, run};
pub use theme::{Depth, Ground, Rgb, Theme};
pub use trust::{Held, HeldBack, HeldFile, Trusted};
