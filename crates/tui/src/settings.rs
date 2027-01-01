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

/// A setting that the files know better than the screen.
#[derive(Debug, Clone, PartialEq)]
pub struct Switch {
    /// As people call it, and as the file does.
    pub name: &'static str,
    pub key: &'static str,
    /// In words.
    pub value: String,
    pub change: Change,
}

/// What Enter does to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// It has few values, and this is the next one.
    To(&'static str),
    /// This is typed, and the rest is for the person.
    Type(&'static str),
}

/// What became of a change.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Configured {
    pub said: String,
    /// Or a page about one setting: its name, and rows of names and values.
    pub page: Option<(String, Vec<(String, String)>)>,
    /// The screen looks like this from now on.
    pub look: Option<Look>,
    /// The session has to know it too.
    pub engine: Option<Command>,
}
