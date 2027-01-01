//! What takes a second press of the same key. The words that say so stand exactly as long as they are true: there is one
//! time for both, and any other key ends both.

use super::App;

/// What the second press does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Again {
    /// Ctrl+C or Ctrl+D leaves the program.
    Leave,
    /// Esc empties the prompt, or goes back to an earlier one.
    Escape,
    /// Esc throws the answers to a question away.
    Discard,
    StopAgent(String),
    StopAllAgents,
    /// Ctrl+X Ctrl+E opens the editor, as in a shell.
    Editor,
    /// `x` takes a rule away that protects something.
    RemoveRule(crate::rules_page::RuleRow),
    /// `c` on the page of the context summarizes the conversation.
    Summarize,
}

/// How long the first press counts, when nothing else is pressed.
#[derive(Debug)]
pub(super) struct Once {
    what: Again,
    until: u64,
    /// It was said, and that goes with it.
    has_words: bool,
}

impl App {
    /// A key was pressed, whichever: what the one before it asked for is settled by it.
    pub(super) fn take_again(&mut self) {
        let once = self.pressed_once.take();
        self.said.take_if(|_| once.as_ref().is_some_and(|once| once.has_words));
        self.second = once.filter(|once| self.now < once.until).map(|once| once.what);
    }

    /// This key is the second one for it.
    pub(super) fn is_second(&mut self, what: &Again) -> bool {
        self.second.take_if(|second| second == what).is_some()
    }

    /// The first press for it still counts.
    pub(super) fn waits_for_second(&self, what: &Again) -> bool {
        self.pressed_once.as_ref().is_some_and(|once| once.what == *what && self.now < once.until)
    }

    /// The next press does it, for as long as these words stand there. Without words it is for something that needs
    /// none.
    pub(super) fn ask_again(&mut self, what: Again, words: &str) {
        let until = self.now + super::time_to_read(words);
        if !words.is_empty() {
            self.said = Some((words.to_owned(), until));
            self.said_for = self.wish();
        }
        self.pressed_once = Some(Once { what, until, has_words: !words.is_empty() });
    }
}
