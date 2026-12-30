//! The state of the screen. Events and keys go in; frames and commands come out. Nothing
//! here touches a terminal or a clock, so all of it can be tested as plain values.

use blinkcode_protocol::{
    Command, Decision, Effort, Event, EventBody, Part, PermissionMode, Receipt, RewindPlan, Takeover,
    event::TurnOutcome,
};
use serde::Deserialize;

use crate::{
    format,
    input::{Code, Input, Key},
    meter::Meter,
    question::{self, Permission, Questions},
    screen::Screen,
    style::{ACCENT, BAD, FAINT, SOFT, Style, TEXT, WARN},
    takeover,
    text::{self, Line, wrap},
    transcript::{Doing, Transcript, VERBS},
    undo,
};

/// Text wider than this is tiring to read.
const MAX_TEXT: usize = 100;
/// The margin that holds the marks: what is yours, what is alive, what is chosen.
const MARGIN: usize = 4;
/// After this long without a sign from the model, say so.
const SILENCE_MS: u64 = 10_000;

/// How long a passing line stays.
const SAID_MS: u64 = 4_000;
/// How long the second press that leaves may take.
const LEAVE_MS: u64 = 2_000;

/// How long the mark stays lit after a sign from the model.
const BEAT_MS: u64 = 400;

/// What the program knows before the first event.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Options {
    /// The working folder, as it should be shown: `~/code/orders`.
    pub folder: String,
    /// Branch and state, such as `main, 3 files changed`.
    pub branch: Option<String>,
    pub model: String,
    /// What the model costs, such as `$0.14 in, $0.28 out per million tokens`.
    pub price: Option<String>,
    /// One sentence about what commands can do here.
    pub safety: Option<String>,
    /// Things to try first, made for this folder.
    pub ideas: Vec<String>,
    pub budget_usd: Option<f64>,
    /// No motion at all.
    pub still: bool,
}

#[derive(Debug)]
struct Turn {
    since: u64,
    /// When the model last sent something.
    heard: u64,
    /// Esc was pressed, and the engine hasn't ended the turn yet.
    is_stopping: bool,
    retry: Option<Retry>,
}

#[derive(Debug)]
struct Retry {
    attempt: u32,
    of: u32,
    at: u64,
    reason: String,
}

pub struct App {
    options: Options,
    now: u64,
    /// Somebody tells us the time. Until then the events do, as when a file is drawn.
    has_clock: bool,
    model: String,
    effort: Option<Effort>,
    mode: PermissionMode,
    transcript: Transcript,
    questions: Questions,
    meter: Meter,
    turn: Option<Turn>,
    agents_running: usize,
    draft: String,
    commands: Vec<Command>,
    effects: Vec<Effect>,
    /// A line above the prompt that goes away by itself, and until when.
    said: Option<(String, u64)>,
    /// The last text that was cleared, which Ctrl+Y brings back.
    cleared: String,
    /// Ctrl+C or Ctrl+D was pressed, and once more until then leaves.
    leaving_until: u64,
    tokens_this_turn: u64,
    receipt: Option<Receipt>,
    panel: Option<Panel>,
}

/// What only the terminal can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    Quit,
    Suspend,
    /// Draw every cell again.
    Redraw,
}

/// A screen that asks for a decision, in the place of the prompt or above it.
struct Panel {
    what: What,
    selected: usize,
    /// When it was drawn, or the last key that belonged to something else.
    quiet_since: Option<u64>,
}

enum What {
    Takeover(Takeover),
    Undo(RewindPlan),
}

impl App {
    pub fn new(options: Options) -> Self {
        let meter = Meter { budget: options.budget_usd, ..Meter::default() };
        Self {
            model: options.model.clone(),
            options,
            now: 0,
            has_clock: false,
            effort: None,
            mode: PermissionMode::Default,
            transcript: Transcript::default(),
            questions: Questions::default(),
            meter,
            turn: None,
            agents_running: 0,
            draft: String::new(),
            commands: Vec::new(),
            effects: Vec::new(),
            said: None,
            cleared: String::new(),
            leaving_until: 0,
            tokens_this_turn: 0,
            receipt: None,
            panel: None,
        }
    }

    /// Milliseconds since 1970, like the time of an event.
    pub fn set_time(&mut self, now: u64) {
        self.has_clock = true;
        self.now = self.now.max(now);
    }

    pub fn event(&mut self, event: Event) {
        if !self.has_clock {
            self.now = self.now.max(event.at);
        }
        let is_main = event.agent_id.is_none();
        match event.body {
            EventBody::UsageUpdated { usage, cost, context_window, .. } => {
                self.meter.add(usage, cost);
                self.tokens_this_turn += usage.output;
                if is_main {
                    self.meter.context = usage.context();
                    self.meter.window = context_window;
                }
            }
            EventBody::PermissionRequested {
                request_id,
                call,
                access,
                reason,
                suggested_rule,
                destructive,
            } => {
                let agent = event.agent_id;
                self.questions.ask(Permission {
                    request_id,
                    agent,
                    call,
                    access,
                    reason,
                    rule: suggested_rule,
                    destructive,
                });
            }
            EventBody::TakeoverFound { takeover } => self.open(What::Takeover(takeover)),
            EventBody::RewindPlanned { plan } => self.open(What::Undo(plan)),
            EventBody::PermissionResolved { request_id, .. } => self.questions.withdraw(&request_id),
            EventBody::AgentStarted { .. } => self.agents_running += 1,
            EventBody::AgentFinished { .. } => self.agents_running = self.agents_running.saturating_sub(1),
            body if is_main => self.main_event(body),
            _ => {}
        }
    }

    fn main_event(&mut self, body: EventBody) {
        let now = self.now;
        if let Some(turn) = &mut self.turn
            && !matches!(body, EventBody::Retrying { .. })
        {
            turn.heard = now;
            turn.retry = None;
        }
        match body {
            EventBody::SessionStarted { model, permission_mode, .. } => {
                self.model = model;
                self.mode = permission_mode;
            }
            EventBody::TurnStarted { .. } => {
                self.turn = Some(Turn { since: now, heard: now, is_stopping: false, retry: None });
                self.tokens_this_turn = 0;
            }
            EventBody::TurnFinished { outcome, duration_ms, .. } => self.end_turn(outcome, duration_ms),
            EventBody::TurnReceipt { receipt, .. } => self.receipt = Some(receipt),
            EventBody::MessageAdded { message } => self.transcript.message(&message, now),
            EventBody::PromptsReturned { prompts } => {
                for text in prompts.iter().flatten().filter_map(|part| match part {
                    Part::Text { text } => Some(text),
                    _ => None,
                }) {
                    self.draft.push_str(if self.draft.is_empty() { "" } else { "\n" });
                    self.draft.push_str(text);
                }
            }
            EventBody::TextDelta { text } => self.transcript.text_delta(&text, now),
            EventBody::ReasoningDelta { text } => self.transcript.reasoning_delta(&text, now),
            EventBody::ToolCallDelta { call_id, name, .. } => {
                self.transcript.tool_delta(&call_id, &name, now)
            }
            EventBody::ToolStarted { call, access, title } => {
                self.transcript.tool_started(&call, &access, &title, now);
            }
            EventBody::ToolOutputDelta { call_id, text } => self.transcript.tool_output(&call_id, &text),
            EventBody::ToolFinished { call_id, result, duration_ms, display } => {
                self.transcript.tool_finished(&call_id, &result, duration_ms, display.as_ref());
            }
            EventBody::Retrying { attempt, max_attempts, delay_ms, reason } => {
                self.transcript.void_live();
                if let Some(turn) = &mut self.turn {
                    turn.retry = Some(Retry { attempt, of: max_attempts, at: now + delay_ms, reason });
                }
            }
            EventBody::Compacted { before_tokens, after_tokens, .. } => {
                self.meter.context = after_tokens;
                let (before, after) = (format::count(before_tokens), format::count(after_tokens));
                self.transcript
                    .note(&format!("Summarised the conversation: {before} → {after} tokens"), SOFT);
            }
            EventBody::ModelChanged { model } => self.model = model,
            EventBody::EffortChanged { effort } => self.effort = Some(effort),
            EventBody::PermissionModeChanged { mode } => self.mode = mode,
            EventBody::Notice { text } => self.transcript.note(&text, SOFT),
            EventBody::PermissionDenied { call, reason, .. } => self.transcript.refused(&call, &reason),
            EventBody::BackgroundFinished { note, .. } => self.transcript.note(&note, SOFT),
            EventBody::Error { message, url, .. } => {
                self.transcript.note(&message, BAD);
                if let Some(url) = url {
                    self.transcript.note(&url, TEXT.underline());
                }
            }
            _ => {}
        }
    }

    fn end_turn(&mut self, outcome: TurnOutcome, ms: u64) {
        self.turn = None;
        let took = format::took(ms);
        if let Some(receipt) = self.receipt.take() {
            self.transcript.receipt(receipt, ms);
        }
        match outcome {
            TurnOutcome::Done => {}
            TurnOutcome::Interrupted => self.transcript.note(&format!("Stopped after {took}"), WARN),
            TurnOutcome::Failed => self.transcript.note(&format!("Failed after {took}"), BAD),
            TurnOutcome::TurnLimit => self.transcript.note("Stopped at the turn limit", WARN),
            TurnOutcome::BudgetLimit => self.transcript.note("Stopped at the budget", WARN),
        }
    }

    /// The last frame is on the terminal: from now on a question can be answered.
    pub fn shown(&mut self) {
        self.questions.drawn(self.now);
        if let Some(panel) = &mut self.panel {
            panel.quiet_since.get_or_insert(self.now);
        }
    }

    /// What to send to the engine since the last call.
    pub fn take_commands(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.commands)
    }

    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    /// Say something that goes away by itself.
    pub fn say(&mut self, text: &str) {
        self.said = Some((text.to_owned(), self.now + SAID_MS));
    }

    /// When the screen changes although nothing arrives. `None` lets the program sleep.
    pub fn wakes_at(&self) -> Option<u64> {
        let after = |at: u64| Some(at).filter(|at| *at > self.now);
        let mut times = vec![self.questions.arms_at().and_then(after)];
        times.push(self.said.as_ref().and_then(|(_, until)| after(*until)));
        times.push(
            self.panel
                .as_ref()
                .and_then(|panel| panel.quiet_since)
                .and_then(|since| after(since + question::QUIET_MS)),
        );
        if let Some(turn) = &self.turn {
            times.push(after(turn.heard + BEAT_MS));
            // Clocks tick with the turn, all at once.
            times.push(after(self.now + 1_000 - self.now.saturating_sub(turn.since) % 1_000));
        }
        times.into_iter().flatten().min()
    }

    pub fn input(&mut self, input: Input) {
        if let Input::Key(key) = input
            && key.ctrl
            && self.control_key(key)
        {
            return;
        }
        match input {
            Input::Key(key) if self.questions.is_empty() && self.panel.is_some() => self.panel_key(key),
            Input::Key(key) if self.questions.is_empty() => self.prompt_key(key),
            Input::Key(key) => self.question_key(key),
            Input::Paste(text) => {
                self.questions.key_pressed(self.now);
                self.draft.push_str(&text);
            }
            Input::Focus(_) => self.questions.key_pressed(self.now),
            Input::PasteKey | Input::Mouse(_) => {}
        }
    }

    /// Keys that mean the same everywhere. Returns false for the others.
    fn control_key(&mut self, key: Key) -> bool {
        match key.code {
            Code::Char('c') => self.control_c(),
            Code::Char('d') if self.draft.is_empty() => self.leave("ctrl+d"),
            Code::Char('z') => self.effects.push(Effect::Suspend),
            Code::Char('l') => self.effects.push(Effect::Redraw),
            _ => return false,
        }
        true
    }

    /// One thing at a time: stop the turn, then clear the draft, then leave.
    fn control_c(&mut self) {
        if self.turn.as_ref().is_some_and(|turn| !turn.is_stopping) {
            self.stop();
        } else if !self.draft.is_empty() {
            self.cleared = std::mem::take(&mut self.draft);
            self.say("Cleared. ctrl+y brings it back");
        } else {
            self.leave("ctrl+c");
        }
    }

    fn stop(&mut self) {
        if let Some(turn) = &mut self.turn {
            turn.is_stopping = true;
            self.commands.push(Command::Interrupt);
        }
    }

    fn leave(&mut self, key: &str) {
        if self.now <= self.leaving_until {
            self.commands.push(Command::Shutdown);
            self.effects.push(Effect::Quit);
        } else {
            self.leaving_until = self.now + LEAVE_MS;
            let what = if self.turn.is_some() { "stops the work and leaves" } else { "leaves" };
            self.say(&format!("{key} again {what}"));
        }
    }

    fn open(&mut self, what: What) {
        self.panel = Some(Panel { what, selected: 0, quiet_since: None });
    }

    fn panel_is_armed(&self) -> bool {
        self.panel
            .as_ref()
            .and_then(|panel| panel.quiet_since)
            .is_some_and(|since| self.now.saturating_sub(since) >= question::QUIET_MS)
    }

    /// Keys of a panel. Whoever goes on typing wants the prompt, so letters go there.
    fn panel_key(&mut self, key: Key) {
        let counts = self.panel_is_armed() && !key.repeat && !key.burst && self.draft.is_empty();
        let Some(panel) = &mut self.panel else { return };
        let count = match &panel.what {
            What::Takeover(_) => 3,
            What::Undo(plan) => undo::choices(plan).len(),
        };
        match key.code {
            Code::Up => panel.selected = panel.selected.saturating_sub(1),
            Code::Down => panel.selected = (panel.selected + 1).min(count - 1),
            Code::Enter if counts => self.take_panel(None),
            Code::Escape if counts => self.take_panel(Some(count - 1)),
            Code::Char(digit @ '1'..='9') if counts && (digit as usize - '1' as usize) < count => {
                self.take_panel(Some(digit as usize - '1' as usize));
            }
            _ => {
                panel.quiet_since = panel.quiet_since.map(|_| self.now);
                self.prompt_key(key);
            }
        }
    }

    fn take_panel(&mut self, choice: Option<usize>) {
        let Some(Panel { what, selected, .. }) = self.panel.take() else { return };
        match (what, choice.unwrap_or(selected)) {
            (What::Takeover(offer), 0) => self.commands.push(Command::TakeOver { id: offer.id }),
            // The full view of what would be sent comes with the transcript of the other agent.
            (What::Takeover(offer), 1) => self.open(What::Takeover(offer)),
            (What::Takeover(_), _) => {}
            (What::Undo(plan), choice) => {
                let has_conflicts = !plan.conflicts.is_empty();
                let overwrite = if has_conflicts && choice == 2 { plan.conflicts } else { Vec::new() };
                if choice < 2 || !overwrite.is_empty() {
                    self.commands.push(Command::Rewind {
                        to_event: plan.to_event,
                        files: true,
                        conversation: choice != 1,
                        overwrite,
                    });
                }
            }
        }
    }

    fn prompt_key(&mut self, key: Key) {
        match key.code {
            Code::Enter if key.shift || key.alt => self.draft.push('\n'),
            Code::Enter if !self.draft.trim().is_empty() => {
                let text = std::mem::take(&mut self.draft);
                self.commands.push(Command::Prompt { parts: vec![Part::Text { text }] });
            }
            Code::Escape if self.turn.is_some() => self.stop(),
            _ => self.edit_draft(key),
        }
    }

    fn edit_draft(&mut self, key: Key) {
        match key.code {
            Code::Char(letter) if !key.ctrl && !key.alt => self.draft.push(letter),
            Code::Char('j') if key.ctrl => self.draft.push('\n'),
            Code::Char('u') if key.ctrl => self.cleared = std::mem::take(&mut self.draft),
            Code::Char('y') if key.ctrl => self.draft.push_str(&self.cleared),
            Code::Backspace => {
                self.draft.pop();
            }
            _ => {}
        }
    }

    /// Letters always belong to the draft. Only a key that stands alone, after a quiet moment
    /// with the whole question on screen, answers.
    fn question_key(&mut self, key: Key) {
        let counts = self.questions.is_armed(self.now) && !key.repeat && !key.burst;
        let answer = match key.code {
            Code::Up | Code::Down if counts || key.repeat => {
                self.questions.select(if key.code == Code::Up { -1 } else { 1 });
                None
            }
            Code::PageUp | Code::PageDown => {
                self.questions.scroll(if key.code == Code::PageUp { -5 } else { 5 });
                None
            }
            Code::Enter if counts => self.questions.choose(),
            Code::Escape if counts => self.questions.step_back(),
            Code::Char(digit @ '1'..='9') if counts && self.draft.is_empty() => {
                let index = digit as usize - '1' as usize;
                if self.questions.mark(index) { self.questions.choose() } else { None }
            }
            Code::Char('y') if counts && self.draft.is_empty() && self.questions.takes_y() => {
                self.questions.answer(Decision::Allow)
            }
            _ => {
                self.questions.key_pressed(self.now);
                self.edit_draft(key);
                None
            }
        };
        if let Some((request_id, decision)) = answer {
            self.commands.push(Command::Permission { request_id, decision });
        }
    }

    /// Draw the state a moment later, when an open question takes answers.
    pub fn settle_for_picture(&mut self, screen: &mut Screen) {
        self.draw(screen);
        self.questions.drawn(self.now.saturating_sub(question::QUIET_MS));
        if let Some(panel) = &mut self.panel {
            panel.quiet_since = Some(self.now.saturating_sub(question::QUIET_MS));
        }
        self.draw(screen);
    }

    /// Draw the whole frame. The caller sends it to the terminal and then calls [`Self::shown`].
    pub fn draw(&mut self, screen: &mut Screen) {
        screen.clear();
        let place = Place::new(screen.cols(), screen.rows());
        if place.width == 0 || screen.rows() == 0 {
            return;
        }
        let mut bottom = screen.rows();
        bottom = self.draw_meter(screen, &place, bottom);
        bottom = match &self.panel {
            _ if !self.questions.is_empty() => self.draw_question(screen, &place, bottom),
            Some(Panel { what: What::Undo(plan), selected, .. }) => {
                let height = bottom.saturating_sub(5);
                let rows = undo::rows(plan, *selected, self.panel_is_armed(), place.width, height);
                draw_rows(screen, &place, bottom, rows)
            }
            _ => self.draw_prompt(screen, &place, bottom),
        };
        bottom = self.draw_rule(screen, &place, bottom);
        bottom = self.draw_now(screen, &place, bottom);
        self.draw_transcript(screen, &place, bottom);
    }

    fn draw_meter(&self, screen: &mut Screen, place: &Place, bottom: usize) -> usize {
        let Some(row) = bottom.checked_sub(if bottom > 16 { 2 } else { 1 }) else { return 0 };
        let mut left = Line::new(mode_name(self.mode), mode_style(self.mode));
        let model = self.model.rsplit('/').next().unwrap_or(&self.model);
        left.push("   ", TEXT);
        left.push(&text::exact(model), TEXT);
        if let Some(effort) = self.effort {
            left.push(&format!(" {}", effort_name(effort)), SOFT);
        }
        if self.agents_running > 0 {
            left.push("   ", TEXT);
            left.push(&format::plural(self.agents_running, "agent", "agents"), TEXT);
        }
        let room = place.width.saturating_sub(left.width() + 3);
        let right = self.meter.line(room);
        let end = screen.put_line(place.left, row, place.right, &left);
        let start = (place.right.saturating_sub(right.width())).max(end + 1);
        screen.put_line(start, row, place.right, &right);
        row
    }

    fn draw_prompt(&self, screen: &mut Screen, place: &Place, bottom: usize) -> usize {
        let mut rows = Vec::new();
        for line in self.draft.split('\n') {
            wrap(&Line::new(line, TEXT), place.width, &Line::default(), &Line::default(), &mut rows);
        }
        let limit = (screen.rows() / 3).max(1);
        let skipped = rows.len().saturating_sub(limit);
        let count = rows.len() - skipped;
        let top = bottom.saturating_sub(count + 1);
        for (at, line) in rows.iter().skip(skipped).enumerate() {
            screen.put_line(place.left, top + at, place.right, line);
        }
        if self.draft.is_empty() {
            let hint = if self.panel.is_some() {
                "Or ask for something else"
            } else if self.turn.is_some() {
                "Say more while it works"
            } else {
                "Ask for anything, / for commands, ? for help"
            };
            screen.put(place.left, top, place.right, hint, SOFT);
        }
        // Only the place that has the keyboard carries the accent.
        let has_keyboard = self.panel.is_none() || !self.draft.is_empty();
        screen.put(place.mark, top, place.left, "›", if has_keyboard { ACCENT } else { FAINT });
        let last = rows.last().map_or(0, Line::width);
        screen.cursor = Some(((place.left + last).min(screen.cols() - 1), top + count - 1));
        top
    }

    fn draw_question(&mut self, screen: &mut Screen, place: &Place, bottom: usize) -> usize {
        self.questions.draw();
        // The rule, the line above it and at least a little of the conversation stay.
        let height = bottom.saturating_sub(if screen.rows() > 24 { 6 } else { 3 });
        let mut panel = self.questions.rows(place.width, height.saturating_sub(2), self.now);
        if !self.draft.is_empty() {
            // What was typed meanwhile isn't lost, and isn't an answer.
            let draft = text::prose(&self.draft).replace('\n', " ");
            let mut line = Line::new(&format!("{:<VERBS$}", "Draft"), SOFT);
            line.push(&text::shorten(&draft, place.width.saturating_sub(VERBS)), TEXT);
            panel.rows.extend([Line::default(), line]);
        }
        let top = bottom.saturating_sub(panel.rows.len() + 1);
        for (at, line) in panel.rows.iter().enumerate() {
            screen.put_line(place.left, top + at, place.right, line);
        }
        if let Some(mark) = panel.mark {
            screen.put(place.mark, top + mark, place.left, question::MARK.0, question::MARK.1);
        }
        top
    }

    fn draw_rule(&self, screen: &mut Screen, place: &Place, bottom: usize) -> usize {
        let Some(row) = bottom.checked_sub(if bottom > 12 { 2 } else { 1 }) else { return 0 };
        let width = place.right - place.mark;
        screen.put_line(place.mark, row, place.right, &self.meter.rule(width));
        row
    }

    /// What is happening, for how long, and how to stop it. The mark beats when the model
    /// sends something, and only then.
    fn draw_now(&self, screen: &mut Screen, place: &Place, bottom: usize) -> usize {
        let Some(row) = bottom.checked_sub(if bottom > 12 { 2 } else { 1 }) else { return 0 };
        if let Some((said, _)) = self.said.as_ref().filter(|(_, until)| *until > self.now) {
            screen.put(place.left, row, place.right, &text::shorten(said, place.width), SOFT);
            return row;
        }
        let Some(turn) = &self.turn else {
            // A row less than while it works: nothing is said here when nothing goes on.
            return row;
        };
        let asks = !self.questions.is_empty();
        let (what, since) = if asks { ("Waiting for you".to_owned(), None) } else { self.doing(turn) };
        let alive = asks || self.options.still || self.now.saturating_sub(turn.heard) < BEAT_MS;
        screen.put(place.mark, row, place.left, "▍", if alive { ACCENT } else { FAINT });

        let mut line = Line::new(&text::shorten(&what, place.width), TEXT);
        if let Some(since) = since {
            line.push(&format!("  {}", format::elapsed(self.now.saturating_sub(since))), SOFT);
            if self.tokens_this_turn > 0 {
                line.push(&format!("  {} tokens written", format::count(self.tokens_this_turn)), SOFT);
            }
        }
        let end = screen.put_line(place.left, row, place.right, &line);
        let hint = "esc to stop";
        let hint_at = place.right.saturating_sub(hint.len());
        if !asks && hint_at > end + 2 {
            screen.put(hint_at, row, place.right, hint, SOFT);
        }
        row
    }

    fn doing(&self, turn: &Turn) -> (String, Option<u64>) {
        if let Some(retry) = &turn.retry {
            let wait = format::elapsed(retry.at.saturating_sub(self.now).max(1_000));
            let reason = text::exact(&retry.reason);
            return (format!("Trying again in {wait}, {} of {}: {reason}", retry.attempt, retry.of), None);
        }
        if turn.is_stopping {
            return ("Stopping".to_owned(), Some(turn.since));
        }
        let silent = self.now.saturating_sub(turn.heard) >= SILENCE_MS;
        match self.transcript.doing() {
            Doing::Working => ("Working".to_owned(), Some(turn.since)),
            _ if silent => ("Nothing from the model for".to_owned(), Some(turn.heard)),
            Doing::Writing => ("Writing".to_owned(), Some(turn.since)),
            Doing::Thinking => ("Thinking".to_owned(), Some(turn.since)),
        }
    }

    fn draw_transcript(&mut self, screen: &mut Screen, place: &Place, bottom: usize) {
        let Some(height) = bottom.checked_sub(1).filter(|height| *height > 0) else { return };
        if let Some(Panel { what: What::Takeover(offer), selected, .. }) = &self.panel {
            let armed = self.panel_is_armed() && self.draft.is_empty();
            let (rows, mark) = takeover::rows(offer, *selected, armed, self.now, place.width);
            let top = height.saturating_sub(rows.len());
            screen.put(place.mark, top, place.left, takeover::MARK.0, takeover::MARK.1);
            draw_rows(screen, place, height + 1, (rows, mark));
            return;
        }
        if self.transcript.is_empty() {
            return self.draw_welcome(screen, place, height);
        }
        let now = self.now;
        let rows = self.transcript.tail(place.width, height);
        // The newest text is always next to the prompt, where the eyes are.
        let top = height - rows.len();
        for (at, row) in rows.iter().enumerate() {
            if row.is_prompt {
                screen.put(place.mark, top + at, place.left, "›", ACCENT);
            }
            screen.put_line(place.left, top + at, place.right, row.line);
            if let Some(since) = row.since {
                let clock = format::elapsed(now.saturating_sub(since));
                let col = place.right.saturating_sub(clock.len());
                screen.put(col, top + at, place.right, &clock, SOFT);
            }
        }
    }

    /// The first thing a person sees: what this is, where it is, and what it may do.
    fn draw_welcome(&self, screen: &mut Screen, place: &Place, height: usize) {
        let mut title = Line::new("Blink Code", TEXT.bold());
        title.push(&format!("   {}", env!("CARGO_PKG_VERSION")), SOFT);
        let mut rows = vec![title];
        let mut place_line = Line::new(&text::exact(&self.options.folder), TEXT);
        if let Some(branch) = &self.options.branch {
            place_line.push("   ", TEXT);
            place_line.push(&text::exact(branch), SOFT);
        }
        rows.push(place_line);
        rows.push(Line::default());
        let mut fact = |name: &str, value: &str, note: Option<&str>| {
            let label = Line::new(&format!("{name:<VERBS$}"), SOFT);
            let mut line = Line::new(&text::exact(value), TEXT);
            if let Some(note) = note {
                line.push("   ", TEXT);
                line.push(&text::exact(note), SOFT);
            }
            wrap(&line, place.width, &label, &Line::new(&" ".repeat(VERBS), SOFT), &mut rows);
        };
        let model = self.model.rsplit('/').next().unwrap_or(&self.model);
        fact("Model", model, self.options.price.as_deref());
        if let Some(safety) = &self.options.safety {
            fact("Sandbox", safety, None);
        }
        fact("Undo", "/undo takes back every change, also what commands did", None);
        for (index, idea) in self.options.ideas.iter().enumerate() {
            fact(if index == 0 { "Try" } else { "" }, idea, None);
        }
        rows.push(Line::default());
        rows.push(Line::new("Screen reader? Start with --plain", SOFT));
        let top = height.saturating_sub(rows.len());
        for (at, line) in rows.iter().take(height).enumerate() {
            screen.put_line(place.left, top + at, place.right, line);
        }
        screen.put(place.mark, top, place.left, "▍", ACCENT);
    }
}

/// Draw rows that end one row above `bottom`, with the mark beside one of them.
fn draw_rows(screen: &mut Screen, place: &Place, bottom: usize, (rows, mark): (Vec<Line>, usize)) -> usize {
    let top = bottom.saturating_sub(rows.len() + 1);
    let skipped = (rows.len() + 1).saturating_sub(bottom);
    for (at, line) in rows.iter().skip(skipped).enumerate() {
        screen.put_line(place.left, top + at, place.right, line);
    }
    if let Some(mark) = mark.checked_sub(skipped) {
        screen.put(place.mark, top + mark, place.left, question::MARK.0, question::MARK.1);
    }
    top
}

/// The columns everything keeps to: marks, then one left edge and one right edge for all.
struct Place {
    mark: usize,
    left: usize,
    right: usize,
    width: usize,
}

impl Place {
    fn new(cols: usize, _rows: usize) -> Self {
        let margin = if cols < 60 { 2 } else { MARGIN };
        let width = cols.saturating_sub(margin * 2).min(MAX_TEXT);
        let left = (cols - width) / 2;
        Self { mark: left.saturating_sub(2), left, right: left + width, width }
    }
}

fn mode_name(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::Default => "Asks first",
        PermissionMode::AcceptEdits => "Edits freely",
        PermissionMode::Plan => "Plans only",
        PermissionMode::Auto => "Auto",
        PermissionMode::DontAsk => "Never asks",
        PermissionMode::Bypass => "No limits",
    }
}

fn mode_style(mode: PermissionMode) -> Style {
    match mode {
        PermissionMode::Bypass => BAD.bold(),
        _ => SOFT,
    }
}

fn effort_name(effort: Effort) -> &'static str {
    match effort {
        Effort::Off => "no thinking",
        Effort::Minimal => "minimal",
        Effort::Low => "low",
        Effort::Medium => "medium",
        Effort::High => "high",
        Effort::Xhigh => "extra high",
        Effort::Max => "max",
    }
}
