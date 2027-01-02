//! What somebody writes while the agent works, until it is read: shown above the prompt, changed there, moved, removed,
//! or read at once.
//!
//! What was sent with Enter is with the engine, which reads it after the step it is at. So every change of that is asked
//! for, and counts once the engine says that it came in time. What is for after this turn waits here.

use blinkcode_protocol::message::BROUGHT;

use super::*;
use crate::{
    commands::{Asked, SessionWish},
    composer::Kept,
};

/// The model can read on while we ask, so a change is made again for what is left. More often than this it can't.
const TRIES: u8 = 8;
/// An engine that says nothing for so long won't any more.
const ANSWERS_WITHIN_MS: u64 = 5_000;

/// What went out and wasn't read yet.
#[derive(Debug, Clone)]
pub(super) struct Sent {
    pub parts: Vec<Part>,
    /// As it was written, with its pictures and pastes.
    pub draft: Composer,
    /// It went out while the agent worked, so it can take a while.
    pub waits: bool,
}

impl Sent {
    /// One that was sent elsewhere.
    fn foreign(parts: Vec<Part>) -> Self {
        let mut draft = Composer::default();
        draft.put(&Words::of(&parts.iter().collect::<Vec<_>>()));
        Self { parts, draft, waits: true }
    }
}

/// Something for after this turn.
#[derive(Debug, Clone, Default)]
pub(super) struct Later {
    pub draft: Composer,
    /// A line for the program, such as `/new`.
    pub is_command: bool,
}

/// The same on its way into another session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waits {
    draft: Kept,
    is_command: bool,
}

impl Later {
    fn is_prompt(&self) -> bool {
        !self.is_command && !self.draft.is_own()
    }
}

/// One of them is in the prompt, to be changed.
#[derive(Debug, Clone)]
struct Editing {
    was: Later,
    /// So many of its kind stand before it.
    at: usize,
    is_later: bool,
    /// It was removed and came back with Ctrl+Y, so Esc leaves it removed.
    was_removed: bool,
}

/// What the engine was asked to do with what it hasn't read.
#[derive(Debug, Clone)]
struct Change {
    id: String,
    what: What,
    next: Vec<Sent>,
    tries: u8,
    until: u64,
}

#[derive(Debug, Clone)]
enum What {
    /// Everything that waits, into the prompt.
    TakeAll,
    Edit(Vec<Part>),
    Remove(Vec<Part>),
    /// Past the one before it, or the one behind it.
    Move(Vec<Part>, bool),
    /// Behind this turn.
    Delay(Vec<Part>),
    /// At this place among those that wait.
    Insert(Box<Sent>, usize),
}

/// The part of a prompt that is about what waits.
#[derive(Debug, Default)]
pub(super) struct InLine {
    pub sent: Vec<Sent>,
    pub later: Vec<Later>,
    /// The one that the keys are about.
    marked: Option<usize>,
    editing: Option<Editing>,
    /// The one that was removed last.
    removed: Option<Editing>,
    change: Option<Change>,
    /// Keys that came while the engine was asked.
    held_keys: Vec<Key>,
    /// What came back into the prompt because nobody will read it, as it was then.
    came_back: Option<Words>,
    /// The next one went out, and its turn hasn't begun.
    begins: bool,
    /// A command of the person that runs because its turn in the line had come.
    own: Option<String>,
    /// How often the engine was asked.
    asked: u64,
}

impl InLine {
    pub fn forget_keys(&mut self) {
        self.held_keys.clear();
    }
}

/// What to show of one of them.
pub(super) struct Row {
    pub words: String,
    /// When it is read or done.
    pub when: When,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum When {
    Next,
    AfterTurn,
    /// The same, and then this conversation leaves the screen.
    Leaves,
}

impl App {
    // ---- What waits ----

    /// What was sent and waits, with its place among everything that was sent.
    fn waiting(&self) -> impl Iterator<Item = (usize, &Sent)> {
        let is_at_work = self.is_at_work();
        self.line.sent.iter().enumerate().filter(move |(_, sent)| sent.waits && is_at_work)
    }

    /// What was sent stands over the prompt until the model has read it.
    pub(super) fn on_its_way(&self) -> impl Iterator<Item = &Sent> {
        self.waiting().map(|(_, sent)| sent)
    }

    pub(super) fn count_in_line(&self) -> usize {
        self.waiting().count() + self.line.later.len()
    }

    pub(super) fn rows_in_line(&self) -> Vec<Row> {
        let words = |draft: &Composer| {
            let (sign, words) = (if draft.is_own() { "!" } else { "" }, draft.for_editor());
            if words.trim().is_empty() { "a picture".to_owned() } else { format!("{sign}{words}") }
        };
        let sent = self.on_its_way().map(|sent| Row { words: words(&sent.draft), when: When::Next });
        let later = self.line.later.iter().map(|later| Row {
            words: words(&later.draft),
            when: match commands::read(later.draft.text()) {
                Asked::New | Asked::Session(SessionWish::Open(_) | SessionWish::Fork) if later.is_command => {
                    When::Leaves
                }
                _ => When::AfterTurn,
            },
        });
        sent.chain(later).collect()
    }

    /// The row that the keys are about.
    pub(super) fn marked_in_line(&self) -> Option<usize> {
        self.line.marked.filter(|_| self.count_in_line() > 0).map(|at| at.min(self.count_in_line() - 1))
    }

    pub(super) fn is_editing_in_line(&self) -> bool {
        self.line.editing.is_some()
    }

    /// The keys are for one that waits.
    pub(super) fn is_at_line(&self) -> bool {
        self.marked_in_line().is_some() || self.is_editing_in_line() || self.line.change.is_some()
    }

    /// What nobody will read stands in the prompt as it came.
    pub(super) fn has_come_back(&self) -> bool {
        self.turn.is_none() && self.line.came_back.as_ref().is_some_and(|words| *words == self.draft.words())
    }

    // ---- Keys ----

    /// Up from the first row. True when something waits there.
    pub(super) fn go_to_line(&mut self) -> bool {
        if self.is_editing_in_line() {
            return true;
        }
        if self.draft.is_own() || self.browsing.is_some() {
            return false;
        }
        match self.count_in_line() {
            0 => return false,
            1 => self.edit_in_line(0),
            count => self.line.marked = Some(count - 1),
        }
        self.menu = None;
        true
    }

    /// A key while one of them is marked. False when it is for the prompt, and then nothing is marked any more.
    pub(super) fn line_key(&mut self, key: Key) -> bool {
        let Some(at) = self.marked_in_line() else {
            self.line.marked = None;
            return false;
        };
        let moves = (key.shift || key.alt) && !key.ctrl;
        let is_plain = !(key.shift || key.alt || key.ctrl);
        match key.code {
            Code::Up if moves => self.move_in_line(at, true),
            Code::Down if moves => self.move_in_line(at, false),
            Code::Up if is_plain && at == 0 => self.take_all(),
            Code::Up if is_plain => self.line.marked = Some(at - 1),
            Code::Down if is_plain => {
                self.line.marked = Some(at + 1).filter(|next| *next < self.count_in_line())
            }
            Code::Enter if is_plain => self.edit_in_line(at),
            Code::Enter if key.ctrl => self.hurry_one(at),
            Code::Backspace | Code::Delete => self.remove_in_line(at),
            Code::Escape => self.line.marked = None,
            _ => {
                self.line.marked = None;
                return false;
            }
        }
        true
    }

    /// A click on one of them marks it, and a second one brings it into the prompt.
    pub(super) fn click_in_line(&mut self, at: usize) {
        if self.is_editing_in_line() || at >= self.count_in_line() {
            return;
        }
        if self.line.marked == Some(at) { self.edit_in_line(at) } else { self.line.marked = Some(at) }
    }

    /// The engine was asked and hasn't answered, so this key has to wait for what comes of it.
    pub(super) fn holds_key(&mut self, key: Key) -> bool {
        let is_open = self.line.change.as_ref().is_some_and(|change| self.now < change.until);
        if !is_open && !self.line.held_keys.is_empty() {
            // It may still answer, and nobody waits for that any more.
            self.play_held_keys();
        }
        // Whoever wants to stop or to leave never waits.
        let is_way_out = key.ctrl && matches!(key.code, Code::Char('c' | 'd' | 'z'));
        if is_open && !is_way_out {
            self.line.held_keys.push(key);
        }
        is_open && !is_way_out
    }

    // ---- Changing it ----

    fn place_in_line(&self, at: usize) -> Result<Sent, usize> {
        let waiting = self.waiting().count();
        self.on_its_way().nth(at).cloned().ok_or(at.saturating_sub(waiting))
    }

    fn edit_in_line(&mut self, at: usize) {
        match self.place_in_line(at) {
            Ok(sent) => self.change(What::Edit(sent.parts)),
            Err(at) if at < self.line.later.len() => {
                let item = self.line.later.remove(at);
                self.begin_edit(item, at, true);
            }
            Err(_) => {}
        }
    }

    fn begin_edit(&mut self, item: Later, at: usize, is_later: bool) {
        self.line.marked = None;
        if self.covered.is_none() && !self.draft.is_empty() {
            self.covered = Some(std::mem::take(&mut self.draft));
        }
        (self.draft, self.is_command) = (item.draft.clone(), item.is_command);
        self.line.editing = Some(Editing { was: item, at, is_later, was_removed: false });
    }

    /// Enter while one is changed: it goes back to its place. Without a word in it, it is gone.
    pub(super) fn end_edit(&mut self) {
        if !self.draft.is_blank() {
            self.remember();
        }
        let Some(Editing { was, at, is_later, .. }) = self.line.editing.take() else { return };
        let (draft, is_command) = (std::mem::take(&mut self.draft), std::mem::take(&mut self.is_command));
        self.menu = None;
        self.uncover_draft();
        if draft.is_blank() {
            self.was_removed(was, at, is_later);
            return self.next_in_line();
        }
        let item = Later { draft, is_command };
        if let Some(agent) = self.shown_agent.as_ref().filter(|_| !self.is_at_work()) {
            let agent = agent.clone();
            self.draft = item.draft;
            return self.say(&format!("Agent {agent} has stopped    esc back"));
        }
        if item.is_prompt() && !is_later && self.is_at_work() {
            let sent = Sent { parts: self.what_goes_out(&item.draft), draft: item.draft, waits: true };
            return match self.line.change {
                // The engine owes an answer. This one just goes behind the others.
                Some(_) => self.send_out(sent),
                None => self.change(What::Insert(Box::new(sent), at)),
            };
        }
        self.line.later.insert(at.min(self.line.later.len()), item);
        self.next_in_line();
    }

    /// Esc while one is changed: it goes back as it was. When all its words were deleted, it stays away.
    pub(super) fn leave_edit(&mut self) {
        if !self.is_at_work() {
            // Its time has come meanwhile, but Esc never sends anything. So everything waits in the prompt.
            self.line.editing = None;
            self.line.came_back = Some(self.draft.words());
            self.take_back_line();
            return;
        }
        if !self.draft.is_blank()
            && let Some(editing) = &self.line.editing
        {
            let was = if editing.was_removed { Later::default() } else { editing.was.clone() };
            (self.draft, self.is_command) = (was.draft, was.is_command);
        }
        self.end_edit();
    }

    fn remove_in_line(&mut self, at: usize) {
        match self.place_in_line(at) {
            Ok(sent) => self.change(What::Remove(sent.parts)),
            Err(at) if at < self.line.later.len() => {
                let item = self.line.later.remove(at);
                self.was_removed(item, at, true);
                self.mark_what_is_left();
            }
            Err(_) => {}
        }
    }

    fn was_removed(&mut self, was: Later, at: usize, is_later: bool) {
        self.draft.can_bring_back(&was.draft.words());
        self.line.removed = Some(Editing { was, at, is_later, was_removed: true });
        self.say("Removed    ctrl+y to the prompt");
    }

    /// Ctrl+Y after one was removed: it is changed in the prompt like one that waits, so what stands there comes back
    /// after it. False when something else was cut since.
    pub(super) fn bring_removed(&mut self) -> bool {
        let has_room = !self.is_editing_in_line() && (self.covered.is_none() || self.draft.is_empty());
        let is_last = |removed: &mut Editing| self.draft.brings_back(&removed.was.draft.words());
        let Some(removed) = self.line.removed.take_if(|removed| has_room && is_last(removed)) else {
            return false;
        };
        self.begin_edit(removed.was.clone(), removed.at, removed.is_later);
        self.line.editing = Some(removed);
        true
    }

    fn mark_what_is_left(&mut self) {
        self.line.marked = self.marked_in_line();
    }

    /// One place up or down. Between what is read next and what comes after this turn lies a step of its own.
    fn move_in_line(&mut self, at: usize, up: bool) {
        let waiting = self.waiting().count();
        match self.place_in_line(at) {
            Ok(_) if up && at == 0 => {}
            Ok(sent) if up || at + 1 < waiting => {
                self.line.marked = Some(if up { at - 1 } else { at + 1 });
                self.change(What::Move(sent.parts, up));
            }
            // An agent has no turn after this one.
            Ok(_) if self.shown_agent.is_some() => {}
            Ok(sent) => self.change(What::Delay(sent.parts)),
            Err(0) if up => self.bring_forward(0),
            Err(later) => {
                let other = if up { later - 1 } else { later + 1 };
                if other < self.line.later.len() {
                    self.line.later.swap(later, other);
                    self.line.marked = Some(if up { at - 1 } else { at + 1 });
                }
            }
        }
    }

    /// One for after this turn is for the next step now.
    fn bring_forward(&mut self, later: usize) {
        let Some(item) = self.line.later.get(later).filter(|item| item.is_prompt()) else {
            return self.say("The agent can't read a command, so it stays after this turn");
        };
        let sent = Sent { parts: self.what_goes_out(&item.draft), draft: item.draft.clone(), waits: true };
        self.line.later.remove(later);
        self.send_out(sent);
    }

    /// A click on the word for when.
    pub(super) fn change_when(&mut self, at: usize) {
        match self.place_in_line(at) {
            _ if self.is_editing_in_line() || self.shown_agent.is_some() => {}
            Ok(sent) => self.change(What::Delay(sent.parts)),
            Err(later) => self.bring_forward(later),
        }
    }

    /// Up from the first one brings all of them into the prompt.
    fn take_all(&mut self) {
        self.line.marked = None;
        if self.on_its_way().next().is_some() {
            self.change(What::TakeAll)
        } else {
            self.took_all(Vec::new())
        }
    }

    /// A command is no part of a prompt, so those stay where they are.
    fn took_all(&mut self, sent: Vec<Sent>) {
        let (stays, comes): (Vec<Later>, Vec<Later>) =
            std::mem::take(&mut self.line.later).into_iter().partition(|later| !later.is_prompt());
        self.line.later = stays;
        let sent = sent.into_iter().map(|sent| sent.draft);
        let drafts = sent.chain(comes.into_iter().map(|later| later.draft));
        let there = std::mem::take(&mut self.draft);
        self.draft = joined(drafts.chain((!there.is_empty()).then_some(there)));
        self.is_command = false;
    }

    // ---- With the engine ----

    fn change(&mut self, what: What) {
        if self.line.change.is_some() {
            return self.say("The agent hasn't answered yet");
        }
        self.change_again(what, 0);
    }

    fn change_again(&mut self, what: What, tries: u8) {
        let mut next = self.line.sent.clone();
        let first = next.iter().position(|sent| sent.waits).unwrap_or(next.len());
        let find = |parts: &[Part]| next.iter().position(|sent| sent.waits && sent.parts == parts);
        let found = match &what {
            What::TakeAll | What::Insert(..) => Some(first),
            What::Edit(parts) | What::Remove(parts) | What::Move(parts, _) | What::Delay(parts) => {
                find(parts)
            }
        };
        let Some(at) = found.filter(|_| tries < TRIES) else {
            if let What::Insert(sent, _) = what {
                // It has lost its place, and never itself.
                self.send_out(*sent);
                return self.play_held_keys();
            }
            self.mark_what_is_left();
            self.say("The agent has read it already");
            // What was pressed since was for that one, and would do something else now. What was typed stays.
            let is_letter = |key: &Key| matches!(key.code, Code::Char(_)) && !(key.ctrl || key.alt);
            self.line.held_keys.retain(is_letter);
            return self.play_held_keys();
        };
        match &what {
            What::TakeAll => next.truncate(at),
            What::Edit(_) | What::Remove(_) | What::Delay(_) => {
                next.remove(at);
            }
            What::Move(_, up) => {
                let other = if *up { at.saturating_sub(1).max(first) } else { (at + 1).min(next.len() - 1) };
                next.swap(at, other);
            }
            What::Insert(sent, place) => next.insert((at + place).min(next.len()), (**sent).clone()),
        }
        self.line.asked += 1;
        let id = format!("{}-{}-{}", std::process::id(), self.now, self.line.asked);
        let parts = |sent: &[Sent]| sent.iter().map(|sent| sent.parts.clone()).collect();
        self.commands.push(Command::ChangeUnread {
            request_id: id.clone(),
            was: parts(&self.line.sent),
            now: parts(&next),
            agent_id: self.shown_agent.clone(),
        });
        self.line.change = Some(Change { id, what, next, tries, until: self.now + ANSWERS_WITHIN_MS });
    }

    /// The engine says what waits, because it was asked to change that, here or in another window.
    pub(super) fn heard_what_waits(&mut self, id: &str, changed: bool, prompts: Vec<Vec<Part>>) {
        let Some(Change { what, next, tries, .. }) = self.line.change.take_if(|change| change.id == id)
        else {
            return self.is_what_waits(prompts);
        };
        if !changed {
            self.is_what_waits(prompts);
            return self.change_again(what, tries + 1);
        }
        let before = std::mem::replace(&mut self.line.sent, next);
        let place = |parts: &[Part]| {
            let mut waiting = before.iter().filter(|sent| sent.waits).enumerate();
            waiting.find(|(_, sent)| sent.parts == parts).map(|(at, sent)| (at, sent.draft.clone()))
        };
        match what {
            What::TakeAll => self.took_all(before.into_iter().filter(|sent| sent.waits).collect()),
            What::Edit(parts) => {
                if let Some((at, draft)) = place(&parts) {
                    self.begin_edit(Later { draft, is_command: false }, at, false);
                }
            }
            What::Remove(parts) => {
                if let Some((at, draft)) = place(&parts) {
                    self.was_removed(Later { draft, is_command: false }, at, false);
                }
                self.mark_what_is_left();
            }
            What::Delay(parts) => {
                if let Some((_, draft)) = place(&parts) {
                    self.line.later.insert(0, Later { draft, is_command: false });
                }
            }
            What::Move(..) | What::Insert(..) => {}
        }
        self.play_held_keys();
    }

    fn is_what_waits(&mut self, prompts: Vec<Vec<Part>>) {
        let mut known = std::mem::take(&mut self.line.sent);
        let find = |parts: Vec<Part>| match known.iter().position(|sent| sent.parts == parts) {
            Some(at) => known.remove(at),
            None => Sent::foreign(parts),
        };
        self.line.sent = prompts.into_iter().map(find).collect();
        self.mark_what_is_left();
    }

    fn play_held_keys(&mut self) {
        for key in std::mem::take(&mut self.line.held_keys) {
            if self.questions.is_empty() {
                self.input(Input::Key(key));
            } else if matches!(key.code, Code::Char(_)) && !(key.ctrl || key.alt) {
                // A question came meanwhile. It was pressed before that, so it is a letter and no answer.
                self.draft.key(key);
            }
        }
    }

    /// A model that gets a picture it can't read refuses it, and every later message with it.
    pub(super) fn what_goes_out(&self, draft: &Composer) -> Vec<Part> {
        let mut parts = draft.parts();
        if self.is_model_blind() {
            parts.retain(|part| !matches!(part, Part::Image { .. }));
        }
        parts
    }

    /// To the agent on the screen, or to the main one.
    fn send_out(&mut self, sent: Sent) {
        let Some(agent_id) = self.shown_agent.clone() else {
            self.commands.push(Command::Prompt { parts: sent.parts.clone() });
            return self.line.sent.push(sent);
        };
        self.send_to_agent(agent_id, sent.draft);
    }

    /// It goes out as one text, so with a paste in it no word of it counts as the person's.
    pub(super) fn send_to_agent(&mut self, agent_id: String, draft: Composer) {
        let words = draft.words();
        let text = if words.is_typed() {
            words.into_text()
        } else {
            format!("{}{}{}", BROUGHT.0, words.text(), BROUGHT.1)
        };
        let parts = vec![Part::Text { text: text.clone() }];
        self.line.sent.push(Sent { parts, draft, waits: true });
        self.commands.push(Command::AgentMessage { agent_id, text });
    }

    // ---- At once, and after this turn ----

    /// Nobody waits for the end of this step: what was written is read now, with everything that was sent before. With
    /// an empty prompt it is only that, and then also what would have waited for the end of the turn.
    pub(super) fn send_now(&mut self) {
        self.tips.used("send-now");
        if self.line.editing.take().is_some() && self.draft.is_blank() {
            self.uncover_draft();
        }
        if self.draft.is_blank() && !self.draft.is_own() {
            let count = self.line.later.iter().take_while(|later| later.is_prompt()).count();
            let count = if self.on_its_way().next().is_some() { 0 } else { count };
            let comes: Vec<Later> = self.line.later.drain(..count).collect();
            for Later { draft, .. } in comes {
                self.send_out(Sent { parts: self.what_goes_out(&draft), draft, waits: true });
            }
        } else {
            self.send();
        }
        self.hurry();
    }

    fn hurry(&mut self) {
        if self.on_its_way().next().is_some() {
            self.commands.push(Command::ReadNow { agent_id: self.shown_agent.clone() });
        }
    }

    /// This one is read now. What was sent before it goes along.
    fn hurry_one(&mut self, at: usize) {
        if let Err(at) = self.place_in_line(at) {
            if !self.line.later.get(at).is_some_and(Later::is_prompt) {
                return self.say("This runs after the turn");
            }
            self.bring_forward(at);
        }
        self.line.marked = None;
        self.hurry();
    }

    /// For when this turn is done. Until then it is ours.
    pub(super) fn send_later(&mut self) {
        self.tips.used("send-later");
        if self.shown_agent.is_some() {
            // It has only one turn, so it hears this while it works or never.
            return self.say("Agents have no queue    enter send now");
        }
        if self.draft.is_blank() {
            return;
        }
        let is_custom = |text: &str| {
            let name = text.trim_start_matches('/').split_whitespace().next().unwrap_or_default();
            self.custom.iter().any(|custom| custom.name == name)
        };
        let text = self.draft.text();
        let is_command = self.is_command && text.starts_with('/') && !is_custom(text);
        if is_command && !waits_for_the_end(&commands::read(text)) || !self.has_something_to_wait_for() {
            // It only shows or sets something, or nothing runs that it could wait for.
            return self.send();
        }
        if self.draft.is_own() && self.checked_own().is_none() {
            return;
        }
        self.remember();
        let item = Later { draft: std::mem::take(&mut self.draft), is_command };
        (self.is_command, self.menu) = (false, None);
        self.uncover_draft();
        // One that was changed keeps its place, and one that was for the next step comes first.
        let editing = self.line.editing.take();
        let at = editing.map_or(usize::MAX, |one| if one.is_later { one.at } else { 0 });
        self.line.later.insert(at.min(self.line.later.len()), item);
    }

    /// Something of the main conversation runs.
    pub(super) fn is_at_something(&self) -> bool {
        self.turn.is_some() || !self.own.is_empty()
    }

    fn has_something_to_wait_for(&self) -> bool {
        self.is_at_something() || !self.line.later.is_empty()
    }

    /// A command that can't be done while something runs, such as `/new`. It is done after that.
    pub(super) fn wait_in_line(&mut self, command: &str) {
        let mut draft = Composer::default();
        draft.type_text(command);
        self.line.later.push(Later { draft, is_command: true });
    }

    /// The turn is done, or whatever else ran: now comes the next one, and one after the other.
    pub(super) fn next_in_line(&mut self) {
        while self.turn.is_none() && !self.line.begins && self.line.own.is_none() && self.no_session.is_none()
        {
            // The one that is being changed keeps its place, and those behind it wait for it.
            let is_changed = self.line.editing.as_ref().is_some_and(|one| one.is_later && one.at == 0);
            let Some(first) = self.line.later.first().filter(|_| !is_changed) else { return };
            let asked = first.is_command.then(|| commands::read(first.draft.text()));
            let leaves = asked.as_ref().is_some_and(leaves_the_session);
            if leaves && !self.own.is_empty() {
                return;
            }
            let first = self.line.later.remove(0);
            if let Some(editing) = self.line.editing.as_mut().filter(|one| one.is_later) {
                editing.at -= 1;
            }
            self.mark_what_is_left();
            match asked {
                Some(asked) => self.carry_out(asked),
                None if first.draft.is_own() => {
                    let id = self.start_own(first.draft.full_text().trim());
                    self.line.own = Some(id);
                }
                None => {
                    // It goes out by itself, so that is no sign of somebody who writes.
                    let typed_at = self.typed_at;
                    let before = self.line.sent.len();
                    self.send_prompt(first.draft);
                    self.typed_at = typed_at;
                    // The turn it begins is the next one, and that comes at once.
                    self.line.sent.iter_mut().for_each(|sent| sent.waits = false);
                    self.line.begins = self.line.sent.len() > before;
                }
            }
            if leaves {
                // The rest comes along into the next one.
                return;
            }
        }
    }

    /// Something has begun or ended in the main conversation.
    pub(super) fn turn_begins(&mut self) {
        self.line.begins = false;
    }

    pub(super) fn own_in_line_ended(&mut self, id: &str, was_stopped: bool) {
        let was_next = self.line.own.take_if(|own| own == id).is_some();
        if was_next && was_stopped {
            self.take_back_line();
        } else {
            self.next_in_line();
        }
    }

    // ---- When nobody will read it ----

    /// After a stop nobody would send what waits here, so all of it goes back to the person.
    pub(super) fn take_back_line(&mut self) -> bool {
        self.line.begins = false;
        let later = std::mem::take(&mut self.line.later);
        let has_some = !later.is_empty();
        self.give_back(later, false);
        has_some
    }

    /// The model won't read these any more, so they belong to the person again.
    pub(super) fn was_returned(&mut self, prompts: &[Vec<Part>]) {
        self.line.begins = false;
        let mut back = Vec::new();
        for prompt in prompts {
            let at = self.line.sent.iter().position(|sent| sent.parts == *prompt);
            let sent = at.map_or_else(|| Sent::foreign(prompt.clone()), |at| self.line.sent.remove(at));
            back.push(Later { draft: sent.draft, is_command: false });
        }
        // They were written before everything that still waits.
        self.give_back(back, true);
    }

    /// Words of the person come back, because nobody has read them. They go into the empty prompt, and to what came
    /// back just before. What is being written stays as it is, and then they are put aside.
    pub(super) fn give_back(&mut self, mut items: Vec<Later>, is_older: bool) {
        let came_back = self.line.came_back.take().is_some_and(|words| words == self.draft.words());
        let is_free = self.draft.is_empty() && !self.draft.is_own();
        if items.len() > 1 || !is_free {
            // Among words a command would be one of them, and the model would read it.
            let commands = items.extract_if(.., |item| !item.is_prompt());
            let sign = |item: &Later| if item.draft.is_own() { "!" } else { "" };
            let commands: Vec<String> =
                commands.map(|item| format!("{}{}", sign(&item), item.draft.for_editor())).collect();
            if !commands.is_empty() {
                self.say(&format!("Won't run: {}", commands.join(", ")));
            }
        }
        if items.is_empty() {
            self.line.came_back = came_back.then(|| self.draft.words());
            return;
        }
        let is_command = items.iter().any(|item| item.is_command);
        let words = joined(items.into_iter().map(|item| item.draft));
        let is_covered = self.covered.is_some() || self.unsent.is_some() || self.is_editing_in_line();
        if is_covered || !is_free && !came_back {
            self.keep_aside(words);
            return self.say("Saved the unsent message as a draft    ctrl+s restore from an empty prompt");
        }
        if is_free {
            // What was cleared there before can still be brought back.
            self.draft.set_own(words.is_own());
            self.draft.append(&words);
            self.is_command = is_command;
        } else {
            let there = std::mem::take(&mut self.draft);
            self.draft = joined(if is_older { [words, there] } else { [there, words] }.into_iter());
            self.is_command = false;
        }
        self.line.came_back = Some(self.draft.words());
    }

    /// The window closes. What waits here is a draft for the next time, and what was sent stands in the file of the
    /// session.
    pub(crate) fn keep_line(&mut self) {
        let mut later = self.in_main_prompt(|app| std::mem::take(&mut app.line.later));
        later.retain(Later::is_prompt);
        if !later.is_empty() {
            self.keep_aside(joined(later.into_iter().map(|later| later.draft)));
        }
    }

    /// What waited in the session before this one.
    pub fn goes_on_with(&mut self, later: Vec<Waits>) {
        let item = |one: Waits| Later { draft: Composer::from_kept(one.draft), is_command: one.is_command };
        self.line.later = later.into_iter().map(item).collect();
        self.next_in_line();
    }

    pub(crate) fn rest_of_line(&mut self) -> Vec<Waits> {
        let later = self.in_main_prompt(|app| std::mem::take(&mut app.line.later));
        later.iter().map(|one| Waits { draft: one.draft.kept(), is_command: one.is_command }).collect()
    }
}

/// One below the other, in their order.
fn joined(mut drafts: impl Iterator<Item = Composer>) -> Composer {
    let mut all = drafts.next().unwrap_or_default();
    drafts.for_each(|draft| all.append(&draft));
    all
}

/// The conversation on the screen gives way to another one.
fn leaves_the_session(asked: &Asked) -> bool {
    match asked {
        Asked::New | Asked::Session(SessionWish::Fork) => true,
        Asked::Session(SessionWish::Open(which)) => !which.is_empty(),
        _ => false,
    }
}

/// Everything else only shows or sets something, and that is done at once.
fn waits_for_the_end(asked: &Asked) -> bool {
    leaves_the_session(asked) || matches!(asked, Asked::Engine(Command::Compact { .. }))
}
