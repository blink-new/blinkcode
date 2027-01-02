//! The screen of Blink Code.
//!
//! [`App`] is all of its state: give it [`Event`](blinkcode_protocol::Event)s, draw it on a
//! [`Screen`], and turn that into bytes with a [`Theme`]. Nothing in it reads a clock or waits
//! for anybody, so every screen can be tested as text. The one file it asks is that of an earlier
//! session, when somebody looks at long words that are still there ([`Unread`]). [`run`] connects it to
//! the real terminal: put events into an [`Inbox`], and get the person's commands back.

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]

mod agents;
mod all_output;
mod ansi;
mod app;
mod areas;
mod ask;
mod attach;
mod away;
mod background;
mod changes;
mod choices;
mod code;
mod commands;
mod composer;
mod connect;
mod diff;
mod drafts;
mod emoji;
#[allow(dead_code, reason = "the view for providers uses the rest of it")]
mod field;
mod find;
mod foreign_keys;
pub mod format;
mod fuzzy;
mod goals;
mod history;
mod hooks;
mod input;
mod look;
mod markdown;
mod menu;
mod meter;
mod names;
mod own;
mod own_folder;
mod own_theme;
mod page;
mod pages;
mod payer;
#[allow(dead_code, reason = "the view for providers is its first user")]
mod pick;
pub mod picture;
mod plain;
mod plan;
mod printed;
mod question;
mod quiet;
mod receipt;
mod rules_page;
mod screen;
mod search;
mod server_page;
mod servers;
pub mod settings;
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
mod unread;
pub mod usage;
mod whole;
mod words;
mod work_list;

pub use all_output::{AllOutput, End};
pub use app::{App, Attention, Effect, Look, Options, PullRequest, Sandbox, Sight};
pub use changes::{Changed, Others, Since, read as read_diff};
pub use commands::{Choice, CustomCommand, INIT, Model, Price, REVIEW, SessionReply, SessionWish};
pub use connect::{Connect, KeyHere, Page, Picked, Way};
pub use format::{count, dollars, elapsed};
pub use history::{Earlier, Past, count as count_prompts, forget as forget_prompts};
pub use hooks::HookRow;
pub use input::{Code, Input, Key, Mouse, MouseKind};
pub use look::foot::mode_name;
pub use names::is_usual as is_usual_file;
pub use own_theme::ThemeFile;
pub use payer::{Answer, Help, SignedIn};
pub use plain::run_plain;
pub use rules_page::{RuleDoes, RuleOrder, RulePlace, RuleRow, RuleTrouble};
pub use screen::{Abilities, Screen};
pub use servers::{
    MoreServers, OtherServer, Server, ServerOrder, ServerState, ServerTool, counted as servers_counted,
};
pub use terminal::{
    AGAIN, Door, Ended, Entrance, Host, Inbox, LookedAt, Looks, Sessions, Setup, end_by, end_now, run, window,
};
pub use text::{exact, prose};
pub use theme::{Depth, Ground, Rgb, Theme};
pub use transcript::View;
pub use trust::{Held, HeldBack, HeldFile, Trusted};
pub use unread::Unread;
pub use words::Words;
