//! What a click means. Whoever draws something that can be chosen says so in the same place, so what
//! is drawn and what can be clicked can't drift apart.

use std::ops::Range;

use crate::input::Key;

/// Something on the screen that a click does something to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hit {
    /// Answer number `n` of the question or the panel that is open.
    Choice(usize),
    /// Question number `n` of a form. The one behind the last is the page with all answers.
    Tab(usize),
    /// Row number `n` of the list over the prompt.
    Item(usize),
    /// Number `n` of what waits over the prompt.
    InLine(usize),
    /// When that one is read: at the next step, or after this turn.
    When(usize),
    /// The agent with this id.
    Agent(String),
    /// All agents.
    Agents,
    /// Open this address.
    Address(String),
    /// Down to the newest of the conversation.
    Newest,
    /// All of the call that is this item of the conversation.
    Call(usize),
    /// Take back the last turn, after a look at what that would do.
    Undo,
    /// Run this command.
    Run(&'static str),
    /// What this key does. Every hint that names a key can be clicked instead.
    Key(Key),
    /// The list of what may follow this command.
    List(&'static str),
}

/// Cells of one row, counted from the corner of whatever it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Area {
    pub row: usize,
    pub cols: Range<usize>,
    pub hit: Hit,
}

impl Area {
    pub fn new(row: usize, cols: Range<usize>, hit: Hit) -> Self {
        Self { row, cols, hit }
    }

    /// The same, for a part that stands at this place of the screen.
    pub fn moved(self, col: usize, row: usize) -> Self {
        let cols = self.cols.start + col..self.cols.end + col;
        Self { row: self.row + row, cols, ..self }
    }

    pub fn covers(&self, col: usize, row: usize) -> bool {
        self.row == row && self.cols.contains(&col)
    }
}
