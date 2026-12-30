//! Who pays for the work, when that has to be decided inside a session: a sign-in that ended, a
//! balance that is used up, or a sign-in to a workspace of somebody else.

use crate::{
    choices::{self, Choice},
    style::{SOFT, TEXT},
    text::{self, Line, wrap},
};

/// What helps after a turn that nobody pays for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Help {
    SignIn,
    /// This person can add money on the page, and then the turn goes on.
    AddMoney {
        page: String,
    },
    /// Somebody has to do something first that isn't seen from here, such as choosing a plan.
    Read {
        words: String,
        page: Option<String>,
    },
}

/// Who pays after a new sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignedIn {
    /// The workspace that paid before.
    Same,
    /// This other one, once the person says yes. Nothing has changed yet.
    Other(String),
}

/// What the panel asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Question {
    Help(Help),
    Other(String),
}

/// What a choice means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    SignIn,
    OpenAndWait,
    Open,
    Accept,
    Leave,
}

impl Question {
    /// The rows in their order. The marked one never costs anybody else's money.
    pub fn answers(&self) -> &'static [Answer] {
        match self {
            Self::Help(Help::SignIn) => &[Answer::SignIn, Answer::Leave],
            Self::Help(Help::AddMoney { .. }) => &[Answer::OpenAndWait, Answer::Leave],
            Self::Help(Help::Read { page: Some(_), .. }) => &[Answer::Open, Answer::Leave],
            Self::Help(Help::Read { page: None, .. }) => &[Answer::Leave],
            Self::Other(_) => &[Answer::Leave, Answer::Accept],
        }
    }

    /// The row that Esc takes.
    pub fn leaves(&self) -> usize {
        self.answers().iter().position(|answer| *answer == Answer::Leave).unwrap_or_default()
    }

    pub fn page(&self) -> Option<&str> {
        match self {
            Self::Help(Help::AddMoney { page }) => Some(page),
            Self::Help(Help::Read { page, .. }) => page.as_deref(),
            _ => None,
        }
    }

    fn words(&self) -> String {
        match self {
            Self::Help(Help::SignIn) => {
                "Your sign-in has ended. Everything here stays as it is, and this turn can go on.".into()
            }
            Self::Help(Help::AddMoney { .. }) => {
                "Your AI balance is used up. This turn can go on when there is money again.".into()
            }
            Self::Help(Help::Read { words, .. }) => text::prose(words).into_owned(),
            Self::Other(name) => format!(
                "This sign-in is not the one from before. From now on “{}” would pay for this session.",
                text::exact(name)
            ),
        }
    }

    /// The rows, and which of them carries the mark. The address is always there as text: over
    /// SSH nothing can open it.
    pub fn rows(&self, selected: usize, armed: bool, width: usize) -> (Vec<Line>, usize) {
        let none = Line::default();
        let mut out = Vec::new();
        let words = self.words();
        wrap(&Line::new(&words, TEXT), width, &none, &none, &mut out);
        if let Some(page) = self.page().filter(|page| !words.contains(page)) {
            wrap(&Line::new(&text::exact(page), TEXT.underline()), width, &none, &none, &mut out);
        }
        out.push(none);
        let mark = out.len() + selected;
        let choice = |(at, answer): (usize, &Answer)| {
            let label = match answer {
                Answer::SignIn => "Sign in again, and go on",
                Answer::OpenAndWait => "Open the page, and go on by itself when the money is there",
                Answer::Open => "Open the page",
                Answer::Accept => "Go on, and let this workspace pay",
                Answer::Leave if matches!(self, Self::Other(_)) => "Leave it as it was",
                Answer::Leave => "Leave it",
            };
            Choice::new(label, if at == self.leaves() { "esc" } else { "" })
        };
        let choices: Vec<Choice> = self.answers().iter().enumerate().map(choice).collect();
        out.extend(choices::rows(&choices, selected, armed, width));
        (out, mark)
    }
}

/// `Waiting for the money, 9 min left`
pub fn waiting(left_ms: u64) -> Line {
    let mut line = Line::new("Waiting for the money", TEXT);
    line.push(&format!("  {} min left", left_ms.div_ceil(60_000)), SOFT);
    line
}
