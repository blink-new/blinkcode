//! Who answers and who pays, when that has to be decided inside a session: a sign-in that ended, a
//! balance that is used up, a service that is gone, or a sign-in to a workspace of somebody else.

use crate::{
    choices::{self, Choice},
    style::{SOFT, TEXT},
    text::{self, Line, wrap},
};

/// What is wrong, and every way on from here. The way out is always there and needs no mention, unless it has a name
/// of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Help {
    pub words: String,
    pub page: Option<String>,
    /// The first one is what Enter does.
    pub ways: Vec<Answer>,
}

/// Who pays after a new sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignedIn {
    /// The session goes on, and this one pays: `Acme`, or the saved sign-in when nobody can name the workspace.
    Done(String),
    /// This other one, once the person says yes. Nothing has changed yet.
    Other(String),
    /// The session has to begin again with it: it ran on something else, or could not start.
    Anew,
}

/// What the panel asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Question {
    Help(Help),
    Other(String),
}

/// A way to a model that Blink has nothing to do with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OtherWay {
    /// A key of another provider.
    OwnKey,
    /// A model on this computer.
    Local,
    /// A server of the person's own, by its address, or by what it is asked for.
    Server(Option<String>),
}

/// What came of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OtherModel {
    /// The session has to begin again with it.
    Chosen,
    /// Something else was changed, in these words.
    Said(String),
    Nothing,
}

/// What a choice means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    SignIn,
    OpenAndWait,
    Open,
    /// A key of another provider.
    OwnKey,
    /// A model on this computer.
    Local,
    /// A server of the person's own.
    Server,
    TryAgain,
    Accept,
    /// Nothing helps now, and that is fine: one can read, write and run commands without a model.
    Offline,
    Leave,
}

impl Question {
    /// The rows in their order. The marked one never costs anybody else's money.
    pub fn answers(&self) -> Vec<Answer> {
        match self {
            Self::Help(help) if help.ways.contains(&Answer::Offline) => help.ways.clone(),
            Self::Help(help) => help.ways.iter().copied().chain([Answer::Leave]).collect(),
            Self::Other(_) => vec![Answer::Leave, Answer::Accept],
        }
    }

    /// The row that Esc takes.
    pub fn leaves(&self) -> usize {
        self.answers()
            .iter()
            .position(|answer| matches!(answer, Answer::Leave | Answer::Offline))
            .unwrap_or_default()
    }

    pub fn page(&self) -> Option<&str> {
        match self {
            Self::Help(help) => help.page.as_deref(),
            Self::Other(_) => None,
        }
    }

    fn words(&self) -> Line {
        match self {
            Self::Help(help) => Line::with_code(&text::prose(&help.words), TEXT),
            Self::Other(name) => Line::new(
                &format!(
                    "This sign-in is not the one from before. From now on “{}” would pay for this session.",
                    text::exact(name)
                ),
                TEXT,
            ),
        }
    }

    /// The rows, and which of them carries the mark. The address is always there as text: over
    /// SSH nothing can open it.
    pub fn rows(&self, selected: usize, armed: bool, width: usize) -> (Vec<Line>, usize) {
        let none = Line::default();
        let mut out = Vec::new();
        let words = self.words();
        wrap(&words, width, &none, &none, &mut out);
        if let Some(page) = self.page().filter(|page| !words.text.contains(page)) {
            wrap(&Line::new(&text::exact(page), TEXT.underline()), width, &none, &none, &mut out);
        }
        out.push(none);
        let mark = out.len() + selected;
        let leaves = self.leaves();
        let choice = |(at, answer): (usize, &Answer)| {
            let label = match answer {
                Answer::SignIn => "Sign in with Blink to continue",
                Answer::OpenAndWait => "Open the page and resume automatically when you're done",
                Answer::OwnKey => "Use my own API key: OpenAI, Anthropic, OpenRouter and others",
                Answer::Local => "Run a model on this computer: Ollama or LM Studio",
                Answer::Server => "Use my own server: vLLM, LiteLLM, llama.cpp and others",
                Answer::TryAgain => "Try again",
                Answer::Open => "Open the page",
                Answer::Accept => "Continue and let this workspace pay",
                Answer::Leave if matches!(self, Self::Other(_)) => "Keep current settings",
                Answer::Offline => "Continue without internet",
                Answer::Leave => "Cancel",
            };
            Choice::new(label, if at == leaves { "esc" } else { "" })
        };
        let choices: Vec<Choice> = self.answers().iter().enumerate().map(choice).collect();
        out.extend(choices::rows(&choices, selected, armed, width));
        (out, mark)
    }
}

/// `Waiting for the page, 9 min left`
pub fn waiting(left_ms: u64) -> Line {
    let mut line = Line::new("Waiting for you to finish in the browser", TEXT);
    line.push(&format!("  {} min left", left_ms.div_ceil(60_000)), SOFT);
    line
}
