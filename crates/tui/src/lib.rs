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
mod diff;
mod drafts;
#[allow(dead_code, reason = "the views for providers and secrets are its first users")]
mod field;
mod foreign_keys;
pub mod format;
mod fuzzy;
mod history;
mod input;
mod markdown;
mod menu;
mod meter;
mod own;
mod own_theme;
mod pages;
mod payer;
#[allow(dead_code, reason = "the view for providers is its first user")]
mod pick;
pub mod picture;
mod plain;
mod plan;
mod question;
mod quiet;
mod receipt;
mod screen;
mod search;
mod servers;
mod shortcuts;
mod small;
mod style;
mod takeover;
mod terminal;
mod text;
mod theme;
mod transcript;
mod trust;
mod undo;
mod whole;
mod words;

pub use app::{App, Effect, Look, Options, PullRequest, Sight};
pub use changes::Since;
pub use commands::{Choice, CustomCommand, SessionReply, SessionWish};
pub use format::{count, dollars, elapsed};
pub use history::{Earlier, count as count_prompts, forget as forget_prompts};
pub use input::{Code, Input, Key, Mouse, MouseKind};
pub use own_theme::ThemeFile;
pub use payer::{Answer, Help, SignedIn};
pub use plain::run_plain;
pub use screen::{Abilities, Screen};
pub use servers::{Server, ServerOrder, ServerState, ServerTool};
pub use terminal::{Ended, Host, Inbox, Setup, end_by, run};
pub use theme::{Depth, Ground, Rgb, Theme};
pub use transcript::View;
pub use trust::{Held, HeldBack, HeldFile, Trusted};
pub use words::Words;
