//! `/config`: the settings people change most, each with its value now, on one page.

use blinkcode_protocol::Command;

use crate::app::Look;

/// The page while it is open.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Settings {
    /// Once they were read.
    pub kept: Option<Kept>,
}

/// What stands in the files.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Kept {
    pub switches: Vec<Switch>,
    /// Where all others are written: `~/.config/blinkcode/settings.json`.
    pub file: String,
}

/// A setting with few values. Enter goes to the next one.
#[derive(Debug, Clone, PartialEq)]
pub struct Switch {
    /// As people call it, and as the file does.
    pub name: &'static str,
    pub key: &'static str,
    /// In words.
    pub value: String,
    pub next: &'static str,
}

/// What became of a change.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Configured {
    pub said: String,
    /// The screen looks like this from now on.
    pub look: Option<Look>,
    /// The session has to know it too.
    pub engine: Option<Command>,
}
