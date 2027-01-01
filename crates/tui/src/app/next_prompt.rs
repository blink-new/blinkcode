//! The next prompt in gray: a guess in the empty field that Tab or → takes. Enter never sends it, and whoever writes
//! something else loses nothing but the guess.

use blinkcode_protocol::{Command, TurnOutcome};

use super::{App, Effect};
use crate::{
    input::{Code, Key},
    text,
};

/// So many that nobody took, one after the other, and they become rare.
const UNWANTED: u32 = 10;
/// How many turns there are to one guess then.
const RARE: usize = 5;

#[derive(Debug, Default)]
pub(super) struct NextPrompt {
    /// One was asked for and hasn't come.
    is_coming: bool,
    /// It stands in the field, unless something else does.
    text: Option<String>,
    /// How many in a row were not taken, also in other windows before this one.
    unwanted: u32,
}

impl App {
    /// So many were not taken before this program began.
    pub fn set_unwanted(&mut self, count: u32) {
        self.next_prompt.unwanted = count;
    }

    /// A turn has ended. Only an answer to the person leads on to something, and only who has an empty field and
    /// nothing else before them can use it.
    pub(super) fn ask_for_next(&mut self, outcome: TurnOutcome) {
        let is_wanted = self.next_prompt.unwanted < UNWANTED || self.meter.prompts.is_multiple_of(RARE);
        let has_room = self.can_offer() && !self.has_page() && self.questions.is_empty();
        // The next one may have gone out just now, and its turn hasn't begun.
        let waits = self.count_in_line() > 0 || !self.line.sent.is_empty();
        let is_over = outcome == TurnOutcome::Done && self.turn.is_none() && !waits;
        if self.look.suggests && is_wanted && has_room && is_over {
            self.next_prompt.is_coming = true;
            self.commands.push(Command::SuggestNext);
        }
    }

    pub(super) fn heard_next(&mut self, guess: &str) {
        let may = std::mem::take(&mut self.next_prompt.is_coming) && self.can_offer();
        self.next_prompt.text = may.then(|| text::exact(guess).into_owned());
    }

    /// The field is that of the main conversation, and empty, and nobody works.
    fn can_offer(&self) -> bool {
        let is_covered = self.menu.is_some() || self.panel.is_some() || self.shown_agent.is_some();
        self.draft.is_empty() && !self.draft.is_own() && self.turn.is_none() && !is_covered
    }

    pub(super) fn next_prompt(&self) -> Option<&str> {
        self.next_prompt.text.as_deref().filter(|_| self.can_offer())
    }

    /// Puts what stands there in gray into the field. True when the key was for that.
    pub(super) fn take_next(&mut self, key: Key) -> bool {
        let is_for_it = matches!(key.code, Code::Tab | Code::Right)
            && !(key.shift || key.alt || key.ctrl || key.burst || key.repeat);
        if !is_for_it || !self.can_offer() {
            return false;
        }
        let guess = self.next_prompt.text.take();
        if guess.is_some() {
            self.count_next(0);
        }
        let begins = self.transcript.has_not_begun();
        let Some(words) = guess.or_else(|| self.idea.clone().filter(|_| begins)) else { return false };
        self.draft.type_text(&words);
        true
    }

    /// After whatever has happened: a guess that the person has written over, or that came too late, is gone.
    pub(super) fn look_at_next(&mut self) {
        if self.draft.is_empty() && self.turn.is_none() {
            return;
        }
        if std::mem::take(&mut self.next_prompt.is_coming) {
            self.commands.push(Command::DropSuggestion);
        }
        // A turn that begins by itself says nothing about whether they wanted it.
        if self.next_prompt.text.take().is_some() && !self.draft.is_empty() {
            self.count_next(self.next_prompt.unwanted.saturating_add(1));
        }
    }

    fn count_next(&mut self, unwanted: u32) {
        if self.next_prompt.unwanted != unwanted {
            self.next_prompt.unwanted = unwanted;
            self.effects.push(Effect::CountUnwanted(unwanted));
        }
    }
}
