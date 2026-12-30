//! The state of the screen. Events and keys go in; frames and commands come out. Nothing
//! here touches a terminal or a clock, so all of it can be tested as plain values.

use blinkcode_protocol::{
    Command, Decision, Effort, Event, EventBody, Part, PermissionMode, Receipt, RewindPlan, Takeover,
    event::TurnOutcome,
};
use serde::Deserialize;

mod draw;
mod keys;
mod reading;

pub use keys::RESULTS;
use reading::Reading;

use crate::{
    ask::Ask,
    attach::{self, Dropped},
    commands::CustomCommand,
    composer::Composer,
    format, fuzzy,
    input::{Code, Input, Key},
    menu::{self, Menu},
    meter::Meter,
    question::{self, Pending, Permission, Questions},
    screen::Screen,
    style::{ACCENT, BAD, FAINT, SOFT, Style, TEXT, WARN},
    takeover,
    terminal::Copied,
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
    draft: Composer,
    commands: Vec<Command>,
    effects: Vec<Effect>,
    /// A line above the prompt that goes away by itself, and until when.
    said: Option<(String, u64)>,
    /// Ctrl+C or Ctrl+D was pressed, and once more until then leaves.
    leaving_until: u64,
    /// The first letter of the prompt is a slash that was typed, not pasted.
    is_command: bool,
    /// Looked like a command, wasn't one, and is sent if Enter comes again.
    confirmed_message: Option<String>,
    custom: Vec<CustomCommand>,
    menu: Option<Menu>,
    /// Counts the questions of the lists, so that an old answer is known as old.
    asked: u64,
    /// Earlier prompts, newest last, and which of them is in the editor.
    history: Vec<String>,
    browsing: Option<usize>,
    /// The draft that waits while an earlier prompt is shown.
    unsent: Option<Composer>,
    focused_at: Option<u64>,
    places: Places,
    /// The keyboard moves through the conversation.
    reading: Option<Reading>,
    tokens_this_turn: u64,
    receipt: Option<Receipt>,
    /// The rewind that `/redo` takes back.
    redo: Option<u64>,
    panel: Option<Panel>,
}

/// What only the terminal can do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    Quit,
    Suspend,
    /// Find files for the list; answer with [`App::found`].
    FindFiles {
        asked: u64,
        query: String,
    },
    /// These may be files that were dropped on the window; answer with [`App::dropped`].
    Drop {
        text: String,
        paths: Vec<String>,
    },
    /// Keep a prompt for the next time.
    Remember(String),
    /// Open a web address or a file of the project.
    Open(String),
    /// Put text into the person's clipboard.
    Copy {
        text: String,
        what: String,
    },
    /// Draw every cell again.
    Redraw,
}

/// Where things were drawn, for the mouse.
#[derive(Debug, Default)]
struct Places {
    /// First row, count of rows, first column.
    prompt: (usize, usize, usize),
    /// Rows of a long prompt that are scrolled away above.
    prompt_skipped: usize,
    /// First row and count of rows.
    transcript: (usize, usize),
    /// The item on each row of the conversation, and whether the row is its first.
    items: Vec<(usize, bool)>,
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
        let meter = Meter::new(options.budget_usd);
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
            draft: Composer::default(),
            commands: Vec::new(),
            effects: Vec::new(),
            said: None,
            leaving_until: 0,
            is_command: false,
            confirmed_message: None,
            custom: Vec::new(),
            menu: None,
            asked: 0,
            history: Vec::new(),
            browsing: None,
            unsent: None,
            focused_at: None,
            places: Places::default(),
            reading: None,
            tokens_this_turn: 0,
            receipt: None,
            redo: None,
            panel: None,
        }
    }

    /// Commands from files, skills and plugins, for the list after `/`.
    pub fn set_commands(&mut self, commands: Vec<CustomCommand>) {
        self.custom = commands;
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
        self.transcript.at_event(event.seq);
        match event.body {
            EventBody::UsageUpdated { model, usage, cost, context_window } => {
                self.meter.add(event.agent_id.as_deref(), &model, usage, cost);
                self.tokens_this_turn += usage.output;
                if is_main {
                    self.meter.context = usage.context();
                    self.meter.window = context_window;
                }
            }
            EventBody::PermissionRequested { request_id, call, access, reason, suggested_rule } => {
                let agent = event.agent_id;
                self.questions.ask(Permission {
                    request_id,
                    agent,
                    call,
                    access,
                    reason,
                    rule: suggested_rule,
                    destructive: false,
                });
            }
            EventBody::TakeoverFound { takeover } => self.open(What::Takeover(takeover)),
            EventBody::RewindPlanned { plan } => self.open(What::Undo(plan)),
            EventBody::QuestionAsked { request_id, questions } if !questions.is_empty() => {
                let agent = event.agent_id;
                self.questions.add(Pending::Ask(Ask::new(request_id, agent, questions)));
            }
            EventBody::PermissionResolved { request_id, .. }
            | EventBody::QuestionAnswered { request_id, .. } => self.questions.withdraw(&request_id),
            EventBody::AgentStarted { .. } => self.agents_running += 1,
            EventBody::AgentFinished { .. } => self.agents_running = self.agents_running.saturating_sub(1),
            EventBody::Rewound { to_event, files, conversation } => {
                self.rewound(event.seq, to_event, files.len() as u64, conversation);
            }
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
                    let gap = if self.draft.is_empty() { "" } else { "\n" };
                    self.draft.paste(&format!("{gap}{text}"));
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
            EventBody::TodosChanged { todos } => self.transcript.todos(&todos),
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

    fn rewound(&mut self, seq: u64, to_event: u64, files: u64, conversation: bool) {
        self.redo = Some(seq);
        if conversation && let Some(prompt) = self.transcript.rewind(to_event) {
            // The words that led there can be changed and sent again.
            if self.draft.is_empty() {
                self.draft.set(&prompt);
            }
        }
        self.transcript.files_are_back(files, self.now);
    }

    fn end_turn(&mut self, outcome: TurnOutcome, ms: u64) {
        self.turn = None;
        let took = format::took(ms);
        if let Some(receipt) = self.receipt.take() {
            self.transcript.receipt(receipt, ms, self.now);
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

    pub fn folder(&self) -> &str {
        &self.options.folder
    }

    /// What became of a copy. Claims only what is known.
    pub fn copied(&mut self, what: &str, how: &Copied) {
        match how {
            Copied::Yes => self.say(&format!("Copied {what}")),
            Copied::Sent => self.say(&format!("Sent {what} to the terminal's clipboard")),
            Copied::File(path) => {
                self.say(&format!("Too long for the terminal's clipboard. It is in {path}"))
            }
            Copied::No(why) => self.say(&format!("Not copied: {why}")),
        }
    }

    /// What the dropped files turned out to be. `None` when they don't exist, so it was text.
    pub fn dropped(&mut self, text: &str, files: Option<Vec<Dropped>>) {
        let Some(files) = files else { return self.draft.paste(text) };
        for file in files {
            match file {
                Dropped::Image(chip) => {
                    self.draft.attach(chip);
                    self.draft.type_text(" ");
                }
                Dropped::File(path) if path.contains(char::is_whitespace) => {
                    self.draft.paste(&format!("@\"{path}\" "));
                }
                Dropped::File(path) => self.draft.paste(&format!("@{path} ")),
                Dropped::Refused(why) => self.say(&why),
            }
        }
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
        if self.is_searching() {
            times.push(Some(self.now));
        }
        if !self.options.still && self.transcript.has_moment(self.now) {
            times.push(after(self.now + 16));
        }
        times.into_iter().flatten().min()
    }
}
