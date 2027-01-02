//! To whom the words in the prompt belong. Each conversation has a prompt of its own, with all that waits behind
//! it, so nothing that was written to one agent ever reaches another.

use std::mem::{replace, take};

use blinkcode_protocol::{Message, Role};

use super::*;
use crate::menu::Kind;

/// What went out and wasn't read yet. The model reads it when it is done with the step it is at.
#[derive(Debug)]
pub struct Sent {
    pub parts: Vec<Part>,
    /// It went out while the agent worked, so it can take a while.
    pub waits: bool,
}

/// The prompt of a conversation that isn't on the screen. That of the other one stands in [`App`].
#[derive(Debug, Default)]
pub struct Prompt {
    draft: Composer,
    sent: Vec<Sent>,
    queue: Vec<Composer>,
    covered: Option<Composer>,
    unsent: Option<Composer>,
    browsing: Option<usize>,
    is_command: bool,
    keeps_choice: bool,
    confirmed_message: Option<String>,
    answered: Option<String>,
    given_back: Option<Words>,
    is_marked: bool,
    again: Option<Words>,
}

pub(super) const SEND_AGAIN: &str = "Press Enter to send your message again.";

impl App {
    /// Nobody answered what was asked. It stands in the line again, if that is empty.
    pub(super) fn ask_once_more(&mut self) -> bool {
        let asked = self.transcript_of(None).last_prompt();
        self.in_main_prompt(|app| {
            let is_free = app.draft.is_empty() && !app.draft.is_own() && app.sent.is_empty();
            let Some(asked) = asked.filter(|_| is_free && app.covered.is_none() && app.unsent.is_none())
            else {
                return false;
            };
            app.draft.set(&asked);
            app.given_back = Some(app.draft.words());
            app.again = app.given_back.clone();
            true
        })
    }

    /// The turn ended because there is no network. Where somebody has written something else since, that goes on with
    /// what was asked as well.
    pub(super) fn offer_again(&mut self) {
        let how =
            if self.ask_once_more() { SEND_AGAIN } else { "Your next message takes the last one along." };
        self.transcript_of(None).note(&format!("This computer is offline. {how}"), WARN);
    }

    /// The words that a step back brought are still as they came.
    pub(super) fn has_marked_words(&self) -> bool {
        self.is_marked && self.given_back.as_ref().is_some_and(|words| *words == self.draft.words())
    }

    /// A paste was opened to read it, and nothing has changed since.
    pub(super) fn has_opened_paste(&self) -> bool {
        self.opened_paste.as_ref().is_some_and(|words| *words == self.draft.words())
    }

    /// Something is typed or pasted. It takes the place of marked words, and Up brings those back.
    pub(super) fn replace_marked_words(&mut self) {
        if self.has_marked_words() {
            self.remember();
            self.draft.clear();
        }
        self.is_marked = false;
    }

    /// It is in the conversation already, so nothing new is sent when nobody has changed it.
    pub(super) fn sends_again(&mut self) -> bool {
        let is_same = self.again.take().is_some_and(|words| words == self.draft.words());
        if is_same && self.turn.is_none() && self.shown_agent.is_none() {
            self.given_back = None;
            self.draft.clear();
            self.commands.push(Command::Prompt { parts: Vec::new() });
            return true;
        }
        false
    }

    /// Put another prompt on the screen. Gives the one that was there.
    pub(super) fn change_prompt(&mut self, next: Prompt) -> Prompt {
        Prompt {
            draft: replace(&mut self.draft, next.draft),
            sent: replace(&mut self.sent, next.sent),
            queue: replace(&mut self.queue, next.queue),
            covered: replace(&mut self.covered, next.covered),
            unsent: replace(&mut self.unsent, next.unsent),
            browsing: replace(&mut self.browsing, next.browsing),
            is_command: replace(&mut self.is_command, next.is_command),
            keeps_choice: replace(&mut self.keeps_choice, next.keeps_choice),
            confirmed_message: replace(&mut self.confirmed_message, next.confirmed_message),
            answered: replace(&mut self.answered, next.answered),
            given_back: replace(&mut self.given_back, next.given_back),
            is_marked: replace(&mut self.is_marked, next.is_marked),
            again: replace(&mut self.again, next.again),
        }
    }

    /// Do this with the prompt of the main agent, also while another conversation is on the screen.
    pub(super) fn in_main_prompt<T>(&mut self, act: impl FnOnce(&mut Self) -> T) -> T {
        self.in_prompt_of(None, act)
    }

    /// The same for the prompt of this agent. `None` is the main one.
    pub(super) fn in_prompt_of<T>(&mut self, agent: Option<&str>, act: impl FnOnce(&mut Self) -> T) -> T {
        if self.shown_agent.as_deref() == agent {
            return act(self);
        }
        let its = take(self.kept_prompt(agent));
        let shown = self.change_prompt(its);
        let done = act(self);
        let its = self.change_prompt(shown);
        *self.kept_prompt(agent) = its;
        done
    }

    /// Where the prompt of a conversation is while another one is on the screen.
    fn kept_prompt(&mut self, agent: Option<&str>) -> &mut Prompt {
        match agent.and_then(|id| self.agents.get(id)) {
            Some(agent) => &mut agent.prompt,
            None => &mut self.parked.1,
        }
    }

    /// What is being written to the main agent, wherever that is and whatever lies over it.
    pub(super) fn main_draft(&self) -> &Composer {
        let (draft, behind) = match &self.shown_agent {
            Some(_) => (&self.parked.1.draft, [&self.parked.1.covered, &self.parked.1.unsent]),
            None => (&self.draft, [&self.covered, &self.unsent]),
        };
        behind.into_iter().flatten().find(|behind| !behind.is_empty()).unwrap_or(draft)
    }

    /// Something waits for the end of the turn, also when another conversation is on the screen.
    pub(super) fn has_queue(&self) -> bool {
        !self.queue.is_empty() || !self.parked.1.queue.is_empty()
    }

    /// Whether the agent on the screen works.
    pub(super) fn is_at_work(&self) -> bool {
        match &self.shown_agent {
            Some(id) => self.agents.find(id).is_some_and(|agent| agent.ended.is_none()),
            None => self.turn.is_some(),
        }
    }

    /// What stands over the prompt until the model has read it.
    pub(super) fn on_its_way(&self) -> impl Iterator<Item = &Sent> {
        let is_at_work = self.is_at_work();
        self.sent.iter().filter(move |sent| sent.waits && is_at_work)
    }

    /// The model reads all that has arrived in one message, in its order. A hook or the program can have changed the
    /// words, so those that aren't found are counted.
    pub(super) fn was_read(&mut self, message: &Message) {
        let read = transcript::own_parts(&message.parts);
        if message.role != Role::User || read.is_empty() {
            return;
        }
        let (mut found, mut from) = (0, 0);
        let (mut counted, mut left) = (0, read.len());
        for (at, sent) in self.sent.iter().enumerate() {
            let first = sent.parts.first();
            if let Some(place) = read[from..].iter().position(|part| Some(*part) == first) {
                (found, from) = (at + 1, (from + place + sent.parts.len()).min(read.len()));
            }
            if counted == at && sent.parts.len() <= left {
                (counted, left) = (at + 1, left - sent.parts.len());
            }
        }
        self.sent.drain(..found.max(counted));
    }

    /// The model won't read these any more, so they belong to the person again.
    pub(super) fn was_returned(&mut self, prompts: &[Vec<Part>]) {
        let mut back = Composer::default();
        for prompt in prompts {
            let at = self.sent.iter().position(|sent| sent.parts == *prompt).unwrap_or(0);
            if at < self.sent.len() {
                self.sent.remove(at);
            }
            if !back.is_empty() {
                back.put(&"\n".into());
            }
            back.put(&Words::of(&prompt.iter().collect::<Vec<_>>()));
        }
        self.give_back(back);
    }

    /// Words of the person come back, because nobody has read them. They go into the empty prompt. What is being
    /// written stays as it is, and then they are put aside.
    pub(super) fn give_back(&mut self, words: Composer) {
        if words.is_empty() {
            return;
        }
        let is_free =
            self.draft.is_empty() && !self.draft.is_own() && self.covered.is_none() && self.unsent.is_none();
        if is_free {
            // What was cleared there before can still be brought back.
            self.draft.append(&words);
        } else {
            self.keep_aside(words);
            self.say("Saved the unsent message as a draft    ctrl+s restore from an empty prompt");
        }
    }

    /// The list over the prompt closes. Over the earlier prompts the line had only what was looked for, so what
    /// was being written is there again. True when it was such a list.
    pub(super) fn close_list(&mut self) -> bool {
        let had_the_line =
            self.menu.take().is_some_and(|menu| matches!(menu.kind, Kind::History | Kind::Turn));
        if had_the_line {
            self.draft = self.unsent.take().unwrap_or_default();
        }
        had_the_line
    }
}

#[cfg(test)]
mod tests {
    use blinkcode_protocol::Event;

    use super::*;

    fn press(app: &mut App, ctrl: bool, letters: &str) {
        for letter in letters.chars() {
            app.input(Input::Key(Key { ctrl, ..Key::new(Code::Char(letter)) }));
        }
    }

    /// Another session begins with what was being written to the main agent, and never with words for another one.
    #[test]
    fn what_is_left_behind_was_written_to_the_main_agent() {
        let mut app = App::new(Options::default());
        let begins = |id: &str| EventBody::AgentStarted {
            id: id.into(),
            name: id.into(),
            model: String::new(),
            task: String::new(),
            kind: None,
            folder: None,
        };
        app.event(Event { seq: 1, at: 0, agent_id: None, body: begins("a1") });
        press(&mut app, false, "half a tho");
        press(&mut app, true, "p");
        assert_eq!(app.left_behind().0.text(), "half a tho");
        app.show_agent(Some("a1".into()));
        press(&mut app, false, "be brief");
        assert_eq!(app.left_behind().0.text(), "half a tho");
        app.show_agent(None);
        assert_eq!(app.left_behind().0.text(), "half a tho");
    }
}
