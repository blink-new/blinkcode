//! What each key does. The topmost thing on the screen gets it first.

use std::{cmp::Reverse, collections::HashSet};

use super::{prompts::Sent, *};
use blinkcode_protocol::message::BROUGHT;

use crate::{
    ask::Done,
    choices::Keyboard,
    commands::{Asked, BUILTINS, SessionWish},
    emoji,
    fuzzy::Nearness,
    history::Earlier,
    input::{Mouse, MouseKind},
    menu::{Fit, HEIGHT, Item, Kind, Menu},
    plan::Said,
    receipt, search,
};

/// How many rows the wheel moves when it turns by one notch.
pub(super) const NOTCH: usize = 3;
/// Nobody presses two keys within this time.
const BY_HAND_MS: u64 = 15;
/// A click that comes with the window to the front is meant for the window.
const CLICK_MS: u64 = 300;
/// More than this is a file, and not a command.
const LONGEST_COMMAND: usize = 16 * 1024;
/// A list of sessions has no more than this, so there may be more.
const MOST_FOUND: usize = 50;
/// How many files a list asks for.
pub const RESULTS: usize = 50;
/// Agents among the files, while nothing is typed behind `@`.
const MOST_AGENTS: usize = 3;
/// So many files stand before them, and both are in sight.
const FILES_FIRST: usize = HEIGHT - MOST_AGENTS;
/// Fewer letters than these begin a word in nearly every description.
const LEAST_ABOUT: usize = 3;
/// The level of a model for which nobody has chosen one.
pub const OWN_LEVEL: &str = "default";

impl App {
    pub fn input(&mut self, input: Input) {
        if matches!(input, Input::Key(_) | Input::Paste(_) | Input::Burst(_)) {
            self.is_answering = false;
            self.said.take_if(|(_, until)| *until == UNTIL_A_KEY);
            self.take_again();
            self.tell_questions();
        }
        // Writing moves nothing. Whatever else somebody does may have made the conversation shorter.
        if !matches!(
            input,
            Input::Key(Key { code: Code::Char(_) | Code::Backspace, ctrl: false, alt: false, .. })
        ) && !matches!(input, Input::Mouse(Mouse { kind: MouseKind::Move, .. }) | Input::Focus(_))
        {
            self.transcript.let_go();
        }
        match input {
            Input::Key(key) => self.key(key),
            Input::Paste(text) => self.paste(&text),
            Input::Burst(text) => self.burst(&text),
            Input::Mouse(mouse) => self.mouse(mouse),
            // Told again, it is no news, and nobody did anything.
            Input::Focus(is_front) if self.is_in_front == Some(is_front) => {}
            Input::Focus(is_front) => {
                self.questions.key_pressed(self.now);
                self.focused_at = is_front.then_some(self.now);
                self.is_in_front = Some(is_front);
                let was_away = self.away.take();
                if !is_front {
                    self.away = Some(Away::new(self.now));
                } else if let Some(words) = was_away.and_then(|away| away.in_words(self.now)) {
                    self.say(&words);
                    self.stays_until_a_key();
                }
            }
            Input::PasteKey => self.effects.push(Effect::TakeClipboard(self.shown_agent.clone())),
        }
        self.second = None;
    }

    fn key(&mut self, key: Key) {
        self.may_move = false;
        self.has_alt |= key.alt && matches!(key.code, Code::Char(_));
        if key.code != Code::Enter {
            // Only the very next Enter is the second one.
            self.confirmed_message = None;
        }
        if key.code != Code::Char('/') {
            self.answered = None;
        }
        (self.pointer, self.clicked) = (None, None);
        if self.is_leaving && key.code == Code::Enter && !key.shift && !key.alt {
            return self.say("One moment: what you write goes along");
        }
        // A question goes before it, and its keys are for that.
        if let Some(action) = self.rekeying.take().filter(|_| self.questions.is_empty()) {
            return self.new_key(action, key);
        }
        match self.shortcuts.press(key, self.now) {
            Taken::Key(mapped) => self.dispatch_key(mapped, mapped != key),
            Taken::Command(command) => {
                self.type_command(&command);
                self.menu = None;
                self.send();
            }
            Taken::Wait(next) => {
                let next: Vec<_> =
                    next.iter().map(|(key, does)| format!("{key} {}", key_name(does))).collect();
                self.say(&format!("Next: {}", next.join("   ")));
            }
            Taken::Nothing => self.said = None,
        }
    }

    /// The key that was asked for with `/keys`.
    fn new_key(&mut self, action: &'static str, key: Key) {
        if key.code == Code::Escape {
            return self.say("Shortcuts unchanged");
        }
        match shortcuts::may_change(key) {
            Ok(key) => self.effects.push(Effect::SaveKey { key, action }),
            Err(why) => {
                self.rekeying = Some(action);
                self.say(&format!("{why}. Another one, or esc"));
            }
        }
    }

    pub(super) fn known_key(&mut self, key: Key) {
        self.dispatch_key(key, false);
    }

    fn dispatch_key(&mut self, key: Key, rebound: bool) {
        self.asked_for_older = false;
        if key.code == Code::Escape && self.stop_waiting() {
            return self.say("Stopped waiting for funds. Type “go on” when funds are available.");
        }
        if key.ctrl && key.code == Code::Char('c') && self.copy_marked() {
            // A selection stands, so that is what the key is about. The next one stops the turn.
            self.selecting.clear();
            return;
        }
        if key.ctrl && !key.alt && self.control_key(key) || self.scroll_key(key) {
            return;
        }
        if self.selecting.clear() && key.code == Code::Escape {
            return;
        }
        if key.alt && !key.ctrl && !key.repeat {
            // Wherever one is: also from a question that an agent asks.
            match key.code {
                Code::Char('x') => return self.stop_all_agents(),
                Code::Char('s') => return self.show_steps(),
                Code::Char('o') => return self.next_view(),
                _ => {}
            }
        }
        if !self.questions.is_empty() {
            self.question_key(key);
        } else if self.is_between() && matches!(key.code, Code::Char('1'..='9') | Code::Enter) {
            // Meant for the question that is about to come, which nobody has read yet.
        } else if self.has_page() {
            self.page_key(key);
        } else if self.agent_list.is_some() {
            self.agents_key(key);
        } else if self.reading.is_some() {
            self.reading_key(key);
        } else if self.menu.is_some() && self.menu_key(key) {
        } else if self.panel.is_some() {
            self.panel_key(key);
        } else if !rebound && key.ctrl && key.code == Code::Char('p') && self.draft.up_in_multiline() {
            // A shortcut assigned to "commands" still opens the list, whatever the length of the draft.
        } else {
            self.prompt_key(key);
        }
    }

    /// In the prompt they are a paste. A list to look something up in has one line, so there they were typed:
    /// Enter ends the first of them, and the rest belongs to whatever has the keyboard then. Nothing of it is
    /// lost, and nothing of it answers a question.
    fn burst(&mut self, text: &str) {
        let has_one_line = self.agent_list.is_some() && self.questions.is_empty();
        let (line, rest) = match text.split_once('\n') {
            Some(_) if !has_one_line => return self.paste(text),
            Some((line, rest)) => (line, Some(rest)),
            None => (text, None),
        };
        let press = |code| Key { burst: true, ..Key::new(code) };
        line.chars().for_each(|letter| self.key(press(Code::Char(letter))));
        if let Some(rest) = rest {
            self.key(press(Code::Enter));
            self.burst(rest);
        }
    }

    /// A paste runs nothing and answers nothing. It is text, unless it is the line of a command: that waits for Enter.
    fn paste(&mut self, text: &str) {
        self.may_move = false;
        if self.questions.is_armed()
            && let Some(ask) = self.questions.asked()
        {
            return ask.paste(text);
        }
        if self.questions.is_armed()
            && let Some(plan) = self.questions.planned()
        {
            return plan.paste(text);
        }
        if !self.questions.keyboard().is_for_words()
            && let Some(words) = self.questions.words()
        {
            return words.paste(text);
        }
        if self.agent_list.is_some() && self.questions.is_empty() {
            return self.look_for_agents(text);
        }
        if self.paste_in_search(text) {
            return;
        }
        if let Some((_, end)) = self.menu.as_ref().and_then(|menu| menu.waits)
            && self.list_has_keyboard()
            && attach::paths(text).is_empty()
        {
            self.draft.hold_behind(end);
            return self.draft.paste(text);
        }
        self.stop_reading();
        self.page = None;
        self.shortcuts.forget_waiting();
        self.confirmed_message = None;
        self.uncover_prompt();
        self.questions.key_pressed(self.now);
        self.replace_marked_words();
        if self.draft.cursor() == 0 {
            self.is_command = false;
        }
        self.menu = None;
        if self.draft.is_empty() && !self.draft.is_own() && self.type_pasted_command(text.trim()) {
            return;
        }
        // It is a command line then, for everybody to see, and only Enter runs it.
        let text = match text.trim_start().strip_prefix('!') {
            Some(command) if self.draft.is_empty() && !self.draft.is_own() && self.shown_agent.is_none() => {
                self.draft.set_own(true);
                command.trim()
            }
            _ => text,
        };
        if self.draft.is_own() {
            // Every letter of what will run is on the screen, and none of it behind a short name.
            if text.len() > LONGEST_COMMAND {
                return self.say("That is too long for a command");
            }
            return self.draft.type_text(text);
        }
        let paths = attach::paths(text);
        if paths.is_empty() {
            self.draft.paste(text);
        } else {
            self.effects.push(Effect::Drop { whose: self.shown_agent.clone(), text: text.to_owned(), paths });
        }
    }

    /// One line that begins with the name of a command is that command, as if somebody had typed it: people copy them
    /// out of a page. A path that begins like one isn't, and neither is a text of several lines.
    fn type_pasted_command(&mut self, line: &str) -> bool {
        let (name, rest) = line.split_once(' ').unwrap_or((line, ""));
        let Some(word) = name.strip_prefix('/').filter(|_| !line.contains(['\n', '\r'])) else {
            return false;
        };
        let is_ours =
            word == commands::INIT || !matches!(commands::read(word), Asked::Unknown | Asked::Elsewhere(_));
        if !is_ours && !self.custom.iter().any(|custom| custom.name == word) {
            return false;
        }
        name.chars().for_each(|letter| self.edit_draft(Code::Char(letter).into()));
        if !rest.is_empty() {
            self.edit_draft(Code::Char(' ').into());
        }
        // In one piece, so the list looks for it once. It was written elsewhere, and stays marked as that.
        if !rest.is_empty() {
            self.draft.paste(rest);
            self.complete(Code::Char(' ').into());
        }
        true
    }

    /// Keys that mean the same everywhere. Returns false for the others.
    fn control_key(&mut self, key: Key) -> bool {
        match key.code {
            Code::Char('c') => self.control_c(),
            Code::Char('d') if self.draft.is_empty() => self.leave("ctrl+d"),
            Code::Char('z') => self.effects.push(Effect::Suspend),
            Code::Char('l') => self.effects.push(Effect::Redraw),
            // Also while a question waits: to see who asks, and what the others do.
            Code::Char('t') => self.next_list(),
            _ => return false,
        }
        true
    }

    /// One thing at a time: stop the turn, then clear the draft, then leave.
    fn control_c(&mut self) {
        // `/exit` asks for it while something works, and then this doesn't only stop the work.
        if self.second == Some(Again::Leave) {
            return self.leave("ctrl+c");
        }
        if self.close_list() && self.questions.is_empty() {
            return;
        }
        if self.has_page() {
            self.page = None;
            return;
        }
        if self.reading.is_some() && self.questions.is_empty() {
            self.stop_reading();
            return self.transcript.go_to_end();
        }
        if self.panel_covers_prompt() {
            self.uncover_prompt();
        } else if self.covered.is_some() {
            self.uncover_draft();
        } else if self.own.iter().any(|own| !own.is_stopping) {
            self.stop_own();
        } else if self.turn.as_ref().is_some_and(|turn| !turn.is_stopping) {
            self.stop();
        } else if self.turn.is_none() && self.waits.summarises_since().is_some() {
            self.stop_summary();
        } else if !self.draft.is_empty() {
            self.draft.clear();
            self.say("Cleared    ctrl+y restore");
        } else if self.draft.is_own() {
            self.draft.set_own(false);
        } else {
            self.leave("ctrl+c");
        }
    }

    /// It was asked for between two prompts.
    fn stop_summary(&mut self) {
        self.waits.end_summary();
        self.commands.push(Command::Interrupt);
        self.say("Stopped. The conversation is as it was");
    }

    pub(super) fn stop(&mut self) {
        self.stopped_at = Some(self.now);
        if let Some(turn) = &mut self.turn {
            turn.is_stopping = true;
            self.commands.push(Command::Interrupt);
        }
        self.tell_why_it_waits();
    }

    fn leave(&mut self, key: &str) {
        if self.is_second(&Again::Leave) {
            self.commands.push(Command::Shutdown);
            self.effects.push(Effect::Quit);
        } else {
            let agents = self.agents.running();
            let what = match (self.turn.is_some(), agents) {
                (true, 0) => "stops the work and leaves".to_owned(),
                (true, _) => format!(
                    "stops the work, also of {}, and leaves",
                    format::plural(agents, "agent", "agents")
                ),
                (false, _) if !self.own.is_empty() => "stops your command and leaves".to_owned(),
                (false, _) if self.background.count() > 0 => {
                    "stops what runs in the background and leaves".to_owned()
                }
                (false, _) if self.has_queue() => "leaves, and drops what is queued".to_owned(),
                (false, _) if self.goals.has_loop() => "ends the loop and leaves".to_owned(),
                (false, _) => "leaves".to_owned(),
            };
            self.ask_again(Again::Leave, &format!("{key} again {what}. The session can be opened again"));
        }
    }

    // ---- The conversation ----

    /// Paging through the conversation never touches the prompt.
    fn scroll_key(&mut self, key: Key) -> bool {
        if self.has_page() {
            return false;
        }
        // A row or two of the page before stay, to go on from.
        let shown = self.places.transcript.1;
        let page = shown.saturating_sub(if shown > 6 { 2 } else { 1 }).max(1) as isize;
        let scroll = self.panel.as_mut().and_then(|panel| match &mut panel.what {
            What::Trust(question) => Some(&mut question.scroll),
            What::Server(_, scroll) => Some(scroll),
            _ => None,
        });
        if let Some(scroll) = scroll.filter(|_| self.questions.is_empty() && !key.shift)
            && matches!(key.code, Code::PageUp | Code::PageDown)
        {
            let by = if key.code == Code::PageUp { -1 } else { 1 };
            *scroll = scroll.saturating_add_signed(by);
            return true;
        }
        let is_reading_question = !self.questions.is_empty() && !key.shift;
        if matches!(self.panel, Some(Panel { what: What::Takeover(_, Some(_)), .. })) {
            return false;
        }
        if self.menu.is_some() && self.questions.is_empty() && self.agent_list.is_none() && !key.shift {
            // The list over the prompt has them.
            return false;
        }
        match key.code {
            Code::PageUp if !is_reading_question => self.transcript.scroll(-page),
            Code::PageDown if !is_reading_question => self.transcript.scroll(page),
            Code::Up if key.shift => self.transcript.scroll(-1),
            Code::Down if key.shift => self.transcript.scroll(1),
            Code::Home if key.ctrl && self.draft.is_empty() => self.transcript.go_to_start(),
            Code::End if key.ctrl && self.draft.is_empty() => self.transcript.go_to_end(),
            _ => return false,
        }
        true
    }

    /// The terminal sends so many events when the wheel turns by one notch, and a notch moves as far everywhere.
    pub fn set_wheel(&mut self, events_for_a_notch: usize) {
        self.wheel = (NOTCH / events_for_a_notch.max(1)).max(1);
    }

    fn scroll_with_wheel(&mut self, events: isize) {
        // What somebody has chosen counts for each event, whatever the terminal is.
        let by = events * self.look.wheel_rows.unwrap_or(self.wheel) as isize;
        if let Some(page) = self.page.as_mut().filter(|_| self.questions.is_empty()) {
            return page.scroll(by);
        }
        if self.questions.scroll_whole(by) {
            return;
        }
        if self.places.has_models && self.is_choosing_model() {
            return self.models_by(by);
        }
        match &mut self.panel {
            Some(Panel { what: What::Takeover(_, Some(shown)), .. }) => shown.scroll(by),
            _ => self.transcript.scroll(by),
        }
    }

    fn mouse(&mut self, mouse: Mouse) {
        let only_focused = self.focused_at.is_some_and(|at| self.now.saturating_sub(at) < CLICK_MS);
        self.hover(mouse);
        match mouse.kind {
            MouseKind::Move => {}
            MouseKind::Press if !only_focused && self.click(mouse) => {}
            MouseKind::WheelUp => self.scroll_with_wheel(-1),
            MouseKind::WheelDown => self.scroll_with_wheel(1),
            MouseKind::Press if !only_focused && !self.questions.is_empty() => {
                self.press_on_text(mouse);
            }
            MouseKind::Press if !only_focused => {
                if self.press_on_text(mouse) {
                    return;
                }
                let (top, rows, left) = self.places.prompt;
                if (top..top + rows).contains(&mouse.row) {
                    let row = self.places.prompt_skipped + mouse.row - top;
                    let stood = self.draft.cursor();
                    self.draft.click(mouse.col.saturating_sub(left), row);
                    if self.draft.cursor() != stood {
                        self.leave_word();
                    }
                }
            }
            MouseKind::Drag => self.drag_over_text(mouse),
            MouseKind::Release => self.let_go(),
            _ => {}
        }
    }

    // ---- The prompt ----

    fn prompt_key(&mut self, key: Key) {
        let is_plain = !(key.shift || key.alt || key.ctrl);
        if self.draft.is_own() && self.own_key(key) {
            return;
        }
        match key.code {
            Code::Enter if is_plain && self.ends_in_backslash() => {
                self.draft.key(Code::Backspace.into());
                self.draft.type_text("\n");
            }
            Code::Enter if is_plain && self.draft.is_blank() && self.waits_to_retry() => {
                // No event says that a try has begun, so the clock is set to it.
                let now = self.now;
                self.turn.iter_mut().flat_map(|turn| &mut turn.retry).for_each(|retry| retry.at = now);
                self.commands.push(Command::RetryNow);
            }
            Code::Enter if is_plain => self.send(),
            // The field says that Esc brings it back, so it must not stop the work.
            Code::Escape if self.has_covered_draft() => self.uncover_draft(),
            // Its place is kept for the next look.
            Code::Escape if self.shown_agent.is_some() => self.show_agent(None),
            Code::Escape if self.transcript.is_scrolled() => self.transcript.go_to_end(),
            // What the line above the prompt shows is what stops.
            Code::Escape if self.own.iter().any(|own| !own.is_stopping) => self.stop_own(),
            // From an agent the way back is to the main conversation, not to stop its work.
            Code::Escape if self.turn.is_some() => self.stop(),
            Code::Escape if self.waits.summarises_since().is_some() => self.stop_summary(),
            // Between two rounds a loop is what goes on.
            Code::Escape if self.draft.is_empty() && self.goals.has_loop() => {
                self.commands.push(Command::Interrupt);
            }
            Code::Escape => self.escape(),
            Code::Tab if key.shift => self.next_mode(),
            Code::Char('?') if self.draft.is_empty() && !(key.ctrl || key.alt || key.burst) => {
                self.open_page(Page::new(pages::KEYS, About::Keys));
            }
            Code::Char('b') if key.ctrl && self.let_go_on() => {}
            Code::Char('s') if key.ctrl => self.put_aside(),
            Code::Char('v') if key.ctrl => {
                self.effects.push(Effect::TakeClipboard(self.shown_agent.clone()));
            }
            Code::Char('p') if key.ctrl => self.type_command("/"),
            Code::Char('p') if key.alt => self.type_command("/model "),
            Code::Char('t') if key.alt => self.type_command("/effort "),
            Code::Tab if is_plain && self.turn.is_some() && !self.draft.is_blank() => self.queue_draft(),
            Code::Char('g') if key.ctrl => self.effects.push(Effect::Edit(self.draft.for_editor())),
            Code::Char('x') if key.ctrl => self.ask_again(Again::Editor, ""),
            Code::Char('e') if key.ctrl && self.is_second(&Again::Editor) => {
                self.effects.push(Effect::Edit(self.draft.for_editor()));
            }
            // Down in an editor and a shell, so it does what the arrow does.
            Code::Char('n') if key.ctrl && !key.alt => {
                if !self.draft.go_row(true) {
                    self.newer();
                }
            }
            Code::Char('r') if key.ctrl => self.open_history(),
            Code::Char('o') if key.ctrl => {
                if self.has_opened_paste() {
                    // Read, and not changed: it folds again.
                    (self.opened_paste, _) = (None, self.draft.undo());
                } else if self.draft.open_chip() {
                    self.opened_paste = Some(self.draft.words());
                } else {
                    self.read_more();
                }
            }
            Code::Up
                if is_plain && self.draft.is_empty() && !self.queue.is_empty() && self.browsing.is_none() =>
            {
                // The last queued prompt is the one that is thought better of.
                self.draft = self.queue.pop().unwrap_or_default();
            }
            Code::Up if is_plain && !self.draft.go_row(false) => self.older(),
            Code::Down if is_plain && !self.draft.go_row(true) => self.newer(),
            Code::Up | Code::Down if is_plain => {}
            _ => self.edit_draft(key),
        }
    }

    /// A countdown runs until the model is asked again.
    pub(super) fn waits_to_retry(&self) -> bool {
        let retry = self.turn.as_ref().and_then(|turn| turn.retry.as_ref());
        self.shown_agent.is_none() && retry.is_some_and(|retry| retry.at > self.now)
    }

    /// A backslash and then Enter is a new line, as in a shell. In a paste that comes as keys
    /// the two belong to the text, and arrive at once.
    fn ends_in_backslash(&self) -> bool {
        let before = &self.draft.text()[..self.draft.cursor()];
        before.ends_with('\\') && self.typed_at.is_none_or(|at| self.now.saturating_sub(at) > BY_HAND_MS)
    }

    pub(super) fn edit_draft(&mut self, key: Key) {
        self.typed_at = Some(self.now);
        if matches!(key.code, Code::Char(_)) && !(key.ctrl || key.alt) {
            self.replace_marked_words();
        }
        if matches!(key.code, Code::Backspace | Code::Delete) && self.has_marked_words() {
            return self.replace_marked_words();
        }
        // Any other key moves in them or changes them, and then they are a prompt like any other.
        self.is_marked = false;
        if self.begins_own(key) {
            return;
        }
        if key.code == Code::Char('/') && self.answered.take().as_deref() == Some(self.draft.text()) {
            // The line had its answer, so this begins the next one. Up brings the old one back.
            self.remember();
            self.draft.take();
        }
        let was_empty = self.draft.is_empty();
        // In a search an editor's keys are for the words that are looked for, and not for the command before them.
        // Only when none are left does the next one take that away.
        let search = self.menu.as_ref().filter(|menu| menu.is_search()).map(|menu| (menu.kind, menu.from));
        self.draft.key_behind(key, search.map_or(0, |(_, from)| from));
        match key.code {
            Code::Char(letter) if !key.ctrl => {
                if was_empty {
                    self.is_command = letter == '/' && !self.draft.is_own();
                    self.pasted_name = None;
                }
                if letter == ':' && !key.burst && !self.is_command && !self.draft.is_own() {
                    let before = &self.draft.text()[..self.draft.cursor()];
                    if let Some((from, picture)) = emoji::at_end(before) {
                        self.draft.complete(from, picture);
                    }
                }
                self.complete(key);
            }
            Code::Backspace | Code::Delete => self.complete(key),
            _ => self.leave_word(),
        }
        // A search for nothing yet is still one.
        if self.draft.is_empty() && self.menu.is_none() {
            self.uncover_draft();
        }
    }

    /// The cursor is somewhere else now. A list of what fits the word it stood behind closes, and one that looks for
    /// all behind a command looks again.
    fn leave_word(&mut self) {
        if self.menu.as_ref().is_some_and(Menu::is_search) {
            self.search_again();
        } else {
            self.menu = None;
        }
    }

    /// Begin a command with a key. What was being written waits, and comes back afterwards.
    pub(super) fn type_command(&mut self, start: &str) {
        self.keeps_choice = false;
        if self.covered.is_none() {
            self.covered = Some(std::mem::take(&mut self.draft));
        }
        self.draft.take();
        start.chars().for_each(|letter| self.edit_draft(Code::Char(letter).into()));
    }

    /// Something was being written before a key began a command.
    pub(super) fn has_covered_draft(&self) -> bool {
        self.covered.as_ref().is_some_and(|draft| !draft.is_empty())
    }

    pub(super) fn uncover_draft(&mut self) {
        if let Some(draft) = self.covered.take() {
            self.draft = draft;
            self.is_command = false;
            self.menu = None;
        }
    }

    /// Put a draft aside, or bring the last one back.
    fn put_aside(&mut self) {
        if self.draft.is_empty() {
            match self.aside.pop() {
                Some((name, draft)) => {
                    self.draft = draft;
                    self.effects.push(Effect::DropDraft(name));
                }
                None => self.say("No saved draft"),
            }
        } else {
            let draft = std::mem::take(&mut self.draft);
            self.keep_aside(draft);
            self.menu = None;
            self.say("Draft saved    ctrl+s restore from an empty prompt");
        }
    }

    pub(super) fn keep_aside(&mut self, draft: Composer) {
        let name = format!("{:013}-{}-{}", self.now, std::process::id(), self.aside.len());
        self.effects.push(Effect::KeepDraft { name: name.clone(), draft: draft.kept() });
        self.aside.push((name, draft));
    }

    /// Esc with nothing to stop or to close: twice empties the draft, and with an empty one it
    /// goes back in the conversation.
    fn escape(&mut self) {
        // Many press it until everything stands still, and mean nothing that comes after that.
        if self.stopped_at.is_some_and(|at| self.now.saturating_sub(at) < FOLLOWS_MS) {
            return self.stopped_at = Some(self.now);
        }
        if self.take_back_queue() {
            return;
        }
        let is_second = self.is_second(&Again::Escape);
        match (self.draft.is_empty(), is_second) {
            // What is typed next would stand right behind it, and go to the model.
            (false, false) if self.is_begun_command() => self.clear_draft(),
            (false, false) => self.ask_again(Again::Escape, "esc again clear prompt"),
            (false, true) => self.clear_draft(),
            (true, false) => {
                let has_prompts = self.transcript.prompts().next().is_some();
                let words = if has_prompts { "esc again return to an earlier prompt" } else { "" };
                self.ask_again(Again::Escape, words);
            }
            (true, true) => {
                self.open_prompts();
            }
        }
    }

    /// `/perm`, and nothing else.
    fn is_begun_command(&self) -> bool {
        let text = self.draft.text();
        text.starts_with('/') && !text.contains(char::is_whitespace) && !self.draft.is_own()
    }

    fn clear_draft(&mut self) {
        let is_own = self.draft.is_own();
        // The same words may have been sent before.
        let draft = Past { words: self.draft.words(), is_own };
        let was_sent = self.history.iter().any(|past| past.is_same(&draft));
        let kept = self.keep_earlier();
        // The command of a page is not among them.
        let said = if kept.is_some() { "Cleared    ↑ restore" } else { "Cleared" };
        self.emptied.extend(kept.filter(|_| !was_sent));
        self.draft.take();
        self.draft.set_own(is_own);
        self.say(said);
    }

    /// The prompts of this session, to go back to before one of them.
    fn open_prompts(&mut self) {
        if self.transcript.prompts().next().is_none() {
            // An answer, so it goes with the next key.
            self.is_answering = true;
            return self.say("No earlier prompts in this session");
        }
        self.unsent = Some(std::mem::take(&mut self.draft));
        self.said = None;
        self.menu = Some(Menu::new(Kind::Turn, 0));
        // The files can have changed since the last time.
        self.rewinds.clear();
        self.counts_asked.clear();
        self.search(String::new());
    }

    /// The prompts in the list get their numbers, so many at a time and from the first one that is in sight.
    /// Once the list is closed nobody counts any more.
    pub(super) fn count_what_is_shown(&mut self) {
        const AT_ONCE: usize = 50;
        let Some(menu) = self.menu.as_ref().filter(|menu| menu.kind == Kind::Turn) else {
            let asked = std::mem::take(&mut self.counts_asked);
            if asked.iter().any(|seq| !self.rewinds.contains_key(seq)) {
                self.commands.push(Command::CountRewinds { prompts: Vec::new() });
            }
            return;
        };
        let has_none = |item: &Item| {
            let seq = item.value.as_ref()?.parse::<u64>().ok()?;
            (!self.rewinds.contains_key(&seq)).then_some(seq)
        };
        let mut in_sight = menu.shown().iter().filter_map(has_none);
        if in_sight.all(|seq| self.counts_asked.contains(&seq)) {
            return;
        }
        let mut prompts: Vec<u64> =
            menu.items[menu.first()..].iter().filter_map(has_none).take(AT_ONCE).collect();
        prompts.sort_unstable_by(|one, other| other.cmp(one));
        self.counts_asked = prompts.iter().copied().collect();
        self.commands.push(Command::CountRewinds { prompts });
    }

    /// The modes in the order of what may happen without a question. The one that never asks is there
    /// only for who started with it, because one key must not lead there.
    fn next_mode(&mut self) {
        const MODES: [PermissionMode; 5] = [
            PermissionMode::Default,
            PermissionMode::AcceptEdits,
            PermissionMode::Plan,
            PermissionMode::Auto,
            PermissionMode::Bypass,
        ];
        let now = self.wanted_mode.unwrap_or(self.mode);
        let at = MODES.iter().position(|mode| *mode == now).map_or(0, |at| at + 1);
        let mut next = MODES.iter().cycle().skip(at).take(MODES.len());
        let Some(mode) = next.find(|mode| self.may_choose(**mode)) else { return };
        self.wanted_mode = Some(*mode);
        self.commands.push(Command::SetPermissionMode { mode: *mode });
    }

    pub(super) fn may_choose(&self, mode: PermissionMode) -> bool {
        !self.options.forbidden_modes.contains(&mode)
            && (mode != PermissionMode::Bypass || self.began_with_all)
    }

    fn send(&mut self) {
        // Whoever has sent something waits for what comes of it, be it a command or what begins the work.
        self.typed_at = None;
        self.send_draft();
        if self.draft.is_empty() {
            self.uncover_draft();
        }
    }

    /// Enter on a row of a list. A command that the row has written, and not the person, is no earlier prompt.
    fn send_choice(&mut self, typed: &str) {
        self.is_chosen = !self.draft.text().trim_end().eq_ignore_ascii_case(typed.trim_end());
        self.send();
        self.is_chosen = false;
    }

    fn send_draft(&mut self) {
        if self.draft.is_blank() {
            return;
        }
        if self.draft.is_own() {
            return self.run_own();
        }
        if self.sends_again() {
            return;
        }
        let text = self.draft.text().to_owned();
        if self.is_command && text.starts_with('/') && self.run_command(&text) {
            return;
        }
        let words = self.draft.words();
        let text = words.text().to_owned();
        self.transcript.go_to_end();
        if let Some(agent_id) = self.shown_agent.clone() {
            let ended = self.agents.get(&agent_id).is_some_and(|agent| agent.ended.is_some());
            if ended {
                // It can't hear it. The words stay, and the screen says so.
                return self.say("This agent has stopped    esc back");
            }
            self.remember();
            self.draft.take();
            // It goes out as one text, so with a paste in it no word of it counts as the person's.
            let text = if words.is_typed() { text } else { format!("{}{text}{}", BROUGHT.0, BROUGHT.1) };
            self.typed_at = Some(self.now);
            self.sent.push(Sent { parts: vec![Part::Text { text: text.clone() }], waits: true });
            self.commands.push(Command::AgentMessage { agent_id, text });
            return;
        }
        if let Some(why) = self.no_session {
            return self.say(why);
        }
        if self.draft.has_pictures() && self.is_model_blind() && !self.is_confirmed(&text) {
            return self.say(&format!(
                "{} can't read images    enter send text only    /model switch models",
                self.model_name()
            ));
        }
        self.remember();
        let parts = self.draft.take();
        self.send_parts(parts);
    }

    /// A model that gets a picture it can't read refuses it, and every later message with it.
    pub(super) fn send_parts(&mut self, mut parts: Vec<Part>) {
        if self.is_model_blind() {
            parts.retain(|part| !matches!(part, Part::Image { .. }));
        }
        if parts.is_empty() {
            return self.say("Add text or choose a model that accepts images");
        }
        // Into work that goes on people write one sentence after the other.
        self.typed_at = self.turn.is_some().then_some(self.now);
        self.sent.push(Sent { parts: parts.clone(), waits: self.turn.is_some() });
        self.commands.push(Command::Prompt { parts });
    }

    pub(super) fn model_name(&self) -> String {
        self.model_title(&self.model)
    }

    fn is_model_blind(&self) -> bool {
        self.models.iter().any(|model| model.value == self.model && model.is_blind)
    }

    /// Said when the picture comes in, so that nobody writes a question about it first.
    pub(super) fn warn_of_blind_model(&mut self) {
        if self.is_model_blind() {
            self.say(&format!("{} can't read images    /model switch models", self.model_name()));
        }
    }

    /// The second Enter for the same words. The first one only says what is wrong.
    pub(super) fn is_confirmed(&mut self, text: &str) -> bool {
        let before = self.confirmed_message.take();
        let is_confirmed = before.as_deref() == Some(text);
        if !is_confirmed {
            self.confirmed_message = Some(text.to_owned());
        }
        is_confirmed
    }

    /// For when this turn is done. Until then it is ours, and can be taken back.
    fn queue_draft(&mut self) {
        if self.shown_agent.is_some() {
            // It has only one turn, so it hears this while it works or never.
            return self.say("Agents have no queue    enter send now");
        }
        self.remember();
        self.queue.push(std::mem::take(&mut self.draft));
    }

    /// After a stop nobody would send what is queued, so all of it goes back to the person.
    pub(super) fn take_back_queue(&mut self) -> bool {
        let mut back = Composer::default();
        for queued in std::mem::take(&mut self.queue) {
            back.append(&queued);
        }
        let has_some = !back.is_empty();
        self.give_back(back);
        has_some
    }

    /// What is in the prompt, before it is sent or run.
    pub(super) fn remember(&mut self) {
        if let Some(kept) = self.keep_earlier() {
            self.emptied.retain(|past| !past.is_same(&kept));
            self.effects.push(Effect::Remember { words: kept.words, is_own: kept.is_own });
        }
    }

    /// Up finds it from now on. Gives it, unless it isn't meant to be kept.
    fn keep_earlier(&mut self) -> Option<Past> {
        let new = Past { words: self.draft.words(), is_own: self.draft.is_own() };
        (self.browsing, self.unsent) = (None, None);
        if !new.is_own && self.is_command && self.only_shows(new.words.text()) {
            return None;
        }
        self.history.retain(|past| !past.is_same(&new));
        if new.words.text().starts_with(' ') {
            return None;
        }
        self.history.push(new.clone());
        Some(new)
    }

    /// The person may have a skill with the name of a page. That is a prompt.
    fn only_shows(&self, text: &str) -> bool {
        let is_theirs = |custom: &CustomCommand| text.strip_prefix('/') == Some(&custom.name);
        commands::only_shows(text) && !self.custom.iter().any(is_theirs)
    }

    /// What was being written is a command.
    fn began_as_own(&self) -> bool {
        self.unsent.as_ref().unwrap_or(&self.draft).is_own()
    }

    /// Which of the earlier ones can come back here. After `!` only commands, so that no prompt is run by accident,
    /// and only prompts for an agent, where nothing can be run.
    fn comes_back(&self) -> impl Fn(&Past) -> bool + use<> {
        let (is_own, runs_commands) = (self.began_as_own(), self.shown_agent.is_none());
        move |past| if past.is_own { runs_commands } else { !is_own }
    }

    /// It comes back as what it was, whatever it begins with. Nothing is sent or run.
    fn bring_back(&mut self, past: &Past) {
        if past.is_own {
            self.draft.set_as(&past.words, true);
        } else {
            self.draft.recall(&past.words);
        }
        self.is_command = !past.is_own && self.draft.text().starts_with('/');
    }

    /// The whole name of a command that needs more, and Enter: the list of what may follow opens, as it does from the
    /// list of commands. False when there is a word already, or nothing to choose from and the name waited for a word.
    fn asks_what_follows(&mut self, text: &str) -> bool {
        let name = text.trim_end();
        if name.contains(char::is_whitespace) {
            return false;
        }
        self.draft.take();
        self.draft.type_text(name);
        self.edit_draft(Code::Char(' ').into());
        self.menu.is_some() || name == text
    }

    /// Returns false when it isn't a command, so it is a message.
    pub(super) fn run_command(&mut self, text: &str) -> bool {
        let name = text.trim_start_matches('/').split_whitespace().next().unwrap_or("").to_owned();
        let asked = match commands::read(text) {
            // Its words stay in the prompt.
            plan @ Asked::Plan(_) => plan,
            // A long paste stands in the prompt as one sign, and the command gets what it stands for.
            _ if text == self.draft.text() => commands::read(&self.draft.full_text()),
            asked => asked,
        };
        (self.is_answering, self.has_asked) = (true, true);
        let plans = matches!(&asked, Asked::Plan(what) if !what.is_empty());
        if self.shown_agent.is_some() && (plans || matches!(asked, Asked::Engine(_) | Asked::Redo)) {
            self.say(&format!("Use /{name} in the main conversation    esc back"));
            return true;
        }
        let is_custom = self.custom.iter().any(|custom| custom.name == name);
        let says_too_little = !is_custom && matches!(asked, Asked::Wrong(_)) || self.finds(&name);
        if says_too_little && self.asks_what_follows(text) {
            return true;
        }
        match asked {
            _ if is_custom => return false,
            // The engine has this one, also before the skills are read.
            Asked::Unknown if name == commands::INIT => return false,
            Asked::Unknown if name.contains('/') || self.is_confirmed(text) => return false,
            Asked::Unknown => {
                self.answered = Some(text.to_owned());
                // Not a paid message by accident.
                let nearest = self.nearest_command(&name);
                let nearest = nearest.map(|name| format!("Did you mean {name}? ")).unwrap_or_default();
                self.say(&format!(
                    "Unknown command /{}. {nearest}   enter send as a message",
                    text::exact(&name)
                ));
                return true;
            }
            Asked::Wrong(why) => {
                self.answered = Some(text.to_owned());
                self.say(&why);
                return true;
            }
            Asked::Elsewhere(why) if self.pasted_name.as_deref() != Some(text) => {
                // No letter of it can be corrected, so the line is free again.
                self.draft.take();
                self.say(why);
                return true;
            }
            // What somebody has copied can be meant as words all the same.
            Asked::Elsewhere(_) if self.is_confirmed(text) => return false,
            Asked::Elsewhere(why) => {
                self.answered = Some(text.to_owned());
                self.say(&format!("{why}    enter send as a message"));
                return true;
            }
            Asked::Beside(_) if self.draft.has_pictures() => {
                self.say("/btw takes no pictures. Send it as a prompt");
                return true;
            }
            // What stands behind it is a prompt like any other, with its pastes and pictures.
            Asked::Plan(what) if plans => {
                let goes_out = self.plans_first();
                if goes_out {
                    self.draft.drop_start(text.trim_end().len() - what.len());
                    self.is_command = false;
                }
                return !goes_out;
            }
            _ => {}
        }
        let on_the_page = std::mem::take(&mut self.keeps_choice) && self.covered.is_some();
        if on_the_page && !self.is_on_the_list(&asked) {
            self.type_command(&format!("/{name} "));
            self.keeps_choice = true;
            self.say("Choose one from the list");
            return true;
        }
        if let Asked::Engine(Command::SetModel { model }) = &asked
            && let Some(provider) = self.who_does_not_list(model)
        {
            // It may be new there, or a slip that would stay for all sessions.
            let (name, provider) = (text::exact(model).into_owned(), text::exact(provider).into_owned());
            if !self.is_confirmed(text) {
                self.answered = Some(text.to_owned());
                self.say(&format!("{provider} doesn't list a model {name}    enter use it anyway"));
                return true;
            }
        }
        if self.is_chosen {
            (self.browsing, self.unsent) = (None, None);
        } else {
            self.remember();
        }
        self.draft.take();
        let level = self.level_beside.take();
        self.keep_choice(&asked, level, on_the_page);
        self.carry_out(asked);
        self.commands.extend(level.map(|effort| Command::SetEffort { effort }));
        true
    }

    /// Do what a command asks for. It may have been clicked, so nothing here is about the draft.
    pub(super) fn carry_out(&mut self, asked: Asked) {
        if let Some(why) = self.no_session.filter(|_| needs_session(&asked)) {
            return self.say(why);
        }
        match asked {
            Asked::Engine(Command::SetPermissionMode { mode })
                if self.options.forbidden_modes.contains(&mode) =>
            {
                self.say("This mode is blocked. Run /status to see why.");
            }
            Asked::Engine(Command::Context) => self.open_context(),
            Asked::Engine(command) => self.commands.push(command),
            Asked::Beside(question) => self.ask_beside(question),
            Asked::Goal if self.goals.is_set() => self.open_page(Page::new("Goal", About::Goal)),
            Asked::Goal => self.say(goals::NO_GOAL),
            Asked::Planned { only_loops } if self.goals.plans(only_loops).is_empty() => {
                self.say(if only_loops { goals::NO_LOOP } else { goals::NOTHING_PLANNED });
            }
            Asked::Planned { only_loops } => {
                let title = if only_loops { "Loops" } else { "Planned prompts" };
                self.open_page(Page::new(title, About::Planned { only_loops, open: None }));
            }
            // Asks once more only when something would be lost.
            Asked::Exit
                if self.turn.is_some()
                    || self.has_queue()
                    || !self.own.is_empty()
                    || self.goals.has_loop() =>
            {
                self.leave("ctrl+c");
            }
            Asked::Exit => {
                self.commands.push(Command::Shutdown);
                self.effects.push(Effect::Quit);
            }
            // A copy of half a turn would be one of something that nobody has seen.
            Asked::Session(SessionWish::Fork) if self.has_work() => {
                self.say("Still working. Press Esc to stop, and then /fork");
            }
            Asked::Session(SessionWish::Fork) if self.transcript.has_not_begun() => {
                self.say("Nothing to fork yet");
            }
            Asked::New => {
                self.leaves_work();
                self.stop_and_go(None);
            }
            Asked::Session(wish) => {
                self.leaves_work();
                self.is_leaving = matches!(wish, SessionWish::Open(_) | SessionWish::Fork);
                self.effects.push(Effect::Session(wish));
            }
            Asked::Line(words) if words.is_empty() => self.type_command("/statusline "),
            Asked::Line(words) => self.change_line(words),
            Asked::Theme(name) => match self.theme_named(&name) {
                Ok(_) => {
                    self.say_what_is_unreadable(&name);
                    self.look.theme.clone_from(&name);
                    self.effects.push(Effect::Save { key: "screen.theme", value: name });
                }
                Err(why) => self.say(&why),
            },
            Asked::Changes(since) => {
                self.changes_asked = None;
                self.look_at_changes(since);
            }
            Asked::Keys(action) => {
                // It stands in place of the prompt as long as it waits.
                self.rekeying = Some(action);
            }
            Asked::ResetKeys => self.effects.push(Effect::ResetKeys),
            Asked::Server(name) => {
                self.open_servers();
                if !name.is_empty() && !self.open_server(&name) {
                    self.servers_said(Err(format!("There is no server {name} here")));
                }
            }
            Asked::Copy(count) => self.copy_answer(count),
            Asked::Search(words) => self.search_conversation(&words),
            Asked::Plan(_) => match self.plan.clone() {
                Some((plan, true)) => self.open_words("The plan you approved", &plan),
                Some((plan, false)) => self.open_words("The last plan, not approved", &plan),
                None if self.plans_first() => {
                    self.say("No plan yet. Plan mode is on, so type what you want to do");
                }
                None => {}
            },
            Asked::Mention(name) => {
                // Behind what was being written before a key opened the commands.
                self.uncover_draft();
                let text = self.draft.text();
                let space = if text.is_empty() || text.ends_with(char::is_whitespace) { "" } else { " " };
                let letters = format!("{space}@{name}");
                letters.chars().for_each(|letter| self.edit_draft(Code::Char(letter).into()));
            }
            Asked::Import => self.effects.push(Effect::Import),
            Asked::Debug => self.effects.push(Effect::Debug),
            // The plan tells whether it would take something away that came since. See `planned`.
            Asked::Redo => match self.redo {
                Some(to_event) => self.commands.push(Command::PlanRewind { to_event: Some(to_event) }),
                None => self.say("Nothing to redo"),
            },
            Asked::Rewind if self.transcript.prompts().next().is_none() => {
                self.say("No prompt to go back to yet");
            }
            Asked::Rewind => self.open_prompts(),
            Asked::Agents => self.open_agents(),
            Asked::Steps => self.show_steps(),
            Asked::View(view) => {
                let name = self.show_view(view);
                self.effects.push(Effect::Save { key: "screen.view", value: name.to_owned() });
            }
            Asked::Trust => self.effects.push(Effect::Held),
            Asked::Help => self.show_help(),
            Asked::Skills => self.show_skills(),
            Asked::Usage => self.show_usage(),
            Asked::Login => self.effects.push(Effect::SignIn),
            Asked::Logout => {
                if self.turn.is_some() {
                    self.stop();
                }
                self.effects.push(Effect::SignOut);
            }
            Asked::Status => self.open_status(),
            Asked::Doctor => self.open_doctor(),
            Asked::Changelog => self.effects.push(Effect::Changelog),
            Asked::Hooks => self.effects.push(Effect::Hooks),
            Asked::Rules => self.effects.push(Effect::Rules),
            Asked::Kinds => self.effects.push(Effect::Kinds),
            Asked::Config(change) if change.is_empty() => self.open_settings(),
            Asked::Config(change) => self.effects.push(Effect::Configure(change)),
            Asked::Wrong(_) | Asked::Elsewhere(_) | Asked::Unknown => {}
        }
    }

    /// Plan mode from now on. False where nobody may use it, and that is said.
    fn plans_first(&mut self) -> bool {
        let mode = PermissionMode::Plan;
        self.carry_out(Asked::Engine(Command::SetPermissionMode { mode }));
        self.may_choose(mode)
    }

    fn copy_answer(&mut self, count: usize) {
        let wanted = self.transcript.answers().nth(count - 1);
        if let Some((text, is_finished)) = wanted {
            let what = match count {
                _ if !is_finished => "the unfinished answer".to_owned(),
                1 => "the last answer".to_owned(),
                2 => "the answer before the last".to_owned(),
                _ => format!("answer {count} from the end"),
            };
            return self.effects.push(Effect::Copy { text, what });
        }
        match self.transcript.answers().count() {
            0 => self.say("There is no answer to copy yet"),
            1 => self.say("Nothing was copied. There is only one answer"),
            there => self.say(&format!("Nothing was copied. There are only {there} answers")),
        }
    }

    fn show_help(&mut self) {
        let mut help = key_page::help(&self.shortcuts, self.has_alt);
        help.push_str("\n**Commands**\n\n| | |\n|---|---|\n");
        for builtin in BUILTINS {
            help.push_str(&format!("| /{} {} | {} |\n", builtin.name, builtin.argument, builtin.description));
        }
        self.open_words("Help", &help);
    }

    /// The steps of the work stand above the prompt, or go again.
    fn show_steps(&mut self) {
        self.shows_steps = !self.shows_steps;
        if self.shows_steps && self.transcript.steps().is_empty() {
            self.say("Steps will appear here when the agent adds them");
        }
    }

    /// The next view, for this session. The command keeps one for good.
    fn next_view(&mut self) {
        let name = self.show_view(self.look.view.next());
        let (_, what) = commands::choices("view").iter().find(|(view, _)| *view == name).unwrap_or(&("", ""));
        self.say(&format!("{name}: {}. /view {name} keeps it", what.to_lowercase()));
    }

    fn show_view(&mut self, view: View) -> &'static str {
        self.look.view = view;
        self.transcript.set_view(view);
        View::ALL.iter().find(|(_, known)| *known == view).map_or("", |(name, _)| name)
    }

    // ---- Earlier prompts ----

    pub fn set_history(&mut self, mut earlier: Earlier) {
        // Those of an earlier version of the program are still in the file.
        earlier.past.retain(|past| past.is_own || !self.only_shows(past.words.text()));
        let before = earlier.aside.into_iter().map(|(name, draft)| (name, Composer::from_kept(draft)));
        let newer = std::mem::take(&mut self.aside);
        self.aside = before.filter(|(name, _)| !newer.iter().any(|(newer, _)| newer == name)).collect();
        if !self.aside.is_empty() {
            self.say("You have a saved draft    ctrl+s restore from an empty prompt");
        }
        self.aside.extend(newer);
        // What was sent while the file was being read is newer.
        let newer = std::mem::replace(&mut self.history, earlier.past);
        self.history.retain(|past| !newer.iter().any(|newer| newer.is_same(past)));
        self.history.extend(newer);
        if std::mem::take(&mut self.asked_for_older) {
            self.older();
        }
    }

    fn older(&mut self) {
        // Right after the start they may not have been read yet. Then they come a moment later.
        let comes_back = self.comes_back();
        self.asked_for_older = !self.history.iter().any(&comes_back);
        let before = self.browsing.unwrap_or(usize::MAX).min(self.history.len());
        if let Some(at) = self.history[..before].iter().rposition(comes_back) {
            if self.browsing.is_none() {
                self.unsent = Some(std::mem::take(&mut self.draft));
            }
            self.show_older(at);
        }
    }

    fn show_older(&mut self, at: usize) {
        self.browsing = Some(at);
        self.bring_back(&self.history[at].clone());
    }

    /// Back towards the draft, which waits with its cursor, pastes and images.
    fn newer(&mut self) {
        let Some(at) = self.browsing else { return };
        let comes_back = self.comes_back();
        let newer = self.history.iter().skip(at + 1).position(comes_back);
        if let Some(steps) = newer {
            self.show_older(at + 1 + steps);
        } else {
            self.browsing = None;
            self.draft = self.unsent.take().unwrap_or_default();
        }
    }

    fn open_history(&mut self) {
        if !self.history.iter().any(self.comes_back()) {
            return self.say("Nothing in the history yet");
        }
        if self.unsent.is_none() {
            self.unsent = Some(std::mem::take(&mut self.draft));
        }
        self.menu = Some(Menu::new(Kind::History, 0));
        self.search(String::new());
    }

    // ---- The list over the prompt ----

    /// Open, change or close the list to fit what stands before the cursor.
    fn complete(&mut self, key: Key) {
        if self.menu.as_ref().is_some_and(|menu| matches!(menu.kind, Kind::History | Kind::Turn)) {
            return self.search(self.draft.text().to_owned());
        }
        if self.draft.is_own() {
            return self.narrow_own(key);
        }
        let before = &self.draft.text()[..self.draft.cursor()];
        // A space can be longer than one byte: the wide one of a Japanese or Chinese keyboard is.
        let word = before.trim_end_matches(|letter: char| !letter.is_whitespace()).len();
        let word_text = &before[word..];
        let argument = self.argument_start(before);
        let found = if let Some(from) = argument {
            Some((Kind::Argument, from))
        } else if self.is_command && word == 0 && word_text.starts_with('/') {
            Some((Kind::Command, word + 1))
        } else if word > 0 && !self.custom.is_empty() && is_name_after_slash(word_text) {
            Some((Kind::Skill, word + 1))
        } else {
            word_text.starts_with('@').then_some((Kind::File, word + 1))
        };
        let Some((kind, from)) = found else {
            self.menu = None;
            return;
        };
        let is_open = self.menu.as_ref().is_some_and(|menu| (menu.kind, menu.from) == (kind, from));
        if !is_open {
            // Only the sign itself, typed now, opens it: Esc keeps it closed for this word.
            let (is_sign, typed) = match kind {
                Kind::Argument => (key.code == Code::Char(' '), 0),
                // In the middle of a sentence a slash alone means many things.
                Kind::Skill => (matches!(key.code, Code::Char(_)), 1),
                _ => (matches!(key.code, Code::Char('/' | '@')), 0),
            };
            if !is_sign || before.len() != from + typed {
                return;
            }
            self.menu = Some(Menu::new(kind, from));
            self.level = None;
            if self.is_choosing_theme() {
                self.effects.push(Effect::FindThemes);
                self.themes_come = true;
            }
        }
        // The cursor may stand anywhere in what is looked for.
        let until = if kind == Kind::Argument { self.draft.text().len() } else { before.len() };
        self.search(self.draft.text()[from..until].to_owned());
        // It may as well be a path. Then nothing stands in the way.
        if kind == Kind::Skill && self.menu.as_ref().is_some_and(|menu| menu.count() == 0) {
            self.menu = None;
        }
    }

    /// Where the argument of a command begins, when we know what may stand there.
    pub(super) fn argument_start(&self, before: &str) -> Option<usize> {
        let (name, rest) = before.strip_prefix('/').filter(|_| self.is_command)?.split_once(' ')?;
        let is_one_word = !rest.contains(char::is_whitespace);
        let is_known = !commands::choices(name).is_empty() || is("keys", name) || is("model", name);
        // Sessions are found by what was said in them, so by any number of words. Modes have names of two, and
        // models are found by the words of theirs.
        let takes_words = ["resume", "mode", "model", "keys"].iter().any(|command| is(command, name));
        // Words for a reviewer start it at once. Only a commit is chosen from one more list.
        let finds = self.finds(name) && (rest.is_empty() || rest.starts_with(commands::COMMIT));
        ((is_one_word && is_known) || takes_words || finds).then(|| before.len() - rest.len())
    }

    /// Opens the list for a command that stands in the prompt already.
    pub(super) fn list_what_may_follow(&mut self) {
        let Some(from) = self.argument_start(&self.draft.text()[..self.draft.cursor()]) else { return };
        self.menu = Some(Menu::new(Kind::Argument, from));
        self.search(self.draft.text()[from..].to_owned());
    }

    /// Our review, and not a skill of the person with its name.
    pub(super) fn finds(&self, name: &str) -> bool {
        self.custom.iter().any(|custom| custom.finds && custom.name == name)
    }

    pub(super) fn arguments(&self) -> Vec<Item> {
        let name = self.command_name();
        // Leave room for the full explanation beside "Accept edits" at 80 columns.
        let in_use = if is("mode", name) { "  in use" } else { "   in use" };
        let item = |label: &str, detail: &str| {
            Item::new(label, format!("{detail}{}", if self.is_in_use(name, label) { in_use } else { "" }))
        };
        if is("keys", name) {
            // By the name that `?` has for it, and found by that of the file as well.
            let row = |(name, _): &(&str, &str)| {
                let keys = self.shortcuts.keys_of(name);
                let keys = if keys.is_empty() { "no key".to_owned() } else { keys };
                Item { value: Some((*name).to_owned()), ..Item::new(key_name(name), keys) }.that_is(name)
            };
            let reset = Item::new(commands::RESET_KEYS, "All keys as they were at first");
            return shortcuts::ACTIONS.iter().map(row).chain([reset]).collect();
        }
        if is("statusline", name) {
            let shown = |part: &str| self.look.line_parts.iter().any(|shown| shown == part);
            let row = |(part, what): &(&str, &str)| {
                Item::new(*part, format!("{} {what}", if shown(part) { signs::DONE.0 } else { " " }))
                    .explained()
            };
            return commands::LINE_PARTS.iter().map(row).collect();
        }
        if is("theme", name) {
            let builtin = commands::choices(name).iter().map(|(name, detail)| item(name, detail));
            let own = self.themes.iter().map(|(file, read)| match read {
                Ok(_) => item(&file.name, &file.place),
                Err(why) => item(&file.name, why).explained(),
            });
            return builtin.chain(own).collect();
        }
        if is("model", name) {
            // One that has a short name stands there once, with that.
            let mut seen = HashSet::new();
            let row = |choice: &commands::Choice| {
                let id = choice.model.as_ref().map_or("", |model| &model.id);
                let credits = self.pays_in.zip(choice.model.as_ref());
                let detail = credits.and_then(|(credits, model)| {
                    crate::look::models::in_credits(&choice.detail, model, credits)
                });
                item(&choice.value, detail.as_deref().unwrap_or(&choice.detail)).that_is(id)
            };
            let all = self.models.iter();
            let once = all.filter(|choice| choice.model.as_ref().is_none_or(|model| seen.insert(&model.id)));
            return once.map(row).collect();
        }
        if is("effort", name) {
            // Only what the model of this session knows, under the names `/model` has for them.
            let known = self.models.iter().filter_map(|choice| choice.model.as_ref());
            let levels = known.filter(|model| model.id == self.model).map(|model| &model.efforts).next();
            let knows = |level: &str| {
                levels
                    .filter(|levels| !levels.is_empty())
                    .is_none_or(|levels| levels.iter().any(|known| foot::effort_name(*known) == level))
            };
            let levels = commands::choices(name).iter().filter(|(level, _)| knows(level));
            // Nobody has chosen one yet, and Enter right away leaves it at that.
            let own = || item(OWN_LEVEL, "Use the model's default");
            let first = self.effort.is_none().then(own);
            // With a level there is a way back from it, for new sessions.
            let last = self.effort.is_some().then(own);
            let levels = levels.map(|(level, detail)| item(level, detail));
            return first.into_iter().chain(levels).chain(last).collect();
        }
        let mode = |value: &str| match commands::read(&format!("/{name} {value}")) {
            Asked::Engine(Command::SetPermissionMode { mode }) => Some(foot::mode_name(mode)),
            _ => None,
        };
        let is_allowed = |value: &str| match commands::read(&format!("/{name} {value}")) {
            Asked::Engine(Command::SetPermissionMode { mode }) => self.may_choose(mode),
            _ => true,
        };
        let choices = commands::choices(name).iter().filter(|(value, _)| is_allowed(value));
        choices
            .map(|(value, detail)| match mode(value) {
                // By the name that stands in the last line, and found by what is typed as well.
                Some(name) => {
                    let has_none = matches!(self.sandbox, Some(Sandbox::Missing | Sandbox::NothingRuns(_)));
                    let detail = commands::without_sandbox(value).filter(|_| has_none).unwrap_or(detail);
                    Item { value: Some(name.to_owned()), label: name.to_owned(), ..item(value, detail) }
                        .that_is(value)
                }
                None => item(value, detail),
            })
            .collect()
    }

    pub(super) fn command_name(&self) -> &str {
        self.draft.text().trim_start_matches('/').split(' ').next().unwrap_or("")
    }

    /// Choosing it would change nothing.
    pub(super) fn is_in_use(&self, name: &str, value: &str) -> bool {
        if is("effort", name) && value == OWN_LEVEL {
            return self.effort.is_none();
        }
        match commands::read(&format!("/{name} {value}")) {
            Asked::Engine(Command::SetModel { model }) => {
                model == self.model || self.model_known_as(&model).is_some_and(|known| known.id == self.model)
            }
            Asked::Engine(Command::SetEffort { effort }) => Some(effort) == self.effort,
            Asked::Engine(Command::SetPermissionMode { mode }) => mode == self.mode,
            Asked::View(view) => view == self.look.view,
            Asked::Theme(name) => name == self.look.theme || (name == "auto" && self.look.theme.is_empty()),
            _ => false,
        }
    }

    /// A part comes and goes with the same words, and the list stays open for the next one. Other words
    /// are what somebody wants to have written.
    fn change_line(&mut self, words: String) {
        if !commands::LINE_PARTS.iter().any(|(part, _)| *part == words) {
            return self.effects.push(Effect::WriteLine(words));
        }
        let parts = &mut self.look.line_parts;
        match parts.iter().position(|part| *part == words) {
            Some(at) => drop(parts.remove(at)),
            None => parts.push(words),
        }
        self.effects.push(Effect::SaveLine(self.look.line_parts.clone()));
        self.type_command("/statusline ");
    }

    /// Words of the program for the model, on behalf of the person.
    pub fn send_words(&mut self, words: String) {
        self.send_parts(vec![Part::Text { text: words }]);
    }

    /// Some words of a theme from a file can't be read. They are shown stronger, and that is said.
    fn say_what_is_unreadable(&mut self, name: &str) {
        let Some((_, Ok(theme))) = self.themes.iter().find(|(file, _)| file.name == name) else { return };
        let faint = [&theme.dark, &theme.light].into_iter().flat_map(|side| side.unreadable(None));
        let mut parts: Vec<String> = faint.map(|(what, found)| format!("{what} ({found:.1} : 1)")).collect();
        parts.sort();
        parts.dedup();
        if !parts.is_empty() {
            let said = format!(
                "In the theme {name} some words can't be read on their background: {}. They are shown stronger",
                parts.join(", ")
            );
            self.transcript.note(&said, WARN);
        }
    }

    /// What the list holds has changed while it is open. The mark stays where somebody put it.
    pub(super) fn list_again(&mut self) {
        if let Some(query) = self.menu.as_ref().map(|menu| menu.query.clone()) {
            self.look_for(query, false);
        }
    }

    pub(super) fn is_choosing_theme(&self) -> bool {
        self.menu.as_ref().is_some_and(|menu| menu.kind == Kind::Argument) && is("theme", self.command_name())
    }

    /// The models to choose from, best known first.
    pub fn set_models(&mut self, models: Vec<commands::Choice>, more_come: bool) {
        (self.models, self.more_models_come) = (models, more_come);
        self.name_models();
        if self.draft.has_pictures() {
            self.warn_of_blind_model();
        }
        if is("effort", self.command_name())
            && self.menu.as_ref().is_some_and(|menu| menu.kind == Kind::Argument)
        {
            // Now it is known which levels the model has.
            self.list_again();
        }
        if !is("model", self.command_name()) {
            return;
        }
        // In the first session of all they arrive a moment after the start, and somebody waits.
        let open = self.menu.as_ref().filter(|menu| menu.kind == Kind::Argument);
        match open.map(|menu| menu.query.clone()) {
            Some(query) => self.look_for(query, false),
            None if self.menu.is_none() => self.offer_what_follows("model"),
            None => {}
        }
        if !(self.models.is_empty() && more_come) {
            self.waiting_key_counts(true);
        }
    }

    /// Open the list of what may follow this command, when the prompt ends right behind it.
    pub(super) fn offer_what_follows(&mut self, command: &str) {
        if self.is_command && is(command, self.command_name()) && self.draft.text().ends_with(' ') {
            self.complete(Key::new(Code::Char(' ')));
        }
    }

    fn is_choosing_session(&self) -> bool {
        self.menu.as_ref().is_some_and(|menu| menu.kind == Kind::Argument)
            && is("resume", self.command_name())
    }

    /// Below the list, as long as it is open. Whoever chooses one while something works stops that.
    pub(super) fn say_keys_of_sessions(&mut self) {
        if !self.is_choosing_session() {
            return;
        }
        let hint = match (self.has_work(), self.everywhere) {
            (false, false) => "ctrl+a all folders",
            (false, true) => "ctrl+a this folder",
            (true, false) => "enter stop here and open   ctrl+a all folders",
            (true, true) => "enter stop here and open   ctrl+a this folder",
        };
        self.menu.iter_mut().for_each(|menu| menu.hint = Some(hint));
    }

    pub(super) fn search(&mut self, query: String) {
        self.look_for(query, true);
    }

    /// `is_new` is false when the same words are looked for in a new list.
    fn look_for(&mut self, query: String, is_new: bool) {
        let Some(menu) = &mut self.menu else { return };
        if is_new {
            menu.waits = None;
        }
        menu.query.clone_from(&query);
        self.asked += 1;
        menu.asked = self.asked;
        let kind = menu.kind;
        if kind == Kind::File {
            menu.searches();
            self.effects.push(Effect::FindFiles { asked: self.asked, query });
            return;
        }
        if self.is_choosing_session() {
            let is_all = query.trim().is_empty();
            if let Some(menu) = &mut self.menu {
                menu.searches();
                let nothing = match (is_all, self.everywhere) {
                    (true, false) => "No earlier sessions in this folder",
                    (true, true) => "No earlier sessions",
                    (false, false) => "No session in this folder matches",
                    (false, true) => "No session matches",
                };
                menu.nothing = Some(nothing.into());
            }
            self.say_keys_of_sessions();
            self.effects.push(Effect::FindSessions { asked: self.asked, query, everywhere: self.everywhere });
            return;
        }
        if kind == Kind::Argument && self.finds(self.command_name()) {
            if let Some(menu) = &mut self.menu {
                (menu.is_searching, menu.nothing) = (true, Some("No commit with these words".into()));
            }
            self.effects.push(Effect::FindReviews { asked: self.asked, query });
            return;
        }
        let all: Vec<Item> = match kind {
            Kind::Command => self.all_commands(&query),
            Kind::Skill => self.custom_commands().collect(),
            Kind::Argument => self.arguments(),
            Kind::Turn => {
                let prompt = |(seq, text): (u64, &str)| Item {
                    value: Some(seq.to_string()),
                    ..Item::new(
                        text::prose(text).replace('\n', " "),
                        self.rewinds.get(&seq).map(receipt::in_short).unwrap_or_default(),
                    )
                };
                self.transcript.prompts().map(prompt).collect()
            }
            _ => {
                // Among prompts a command has its sign, as it was typed.
                let sign = if self.began_as_own() { "" } else { "!" };
                let item = |past: &Past| {
                    let text = past.words.text();
                    let label = if past.is_own { format!("{sign}{text}") } else { text.to_owned() };
                    let command = past.is_own.then(|| text.to_owned());
                    Item { value: command, ..Item::new(label, "").that_wants_more(true) }
                };
                let comes_back = self.comes_back();
                let was_sent = |past: &&Past| !self.emptied.iter().any(|emptied| emptied.is_same(past));
                let past = self.history.iter().rev().filter(|past| comes_back(past));
                past.filter(was_sent).map(item).collect()
            }
        };
        let is_model = kind == Kind::Argument && is("model", self.command_name());
        let all = if is_model { self.models_to_show(&query, &all) } else { all };
        let found = match kind {
            _ if is_model => None,
            Kind::Command | Kind::Skill | Kind::Argument => Some(nearest_first(&query, &all)),
            _ => fuzzy::best(&query, all.iter().map(Item::sought), all.len(), || false),
        };
        let is_choice = kind == Kind::Argument && query.is_empty();
        let order = match found {
            Some(found) if !query.is_empty() => found,
            _ => (0..all.len()).collect(),
        };
        // Enter right away changes nothing.
        let name = self.command_name();
        let in_use = is_choice.then(|| {
            order
                .iter()
                .position(|at| self.is_in_use(name, all[*at].value.as_ref().unwrap_or(&all[*at].label)))
        });
        let more_come = is("model", name) && self.more_models_come;
        let nothing = match name {
            _ if kind != Kind::Argument || is("model", name) => None,
            _ if is("statusline", name) => Some("No such part. Enter has the agent write a line like this"),
            _ => Some("Nothing matches"),
        };
        if let Some(menu) = &mut self.menu {
            menu.nothing = nothing.map(Into::into);
            menu.grows(more_come);
            menu.show(order.into_iter().map(|index| all[index].clone()).collect(), is_new);
            if !menu.has_moved() {
                menu.selected = in_use.flatten().unwrap_or(0);
            }
        }
    }

    /// Each by the name that somebody seems to type, which can be another one than ours: `/doctor` for
    /// `/status`.
    fn all_commands(&self, query: &str) -> Vec<Item> {
        let builtin = BUILTINS.iter().map(|builtin| {
            // A skill of the person's own with such a name goes before it, and is in the list itself.
            let is_free = |name: &&&str| !self.custom.iter().any(|custom| custom.name == **name);
            let others = builtin.also.iter().filter(is_free).filter(|_| !query.is_empty());
            // Ours is the last one, so it wins where two are as near.
            let names = others.rev().chain([&builtin.name]);
            let name = names.max_by_key(|name| fuzzy::nearness(query, name)).unwrap_or(&builtin.name);
            let takes_words = !builtin.argument.is_empty();
            Item::new(format!("/{name}"), builtin.description).that_wants_more(takes_words)
        });
        // One that is none here, for whoever typed the whole of it. It takes the place of nothing that fits.
        let is_own = self.custom.iter().any(|custom| custom.name.eq_ignore_ascii_case(query));
        let elsewhere = commands::elsewhere(query).filter(|_| !is_own);
        let elsewhere = elsewhere
            .map(|why| Item::new(format!("/{query}"), why).that_fits(commands::fit_of_elsewhere(query)));
        let says_what_to_use = elsewhere.is_some() && commands::fit_of_elsewhere(query) == Fit::Elsewhere;
        // One of our second names that only begins like that isn't what they meant: `/app` is no `/approvals`.
        let builtin = builtin.zip(BUILTINS).map(|(mut item, builtin)| {
            let is_second_name = item.label != format!("/{}", builtin.name);
            if says_what_to_use && is_second_name && item.fit(query) < Some(Fit::Whole) {
                item.fits = Some(Fit::Within);
            }
            item
        });
        let mut all: Vec<Item> = builtin.chain(elsewhere).chain(self.custom_commands()).collect();
        let has_name = all.iter().any(|item| item.fit(query) >= Some(Fit::Elsewhere));
        if has_name || query.chars().count() < LEAST_ABOUT {
            return all;
        }
        // No name fits, so what one of the person's own is for finds it. Further down a description also says what it
        // is not for.
        let (own, wanted) = (all.len() - self.custom.len(), search::query(query));
        for (item, custom) in all[own..].iter_mut().zip(&self.custom) {
            let about = search::word_at(first_sentence(&custom.description), &wanted);
            let about = about.map(|at| Fit::About(Reverse(at)));
            item.fits = item.fit(query).max(about);
        }
        all
    }

    /// The command somebody may have meant with this name that is none, with its slash.
    fn nearest_command(&self, name: &str) -> Option<String> {
        let ours = BUILTINS.iter().flat_map(|builtin| [&builtin.name].into_iter().chain(builtin.also));
        let all = ours.copied().chain(self.custom.iter().map(|custom| custom.name.as_str()));
        let near = all.map(|other| (fuzzy::distance(name, other), other)).min_by_key(|(far, _)| *far);
        // Of a short name nearly every other one is only a few letters away.
        near.filter(|(far, _)| far * 3 <= name.chars().count())
            .map(|(_, name)| format!("/{}", text::exact(name)))
    }

    fn custom_commands(&self) -> impl Iterator<Item = Item> {
        self.custom.iter().map(|custom| {
            let what = [&*custom.argument, &*custom.description].join(if custom.argument.is_empty() {
                ""
            } else {
                "  "
            });
            Item::new(format!("/{}", custom.name), what).that_wants_more(true)
        })
    }

    /// Files that fit, for the list that asked. Answers to an older question are dropped.
    pub fn found(&mut self, asked: u64, files: Vec<String>, is_first: bool) {
        let agents = self.agents_that_fit(&files);
        let mut items: Vec<Item> =
            files.into_iter().map(|file| Item::new(file, "").that_wants_more(true)).collect();
        // From the last one on, so that the places of the others stay.
        for (at, agent) in agents.into_iter().rev() {
            items.insert(at, agent);
        }
        self.list_is_here(asked, Kind::File, items, is_first);
    }

    /// The person's own agents, a few of them as long as nothing is typed, and ours for whoever types their name,
    /// each with its place among the files. `@` mostly means a file, so those that fit as well stand before it, but
    /// it stays in sight. What has the very name of a file is not the agent.
    fn agents_that_fit(&self, files: &[String]) -> Vec<(usize, Item)> {
        let Some(query) = self.menu.as_ref().map(|menu| &*menu.query) else { return Vec::new() };
        let [own, ours] = &self.kinds;
        let of_file = |file: &String| {
            let file = file.trim_end_matches('/');
            let name = file.rsplit('/').next().unwrap_or(file);
            fuzzy::nearness(query, name).max(fuzzy::nearness(query, file))
        };
        let all = own.iter().chain(ours.iter().filter(|_| !query.is_empty()));
        let free = all.filter(|(name, _)| !files.iter().any(|file| file.trim_end_matches('/') == name));
        let near = free.filter_map(|kind| Some((fuzzy::nearness(query, &kind.0)?, kind)));
        let mut near: Vec<_> = near.filter(|(near, _)| *near >= Nearness::Word).collect();
        near.sort_by_key(|(near, _)| Reverse(*near));
        if query.is_empty() {
            near.truncate(MOST_AGENTS);
        }
        let row = |(near, (name, about)): (Nearness, &(String, String))| {
            let before = files.iter().take_while(|file| of_file(file) >= Some(near)).count();
            // Its first sentence. The others are for the model, on when to use it.
            let about = text::prose(about.lines().next().unwrap_or_default());
            let about = first_sentence(&about).trim_end_matches('.');
            let item = Item::new(text::exact(name), format!("agent   {about}")).that_wants_more(true);
            (before.min(FILES_FIRST), item)
        };
        near.into_iter().map(row).collect()
    }

    /// What a list asked for. A key that came before it counts now, unless somebody marked something in what was
    /// there until then: that is another list.
    fn list_is_here(&mut self, asked: u64, kind: Kind, items: Vec<Item>, is_first: bool) {
        let menu = self.menu.as_mut().filter(|menu| menu.asked == asked && menu.kind == kind);
        let Some(menu) = menu else { return };
        let was_old = menu.is_searching && menu.has_moved();
        menu.show(items, is_first || was_old);
        self.waiting_key_counts(!was_old && self.list_has_keyboard());
    }

    /// The list has what fits, and a key waited for that. It counts for the words that stood there then, and what was
    /// written since goes to what comes next. A command goes out as it was typed when nothing fits: the list doesn't know
    /// every name. In a sentence all of it stays in the line then, and nothing is sent.
    pub(super) fn waiting_key_counts(&mut self, counts: bool) {
        let Some((key, end)) = self.menu.as_mut().and_then(|menu| menu.waits.take()) else { return };
        if self.draft.cursor() <= end {
            if counts {
                self.menu_key(key);
            }
            return;
        }
        let is_taken = |menu: &Menu| menu.kind == Kind::Argument || menu.marked().is_some();
        let counts = counts && self.menu.as_ref().is_some_and(is_taken);
        let Some(next) = counts.then(|| self.draft.take_behind(end)).flatten() else {
            return self.leave_word();
        };
        self.menu_key(key);
        for (text, is_brought) in next.pieces() {
            if is_brought {
                self.draft.put(&Words::brought(text));
            } else {
                text.chars().for_each(|letter| self.edit_draft(Code::Char(letter).into()));
            }
        }
    }

    /// A key behind one that waits for the list. False when it is for the list, which takes back the one that waits.
    fn key_behind_waiting(&mut self, key: Key) -> bool {
        let Some((_, end)) = self.menu.as_ref().and_then(|menu| menu.waits) else { return false };
        let has_more = self.draft.cursor() > end;
        let is_plain = !(key.ctrl || key.alt);
        let is_new_line = match key.code {
            Code::Enter if is_plain && !key.shift && has_more && self.ends_in_backslash() => {
                self.draft.key(Code::Backspace.into());
                true
            }
            Code::Enter => key.shift || key.alt,
            Code::Char('j') => key.ctrl && !key.alt,
            _ => false,
        };
        let key = if is_new_line { Code::Char('\n').into() } else { key };
        match key.code {
            Code::Char(_) if is_plain || is_new_line => {
                self.typed_at = Some(self.now);
                self.draft.hold_behind(end);
                self.draft.key(key);
            }
            Code::Backspace if is_plain && has_more => {
                self.draft.key(key);
            }
            // There is nobody yet to send it to. It stays in sight, for an Enter that comes after the list.
            Code::Enter if is_plain && has_more => {}
            Code::Escape => {
                if has_more {
                    self.draft.complete(end, "");
                }
                if let Some(menu) = &mut self.menu {
                    menu.waits = None;
                }
            }
            _ if has_more => {
                self.leave_word();
                return false;
            }
            _ => return false,
        }
        true
    }

    /// None fits in this folder, and so many do in others. The list says so, beside the key that shows them.
    pub fn fit_elsewhere(&mut self, asked: u64, count: usize) {
        let menu = self.menu.as_mut().filter(|menu| menu.asked == asked && count > 0);
        if let Some(nothing) = menu.and_then(|menu| menu.nothing.as_mut()) {
            let many = if count < MOST_FOUND { "" } else { " or more" };
            let others = if count == 1 { "another folder" } else { "other folders" };
            nothing.to_mut().push_str(&format!(". {count}{many} in {others}"));
        }
    }

    /// Not all could be read, so an empty list doesn't say that there are none. And a key that waits for the list means
    /// what stands on top of the whole one: it goes on waiting, and when this was the last look it means nothing.
    pub fn part_of_sessions(
        &mut self,
        asked: u64,
        sessions: Vec<commands::Choice>,
        is_first: bool,
        is_last: bool,
    ) {
        let Some(menu) = self.menu.as_mut().filter(|menu| menu.asked == asked) else { return };
        menu.nothing = Some("Your sessions can't be read right now. Try again in a moment".into());
        let waits = menu.waits.take();
        self.show_sessions(asked, sessions, is_first);
        if let Some(menu) = &mut self.menu {
            menu.waits = waits;
        }
        if is_last {
            self.waiting_key_counts(false);
        }
    }

    /// Sessions that fit, or what can be reviewed, for the list that asked.
    pub fn found_sessions(&mut self, asked: u64, sessions: Vec<commands::Choice>) {
        self.show_sessions(asked, sessions, true);
    }

    /// The same list after another look. The mark stays where somebody put it.
    pub fn sessions_again(&mut self, asked: u64, sessions: Vec<commands::Choice>) {
        self.show_sessions(asked, sessions, false);
    }

    fn show_sessions(&mut self, asked: u64, sessions: Vec<commands::Choice>, is_first: bool) {
        let item = |session: commands::Choice| {
            let label = session.label.unwrap_or_else(|| session.value.clone());
            let goes_on = session.value.ends_with(' ');
            Item { value: Some(session.value), ..Item::new(label, session.detail) }.that_wants_more(goes_on)
        };
        self.list_is_here(asked, Kind::Argument, sessions.into_iter().map(item).collect(), is_first);
    }

    /// Nothing lies over the list at the prompt, so a key means it.
    pub(super) fn list_has_keyboard(&self) -> bool {
        self.questions.is_empty() && !self.has_page() && self.agent_list.is_none() && self.reading.is_none()
    }

    /// Returns false for keys that go on to the prompt.
    pub(super) fn menu_key(&mut self, key: Key) -> bool {
        if self.key_behind_waiting(key) {
            return true;
        }
        if self.is_choosing_model() && self.model_key(key) {
            return true;
        }
        if key.code == Code::Char('a') && key.ctrl && self.is_choosing_session() {
            self.everywhere = !self.everywhere;
            if let Some(query) = self.menu.as_ref().map(|menu| menu.query.clone()) {
                self.look_for(query, true);
            }
            return true;
        }
        let has_no_models = self.is_choosing_model() && self.models.is_empty() && self.more_models_come;
        // One of the person's own is found a moment after the list opens. Those of ours are there at once.
        let has_none = self.menu.as_ref().is_some_and(|menu| menu.count() == 0);
        let themes_come = self.themes_come && has_none && self.is_choosing_theme();
        // The second time it means what stands there, whatever is found.
        let has_waited = self.menu.as_mut().is_some_and(|menu| menu.waits.take().is_some());
        let is_too_early = !has_waited
            && (themes_come || self.menu.as_ref().is_some_and(|menu| menu.is_searching))
            && !(key.shift || key.alt || key.ctrl);
        let waits = match key.code {
            Code::Enter => has_no_models || is_too_early,
            Code::Tab => is_too_early && !themes_come,
            _ => false,
        };
        if waits {
            // A review costs something, so only an Enter that has seen how much there is to read is a yes.
            let is_a_yes = self.finds(self.command_name());
            if let Some(menu) = self.menu.as_mut().filter(|_| !is_a_yes) {
                // All behind the command is looked for, and for a file what stands before the cursor.
                let is_all = menu.kind == Kind::Argument;
                let end = if is_all { self.draft.text().len() } else { self.draft.cursor() };
                menu.waits = Some((key, end));
            }
            return true;
        }
        let finds = self.finds(self.command_name());
        let Some(menu) = &mut self.menu else { return false };
        let is_slash = key.code == Code::Char('/') && !(key.ctrl || key.alt);
        if is_slash && menu.kind == Kind::Turn && menu.query.is_empty() {
            // Nobody looks for a prompt with it. What was being written comes back after the command.
            self.close_list();
            self.type_command("/");
            return true;
        }
        match key.code {
            Code::Up => menu.go(false),
            Code::Down => menu.go(true),
            Code::Char('p') if key.ctrl => menu.go(false),
            Code::Char('n' | 'r') if key.ctrl => menu.go(true),
            Code::PageUp | Code::PageDown => menu.page(key.code == Code::PageDown),
            Code::Escape => {
                let (kind, from, has_words) = (menu.kind, menu.from, !menu.query.is_empty());
                if self.close_list() {
                } else if kind == Kind::Argument {
                    // Nothing was chosen, so nothing stays behind.
                    self.draft.take();
                    self.is_command = false;
                } else if matches!(kind, Kind::File | Kind::Command) && !has_words {
                    // The sign was only there for the list.
                    self.draft.complete(from - 1, "");
                }
                self.uncover_draft();
            }
            Code::Tab => self.take_item(false),
            // There is nothing to choose from at all, and the list says so.
            Code::Enter if menu.kind == Kind::Argument && menu.query.is_empty() && menu.count() == 0 => {}
            // The yes to a review is for what stands in its row, and that is on its way.
            Code::Enter if menu.kind == Kind::Argument && finds && menu.is_searching => {}
            Code::Enter if !(key.shift || key.alt || key.ctrl) => {
                // In a sentence Enter sends, unless somebody has chosen in the list. A command whose letters
                // only happen to be in what was typed isn't taken either.
                let is_meant = match menu.kind {
                    _ if menu.has_moved() => true,
                    Kind::Skill => false,
                    Kind::Command => menu.marked().is_some_and(|item| item.is_meant(&menu.query)),
                    _ => true,
                };
                if menu.marked().is_none() || !is_meant {
                    // Nothing fits, so there is nothing to take, and Enter means what it always
                    // does. Who is quicker than the search may still want one of its files.
                    let sends = match menu.kind {
                        Kind::Command | Kind::Argument | Kind::Skill => true,
                        Kind::File => !menu.is_searching,
                        Kind::History | Kind::Turn | Kind::Own => false,
                    };
                    self.menu = None;
                    if sends {
                        self.send();
                    }
                } else {
                    self.take_item(true);
                }
            }
            _ => return false,
        }
        true
    }

    pub(super) fn take_item(&mut self, may_run: bool) {
        let Some(menu) = self.menu.take() else { return };
        let Some(item) = menu.marked().cloned() else { return };
        let typed = self.draft.text().to_owned();
        match menu.kind {
            Kind::Own => self.take_completed(&item),
            Kind::History => {
                // Only a command has a value of its own.
                let is_own = item.value.is_some();
                let chosen = Past { words: Words::brought(&item.value.unwrap_or(item.label)), is_own };
                let kept = self.history.iter().find(|past| past.is_same(&chosen)).cloned();
                self.bring_back(&kept.unwrap_or(chosen));
                (self.browsing, self.unsent) = (None, None);
            }
            Kind::Turn => {
                self.draft = self.unsent.take().unwrap_or_default();
                let to_event = item.value.and_then(|seq| seq.parse().ok());
                self.prompt_chosen = to_event;
                self.commands.push(Command::PlanRewind { to_event });
            }
            Kind::File => {
                // A folder goes on: its files come next.
                let is_folder = item.label.ends_with('/');
                let file = match (is_folder, item.label.contains(char::is_whitespace)) {
                    (true, _) => item.label.clone(),
                    // Without quotes nobody could tell where the name ends.
                    (_, true) => format!("\"{}\" ", item.label),
                    _ => format!("{} ", item.label),
                };
                self.draft.complete(menu.from, &file);
                if is_folder {
                    self.menu = Some(Menu::new(Kind::File, menu.from));
                    self.search(item.label);
                }
            }
            Kind::Skill => {
                self.draft.complete(menu.from, &format!("{} ", item.label.trim_start_matches('/')));
            }
            Kind::Command => {
                // Whatever can take words after it waits for them, unless its whole name was typed by hand
                // and says enough.
                let is_whole = menu.query.eq_ignore_ascii_case(item.sought_name())
                    && !matches!(commands::read(&item.label), Asked::Wrong(_))
                    && !self.finds(item.sought_name());
                self.draft.complete(menu.from, item.sought_name());
                if may_run && (!item.wants_more || is_whole) {
                    self.send_choice(&typed);
                } else {
                    // The list of what may follow opens at once.
                    self.edit_draft(Code::Char(' ').into());
                }
            }
            Kind::Argument if is("effort", self.command_name()) && item.label == OWN_LEVEL => {
                self.draft.take();
                self.is_command = false;
                self.uncover_draft();
                self.effects.push(Effect::OwnLevel { stays: self.effort });
            }
            Kind::Argument => {
                let level = self.chosen_level(&item.label);
                self.draft.hold_behind(usize::MAX);
                let value = item.value.as_ref().unwrap_or(&item.label);
                self.draft.complete(menu.from, value);
                if item.wants_more {
                    // The next list, with what it can be.
                    self.menu = Some(Menu::new(Kind::Argument, menu.from));
                    self.search(value.clone());
                } else if may_run {
                    self.level_beside = level;
                    self.send_choice(&typed);
                    self.level_beside = None;
                }
            }
        }
    }

    // ---- Questions and panels ----

    /// Letters always belong to the draft. Only a key that stands alone, after a quiet moment
    /// with the whole question on screen, answers.
    /// A key that counts, for the plan on screen. False when there is none.
    pub(super) fn plan_key(&mut self, key: Key) -> bool {
        let Some(plan) = self.questions.planned() else { return false };
        let request_id = plan.request_id.clone();
        match plan.key(key) {
            None => {}
            Some(Said::Answer(answer)) => {
                (self.answered_at, self.typed_at) = (Some(self.now), None);
                self.questions.done();
                self.commands.push(Command::AnswerPlan { request_id, answer });
            }
            Some(Said::Stop(words)) => {
                self.questions.done();
                let mut back = Composer::default();
                back.set(&words.into());
                self.in_main_prompt(|app| app.give_back(back));
                self.stop();
            }
            Some(Said::Edit(text)) => {
                self.is_editing_plan = true;
                self.effects.push(Effect::Edit(text));
            }
        }
        true
    }

    /// What came of a key or a click in a question of the model.
    pub(super) fn asked_and_done(&mut self, done: Option<Done>) {
        let answers = match done {
            None => return,
            Some(Done::Warn) if !self.is_second(&Again::Discard) => {
                return self.ask_again(Again::Discard, "esc again discard answers");
            }
            Some(Done::Send(answers)) => answers,
            Some(Done::Warn | Done::Leave) if self.questions.esc_stops() => return self.stop(),
            // No answer is an answer too: the agent hears that, and goes on.
            Some(Done::Warn | Done::Leave) => Vec::new(),
        };
        let Some(request_id) = self.questions.asked().map(|ask| ask.request_id.clone()) else { return };
        (self.answered_at, self.typed_at) = (Some(self.now), None);
        self.questions.done();
        self.commands.push(Command::Answer { request_id, answers });
    }

    /// What a question has to know about the rest of the screen before it takes a key or is drawn.
    pub(super) fn tell_questions(&mut self) {
        self.questions.has_words = !self.draft.is_blank();
        self.questions.is_at_work = self.turn.is_some();
    }

    pub(super) fn question_key(&mut self, key: Key) {
        if self.questions.reads(key) {
            return;
        }
        // Esc allows nothing, so nobody has to have read the question first, and it is never lost. The
        // question that isn't on the terminal yet is no question to anybody: Esc is for the work then.
        let is_no = key.code == Code::Escape && !key.repeat;
        if is_no && !self.questions.was_shown() {
            return self.stop();
        }
        match self.questions.keyboard() {
            keyboard if keyboard.is_for_words() && key.code != Code::Escape => {
                return self.key_beside_question(key);
            }
            // What was written is nearer than a no.
            Keyboard::Lent if is_no => return self.questions.give_back(),
            _ => {}
        }
        let counts = is_no || self.questions.is_armed() && key.is_alone();
        // Once it takes answers, typing is the answer in one's own words. The end of a paste is no Enter.
        let is_text = key.code != Code::Enter || !(key.repeat || key.burst);
        let is_armed = is_no || self.questions.is_armed() && is_text;
        let is_new = self.questions.is_last_page_new();
        if is_armed && let Some(ask) = self.questions.asked() {
            let sends = matches!(key.code, Code::Enter | Code::Char('1'..='9'));
            let done = if is_new && sends { None } else { ask.key(key) };
            return self.asked_and_done(done);
        }
        if is_armed && !matches!(key.code, Code::PageUp | Code::PageDown) && self.plan_key(key) {
            return;
        }
        // It answers nothing, so it needs no quiet moment.
        if key.code == Code::Tab && !key.shift && !key.burst && self.questions.put_off() {
            return;
        }
        let answer = match key.code {
            _ if !matches!(
                key,
                Key { code: Code::Enter, shift: false, .. } | Key { code: Code::Escape, .. }
            ) && self.questions.words().is_some() =>
            {
                if let Some(words) = self.questions.words() {
                    match key.code {
                        Code::Up if !words.go_row(false) => self.questions.leave_words(),
                        Code::Up => {}
                        Code::Down => drop(words.go_row(true)),
                        _ => drop(words.key(key)),
                    }
                }
                None
            }
            Code::Up | Code::Down if counts || key.repeat => {
                self.questions.select(if key.code == Code::Up { -1 } else { 1 });
                None
            }
            Code::PageUp | Code::PageDown => {
                self.questions.scroll(key.code == Code::PageDown);
                None
            }
            Code::Enter if counts && self.questions.words().is_some() => self.questions.send_words(),
            Code::Enter if counts => self.questions.choose(),
            Code::Escape if counts && self.questions.esc_stops() => return self.stop(),
            Code::Escape if counts => self.questions.step_back(),
            Code::Char(digit @ '1'..='9') if counts => {
                let index = digit as usize - '1' as usize;
                if self.questions.mark(index) { self.questions.choose() } else { None }
            }
            // The first letter of a word, when something stands there.
            Code::Char('y') if counts && self.draft.is_empty() && self.questions.takes_y() => {
                self.questions.answer(Decision::Allow)
            }
            // Meant for the question, and too early for an answer.
            Code::Char('1'..='9')
                if self.questions.is_next_step() || self.questions.keyboard() == Keyboard::Lent =>
            {
                self.questions.key_pressed(self.now);
                None
            }
            _ => {
                self.questions.key_pressed(self.now);
                if matches!(key.code, Code::Char(_)) {
                    self.questions.give_back();
                }
                // Alt+y is also how Esc and a quick y arrive.
                if !(key.alt || key.code == Code::Enter) {
                    self.edit_draft(key);
                    self.menu = None;
                }
                None
            }
        };
        if let Some(question::Answered { request_id, decision, frees_edits }) = answer {
            (self.answered_at, self.typed_at) = (Some(self.now), None);
            let has_more = self.questions.is_empty() && self.transcript.has_waiting(2);
            self.answered_one = (has_more && !frees_edits).then_some(self.now);
            if frees_edits {
                // Before the answer, so that it holds for the next edit already.
                self.commands.push(Command::SetPermissionMode { mode: PermissionMode::AcceptEdits });
            }
            self.commands.push(Command::Permission { request_id, decision });
        }
    }

    /// A key while words stand in the prompt: it is for them. Only an arrow goes to the question.
    fn key_beside_question(&mut self, key: Key) {
        let is_plain = !(key.shift || key.alt || key.ctrl);
        match key.code {
            Code::Up | Code::Down if is_plain && self.questions.was_shown() => self.questions.lend(self.now),
            Code::PageUp | Code::PageDown => self.questions.scroll(key.code == Code::PageDown),
            Code::Tab if !key.shift && !key.burst && self.questions.put_off() => {}
            Code::Enter => self.send_beside_question(key),
            _ => {
                self.questions.key_pressed(self.now);
                // Alt+y is also how Esc and a quick y arrive.
                if !key.alt {
                    self.edit_draft(key);
                    self.menu = None;
                }
            }
        }
    }

    /// Enter does with the words what it does while the agent works. The next one may be for the question, so it has
    /// to be read again before that.
    fn send_beside_question(&mut self, key: Key) {
        // One more Enter right after an answer was for a question, too. Half a sentence doesn't go out with it.
        let is_for_a_question = self.answered_at.is_some_and(|at| self.now.saturating_sub(at) < FOLLOWS_MS);
        let is_command = self.is_command && commands::find(self.command_name()).is_some();
        let text = self.draft.text().trim().to_lowercase();
        // Most likely an answer, and as words it would only reach the agent after one.
        let is_answer = matches!(text.as_str(), "y" | "n" | "yes" | "no")
            || text.len() == 1 && matches!(text.as_bytes()[0], b'1'..=b'9');
        if key.repeat || key.burst || is_for_a_question {
            // Nobody pressed it for these words.
        } else if text.is_empty() {
            self.say("↑ goes to the question");
        } else if is_command {
            self.say("Answer the question first    enter then runs this command");
        } else if is_answer && !self.is_confirmed(&text) {
            self.say("↑ goes to the question    enter sends this as a message");
        } else {
            // A command of one's own is no word to the agent. Whoever looked something up with it comes back to answer.
            let is_own = self.draft.is_own();
            self.prompt_key(key);
            if self.draft.is_empty() && !is_own {
                self.questions.was_written_beside();
            }
        }
        self.questions.key_pressed(self.now);
    }

    pub(super) fn open(&mut self, what: What) {
        self.page = None;
        self.panels += 1;
        let (number, in_frame) = (self.panels, false);
        // Whoever asks for the last undo to be undone doesn't ask for newer work to go, so Enter alone leaves it.
        let selected = match &what {
            What::Undo(plan, _) if plan.new_work.is_some() => what.count() - 1,
            _ => 0,
        };
        let (quiet, is_lent, is_written_beside) = (Quiet::default(), false, false);
        self.panel = Some(Panel { what, selected, quiet, number, in_frame, is_lent, is_written_beside });
    }

    /// What going back would do is known. A redo that takes nothing away but what it redoes needs no question.
    pub(super) fn planned(&mut self, plan: RewindPlan) {
        if self.redo != Some(plan.to_event) || plan.new_work.is_some() {
            let is_chosen = self.prompt_chosen.take() == Some(plan.to_event);
            return self.open(What::Undo(plan, is_chosen));
        }
        self.commands.push(Command::Rewind {
            to_event: plan.to_event,
            files: true,
            conversation: true,
            overwrite: Vec::new(),
            new_work: false,
        });
    }

    pub(super) fn panel_is_armed(&self) -> bool {
        self.panel.as_ref().is_some_and(|panel| panel.quiet.is_armed())
    }

    /// Who gets the next key while a panel stands there. The same as with a question of the agent.
    pub(super) fn keyboard_of_panel(&self) -> Keyboard {
        let Some(panel) = &self.panel else { return Keyboard::Question };
        match (!self.draft.is_blank(), panel.is_lent) {
            (true, true) => Keyboard::Lent,
            (true, false) => Keyboard::Words,
            (false, false) if panel.is_written_beside => Keyboard::NextWords,
            (false, _) => Keyboard::Question,
        }
    }

    /// Will a key count as its answer?
    pub(super) fn panel_takes_keys(&self) -> bool {
        self.panel_is_armed() && !self.keyboard_of_panel().is_for_words()
    }

    /// Undo and trust stand where the prompt is.
    fn panel_covers_prompt(&self) -> bool {
        self.panel.as_ref().is_some_and(|panel| !matches!(panel.what, What::Takeover(..)))
    }

    /// Whoever goes on typing wants the prompt, so what stands in its place goes away.
    fn uncover_prompt(&mut self) {
        if self.panel_covers_prompt() {
            let what = self.panel.take().map(|panel| panel.what);
            if matches!(what, Some(What::Server(..))) {
                self.page = None;
                return;
            }
            self.say(match what {
                Some(What::Undo(plan, _)) if plan.new_work.is_some() => {
                    "Nothing was changed. /redo asks again"
                }
                Some(What::Undo(..)) => "Nothing was undone. /undo asks again",
                Some(What::Payer(payer::Question::Other(_))) => "It is as it was. /login asks again",
                Some(What::Payer(_)) => "Nothing was changed. You are asked again after the next prompt",
                _ => "Still off. Use /trust to review.",
            });
        }
    }

    fn panel_key(&mut self, key: Key) {
        let covers = self.panel_covers_prompt();
        let keyboard = self.keyboard_of_panel();
        // Esc leaves everything as it is, so it counts at once.
        let is_no = key.code == Code::Escape && !key.repeat && covers;
        let counts = is_no || self.panel_takes_keys() && key.is_alone();
        let Some(panel) = &mut self.panel else { return };
        if let What::Takeover(_, shown @ Some(_)) = &mut panel.what {
            match key.code {
                Code::Up => shown.iter_mut().for_each(|shown| shown.scroll(-1)),
                Code::Down | Code::Enter => shown.iter_mut().for_each(|shown| shown.scroll(1)),
                Code::PageUp => shown.iter_mut().for_each(|shown| shown.scroll(-20)),
                Code::PageDown | Code::Char(' ') => shown.iter_mut().for_each(|shown| shown.scroll(20)),
                Code::Home => shown.iter_mut().for_each(|shown| shown.scroll(isize::MIN)),
                Code::End => shown.iter_mut().for_each(|shown| shown.scroll(isize::MAX)),
                Code::Escape | Code::Char('v' | 'q') => {
                    // The card has to be seen again before it takes an answer.
                    if let Some(Panel { what: What::Takeover(offer, _), .. }) = self.panel.take() {
                        self.open(What::Takeover(offer, None));
                    }
                }
                _ => {}
            }
            return;
        }
        if let (What::Undo(plan, _), Code::Char('o'), true) = (&panel.what, key.code, key.ctrl) {
            let names = undo::names(plan);
            return self.open_words("What goes back", &names);
        }
        match (key.code, keyboard) {
            (Code::Up | Code::Down, keyboard) if keyboard.is_for_words() => {
                panel.is_lent = true;
                if !panel.quiet.is_armed() {
                    panel.quiet.begin_again(self.now);
                }
                return;
            }
            (Code::Escape, Keyboard::Lent) if !covers => return panel.is_lent = false,
            _ => {}
        }
        let count = panel.what.count();
        let (leaves, trusts) = match &panel.what {
            What::Takeover(..) | What::Undo(..) => (count - 1, false),
            What::Payer(question) => (question.leaves(), false),
            // What runs something never stands where Esc goes.
            What::Trust(_) => (0, true),
            What::Server(server, _) => {
                let leaves = server.choices().1;
                (leaves, leaves == 0)
            }
        };
        let answer = match key.code {
            Code::Up => return panel.selected = panel.selected.saturating_sub(1),
            Code::Down => return panel.selected = (panel.selected + 1).min(count - 1),
            Code::Enter => Some(panel.selected),
            Code::Escape => Some(leaves),
            Code::Char('y') if trusts => Some(1),
            Code::Char('v') if matches!(panel.what, What::Takeover(..)) => Some(1),
            Code::Char(digit @ '1'..='9') => Some(digit as usize - '1' as usize).filter(|at| *at < count),
            _ => None,
        };
        if let Some(choice) = answer.filter(|_| counts) {
            return self.take_panel(choice);
        }
        panel.quiet.begin_again(self.now);
        let goes_on_writing = keyboard.is_for_words() && matches!(key.code, Code::Char(_));
        if covers && answer.is_some() && !key.burst && !goes_on_writing {
            // Too early to be an answer, and nobody would see it in the prompt.
            return;
        }
        if matches!(key.code, Code::Char(_)) {
            self.uncover_prompt();
        }
        if self.panel_covers_prompt() {
            return;
        }
        if key.code == Code::Enter && keyboard == Keyboard::NextWords {
            return self.say("↑ goes to the question");
        }
        let is_own = self.draft.is_own();
        self.prompt_key(key);
        let was_sent =
            key.code == Code::Enter && keyboard == Keyboard::Words && self.draft.is_empty() && !is_own;
        if let Some(panel) = self.panel.as_mut().filter(|_| was_sent) {
            panel.is_written_beside = true;
        }
    }

    pub(super) fn take_panel(&mut self, choice: usize) {
        let Some(Panel { what, .. }) = self.panel.take() else { return };
        match (what, choice) {
            (What::Takeover(offer, _), 0) => self.commands.push(Command::TakeOver { id: offer.id }),
            // The card stays until the answer covers it.
            (What::Takeover(offer, _), 1) => {
                self.commands.push(Command::ShowTakeover { id: offer.id.clone() });
                self.open(What::Takeover(offer, None));
            }
            (What::Takeover(offer, _), _) => self.commands.push(Command::DeclineTakeover { id: offer.id }),
            (What::Trust(question), choice) => match question.choose(choice) {
                trust::Outcome::Next(question) => self.open(What::Trust(question)),
                trust::Outcome::Trust(which) => self.effects.push(Effect::Trust(which)),
                trust::Outcome::LeaveOff => {}
            },
            (What::Payer(question), choice) => self.answer_payer(&question, choice),
            (What::Server(mut server, _), choice) => {
                let page = self.page.take();
                let is_new = server.order(choice) == Some(ServerOrder::Remove) && !server.is_leaving;
                if is_new || server.is_leaving && choice == 0 {
                    server.is_leaving = is_new;
                    self.open(What::Server(server, 0));
                    self.page = page;
                    return;
                }
                self.page = page;
                if let Some(order) = server.order(choice) {
                    self.effects.push(Effect::Server { name: server.name, order });
                }
            }
            (What::Undo(plan, chosen), choice) => {
                match undo::answers(&plan, chosen).get(choice).map(|(_, act)| *act) {
                    Some(undo::Act::Go { files, conversation, overwrite }) => {
                        let overwrite = if overwrite { plan.conflicts } else { Vec::new() };
                        let to_event = plan.to_event;
                        let new_work = plan.new_work.is_some();
                        self.commands.push(Command::Rewind {
                            to_event,
                            files,
                            conversation,
                            overwrite,
                            new_work,
                        });
                    }
                    Some(undo::Act::Further) => self.open_prompts(),
                    Some(undo::Act::Leave) | None => {}
                }
            }
        }
    }
}

/// It may be the beginning of a command's name, and is no path.
pub(super) fn is_name_after_slash(word: &str) -> bool {
    let is_none = |letter: char| letter.is_whitespace() || matches!(letter, '/' | '.' | '\\');
    word.strip_prefix('/').is_some_and(|name| !name.is_empty() && !name.contains(is_none))
}

fn first_sentence(text: &str) -> &str {
    text.split_once(". ").map_or(text, |(first, _)| first)
}

/// What fits best comes first. Of commands that fit as well, our own come first, by the names we use and then by
/// others: a skill that begins the same must not take the place of one, because Enter runs it.
fn nearest_first(query: &str, all: &[Item]) -> Vec<usize> {
    let near = |(index, item): (usize, &Item)| {
        let ours = item.label.strip_prefix('/').and_then(commands::find);
        let whose = ours.map_or(0, |builtin| if builtin.name == item.sought() { 2 } else { 1 });
        Some((Reverse((item.fit(query)?, whose, fuzzy::score(query, item.sought()))), index))
    };
    let mut found: Vec<_> = all.iter().enumerate().filter_map(near).collect();
    found.sort_unstable();
    found.into_iter().map(|(_, index)| index).collect()
}

/// Without a session nobody hears it, or there is nothing it could show.
fn needs_session(asked: &Asked) -> bool {
    matches!(
        asked,
        Asked::Skills
            | Asked::Trust
            | Asked::Hooks
            | Asked::Rules
            | Asked::Server(_)
            | Asked::Session(SessionWish::Fork | SessionWish::Rename(_) | SessionWish::Export(_))
            | Asked::Redo
            | Asked::Agents
            | Asked::Kinds
            | Asked::Goal
            | Asked::Beside(_)
            | Asked::Planned { .. }
            | Asked::Engine(_)
    )
}

/// Is `name` this command, or another word for it?
pub(super) fn is(command: &str, name: &str) -> bool {
    commands::find(name).is_some_and(|builtin| builtin.name == command)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::CustomCommand;

    /// No effect, no command, no page.
    const NOTHING: &str = "[] [] None";

    /// Names of the kind that people have hundreds of. Most words are found in one of them, letter by letter.
    fn skills() -> Vec<CustomCommand> {
        const WORDS: [&str; 7] =
            ["blender", "commercial", "director", "kstack", "skill-creator", "app-store", "text-to-speech"];
        let named = |name: String| CustomCommand {
            name,
            argument: String::new(),
            description: String::new(),
            finds: false,
        };
        let three = |n: usize| [WORDS[n % 7], WORDS[n / 7 % 7], WORDS[n / 49 % 7]].join("-");
        (0..300).map(|n| named(format!("{}-{n}", three(n)))).collect()
    }

    /// What is written, what is said and what happens after this was typed, and Enter. Without the list Enter
    /// sends what stands there.
    fn after(typed: &str, skills: Vec<CustomCommand>, has_list: bool) -> [String; 3] {
        let mut app = App::new(Options::default());
        app.set_commands(skills);
        let mut now = 1_000;
        for code in typed.chars().map(Code::Char).chain([Code::Enter]) {
            now += 100;
            app.set_time(now);
            app.menu = app.menu.take().filter(|_| has_list || code != Code::Enter);
            app.input(Input::Key(code.into()));
        }
        let said = app.said.as_ref().map(|(said, _)| said.clone()).unwrap_or_default();
        let page = app.page.as_ref().map(|page| page.title.clone());
        let happens = format!("{:?} {:?} {page:?}", app.take_effects(), app.take_commands());
        [app.draft.text().to_owned(), said, happens]
    }

    #[test]
    fn every_name_of_a_command_runs_it_beside_300_skills() {
        for builtin in BUILTINS {
            for name in [&builtin.name].into_iter().chain(builtin.also) {
                let typed = format!("/{name}");
                let got = after(&typed, skills(), true);
                // One that says too little alone gets the list of what may follow. Somebody who has closed the list
                // of commands, or brought the line back with Up, gets the same.
                let waits = got[0] == format!("{typed} ") && got[2].ends_with("[] None");
                assert!(!waits || !builtin.argument.is_empty(), "{typed}: {got:?}");
                assert_eq!(got, after(&typed, Vec::new(), false), "{typed}");
                assert!(commands::find(name).is_some_and(|found| found.name == builtin.name), "{typed}");
            }
        }
        // Those that are none here say what to use, or that they are none.
        for name in ["voice", "vim", "sandbox", "access", "Memory"] {
            let typed = format!("/{name}");
            let why = commands::elsewhere(name).unwrap();
            let got = after(&typed, skills(), true);
            assert_eq!(got, [String::new(), why.to_owned(), NOTHING.to_owned()], "{typed}");
        }
        let own = after("/kstack-kstack-kstack-171", skills(), true);
        assert!(own[2].contains("Prompt"), "typed whole, it runs: {own:?}");
    }

    /// Letters that only happen to stand in a name choose nothing. The beginning of a word in it does.
    #[test]
    fn enter_takes_what_was_meant_and_guesses_nothing() {
        let of = |typed: &str| after(typed, skills(), true);
        for typed in ["/dtr", "/doctr", "/bcd", "/stauts"] {
            let [draft, said, happens] = of(typed);
            assert_eq!((draft.as_str(), happens.as_str()), (typed, NOTHING), "{said}");
            assert!(said.contains(&format!("Unknown command {typed}.")), "{said}");
        }
        assert!(of("/doctr")[1].contains("Did you mean /doctor?"));
        assert!(of("/stauts")[1].contains("Did you mean /status?"));
        assert!(!of("/bcd")[1].contains("Did you mean"), "{:?}", of("/bcd"));
        assert!(of("/doc")[2].contains("Status"), "the beginning is enough: {:?}", of("/doc"));
        assert!(of("/skill-cr")[0].contains("skill-creator"), "{:?}", of("/skill-cr"));
    }

    fn typed(app: &mut App, keys: &[Code]) {
        for code in keys {
            app.set_time(app.now + 100);
            app.input(Input::Key((*code).into()));
        }
    }

    fn letters(text: &str) -> Vec<Code> {
        text.chars().map(Code::Char).collect()
    }

    /// Only the Enter right after the warning is the second one. Later the same words are asked about again.
    #[test]
    fn any_other_key_ends_the_second_enter() {
        let mut app = App::new(Options::default());
        let line = [letters("/nonsense"), vec![Code::Enter]].concat();
        typed(&mut app, &line);
        assert!(app.take_commands().is_empty());
        typed(&mut app, &[Code::Escape, Code::Escape]);
        assert!(app.draft.is_empty(), "{}", app.draft.text());
        typed(&mut app, &line);
        assert!(app.take_commands().is_empty(), "it was sent at the first Enter");
        typed(&mut app, &[Code::Enter]);
        assert!(matches!(&app.take_commands()[..], [Command::Prompt { .. }]));
    }

    /// The next slash begins a new line, and nothing of two commands goes to the model.
    #[test]
    fn a_slash_after_an_answer_begins_a_new_line() {
        for first in ["/nonsense now", "/effort 7"] {
            let mut app = App::new(Options::default());
            typed(&mut app, &[letters(first), vec![Code::Enter]].concat());
            assert_eq!(app.draft.text(), first, "it stays, to be put right");
            typed(&mut app, &letters("/und"));
            assert_eq!(app.draft.text(), "/und");
            assert!(app.menu.is_some(), "with its list");
            assert!(app.take_commands().is_empty());
        }
        let mut app = App::new(Options::default());
        typed(&mut app, &[letters("/etc"), vec![Code::Enter], letters(" x/y")].concat());
        assert_eq!(app.draft.text(), "/etc x/y", "after any other key it belongs to the line");
    }

    /// Skills are read after the first picture, and a person can be faster.
    #[test]
    fn an_open_list_gets_the_skills_when_they_come() {
        let mut app = App::new(Options::default());
        typed(&mut app, &letters("/kstack"));
        assert!(app.menu.as_ref().unwrap().items.is_empty());
        app.set_commands(skills());
        assert!(!app.menu.as_ref().unwrap().items.is_empty());
        typed(&mut app, &[Code::Escape]);
        app.set_commands(skills());
        assert!(app.menu.is_none(), "a closed one stays closed");
    }

    /// Page by page through a long list, and not beyond its ends.
    #[test]
    fn a_list_has_pages() {
        let mut app = App::new(Options::default());
        app.set_commands(skills());
        typed(&mut app, &letters("/"));
        let at = |app: &App| app.menu.as_ref().unwrap().selected;
        typed(&mut app, &[Code::PageUp]);
        assert_eq!(at(&app), 0);
        typed(&mut app, &[Code::PageDown, Code::PageDown, Code::PageUp]);
        assert_eq!(at(&app), 8);
        typed(&mut app, &[Code::PageDown; 60]);
        assert_eq!(at(&app), BUILTINS.len() + 300 - 1);
    }

    /// Hundreds of skills with long descriptions are one row each, in a wide window and in a narrow one.
    #[test]
    fn each_skill_has_one_row_that_says_what_it_is_for() {
        for (cols, says) in [(80, "asks to"), (120, "asks to compare the weekly numbers")] {
            let mut app = App::new(Options::default());
            let skill = |n: usize| CustomCommand {
                name: format!("team-app-store-screens-{n:03}"),
                finds: false,
                argument: String::new(),
                description: "Use when the user asks to compare the weekly numbers | or shares a link. "
                    .repeat(5),
            };
            app.set_commands((0..300).map(skill).collect());
            app.event(Event { seq: 1, at: 0, agent_id: None, body: EventBody::TurnStarted { turn: 1 } });
            let mut screen = Screen::new(cols, 24);
            app.draw(&mut screen);
            typed(&mut app, &[letters("/skills"), vec![Code::Enter]].concat());
            app.draw(&mut screen);
            let page = screen.text();
            let rows: Vec<&str> = page.lines().filter(|row| row.contains("/team")).collect();
            assert!(rows.len() > 5 && rows.iter().all(|row| row.contains(says)), "{page}");
            assert!(page.contains(&format!("{} more", 300 - rows.len())), "{page}");
        }
    }

    /// 80 columns are the usual window. There every command says whole what it does, by each of its names, and so
    /// do the names of other programs, on the start page and in a conversation.
    #[test]
    fn what_a_command_does_is_never_cut_in_80_columns() {
        for is_start in [true, false] {
            let mut app = App::new(Options::default());
            if !is_start {
                app.event(Event { seq: 1, at: 0, agent_id: None, body: EventBody::TurnStarted { turn: 1 } });
            }
            let is_whole = |app: &mut App, what: &str| {
                let mut screen = Screen::new(80, 24);
                app.draw(&mut screen);
                let text = screen.text();
                assert!(text.contains(what) && !text.contains('…'), "{what}: {text}");
            };
            typed(&mut app, &letters("/"));
            for builtin in BUILTINS {
                is_whole(&mut app, builtin.description);
                typed(&mut app, &[Code::Down]);
            }
            let ours = BUILTINS
                .iter()
                .map(|builtin| ([&[builtin.name], builtin.also].concat(), builtin.description));
            let others = commands::ELSEWHERE.iter().map(|(names, why)| (names.to_vec(), *why));
            for (names, what) in ours.chain(others) {
                for name in names {
                    app.draft.clear();
                    typed(&mut app, &letters(&format!("/{name}")));
                    is_whole(&mut app, what);
                }
            }
        }
    }

    /// The list is as high as what is in it, and says how many more there are.
    #[test]
    fn the_list_has_no_empty_rows_and_counts_all() {
        let mut app = App::new(Options::default());
        app.set_commands(skills());
        let mut rows = |text: &str| {
            app.draft.clear();
            typed(&mut app, &letters(text));
            let menu = app.menu.take().unwrap();
            menu.rows(80, crate::menu::MOST_ROWS)
                .0
                .iter()
                .map(|line| line.text.trim_end().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(rows("/undo").len(), 1, "{:?}", rows("/undo"));
        assert_eq!(rows("/qqqq").len(), 1);
        let all = rows("/");
        assert_eq!(all[8], format!("{} more ↓", BUILTINS.len() + 300 - 8), "{all:?}");
        assert!(all.iter().all(|row| !row.is_empty()), "{all:?}");
    }

    /// Enter that came before the list counts for the whole one. Of a part of it nobody knows whether the session on top
    /// is the one that somebody meant.
    #[test]
    fn a_key_waits_for_the_whole_list() {
        let choice = |value: &str| commands::Choice { value: value.into(), ..commands::Choice::default() };
        let opened = |app: &mut App| {
            let wishes = app.take_effects().into_iter().filter_map(|effect| match effect {
                Effect::Session(commands::SessionWish::Open(id)) => Some(id),
                _ => None,
            });
            wishes.collect::<Vec<_>>()
        };
        for is_whole_at_last in [true, false] {
            let mut app = App::new(Options::default());
            typed(&mut app, &[letters("/resume "), vec![Code::Enter]].concat());
            app.part_of_sessions(app.asked, vec![choice("earlier")], true, false);
            assert_eq!(opened(&mut app), [""; 0], "more may come");
            if is_whole_at_last {
                app.sessions_again(app.asked, vec![choice("last"), choice("earlier")]);
                assert_eq!(opened(&mut app), ["last"]);
                continue;
            }
            app.part_of_sessions(app.asked, vec![choice("earlier")], false, true);
            assert_eq!(opened(&mut app), [""; 0], "nobody knows what is missing");
            typed(&mut app, &[Code::Enter]);
            assert_eq!(opened(&mut app), ["earlier"], "this one has seen the list");
        }
        // The last answer to an older search comes late. The key waits for the newer one.
        let mut app = App::new(Options::default());
        typed(&mut app, &letters("/resume the"));
        let older = app.asked;
        typed(&mut app, &[letters(" bug"), vec![Code::Enter]].concat());
        assert_ne!(app.asked, older);
        app.part_of_sessions(older, vec![choice("earlier")], true, true);
        assert_eq!(opened(&mut app), [""; 0]);
        app.found_sessions(app.asked, vec![choice("last")]);
        assert_eq!(opened(&mut app), ["last"]);
        // What was written behind the key stays in the line, and the list looks for all of it.
        let mut app = App::new(Options::default());
        typed(&mut app, &[letters("/resume the"), vec![Code::Enter], letters(" bug")].concat());
        let _ = app.take_effects();
        app.part_of_sessions(app.asked, vec![choice("earlier")], true, false);
        app.part_of_sessions(app.asked, vec![choice("earlier")], false, true);
        assert_eq!(app.draft.text(), "/resume the bug");
        let looks_for =
            |effect: &Effect| matches!(effect, Effect::FindSessions { query, .. } if query == "the bug");
        let effects = app.take_effects();
        assert!(effects.iter().any(looks_for), "{effects:?}");
        assert!(!effects.iter().any(|effect| matches!(effect, Effect::Session(_))), "{effects:?}");
    }

    /// Whoever has no earlier session hears that, and Enter has nothing to choose.
    #[test]
    fn a_list_without_sessions_says_so() {
        let mut app = App::new(Options::default());
        typed(&mut app, &letters("/resume "));
        let said = |app: &App| app.menu.as_ref().unwrap().rows(80, crate::menu::MOST_ROWS).0[0].text.clone();
        app.found_sessions(app.asked, Vec::new());
        assert_eq!(said(&app), "No earlier sessions in this folder");
        typed(&mut app, &[Code::Enter]);
        assert_eq!(
            (said(&app).as_str(), app.take_commands().len()),
            ("No earlier sessions in this folder", 0)
        );
        typed(&mut app, &letters("zebra"));
        for (elsewhere, words) in [
            (0, "No session in this folder matches"),
            (1, "No session in this folder matches. 1 in another folder"),
            (50, "No session in this folder matches. 50 or more in other folders"),
        ] {
            app.look_for("zebra".into(), true);
            app.fit_elsewhere(app.asked, elsewhere);
            app.found_sessions(app.asked, Vec::new());
            assert_eq!(said(&app), words);
        }
        app.input(Input::Key(Key { ctrl: true, ..Key::new(Code::Char('a')) }));
        app.found_sessions(app.asked, Vec::new());
        assert_eq!(said(&app), "No session matches");
    }

    /// 2K5: Ctrl+P follows the rows on screen, including lines that wrap. A custom shortcut still wins.
    #[test]
    fn ctrl_p_moves_up_in_a_multiline_prompt() {
        let mut app = App::new(Options::default());
        let key = Input::Key(Key { ctrl: true, ..Key::new(Code::Char('p')) });
        typed(&mut app, &letters("abcd ef"));
        app.draft.rows(5);
        app.input(key.clone());
        assert_eq!(app.draft.cursor(), 2);
        app.input(key.clone());
        assert_eq!(app.draft.cursor(), 2);
        assert!(app.menu.is_none());
        app.set_shortcuts(r#"{"ctrl+p":"aside","ctrl+e":"commands"}"#);
        app.input(Input::Key(Key { ctrl: true, ..Key::new(Code::Char('e')) }));
        assert!(app.has_covered_draft() && app.menu.is_some());
        typed(&mut app, &[Code::Escape]);
        app.input(key);
        assert!(app.draft.is_empty());
    }

    /// What was being written waits while a key opens the commands, and one Esc brings it back.
    #[test]
    fn a_draft_waits_for_a_command_and_comes_back() {
        let mut app = App::new(Options::default());
        app.event(Event { seq: 1, at: 0, agent_id: None, body: EventBody::TurnStarted { turn: 1 } });
        typed(&mut app, &letters("fix the loader"));
        app.input(Input::Key(Key { ctrl: true, ..Key::new(Code::Char('p')) }));
        assert!(app.has_covered_draft() && app.menu.is_some());
        typed(&mut app, &letters("effort "));
        app.menu = None;
        typed(&mut app, &[Code::Escape]);
        assert_eq!((app.draft.text(), app.has_covered_draft()), ("fix the loader", false));
        assert!(app.take_commands().is_empty(), "the work goes on");
    }

    #[test]
    fn a_row_has_the_name_that_is_typed() {
        let mut app = App::new(Options::default());
        app.set_commands(skills());
        let mut rows = |typed: &str| {
            app.draft.clear();
            typed.chars().for_each(|letter| app.input(Input::Key(Code::Char(letter).into())));
            let menu = app.menu.take().unwrap();
            menu.items.iter().map(|item| item.label.clone()).collect::<Vec<_>>()
        };
        assert_eq!(rows("/pwd")[0], "/pwd");
        assert_eq!(rows("/stat")[..2], ["/status", "/statusline"]);
        assert!(!rows("/").contains(&"/pwd".to_owned()), "the list of all has each of them once");
    }
}
