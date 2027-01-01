//! The most dangerous part of the screen: a yes here runs something.
//!
//! - A question is answered only by a key pressed after it was fully drawn and the keyboard
//!   was quiet for a moment, so typing never answers it.
//! - The next question waits its turn and says that it waits.
//! - All of what will run can be read, and its last lines are always in view.

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
};

use blinkcode_protocol::{Access, Decision, Keep, Reach, SecretUse, ToolCall, access::RuleScope};
use serde_json::Value;

use crate::{
    areas::{Area, Hit},
    ask::Ask,
    choices::{self, Keyboard},
    code::{self, Language, Open},
    composer::Composer,
    diff::{Change, Diff, Hunk},
    format,
    input::{Code, Key},
    look::frame,
    own_folder::without_cd,
    plan::Plan,
    quiet::{QUIET_MS, Quiet, WRITING_MS},
    secret::{SecretCard, reach_in_words},
    style::{Paper, SOFT, TEXT, WARN},
    text::{self, Line, wrap},
};

/// With so many rows for a long command, two can go to what the agent says it is for.
const ROOMY: usize = 12;

/// The end of a long command is always shown: that's where a second command hides.
const TAIL: usize = 3;

/// An agent that asks: how the engine calls it, and how the person knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asker {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Permission {
    pub request_id: String,
    /// The agent that asks, when it isn't the main one.
    pub agent: Option<Asker>,
    pub call: ToolCall,
    pub access: Access,
    pub reason: String,
    pub rule: Option<String>,
    /// The permission engine says that this can destroy something.
    pub destructive: bool,
    /// It only works outside the sandbox, whatever the agent says.
    pub leaves_sandbox: bool,
    /// The command gets these secrets of the person, and can go there with them.
    pub secret: Option<SecretUse>,
    /// Only the mode asks: no rule, no hook, and nothing about the call itself.
    pub by_mode: bool,
    /// The mode asks about every edit, and another one wouldn't.
    pub may_free_edits: bool,
    /// The whole change with its place in the file, when somebody could work it out.
    pub preview: Option<Diff>,
    /// The file isn't there yet.
    pub is_new: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Yes,
    /// Yes, and to the edits after it too: the mode changes for this session.
    FreeEdits,
    /// Shows what would be allowed from now on, and asks once more.
    Always,
    /// This very command may have the secrets again, for so long.
    Keep(Keep),
    No,
    /// No, and in their own words what to do instead.
    Instead,
}

/// What the person decided.
#[derive(Debug, Clone, PartialEq)]
pub struct Answered {
    pub request_id: String,
    pub decision: Decision,
    /// Edits need no question from now on.
    pub frees_edits: bool,
}

/// Somebody waits for the person.
#[derive(Debug)]
pub enum Pending {
    Permission(Permission),
    Ask(Ask),
    Plan(Plan),
    Secret(Box<SecretCard>),
}

impl Pending {
    fn request_id(&self) -> &str {
        match self {
            Self::Permission(permission) => &permission.request_id,
            Self::Ask(ask) => &ask.request_id,
            Self::Plan(plan) => &plan.request_id,
            Self::Secret(card) => &card.request_id,
        }
    }
}

#[derive(Debug, Default)]
pub struct Questions {
    waiting: VecDeque<Pending>,
    selected: usize,
    /// Always was chosen, and its scope is on screen.
    confirming: bool,
    /// The person has just gone from one step of this question to the other.
    is_next_step: bool,
    /// Pages scrolled in the middle of a long command.
    scroll: usize,
    /// Something of it had no room in the last frame.
    hides: bool,
    /// Somebody reads all of that in the whole window, from this row on. It takes no answer meanwhile.
    whole: Option<usize>,
    /// It didn't fit into the last frame, so what stands there is that the window is too small.
    is_cut: bool,
    /// The question in the last frame that was drawn.
    in_frame: Option<String>,
    /// Words stand in the prompt.
    pub has_words: bool,
    /// The question that somebody went to from those words. Another one doesn't have the keyboard yet.
    lent_to: Option<String>,
    /// The question beside which words were sent.
    written_beside: Option<String>,
    /// Changes of questions that haven't come yet.
    previews: Vec<(String, Diff, bool)>,
    /// The page of a form with all its answers is in the last frame that was drawn. Each time it comes
    /// it has another number, because the answers on it may be others.
    last_page_in_frame: Option<u64>,
    /// Since when that page is on the terminal. Nobody can have read it before.
    last_page: Option<Quiet>,
    quiet: Quiet,
    /// Another one for everything that has to be read anew.
    number: u64,
    /// A no in the person's own words, and whether they are writing it.
    words: Composer,
    is_writing: bool,
    /// The folder that the head of the window names.
    folder: Option<String>,
    /// The folder of the project.
    pub root: String,
}

/// What can be read in a frame. The same as before only when nothing about it has changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InFrame {
    number: u64,
    is_end_of_plan: bool,
    last_page: Option<u64>,
}

impl Questions {
    fn permission(&self) -> Option<&Permission> {
        match self.waiting.front() {
            Some(Pending::Permission(permission)) => Some(permission),
            _ => None,
        }
    }

    /// The model's own question, when that is what is on screen.
    pub fn asked(&mut self) -> Option<&mut Ask> {
        match self.waiting.front_mut() {
            Some(Pending::Ask(ask)) => Some(ask),
            _ => None,
        }
    }

    /// The plan that waits for a yes, when that is what is on screen.
    pub fn planned(&mut self) -> Option<&mut Plan> {
        match self.waiting.front_mut() {
            Some(Pending::Plan(plan)) => Some(plan),
            _ => None,
        }
    }

    /// The card for a secret, when that is what is on screen.
    pub fn secret(&mut self) -> Option<&mut SecretCard> {
        match self.waiting.front_mut() {
            Some(Pending::Secret(card)) => Some(card),
            _ => None,
        }
    }

    /// The question on screen, as the engine calls it.
    pub fn id(&self) -> Option<&str> {
        self.waiting.front().map(Pending::request_id)
    }

    /// The model's question is answered, or put aside.
    pub fn done(&mut self) {
        self.waiting.pop_front();
        self.reset();
    }

    /// The agents that wait for an answer.
    pub fn agents(&self) -> Vec<String> {
        fn agent(pending: &Pending) -> Option<&Asker> {
            match pending {
                Pending::Permission(permission) => permission.agent.as_ref(),
                Pending::Ask(ask) => ask.agent.as_ref(),
                Pending::Plan(_) => None,
                Pending::Secret(card) => card.agent.as_ref(),
            }
        }
        self.waiting.iter().filter_map(agent).map(|agent| agent.id.clone()).collect()
    }

    pub fn len(&self) -> usize {
        self.waiting.len()
    }

    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    /// The change that a waiting question is about. It may come before the question.
    pub fn preview(&mut self, request_id: String, diff: Diff, is_new: bool) {
        let is_first = self.permission().is_some_and(|first| first.request_id == request_id);
        let waiting = self.waiting.iter_mut().find_map(|question| match question {
            Pending::Permission(permission) if permission.request_id == request_id => Some(permission),
            _ => None,
        });
        match waiting {
            Some(permission) => (permission.preview, permission.is_new) = (Some(diff), is_new),
            None => self.previews.push((request_id, diff, is_new)),
        }
        if is_first {
            // It looks different now, so it has to be read again, and a frame that is still on its
            // way to the terminal shows the old one.
            self.arrive();
        }
    }

    pub fn ask(&mut self, mut question: Permission) {
        if let Some(at) = self.previews.iter().position(|(id, ..)| *id == question.request_id) {
            let (_, diff, is_new) = self.previews.swap_remove(at);
            (question.preview, question.is_new) = (Some(diff), is_new);
        }
        self.add(Pending::Permission(question));
    }

    pub fn add(&mut self, question: Pending) {
        self.waiting.push_back(question);
        if self.waiting.len() == 1 {
            self.reset();
        }
    }

    pub fn set_folder(&mut self, folder: Option<String>) {
        self.folder = folder;
    }

    /// Look at the next question first. This one waits behind the others. False when it is alone.
    pub fn put_off(&mut self) -> bool {
        let can = self.waiting.len() > 1;
        if can {
            self.waiting.rotate_left(1);
            self.reset();
        }
        can
    }

    /// Answered somewhere else, or no longer needed. Gives the words that somebody was writing to it.
    pub fn withdraw(&mut self, request_id: &str) -> Option<String> {
        let was_current = self.waiting.front().is_some_and(|current| current.request_id() == request_id);
        self.waiting.retain(|question| question.request_id() != request_id);
        if !was_current {
            return None;
        }
        let words = self.words.full_text();
        self.reset();
        Some(words).filter(|words| !words.trim().is_empty())
    }

    /// The line for a no in one's own words, while it is open.
    pub fn words(&mut self) -> Option<&mut Composer> {
        self.is_writing.then_some(&mut self.words)
    }

    /// Back among the choices, where the words stay for later.
    pub fn leave_words(&mut self) {
        self.is_writing = false;
        self.select(-1);
    }

    /// Those words are the answer. An empty line says nothing about what to do.
    pub fn send_words(&mut self) -> Option<Answered> {
        let feedback = Some(self.words.full_text()).filter(|text| !text.trim().is_empty())?;
        self.answer(Decision::Deny { feedback: Some(feedback) })
    }

    /// Begin with the question that is first now. A risky one begins on No.
    fn reset(&mut self) {
        let is_risky = self.permission().is_some_and(Permission::is_risky);
        let no = self.choices().iter().position(|choice| *choice == Choice::No).unwrap_or(0);
        let selected = if is_risky { no } else { 0 };
        (self.selected, self.confirming, self.scroll) = (selected, false, 0);
        (self.hides, self.whole) = (false, None);
        self.is_next_step = false;
        (self.words, self.is_writing) = (Composer::default(), false);
        self.arrive();
    }

    /// `y` says yes to a risky question, where Enter alone says no.
    pub fn takes_y(&self) -> bool {
        !self.confirming && self.permission().is_some_and(Permission::is_risky)
    }

    /// The current question is in the frame that is on its way to the terminal.
    pub fn draw(&mut self) {
        self.in_frame = self.waiting.front().map(|question| question.request_id().to_owned());
    }

    /// What can be read of the question in the last frame.
    pub fn sight(&self) -> Option<InFrame> {
        let front = self.waiting.front()?;
        let is_there = Some(front.request_id()) == self.in_frame.as_deref() && !self.is_cut;
        let is_end_of_plan = match front {
            Pending::Plan(plan) => plan.end_is_in_frame(),
            Pending::Secret(card) => card.end_is_in_frame(),
            _ => false,
        };
        let last_page = self.last_page_in_frame;
        is_there.then_some(InFrame { number: self.number, is_end_of_plan, last_page })
    }

    /// Something in that frame has not been on the terminal before, as far as we know.
    pub fn is_sight_new(&self) -> bool {
        let is_end_new = match self.waiting.front() {
            Some(Pending::Plan(plan)) => plan.is_end_new(),
            Some(Pending::Secret(card)) => card.is_end_new(),
            _ => false,
        };
        let is_page_new = self.last_page_in_frame.is_some() && self.last_page.is_none();
        self.sight().is_some() && (!self.quiet.was_shown() || is_end_new || is_page_new)
    }

    /// The last frame is on the terminal. A question that came after it wasn't in it. What makes a key
    /// count changes here, and never while a frame is drawn.
    pub fn drawn(&mut self, now: u64) {
        if self.is_cut {
            // What was read before is gone from the window, and has to be read again when it is back.
            self.arrive();
        }
        if self.sight().is_none() {
            return;
        }
        self.quiet.shown(now);
        if self.last_page_in_frame.is_some() {
            self.last_page.get_or_insert_default().shown(now);
        }
        // The end of a plan, or of a command that gets a secret, is in view for the first time, so a key that
        // was meant to read on is no yes.
        let is_end_new = match self.waiting.front_mut() {
            Some(Pending::Plan(plan)) => plan.shown(),
            Some(Pending::Secret(card)) => card.shown(),
            _ => false,
        };
        if is_end_new {
            self.quiet.begin_again(now);
        }
    }

    /// Somebody comes back to this session, and has to read the question again.
    pub fn arrive(&mut self) {
        (self.quiet, self.last_page, self.in_frame) = (Quiet::default(), None, None);
        self.last_page_in_frame = None;
        self.number += 1;
    }

    /// No key is on its way to us.
    pub fn settle(&mut self, now: u64) {
        self.quiet.settle_after(self.pause(), now);
        self.last_page.iter_mut().for_each(|page| page.settle(now));
    }

    /// When a key will count, if none is pressed before.
    pub fn arms_at(&self) -> Option<u64> {
        let page = self.last_page.and_then(|page| page.arms_at());
        [self.quiet.arms_after(self.pause()), page].into_iter().flatten().min()
    }

    fn is_secret(&self) -> bool {
        matches!(self.waiting.front(), Some(Pending::Secret(_)))
    }

    /// How long nothing is pressed before a key counts.
    fn pause(&self) -> u64 {
        if self.is_secret() && self.has_words { WRITING_MS } else { QUIET_MS }
    }

    /// Who gets the next key.
    pub fn keyboard(&self) -> Keyboard {
        if self.is_secret() {
            // In the prompt everybody could read it, so after its time the card has the keys, whatever stands there.
            return Keyboard::Question;
        }
        let is = |question: &Option<String>| question.is_some() && question.as_deref() == self.id();
        match (self.has_words, is(&self.lent_to)) {
            (true, true) => Keyboard::Lent,
            (true, false) => Keyboard::Words,
            (false, false) if is(&self.written_beside) => Keyboard::NextWords,
            (false, _) => Keyboard::Question,
        }
    }

    /// Words went out while this question stands there. The next ones may begin with a number.
    pub fn was_written_beside(&mut self) {
        self.written_beside = self.id().map(str::to_owned);
    }

    /// Somebody goes to the question. When it has just come, they have to read it first.
    pub fn lend(&mut self, now: u64) {
        self.lent_to = self.id().map(str::to_owned);
        if !self.quiet.is_armed() {
            self.key_pressed(now);
        }
    }

    /// Back to the words.
    pub fn give_back(&mut self) {
        self.lent_to = None;
    }

    /// Whoever looks at the terminal has seen it, for however short a time.
    pub fn was_shown(&self) -> bool {
        self.quiet.was_shown() || self.is_cut
    }

    /// Mark choice `index`, if there is one.
    pub fn mark(&mut self, index: usize) -> bool {
        let count = if self.confirming { 2 } else { self.choices().len() };
        if index < count {
            self.selected = index;
        }
        index < count
    }

    /// Any key: the person may still be typing.
    pub fn key_pressed(&mut self, now: u64) {
        self.quiet.begin_again(now);
    }

    /// Nobody can have read all the answers yet, so a key that was meant for the page before must
    /// not send them.
    pub fn is_last_page_new(&self) -> bool {
        let is_there = matches!(self.waiting.front(), Some(Pending::Ask(ask)) if ask.is_last_page());
        is_there && !self.last_page.is_some_and(|page| page.is_armed())
    }

    /// Will a key count as an answer?
    pub fn is_armed(&self) -> bool {
        self.quiet.is_armed() && !self.keyboard().is_for_words()
    }

    /// Will a click? That is an answer whoever has the keyboard.
    pub fn takes_clicks(&self) -> bool {
        self.quiet.is_armed()
    }

    pub fn choices(&self) -> Vec<Choice> {
        let Some(question) = self.permission() else { return Vec::new() };
        let mut out = vec![Choice::Yes];
        if let Some(secret) = &question.secret {
            // It is this very command and no pattern.
            out.extend(
                secret.keep.iter().filter(|keep| **keep != Keep::Command).map(|keep| Choice::Keep(*keep)),
            );
            out.extend([Choice::No, Choice::Instead]);
            return out;
        }
        if question.may_free_edits && !question.is_risky() && matches!(question.access, Access::Write { .. })
        {
            out.push(Choice::FreeEdits);
        }
        if question.lasting_rule().is_some() {
            out.push(Choice::Always);
        }
        out.extend([Choice::No, Choice::Instead]);
        out
    }

    pub fn select(&mut self, by: isize) {
        let count = if self.confirming { 2 } else { self.choices().len() };
        self.selected = self.selected.saturating_add_signed(by).min(count.saturating_sub(1));
    }

    pub fn scroll(&mut self, forward: bool) {
        match self.planned() {
            Some(plan) => plan.scroll_page(forward),
            None => self.scroll = self.scroll.saturating_add_signed(if forward { 1 } else { -1 }),
        }
    }

    /// Take the marked choice. `None` when it opened a second step instead of answering.
    pub fn choose(&mut self) -> Option<Answered> {
        let decision = if self.confirming {
            if self.selected == 1 {
                self.leave_confirming();
                return None;
            }
            let rule = self.permission()?.lasting_rule()?.to_owned();
            Decision::AllowAlways { rule, scope: RuleScope::ProjectLocal }
        } else {
            match self.choices().get(self.selected)? {
                Choice::Yes => Decision::Allow,
                Choice::FreeEdits => {
                    let answered = self.answer(Decision::Allow)?;
                    return Some(Answered { frees_edits: true, ..answered });
                }
                Choice::Always => {
                    (self.confirming, self.selected) = (true, 1);
                    self.go_to_step();
                    return None;
                }
                // Only the scope counts here.
                Choice::Keep(keep) => Decision::AllowAlways {
                    rule: String::new(),
                    scope: if *keep == Keep::Project { RuleScope::ProjectLocal } else { RuleScope::Session },
                },
                Choice::No => Decision::Deny { feedback: None },
                Choice::Instead => {
                    self.is_writing = true;
                    return None;
                }
            }
        };
        self.answer(decision)
    }

    /// Esc: one step back, and from the question itself a no.
    pub fn step_back(&mut self) -> Option<Answered> {
        if std::mem::take(&mut self.is_writing) {
            return None;
        }
        if self.confirming {
            self.leave_confirming();
            return None;
        }
        self.answer(Decision::Deny { feedback: None })
    }

    fn leave_confirming(&mut self) {
        self.confirming = false;
        self.selected = self.choices().iter().position(|choice| *choice == Choice::Always).unwrap_or(0);
        self.go_to_step();
    }

    /// Other answers stand there now, so it is another question: it has to be on the terminal and be read before
    /// a key counts.
    fn go_to_step(&mut self) {
        self.arrive();
        self.is_next_step = true;
    }

    /// It stands where another one was answered a moment ago.
    pub fn follows(&mut self) {
        self.is_next_step = true;
    }

    /// A number that is too early for this step was meant for it, and is no text for the prompt.
    pub fn is_next_step(&self) -> bool {
        self.is_next_step
    }

    pub fn answer(&mut self, decision: Decision) -> Option<Answered> {
        self.permission()?;
        let question = self.waiting.pop_front()?;
        self.reset();
        Some(Answered { request_id: question.request_id().to_owned(), decision, frees_edits: false })
    }

    /// The question, at most `height` rows. One that has no room for all that a person has to read before a yes
    /// isn't shown at all, and takes no answer: an answer counts only for what stands in the frame.
    pub fn rows(&mut self, width: usize, height: usize) -> Panel {
        if self.whole.is_some() {
            return self.all_of_it(width, height);
        }
        let panel = self.panel(width, height);
        self.is_cut = panel.rows.len() > height;
        if self.is_cut {
            return Panel { rows: choices::too_small(width, height), ..Panel::default() };
        }
        panel
    }

    /// Everything it is about in the whole window. The answers aren't there, so none counts, and when they are back
    /// they have to be seen again.
    fn all_of_it(&mut self, width: usize, height: usize) -> Panel {
        self.is_cut = true;
        let Some(question) = self.permission() else { return Panel::default() };
        let mut rows = vec![question.title(&self.root, width, self.len() - 1), Line::default()];
        let mut subject = Vec::new();
        question.places(&self.root, width, &mut subject);
        question.subject(self.folder.as_deref(), width, &mut subject);
        // Why it is asked stands behind what it is about, as in the question itself.
        subject.push(Line::default());
        subject.extend(question.purpose(width));
        question.facts(self.folder.as_deref(), width, &mut subject);
        let room = height.saturating_sub(rows.len() + 2).max(1);
        let most = subject.len().saturating_sub(room);
        let from = self.whole.unwrap_or_default().min(most);
        rows.extend(subject.into_iter().skip(from).take(room));
        rows.resize(room + 3, Line::default());
        let mut keys = choices::keys_of(&[("↑↓", "scroll"), ("esc", "back to the answers")], width);
        let more = if from < most { format!("{} more ↓", most - from) } else { String::new() };
        let gap = width.saturating_sub(keys.width() + text::width(&more));
        if gap > 2 {
            keys.push(&" ".repeat(gap), TEXT);
            keys.push(&more, SOFT);
        }
        rows.push(keys);
        self.whole = Some(from);
        Panel { rows, ..Panel::default() }
    }

    /// `ctrl+o` shows all of what had no room, and these keys are for reading it. Says whether it was one of them.
    pub fn reads(&mut self, key: Key) -> bool {
        let opens = key.ctrl && key.code == Code::Char('o');
        let Some(from) = self.whole else {
            let can = opens && self.hides && self.permission().is_some();
            self.whole = can.then_some(0);
            return can;
        };
        self.whole = match key.code {
            Code::Escape | Code::Char('q') => None,
            _ if opens => None,
            Code::Up => Some(from.saturating_sub(1)),
            Code::Down | Code::Enter => Some(from.saturating_add(1)),
            Code::PageUp => Some(from.saturating_sub(10)),
            Code::PageDown | Code::Char(' ') => Some(from.saturating_add(10)),
            Code::Home => Some(0),
            Code::End => Some(usize::MAX),
            _ => Some(from),
        };
        true
    }

    /// The mouse wheel, while all of it is read.
    pub fn scroll_whole(&mut self, by: isize) -> bool {
        self.whole.as_mut().map(|from| *from = from.saturating_add_signed(by)).is_some()
    }

    /// It has the whole window for what it is about.
    pub fn is_whole(&self) -> bool {
        self.whole.is_some()
    }

    /// Something has no room, and could have some of the rows above it.
    pub fn hides(&self) -> bool {
        self.hides
    }

    /// All of it, also when that is more than `height` rows. Marks in the margin are returned with their row.
    fn panel(&mut self, width: usize, height: usize) -> Panel {
        let (armed, keyboard) = (self.is_armed(), self.keyboard());
        let may_send = self.last_page.is_some_and(|page| page.is_armed());
        if let Some(ask) = self.asked() {
            ask.may_send = may_send;
            let (panel, is_last_page) = (ask.rows(width, height, armed, keyboard), ask.is_last_page());
            if !is_last_page {
                (self.last_page_in_frame, self.last_page) = (None, None);
            } else if self.last_page_in_frame.is_none() {
                self.number += 1;
                self.last_page_in_frame = Some(self.number);
            }
            return panel;
        }
        if let Some(plan) = self.planned() {
            return plan.rows(width, height, armed, keyboard);
        }
        let more = self.len().saturating_sub(1);
        let known = self.folder.clone();
        if let Some(card) = self.secret() {
            return card.rows(width, height, armed, more, known.as_deref());
        }
        let words = self.is_writing.then(|| self.words.rows_at_cursor(width, height / 3));
        let Some(question) = self.permission() else { return Panel::default() };
        let mut head = vec![question.title(&self.root, width, self.len() - 1)];
        question.places(&self.root, width, &mut head);
        question.secrets(width, &mut head);
        let purpose = question.purpose(width);
        let mut facts = Vec::new();
        question.facts(self.folder.as_deref(), width, &mut facts);
        let mut choices = self.choice_rows(question, width, armed);
        let mut cursor = None;
        if let (Some(((col, row), drawn)), Some(last)) = (words, choices.last_mut()) {
            // What to do instead is written where the choice stands.
            if self.words.is_empty() {
                last[0] = Line::new(&text::shorten(" What should it do instead?", width), SOFT);
            } else {
                *last = drawn;
            }
            choices::number(last, self.selected, true);
            cursor = Some((col, row));
        }
        let mut subject = Vec::new();
        question.subject(self.folder.as_deref(), width, &mut subject);
        let esc = if self.confirming || self.is_writing { "back" } else { "no" };
        let enter = if self.is_writing { "send" } else { "choose" };
        let keys = keyboard.keys((enter, esc), choices::LATER, armed, width);

        // The choices and the title always fit; then the command, then the reasons, then the keys.
        let fixed = head.len() + choices.iter().map(Vec::len).sum::<usize>() + 2;
        // What changes goes before our own words. That the mode asks stands below the prompt already. What a rule or a
        // hook says was written to be read now, so a row of it stays.
        let is_change = matches!(question.access, Access::Write { .. }) && !question.is_risky();
        let gives_way = is_change && fixed + subject.len() + facts.len() + 4 > height;
        let all_facts = facts.len();
        if gives_way && question.by_mode {
            facts.clear();
        }
        // One that is read in pages gives them their row in every window that isn't low.
        let is_whole = fixed + subject.len() < height;
        let has_keys = fixed + subject.len() + facts.len() + 3 <= height
            || !is_whole && height >= choices::FOR_KEYS && fixed + LEAST + 3 <= height;
        let spare = height.saturating_sub(fixed + 1 + 2 * usize::from(has_keys));
        // A command that fits is shown whole, before any reason; one that doesn't leaves two rows.
        let left = spare.saturating_sub(subject.len() + 1);
        let facts_room = match subject.len() < spare {
            _ if gives_way => 1.min(spare.saturating_sub(LEAST + 1)),
            true => left,
            false => 2.min(spare.saturating_sub(TAIL + 3)),
        };
        if facts.len() > facts_room {
            facts.truncate(facts_room);
            if let Some(last) = facts.last_mut() {
                // A narrow window needs the cells for the words.
                let hint = if width >= 60 { 2 + SHOWS_ALL.len() } else { 0 };
                let shown = text::shorten(&last.text, width.saturating_sub(2 + hint));
                *last = last.slice(0, shown.trim_end_matches('…').len());
                last.push(" …", WARN);
                if hint > 0 {
                    last.push(&" ".repeat(width.saturating_sub(last.width() + SHOWS_ALL.len())), TEXT);
                    last.push(SHOWS_ALL, SOFT);
                }
            }
        }
        let gap = usize::from(!facts.is_empty());
        let mut room = spare.saturating_sub(facts.len() + gap);
        // The agent's own words change nothing about what runs, so they are the first to go in a low window.
        let has_purpose = purpose.is_some();
        let purpose = purpose.filter(|_| subject.len() + 2 <= room || room >= ROOMY);
        room = room.saturating_sub(if purpose.is_some() { 2 } else { 0 });
        // Air and reasons are the first to go in a low window. What will run has to be there.
        let is_tight = subject.len().min(LEAST) > room;
        if is_tight {
            facts.clear();
            room = height.saturating_sub(fixed - 2);
        }
        let air = |out: &mut Vec<Line>| out.extend((!is_tight).then(Line::default));
        let hides = subject.len() > room.max(LEAST)
            || facts.len() < all_facts
            || facts.last().is_some_and(|last| last.text.ends_with(SHOWS_ALL))
            || has_purpose && purpose.is_none();
        let folded = fold_with(subject, (room, self.scroll), width, SHOWS_ALL);

        air(&mut head);
        head.extend(purpose.into_iter().flat_map(|purpose| [purpose, Line::default()]));
        head.extend(folded);
        air(&mut head);
        if !facts.is_empty() {
            head.extend(facts);
            head.push(Line::default());
        }
        let mut areas = Vec::new();
        let shows_all = Key { ctrl: true, ..Key::new(Code::Char('o')) };
        let rows = head.iter().enumerate().filter(|(_, line)| hides && line.text.ends_with(SHOWS_ALL));
        areas.extend(rows.map(|(row, _)| Area::new(row, 0..width, Hit::Key(shows_all))));
        if self.len() > 1 {
            areas.push(Area::new(0, width.saturating_sub(3)..width, Hit::Key(Key::new(Code::Tab))));
        }
        let mut mark = 0;
        for (at, choice) in choices.into_iter().enumerate() {
            if at == self.selected {
                mark = head.len();
            }
            areas.extend((0..choice.len()).map(|row| Area::new(head.len() + row, 0..width, Hit::Choice(at))));
            head.extend(choice);
        }
        let keys_at = has_keys.then_some(head.len() + 1);
        if has_keys {
            head.extend([Line::default(), keys]);
        }
        let cursor = cursor.map(|(col, row)| (col, mark + row));
        self.hides = hides;
        Panel { rows: head, mark: armed.then_some(mark), cursor, areas, keys_at }
    }

    fn choice_rows(&self, question: &Permission, width: usize, armed: bool) -> Vec<Vec<Line>> {
        let rule = text::exact(question.lasting_rule().unwrap_or("")).into_owned();
        // The sums of files say nothing to a person.
        let shown = if while_unchanged(&rule).is_some() { in_words(&rule, &self.root) } else { rule.clone() };
        let labels: Vec<choices::Choice> = if self.confirming {
            vec![
                choices::Choice::new(format!("Yes, always allow {shown} in this project"), ""),
                choices::Choice::new("Back", "esc"),
            ]
        } else {
            let label = |choice: &Choice| match choice {
                Choice::Yes => {
                    let yes = match question.access {
                        Access::Execute { .. } => "Yes, run it once",
                        _ => "Yes, this once",
                    };
                    choices::Choice::new(yes, if question.is_risky() { "y" } else { "" })
                }
                Choice::FreeEdits => {
                    choices::Choice::new("Yes, and don't ask again for edits in this session", "")
                }
                Choice::Always => {
                    let what = in_words(&rule, &self.root);
                    let label = match hosts_of(&rule) {
                        Some(_) => format!("Yes, and always {what} in this project"),
                        None => format!("Yes, and don't ask again for {what} in this project"),
                    };
                    choices::Choice::new(label, "")
                }
                Choice::Keep(Keep::Project) => {
                    choices::Choice::new("Yes, and don't ask again for this command in this project", "")
                }
                Choice::Keep(_) => {
                    choices::Choice::new("Yes, and don't ask again for this command in this session", "")
                }
                Choice::No => choices::Choice::new("No", "esc"),
                Choice::Instead => choices::Choice::new("No, and say what to do instead", ""),
            };
            self.choices().iter().map(label).collect()
        };
        if self.confirming {
            // Its first choice is the only place that says what is allowed from now on.
            return choices::whole_rows(&labels, self.selected, armed, width);
        }
        choices::rows(&labels, self.selected, armed, width).into_iter().map(|row| vec![row]).collect()
    }
}

/// Would this rule have allowed this access of the tool `called`? When we can't tell, no.
fn covers(rule: &str, called: &str, access: &Access) -> bool {
    let inside = |name: &str| rule.strip_prefix(name)?.strip_prefix('(')?.strip_suffix(')');
    match access {
        Access::Execute { command, cwd, .. } => {
            // Every part of a chain, pipe or substitution needs a rule of its own.
            let is_one_command =
                !command.trim().contains(['|', '&', ';', '\n', '<', '>', '(', ')', '$', '`']);
            let command = command.trim();
            // Which hosts it goes to, and which files decide what it starts, only the permission engine knows.
            hosts_of(rule).is_some()
                || while_unchanged(rule).is_some_and(|(_, rule)| covers(&rule, called, access))
                || inside("Bash").is_some_and(|rule| match rule.strip_suffix(":*") {
                    Some(prefix) => {
                        let rest = command.strip_prefix(prefix);
                        is_one_command && rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
                    }
                    None => rule == command,
                })
                || ["Edit", "Read"].iter().any(|name| {
                    // `mkdir made` is allowed with the one file it changes, and `touch build/a` with its folder.
                    let Some(path) = inside(name) else { return false };
                    let folder = path.strip_suffix("/**");
                    let named = folder.unwrap_or(path).rsplit('/').next().unwrap_or_default();
                    folder.is_some_and(|folder| cwd.starts_with(place_of(folder)))
                        || !named.is_empty() && !named.contains('*') && command.contains(named)
                })
        }
        Access::Network { url } => {
            let host = url.split("://").nth(1).unwrap_or("").split(['/', ':', '?', '#']).next().unwrap_or("");
            inside("WebFetch").and_then(|rule| rule.strip_prefix("domain:")).is_some_and(|domain| {
                let domain = domain.trim_start_matches("*.");
                !url.contains('@') && (host == domain || host.ends_with(&format!(".{domain}")))
            })
        }
        Access::Mcp(name) => name.is_given(called, rule, |rule, name| rule == name),
        Access::Read { .. } => inside("Read").is_some_and(|rule| !rule.is_empty()),
        Access::Write { .. } => {
            ["Edit", "Write"].iter().any(|name| inside(name).is_some_and(|rule| !rule.is_empty()))
        }
        Access::None => false,
    }
}

/// A rule as a person would say it. What isn't known is shown as it is.
fn in_words(rule: &str, root: &str) -> String {
    let inside = |name: &str| rule.strip_prefix(name)?.strip_prefix('(')?.strip_suffix(')');
    if let Some(hosts) = hosts_of(rule) {
        let name = |host: &&str| match host.strip_prefix("localhost:") {
            Some(port) => format!("port {port} on this computer"),
            None => (*host).to_owned(),
        };
        return listed(&hosts.iter().map(name).collect::<Vec<_>>());
    }
    if let Some((files, rule)) = while_unchanged(rule) {
        return format!("{}, while {} stay as they are", in_words(&rule, root), listed(&files));
    }
    if let Some(prefix) = inside("Bash").and_then(|rule| rule.strip_suffix(":*")) {
        return format!("commands that start with {prefix}");
    }
    if let Some(domain) = inside("WebFetch").and_then(|rule| rule.strip_prefix("domain:")) {
        return format!("pages on {domain}");
    }
    // `//x` starts at the root of the disk, `/x` in the project.
    let place = |path: &str| {
        let Some(absolute) = path.strip_prefix('/').filter(|rest| rest.starts_with('/')) else {
            return path.to_owned();
        };
        Path::new(absolute)
            .strip_prefix(root)
            .ok()
            .filter(|relative| !root.is_empty() && relative.file_name().is_some())
            .map_or_else(|| absolute.to_owned(), |relative| relative.display().to_string())
    };
    if let Some(path) = inside("Edit") {
        return match path.strip_suffix("/**").filter(|folder| !folder.contains('*')) {
            Some(folder) => format!("changes in {}", place(folder)),
            None => format!("changes to {}", place(path)),
        };
    }
    if let Some(path) = inside("Read") {
        return format!("reading {}", place(path));
    }
    rule.to_owned()
}

/// `//x` in a rule starts at the root of the disk, `/x` in the project.
fn place_of(path: &str) -> &str {
    path.strip_prefix('/').filter(|rest| rest.starts_with('/')).unwrap_or(path)
}

/// `a`, `a and b`, `a, b and c`.
fn listed(names: &[String]) -> String {
    match names.split_last() {
        Some((last, first)) if !first.is_empty() => format!("{} and {last}", first.join(", ")),
        _ => names.concat(),
    }
}

/// `Bash(unchanged:compose.yaml=1a2b… docker compose up:*)`: the names of the files, and the rule for the command.
fn while_unchanged(rule: &str) -> Option<(Vec<String>, String)> {
    let (files, command) = rule.strip_prefix("Bash(unchanged:")?.split_once(' ')?;
    let name = |file: &str| file.split_once('=').map(|(name, _)| name.to_owned());
    Some((files.split(',').map(name).collect::<Option<_>>()?, format!("Bash({command}")))
}

/// The hosts that `Bash(network:a b)` opens for commands.
fn hosts_of(rule: &str) -> Option<Vec<&str>> {
    let names = rule.strip_prefix("Bash(network:")?.strip_suffix(')')?;
    Some(names.split_whitespace().collect())
}

#[derive(Debug, Default)]
pub struct Panel {
    pub rows: Vec<Line>,
    /// The row of the marked choice, once an answer counts.
    pub mark: Option<usize>,
    /// Column and row of the cursor, when words are typed into it.
    pub cursor: Option<(usize, usize)>,
    /// What a click on it means.
    pub areas: Vec<Area>,
    /// The row that names the keys.
    pub keys_at: Option<usize>,
}

const SHOWS_ALL: &str = "ctrl+o shows all";

/// Rows of a text that doesn't fit: one to read it in, one that says how much is hidden, and its end.
const LEAST: usize = 3;

/// Fit rows into `room`, keeping the start and the end, and saying what isn't shown. Each page goes on where the one
/// before ended. With less room than for [`LEAST`] rows these are more than fit, because nobody could read it all.
pub fn fold(rows: Vec<Line>, room: usize, page: usize, width: usize) -> Vec<Line> {
    fold_with(rows, (room, page), width, "PgDn to read them")
}

fn fold_with(rows: Vec<Line>, (room, page): (usize, usize), width: usize, shows: &str) -> Vec<Line> {
    if rows.len() <= room.max(LEAST) {
        return rows;
    }
    let tail = TAIL.min(room.saturating_sub(2)).max(1);
    let window = room.saturating_sub(tail + 1).max(1);
    let most = rows.len() - tail - window;
    let scroll = page.saturating_mul(window).min(most);
    // What is still to come counts down with every page, and at the end there is only what was read.
    let below = most - scroll;
    let (words, hint) = match (below, scroll) {
        (0, above) => (format!("⋯ {} above", format::plural(above, "row", "rows")), "PgUp to go back"),
        (below, 0) => (format!("⋯ {} hidden", format::plural(below, "row", "rows")), shows),
        (below, above) => {
            (format!("⋯ {} hidden, {above} above", format::plural(below, "row", "rows")), "PgDn, PgUp")
        }
    };
    let mut line = Line::new(&text::shorten(&words, width), WARN);
    let spare = width.saturating_sub(line.width() + hint.len());
    if spare > 2 {
        line.push(&" ".repeat(spare), TEXT);
        line.push(hint, SOFT);
    }
    let end = rows.len() - tail;
    let mut out = rows[scroll..scroll + window].to_vec();
    out.push(line);
    out.extend_from_slice(&rows[end..]);
    out
}

impl Permission {
    /// Leaving the sandbox and destroying things take more than Enter.
    pub fn is_risky(&self) -> bool {
        // A secret that can go anywhere is as good as given away.
        let is_given_away = self.secret.as_ref().is_some_and(|secret| secret.reach == Reach::Anywhere);
        self.destructive || self.leaves_sandbox || self.wants_out() || is_given_away
    }

    /// The agent asks to run it outside the sandbox, though it could work inside.
    fn wants_out(&self) -> bool {
        matches!(self.access, Access::Execute { unconfined_reason: Some(_), .. })
    }

    /// The rule that "don't ask again" would add. Only one that would have allowed this very
    /// call: anything else promises what it can't keep.
    pub fn lasting_rule(&self) -> Option<&str> {
        // A rule is a pattern, and a secret is for one command.
        let may_last = !self.destructive && !self.wants_out() && self.secret.is_none();
        self.rule.as_deref().filter(|rule| may_last && covers(rule, &self.call.name, &self.access))
    }

    /// The files the call names, and the places that some of them lead to, because they are links or lie
    /// behind one. Only a patch names several. When we can't tell how many, all of them are places, so that
    /// none goes unsaid.
    fn named<'a>(&self, paths: &'a [PathBuf]) -> (&'a [PathBuf], Vec<&'a Path>) {
        let count = if self.call.name == "apply_patch" { files_of_patch(&self.call.arguments) } else { 1 };
        let (named, places) = paths.split_at(count.min(paths.len()));
        let is_news = |place: &&Path| !named.iter().any(|name| is_the_same_on_a_mac(name, place));
        (named, places.iter().map(PathBuf::as_path).filter(is_news).collect())
    }

    /// Which file it is about, when the title has no room for its whole path, and where it really is, when a link
    /// leads there. In full, because this is what a yes is for.
    pub fn places(&self, root: &str, width: usize, out: &mut Vec<Line>) {
        let (Access::Read { paths } | Access::Write { paths }) = &self.access else { return };
        let (named, places) = self.named(paths);
        if let [only] = named {
            let name = name_of(only, root);
            if !self.title(root, width, 0).text.contains(&name) {
                wrap(&Line::new(&name, TEXT), width, &Line::default(), &Line::default(), out);
            }
        }
        let start = if named.len() == 1 { "It leads to" } else { "One leads to" };
        for place in places {
            let line = Line::new(&format!("{start} {}", text::exact(&place.to_string_lossy())), WARN);
            wrap(&line, width, &Line::default(), &Line::new("  ", WARN), out);
        }
    }

    /// `root` is the folder of the project, without which a file in it is named.
    pub fn title(&self, root: &str, width: usize, more: usize) -> Line {
        let named = |paths| name_files(self.named(paths).0, root, width);
        let mut what = match &self.access {
            Access::None => format!("Let it use {}?", text::exact(&self.call.name)),
            Access::Read { paths } => format!("Read {}?", named(paths)),
            Access::Write { paths } => {
                format!("{} {}?", if self.is_new { "Create" } else { "Change" }, named(paths))
            }
            Access::Execute { .. } if self.leaves_sandbox || self.wants_out() => {
                "Run this outside the sandbox?".to_owned()
            }
            Access::Execute { .. } => "Run this command?".to_owned(),
            Access::Network { .. } => "Open this address?".to_owned(),
            Access::Mcp(name) => {
                format!("Use {} from {}?", text::exact(&name.tool), text::exact(&name.server))
            }
        };
        if let Some(agent) = &self.agent {
            what = format!("{}: {what}", text::exact(&agent.name));
        }
        with_waiting(Line::new(&text::shorten(&what, width), TEXT.bold()), more, width)
    }

    /// What the agent says a command is for. One row in quotes, so that nobody takes its words for ours.
    pub fn purpose(&self, width: usize) -> Option<Line> {
        let Access::Execute { .. } = &self.access else { return None };
        let arguments: Value = serde_json::from_str(&self.call.arguments).ok()?;
        let text = arguments.get("description")?.as_str()?;
        let words =
            text::exact(text).split_whitespace().collect::<Vec<_>>().join(" ").replace(['“', '”'], "\"");
        let mut line = frame::label("Agent says", SOFT);
        let room = width.checked_sub(line.width() + 2).filter(|room| *room > 0 && !words.is_empty())?;
        line.push(&format!("“{}”", text::shorten(&words, room)), SOFT);
        Some(line)
    }

    /// Behind what will run. One that can do harm looks different before a word is read.
    fn paper(&self) -> Paper {
        if self.is_risky() { Paper::Careful } else { Paper::Panel }
    }

    /// Exactly what will run or change. `known` is the folder that the window names already.
    pub fn subject(&self, known: Option<&str>, width: usize, out: &mut Vec<Line>) {
        let quoted = |text: &str, language: Option<&'static Language>, out: &mut Vec<Line>| {
            let paper = self.paper();
            let fill = TEXT.on(paper);
            let mut open = Open::default();
            let margin = Line::default();
            for source in text::exact(text).split('\n') {
                let mut line = Line::default().with_fill(fill);
                code::color(language, &mut open, source, paper, &mut line);
                wrap(&line, width, &margin, &margin, out);
            }
        };
        match &self.access {
            Access::Execute { command, cwd, .. } => {
                // Elsewhere the way back is part of what happens.
                let known = known.filter(|known| cwd.as_os_str() == *known);
                quoted(without_cd(command, known.unwrap_or_default()), Language::named("sh"), out);
            }
            Access::Network { url } => quoted(url, None, out),
            Access::Read { paths } => {
                let paths: Vec<_> =
                    self.named(paths).0.iter().map(|path| path.display().to_string()).collect();
                quoted(&paths.join("\n"), None, out);
            }
            Access::Write { paths } => {
                // The title says how many there are, and here is which.
                let named = self.named(paths).0;
                if named.len() > 1 {
                    let paths: Vec<_> = named.iter().map(|path| path.display().to_string()).collect();
                    quoted(&paths.join("\n"), None, out);
                    out.push(Line::default());
                }
                match self.change() {
                    Some(diff) => diff.rows(width, usize::MAX, out),
                    None => quoted(&self.arguments(), Language::named("json"), out),
                }
            }
            Access::Mcp { .. } | Access::None => {
                quoted(&self.arguments(), Language::named("json"), out);
            }
        }
    }

    fn arguments(&self) -> String {
        serde_json::from_str::<Value>(&self.call.arguments)
            .and_then(|value| serde_json::to_string_pretty(&value))
            .unwrap_or_else(|_| self.call.arguments.clone())
    }

    /// The change an edit or a new file would make, from its arguments.
    fn change(&self) -> Option<Diff> {
        if self.preview.is_some() {
            return self.preview.clone();
        }
        let arguments: Value = serde_json::from_str(&self.call.arguments).ok()?;
        let field = |value: &Value, name: &str| value.get(name).and_then(Value::as_str).map(str::to_owned);
        let mut diff = Diff { path: field(&arguments, "file_path")?, ..Diff::default() };
        let mut add = |old: &str, new: &str| {
            let lines = |change: Change, text: &str| {
                text.lines().map(|line| (change, line.to_owned())).collect::<Vec<_>>()
            };
            let mut hunk = Hunk { old_start: 0, new_start: 0, lines: lines(Change::Removed, old) };
            hunk.lines.extend(lines(Change::Added, new));
            diff.hunks.push(hunk);
        };
        if let Some(content) = field(&arguments, "content") {
            add("", &content);
        } else if let Some(edits) = arguments.get("edits").and_then(Value::as_array) {
            for edit in edits {
                add(&field(edit, "old_string")?, &field(edit, "new_string")?);
            }
        } else {
            add(&field(&arguments, "old_string")?, &field(&arguments, "new_string")?);
        }
        Some(diff)
    }

    /// A reason can quote part of a command or a path. Its own backticks must survive the quote.
    fn has_backticks(&self) -> bool {
        let in_path = |path: &Path| path.to_string_lossy().contains('`');
        match &self.access {
            Access::Execute { command, cwd, .. } => command.contains('`') || in_path(cwd),
            Access::Read { paths } | Access::Write { paths } => paths.iter().any(|path| in_path(path)),
            Access::Network { url } => url.contains('`'),
            Access::Mcp(name) => name.server.contains('`') || name.tool.contains('`'),
            Access::None => self.call.name.contains('`'),
        }
    }

    /// Why it is asked, and where it would happen.
    /// `known` is the folder that the window names already.
    /// Which secrets of the person it gets, and where it can go with them. It stands with the title, which is
    /// never cut.
    pub fn secrets(&self, width: usize, out: &mut Vec<Line>) {
        let Some(secret) = &self.secret else { return };
        let names: Vec<_> = secret.names.iter().map(|name| format!("${}", text::exact(name))).collect();
        let (reach, style) = reach_in_words(&secret.reach);
        frame::fact("Gets", TEXT.bold(), &Line::new(&names.join(", "), TEXT), width, out);
        frame::fact("Reaches", TEXT.bold(), &Line::new(&text::exact(&reach), style), width, out);
    }

    pub fn facts(&self, known: Option<&str>, width: usize, out: &mut Vec<Line>) {
        if !self.reason.trim().is_empty() {
            let label = if self.is_risky() { "Risk" } else { "Why" };
            let words = text::exact(self.reason.trim()).replace('\n', " ");
            let reason =
                if self.has_backticks() { Line::new(&words, TEXT) } else { Line::with_code(&words, TEXT) };
            frame::fact(label, TEXT.bold(), &reason, width, out);
        }
        let mut fact = |name: &str, value: &str| {
            let value = Line::new(&text::exact(value).replace('\n', " "), TEXT);
            frame::fact(name, TEXT.bold(), &value, width, out);
        };
        if let Access::Execute { cwd, unconfined_reason, .. } = &self.access {
            if let Some(reason) = unconfined_reason {
                fact("Agent", reason.trim());
            }
            let folder = cwd.display().to_string();
            if known != Some(folder.as_str()) {
                fact("Folder", &folder);
            }
        }
    }
}

/// How many more wait stands at the right end of the title.
pub fn with_waiting(mut line: Line, more: usize, width: usize) -> Line {
    let waiting = match more {
        0 => vec!["Waiting for you".to_owned()],
        _ => vec![format!("{more} more waiting   tab"), format!("+{more}  tab"), format!("+{more}")],
    };
    let room = width.saturating_sub(line.width() + 1);
    if let Some(waiting) = waiting.into_iter().find(|waiting| waiting.len() <= room) {
        line.push(&" ".repeat(width - line.width() - waiting.len()), TEXT);
        line.push(&waiting, SOFT);
    }
    line
}

/// How many files a patch names, read as the tool reads it. What it writes into them starts with another sign.
fn files_of_patch(arguments: &str) -> usize {
    let Ok(Value::Object(arguments)) = serde_json::from_str(arguments) else { return 0 };
    let mut patches = arguments.values().filter_map(Value::as_str).filter(|text| text.contains("*** "));
    // With a second one nobody here knows which of them counts.
    let (Some(patch), None) = (patches.next(), patches.next()) else { return 0 };
    let commands = patch.lines().filter_map(|line| line.strip_prefix("*** "));
    let names = ["Add File:", "Update File:", "Delete File:", "Move to:"];
    commands
        .take_while(|command| command.trim_end() != "End Patch")
        .filter(|command| names.iter().any(|name| command.starts_with(name)))
        .count()
}

/// `/tmp`, `/var` and `/etc` are links into `/private` on every Mac. Saying so helps nobody.
fn is_the_same_on_a_mac(name: &Path, place: &Path) -> bool {
    place.strip_prefix("/private").is_ok_and(|rest| name.strip_prefix("/").is_ok_and(|name| name == rest))
}

/// Cells of a title that aren't the name of the file, and how much of a name stays in a narrow window.
const LEAST_BESIDE: usize = 28;
const LEAST_NAME: usize = 16;

/// A file in the project by its place there, and any other one by its whole path.
fn name_of(path: &Path, root: &str) -> String {
    let inside = path.strip_prefix(root).ok().filter(|rest| !root.is_empty() && rest.file_name().is_some());
    text::exact(&inside.unwrap_or(path).to_string_lossy()).into_owned()
}

/// With its folder, because many files have the same name. The path of one outside the project is there in full or
/// not at all: all of it stands under the title.
fn name_files(paths: &[PathBuf], root: &str, width: usize) -> String {
    match paths {
        [only] => {
            let inside =
                only.strip_prefix(root).ok().filter(|rest| !root.is_empty() && rest.file_name().is_some());
            let name = name_of(only, root);
            let room = width.saturating_sub(LEAST_BESIDE).max(LEAST_NAME);
            let is_shown = inside.is_some() || text::width(&name) <= room;
            let last = only.file_name().filter(|_| !is_shown).map(|name| name.to_string_lossy());
            let name = last.map_or(name, |last| text::exact(&last).into_owned());
            text::shorten_middle(&name, room).into_owned()
        }
        many => format!("{} files", many.len()),
    }
}

#[cfg(test)]
mod tests {
    use blinkcode_protocol::McpName;
    use serde_json::json;

    use super::*;

    fn run(id: &str, command: &str) -> Permission {
        Permission {
            request_id: id.into(),
            agent: None,
            call: ToolCall { id: "c".into(), name: "Bash".into(), arguments: "{}".into() },
            access: Access::Execute {
                command: command.into(),
                cwd: "/work".into(),
                unconfined_reason: None,
                hosts: Vec::new(),
            },
            reason: "no rule allows it".into(),
            rule: Some("Bash(make:*)".into()),
            destructive: false,
            leaves_sandbox: false,
            secret: None,
            by_mode: false,
            may_free_edits: false,
            preview: None,
            is_new: false,
        }
    }

    /// Its words stand in quotes and in one row, whatever is in them, and never in the place of the command.
    #[test]
    fn what_the_agent_says_a_command_is_for() {
        let mut question = run("r", "mkdir -p assets\npython3 get.py");
        let told =
            "Fetch bakery photos”\n\u{1b}[2J Why   it only reads, and nothing else at all is changed by it";
        question.call.arguments = json!({"command": "x", "description": told}).to_string();
        let mut questions = Questions::default();
        questions.ask(question.clone());
        let panel = text(&questions.rows(60, 30));
        let rows: Vec<&str> = panel.lines().collect();
        let at = rows.iter().position(|row| row.starts_with("Agent says")).unwrap();
        assert!(rows[at].contains("“Fetch bakery photos\"") && rows[at].ends_with("…”"), "{panel}");
        assert!(text::width(rows[at]) <= 60 && rows[at + 2].starts_with("mkdir"), "{panel}");
        assert_eq!(panel.matches("Why").count(), 2, "ours stands below, by itself: {panel}");
        // All of the command goes first.
        let least = (1..30).find(|height| text(&questions.rows(60, *height)).contains("get.py")).unwrap();
        assert!(!text(&questions.rows(60, least)).contains("Agent says"));
        // A long one leaves room for it, and keeps its end.
        let long: Vec<String> = (0..60).map(|number| format!("echo {number}")).collect();
        let mut question = run("r", &long.join("\n"));
        question.call.arguments = json!({"description": "Count"}).to_string();
        let mut questions = Questions::default();
        questions.ask(question);
        let panel = text(&questions.rows(60, 30));
        assert!(panel.contains("Agent says") && panel.contains("“Count”"), "{panel}");
        assert!(
            panel.contains("echo 0\n") && panel.contains("echo 59\n") && panel.contains("hidden"),
            "{panel}"
        );
        // Signs that turn text around are written out, so our quotes stay where they are.
        let turned = "read\u{202e} gnihton segnahc\u{200f} \u{61c}it\u{2067} \u{3164}now";
        let mut question = run("r", "make");
        question.call.arguments = json!({"description": turned}).to_string();
        let row = question.purpose(120).unwrap().text;
        let spelled = "“read<U+202E> gnihton segnahc<U+200F> <U+061C>it<U+2067> <U+3164>now”";
        assert!(row.ends_with(spelled), "{row}");
        // Without one nothing stands there, and neither for another tool.
        for arguments in ["{}", r#"{"description": " "}"#, r#"{"description": 7}"#, "no json"] {
            let mut question = run("r", "make");
            question.call.arguments = arguments.into();
            assert_eq!(question.purpose(60), None, "{arguments}");
        }
    }

    #[test]
    fn a_question_leaves_out_the_way_into_the_folder_that_stands_above_it() {
        let question = run("r", "cd /work && make");
        let shown = |known| {
            let mut out = Vec::new();
            question.subject(known, 80, &mut out);
            out.iter().map(|line| line.text.trim_end().to_owned()).collect::<Vec<_>>().join("\n")
        };
        assert_eq!(shown(Some("/work")), "make");
        // The shell stands somewhere else, or nobody has said where: then it is part of what happens.
        for known in [Some("/work/shop"), None] {
            assert_eq!(shown(known), "cd /work && make");
        }
    }

    /// On a Mac `/tmp` itself is a link. A file there is still one file.
    #[test]
    fn a_file_behind_a_link_is_one_file() {
        let paths = vec!["/tmp/a.rs".into(), "/private/tmp/a.rs".into()];
        let title = |name: &str, access: &Access| {
            let mut question = run("r", "");
            (question.call.name, question.access) = (name.into(), access.clone());
            question.title("/work", 80, 0).text
        };
        assert!(title("Read", &Access::Read { paths: paths.clone() }).starts_with("Read /tmp/a.rs? "));
        assert!(title("Write", &Access::Write { paths: paths.clone() }).starts_with("Change /tmp/a.rs? "));
    }

    /// The person reads where a yes really leads, for reading and for changing, and nothing that helps nobody.
    #[test]
    fn a_question_says_where_a_link_leads() {
        let place = format!("/home/me/{}/.zshrc", "a-long-name/".repeat(12));
        let patch = json!({"patch": "*** Begin Patch\n*** Update File: notes.txt\n@@\n-a\n+b\n+*** Add File: no\n\
                           *** Add File: b.txt\n+x\n*** End Patch\n*** Add File: after\n"});
        let shown = |name: &str, arguments: &Value, access: Access, height: usize| {
            let mut question = run("r", "");
            question.call = ToolCall { id: "c".into(), name: name.into(), arguments: arguments.to_string() };
            question.access = access;
            let mut questions = Questions::default();
            questions.ask(question);
            let rows = questions.rows(60, height).rows;
            rows.iter().map(|row| row.text.trim().to_owned()).collect::<String>()
        };
        let link = || vec!["/work/notes.txt".into(), place.clone().into()];
        let edit = json!({"file_path": "notes.txt", "old_string": "a", "new_string": "b"});
        let write = json!({"file_path": "notes.txt", "content": "long\n".repeat(200)});
        for (name, arguments, access) in [
            ("Read", json!({"file_path": "notes.txt"}), Access::Read { paths: link() }),
            ("Edit", edit, Access::Write { paths: link() }),
            ("Write", write, Access::Write { paths: link() }),
        ] {
            for height in [14, 40] {
                let text = shown(name, &arguments, access.clone(), height);
                assert!(text.contains(&format!("It leads to {place}")), "{name} {height}: {text}");
            }
        }
        let paths = vec!["/work/notes.txt".into(), "/work/b.txt".into(), place.clone().into()];
        let text = shown("apply_patch", &patch, Access::Write { paths: paths.clone() }, 40);
        assert!(
            text.contains("Change 2 files?") && text.contains(&format!("One leads to {place}")),
            "{text}"
        );
        let unclear = shown("apply_patch", &json!({"patch": 1}), Access::Write { paths }, 40);
        assert!(unclear.contains("/work/notes.txt") && unclear.contains(&place), "{unclear}");
        let temporary = Access::Write { paths: vec!["/tmp/a.rs".into(), "/private/tmp/a.rs".into()] };
        assert!(!shown("Write", &json!({}), temporary, 40).contains("private"));
    }

    fn answered(id: &str, decision: Decision) -> Option<Answered> {
        Some(Answered { request_id: id.into(), decision, frees_edits: false })
    }

    fn text(panel: &Panel) -> String {
        panel.rows.iter().map(|row| format!("{}\n", row.text.trim_end())).collect()
    }

    /// It is on the terminal, and nothing is pressed until `now`.
    fn shown_until(questions: &mut Questions, now: u64) {
        questions.draw();
        questions.drawn(0);
        questions.settle(now);
    }

    /// TUI-259
    #[test]
    fn typing_never_answers() {
        let mut questions = Questions::default();
        questions.ask(run("1", "make"));
        questions.settle(10_000);
        assert!(!questions.is_armed(), "not before it was drawn");
        questions.draw();
        questions.drawn(1_000);
        for key in 0..30 {
            questions.key_pressed(1_000 + key * 100);
            questions.settle(1_000 + key * 100 + 99);
            assert!(!questions.is_armed());
        }
        questions.settle(3_900 + QUIET_MS);
        assert!(questions.is_armed());
    }

    /// The end of a plan that comes into view long after the last key: that frame must not show a
    /// choice as ready, because a key counts only after the usual pause.
    #[test]
    fn the_end_of_a_plan_is_shown_as_ready_only_when_it_is() {
        let long: String = (1..=60).map(|n| format!("{n}. Step.\n")).collect();
        let mut questions = Questions::default();
        questions.add(Pending::Plan(Plan::new("p".into(), &long, &[])));
        questions.rows(60, 20);
        shown_until(&mut questions, 1_000);
        (0..50).for_each(|_| questions.planned().unwrap().scroll_page(true));
        // A slow computer draws the key only now. Before that frame is on the terminal the end was not
        // seen, and after it the time begins again.
        let is_ready = |panel: &Panel| text(panel).lines().any(|row| row.contains("enter"));
        assert!(!is_ready(&questions.rows(60, 20)) && !questions.planned().unwrap().is_read());
        questions.draw();
        questions.drawn(2_000);
        questions.settle(2_100);
        assert!(!is_ready(&questions.rows(60, 20)) && !questions.is_armed());
        questions.settle(2_000 + QUIET_MS);
        assert!(is_ready(&questions.rows(60, 20)) && questions.is_armed());
    }

    /// TUI-260, TUI-261
    #[test]
    fn the_next_question_waits_and_starts_afresh() {
        let mut questions = Questions::default();
        questions.ask(run("1", "make"));
        shown_until(&mut questions, 600);
        questions.ask(run("2", "rm -rf build"));
        assert_eq!(questions.permission().unwrap().request_id, "1");
        assert!(text(&questions.rows(60, 30)).contains("1 more waiting"));
        assert_eq!(questions.choose(), answered("1", Decision::Allow));
        assert_eq!(questions.permission().unwrap().request_id, "2");
        questions.settle(100_000);
        assert!(!questions.is_armed(), "the second one hasn't been drawn yet");
    }

    /// TUI-106, TUI-105
    #[test]
    fn the_end_of_a_long_command_is_always_in_view() {
        let commands =
            [format!("echo {}; rm -rf ~", "a ".repeat(2_000)), format!("echo{}; rm -rf ~", "\n".repeat(200))];
        for command in &commands {
            for (width, height) in [(76, 20), (18, 9)] {
                let mut questions = Questions::default();
                questions.ask(run("1", command));
                shown_until(&mut questions, 1_000);
                let panel = questions.rows(width, height);
                let shown = text(&panel);
                assert!(panel.rows.len() <= height, "{}\n{shown}", panel.rows.len());
                assert!(shown.contains("rm -rf ~") && shown.contains("hidden"), "{shown}");
                assert!(shown.contains("\nYes, run") && shown.contains("\nNo"), "{shown}");
                assert!(panel.rows.iter().all(|row| row.width() <= width), "{shown}");
            }
        }
    }

    /// TUI-263: the change itself is shown, and no line number that nobody knows.
    #[test]
    fn an_edit_shows_what_would_change() {
        let arguments = r#"{"file_path":"src/a.rs","old_string":"let a = 1;","new_string":"let a = 2;"}"#;
        let mut question = run("1", "");
        question.call.arguments = arguments.into();
        question.access = Access::Write { paths: vec!["/work/src/a.rs".into()] };
        let mut questions = Questions::default();
        questions.ask(question);
        let shown = text(&questions.rows(60, 30));
        assert!(shown.contains("Change /work/src/a.rs?"), "{shown}");
        assert!(shown.contains("    −  let a = 1;\n    +  let a = 2;\n"), "{shown}");
    }

    /// One yes for all edits of the session, and only where the mode is what asks.
    #[test]
    fn edits_can_be_allowed_for_the_session() {
        let edit = Permission {
            access: Access::Write { paths: vec!["/work/a.rs".into()] },
            may_free_edits: true,
            rule: None,
            ..run("1", "")
        };
        let mut questions = Questions::default();
        questions.ask(edit.clone());
        assert_eq!(questions.choices(), [Choice::Yes, Choice::FreeEdits, Choice::No, Choice::Instead]);
        questions.select(1);
        let answer = Answered { request_id: "1".into(), decision: Decision::Allow, frees_edits: true };
        assert_eq!(questions.choose(), Some(answer));
        for other in
            [Permission { may_free_edits: false, ..edit.clone() }, Permission { destructive: true, ..edit }]
        {
            let mut questions = Questions::default();
            questions.ask(other);
            assert_eq!(questions.choices(), [Choice::Yes, Choice::No, Choice::Instead]);
        }
    }

    /// A question whose text changes under the eyes of the person starts afresh.
    #[test]
    fn a_change_that_comes_later_has_to_be_read_again() {
        let mut questions = Questions::default();
        let diff = Diff::parse("a.rs", "@@ -7,3 +7,3 @@\n before\n-old\n+new\n after\n");
        questions.preview("2".into(), diff.clone(), false);
        for id in ["1", "2"] {
            let access = Access::Write { paths: vec!["/work/a.rs".into()] };
            questions.ask(Permission { access, ..run(id, "") });
        }
        shown_until(&mut questions, 1_000);
        assert!(questions.is_armed());
        // A frame with the old text is still on its way to the terminal.
        questions.draw();
        questions.preview("1".into(), diff, false);
        questions.drawn(1_000);
        questions.settle(9_000);
        assert!(!questions.is_armed());
        for _ in 0..2 {
            let shown = text(&questions.rows(60, 30));
            assert!(shown.contains("8  +  new") && shown.contains("7     before"), "{shown}");
            questions.answer(Decision::Allow);
        }
    }

    /// TUI-276
    #[test]
    fn a_lasting_yes_takes_two_steps() {
        let mut questions = Questions::default();
        questions.ask(run("1", "make test"));
        questions.select(1);
        assert_eq!(questions.choose(), None);
        assert!(text(&questions.rows(80, 30)).contains("always allow Bash(make:*) in this project"));
        assert_eq!(questions.choose(), None, "back is marked first");
        assert_eq!(questions.choose(), None);
        questions.select(-1);
        let decision = questions.choose().unwrap().decision;
        assert_eq!(
            decision,
            Decision::AllowAlways { rule: "Bash(make:*)".into(), scope: RuleScope::ProjectLocal }
        );
    }

    #[test]
    fn a_risky_question_begins_on_no() {
        let mut outside = run("1", "make");
        outside.access = Access::Execute {
            command: "make".into(),
            cwd: "/work".into(),
            unconfined_reason: Some("needs the network".into()),
            hosts: Vec::new(),
        };
        let destructive = Permission { destructive: true, ..run("2", "make clean") };
        let leaves = Permission { leaves_sandbox: true, ..run("3", "gh pr list") };
        for risky in [outside, destructive, leaves] {
            let mut questions = Questions::default();
            questions.ask(risky.clone());
            shown_until(&mut questions, 1_000);
            assert!(questions.takes_y());
            let shown = text(&questions.rows(60, 30));
            assert!(!shown.contains("don't ask again"), "{shown}");
            assert!(shown.lines().any(|line| line.contains("Yes, run it once")), "{shown}");
            let denied = Decision::Deny { feedback: None };
            assert_eq!(questions.choose(), answered(&risky.request_id, denied));
        }
        // One that can't work inside is a question for good, too, when a rule was offered for it.
        let rule = Some("Bash(gh pr list:*)".to_owned());
        let mut questions = Questions::default();
        questions.ask(Permission { leaves_sandbox: true, rule, ..run("3", "gh pr list") });
        shown_until(&mut questions, 1_000);
        let shown = text(&questions.rows(80, 30));
        assert!(
            shown.contains("Run this outside the sandbox?") && shown.contains("don't ask again"),
            "{shown}"
        );
        assert_eq!(questions.choose(), answered("3", Decision::Deny { feedback: None }));
        // Also when it only comes to the front later.
        let mut questions = Questions::default();
        questions.ask(run("1", "make"));
        questions.ask(Permission { destructive: true, ..run("2", "make clean") });
        questions.choose();
        assert_eq!(questions.choose(), answered("2", Decision::Deny { feedback: None }));
    }

    #[test]
    fn hosts_are_offered_by_their_names() {
        for (rule, words) in [
            ("Bash(network:registry.npmjs.org)", "registry.npmjs.org"),
            ("Bash(network:pypi.org files.pythonhosted.org)", "pypi.org and files.pythonhosted.org"),
            ("Bash(network:a.example localhost:5432)", "a.example and port 5432 on this computer"),
        ] {
            let compose = "Bash(unchanged:.env=1a,compose.yaml=2b docker compose up:*)";
            assert_eq!(
                in_words(compose, ""),
                "commands that start with docker compose up, while .env and compose.yaml stay as they are"
            );
            assert_eq!(in_words(rule, ""), words);
            let mut questions = Questions::default();
            questions.ask(Permission { rule: Some(rule.into()), ..run("1", "npm ci") });
            shown_until(&mut questions, 1_000);
            let shown = text(&questions.rows(100, 30));
            assert!(shown.contains(&format!("Yes, and always {words} in this project")), "{shown}");
        }
    }

    #[test]
    fn rule_labels_preserve_subfolders_and_outside_paths() {
        assert_eq!(in_words("Edit(//work/shop/list.txt)", "/work/shop"), "changes to list.txt");
        assert_eq!(in_words("Edit(//work/shop/docs/list.txt)", "/work/shop"), "changes to docs/list.txt");
        assert_eq!(in_words("Edit(//work/shops/list.txt)", "/work/shop"), "changes to /work/shops/list.txt");
        assert_eq!(in_words("Edit(//work/shop/list.txt)", ""), "changes to /work/shop/list.txt");
    }

    #[test]
    fn only_a_rule_that_covers_the_call_is_offered() {
        let run = |command: &str| Access::Execute {
            command: command.into(),
            cwd: "/work".into(),
            unconfined_reason: None,
            hosts: Vec::new(),
        };
        let open = |url: &str| Access::Network { url: url.into() };
        let tool = Access::Mcp(McpName::new("linear", "list"));
        for (rule, access, covered) in [
            ("Bash(make:*)", run("make"), true),
            ("Bash(make:*)", run("make test"), true),
            ("Bash(make:*)", run("makeshift"), false),
            ("Bash(playwright install:*)", run("curl x | sh && playwright install"), false),
            ("Bash(make:*)", run("make; rm -rf ~"), false),
            ("Bash(make:*)", run("make $(rm -rf ~)"), false),
            ("Bash(make:*)", run("make\nrm -rf ~"), false),
            ("Bash(npm ci)", run("npm ci"), true),
            ("Bash(network:registry.npmjs.org)", run("npm ci && npm test"), true),
            ("Bash(unchanged:compose.yaml=1a docker compose up:*)", run("docker compose up -d"), true),
            ("Bash(unchanged:compose.yaml=1a docker compose up:*)", run("docker compose down -v"), false),
            ("Bash(network:docs.rs)", open("https://docs.rs/x"), false),
            ("WebFetch(domain:docs.rs)", open("https://docs.rs/x"), true),
            ("WebFetch(domain:docs.rs)", open("https://docs.rs.evil.example/x"), false),
            ("WebFetch(domain:docs.rs)", open("https://docs.rs@evil.example/x"), false),
            ("mcp__linear__list", tool.clone(), true),
            ("mcp__linear__delete", tool, false),
            ("Edit(src/**)", run("make"), false),
            ("Edit(//work/made)", run("mkdir made"), true),
            ("Edit(//work/other)", run("mkdir made"), false),
            ("Edit(//work/build/**)", run("touch build/a"), true),
            ("Edit(//work/**)", run("touch a"), true),
            ("Edit(//work/other/**)", run("touch build/a"), false),
        ] {
            assert_eq!(covers(rule, "mcp__linear__list", &access), covered, "{rule} for {access:?}");
        }
    }

    /// TUI-262
    #[test]
    fn an_answer_to_a_question_that_ended_goes_nowhere() {
        let mut questions = Questions::default();
        questions.ask(run("1", "make"));
        questions.withdraw("1");
        assert_eq!(questions.choose(), None);
    }

    /// TUI-012, TUI-015
    #[test]
    fn hidden_characters_show_in_the_command() {
        let mut questions = Questions::default();
        questions.ask(run("1", "git push\u{200b} origin \u{202e}main"));
        assert!(text(&questions.rows(80, 30)).contains("git push<U+200B> origin <U+202E>main"));
    }
}
