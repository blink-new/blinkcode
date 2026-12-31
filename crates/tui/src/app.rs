//! The state of the screen. Events and keys go in; frames and commands come out. Nothing
//! here touches a terminal or a clock, so all of it can be tested as plain values.

use std::{path::PathBuf, sync::Arc};

use blinkcode_protocol::{
    Command, Decision, Effort, Event, EventBody, Keep, Part, PermissionMode, Receipt, RewindPlan, Takeover,
    event::TurnOutcome,
};
use serde::Deserialize;

mod agent_keys;
mod clicking;
mod draw;
mod keys;
mod own_keys;
mod reading;
mod selecting;
mod standing;

pub use keys::RESULTS;
use reading::Reading;
use standing::needs_somebody;

use crate::{
    agents::{Agent, AgentList, Agents, Group, Others},
    ansi,
    areas::Area,
    ask::Ask,
    attach::{self, Dropped},
    beside::{Beside, Who},
    changes::{self, Since},
    commands::{self, CustomCommand, SessionReply, SessionWish},
    composer::Composer,
    diff::Diff,
    format, fuzzy,
    input::{Code, Input, Key},
    menu::{self, Menu},
    meter::Meter,
    own_theme::{OwnTheme, ThemeFile},
    plan::Plan,
    question::{self, Asker, Pending, Permission, Questions},
    screen::Screen,
    secret::{Given, SecretCard},
    servers::{Server, ServerOrder},
    shortcuts::{self, Shortcuts, Taken},
    small::{self, Small},
    style::{ACCENT, BAD, FAINT, Paper, SOFT, Style, TEXT, WARN},
    takeover,
    tasks::Tasks,
    terminal::Copied,
    text::{self, Line, wrap},
    theme,
    transcript::{Doing, Point, Transcript, VERBS},
    trust::{self, HeldBack},
    undo,
};

/// Text wider than this is tiring to read.
const MAX_TEXT: usize = 100;
/// The margin that holds the marks: what is yours, what is alive, what is chosen.
const MARGIN: usize = 4;
/// After this long without a sign from the model, say so.
const SILENCE_MS: u64 = 10_000;

/// The most rows that the person's own status command gets.
const OWN_LINES: usize = 3;

/// How long a passing line stays.
const SAID_MS: u64 = 3_000;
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
    /// Changes to files can be taken back.
    pub can_undo: bool,
    /// Things to try first, made for this folder.
    pub ideas: Vec<String>,
    pub budget_usd: Option<f64>,
    /// Modes that the company or the settings don't allow. They are not offered.
    pub forbidden_modes: Vec<PermissionMode>,
    /// No motion at all.
    pub still: bool,
    /// The permission mode is told by an event, and isn't shown before that.
    pub mode_comes: bool,
}

/// How the person wants the screen to be. It comes from the settings, a moment after the start.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Look {
    /// One of [`crate::theme::THEMES`], or one of the person's own. Empty is `auto`.
    pub theme: String,
    /// The ready parts of the line under the prompt.
    pub line_parts: Vec<String>,
    /// The file of that theme, when it is one of the person's own.
    pub theme_file: Option<ThemeFile>,
    /// No motion at all.
    pub still: bool,
    /// The widest a line of an answer gets.
    pub text_width: Option<usize>,
    /// Marking text with the mouse doesn't copy it. Ctrl+C does.
    pub copies_by_key: bool,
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
    mode_is_known: bool,
    transcript: Transcript,
    questions: Questions,
    meter: Meter,
    turn: Option<Turn>,
    agents: Agents,
    /// The list of agents is on screen.
    agent_list: Option<AgentList>,
    /// The agent whose conversation is on screen. `transcript` is then its, and the main
    /// one waits in `parked`, together with its draft.
    shown_agent: Option<String>,
    parked: (Transcript, Composer),
    /// Prompts for after this turn. They are here until then, so they can still be changed.
    queue: Vec<Composer>,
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
    /// The last plan the person approved, and one that has no answer yet.
    plan: Option<String>,
    proposed: Option<String>,
    is_editing_plan: bool,
    selecting: selecting::Selecting,
    clicked: Option<clicking::Clicked>,
    /// Column and row of the pointer, until a key is pressed.
    pointer: Option<(usize, usize)>,
    confirmed_message: Option<String>,
    custom: Vec<CustomCommand>,
    models: Vec<commands::Choice>,
    /// What the project would run, and may not yet.
    held: HeldBack,
    has_no_sandbox: bool,
    /// The clipboard was asked for in the field of a secret. What it holds may go nowhere else.
    is_secret_on_its_way: bool,
    look: Look,
    /// Themes from files, and what was read in each.
    themes: Vec<(ThemeFile, Result<Arc<OwnTheme>, String>)>,
    servers: Vec<Server>,
    /// What the person's own command says, under everything else.
    own_lines: Vec<Line>,
    menu: Option<Menu>,
    /// Counts the questions of the lists, so that an old answer is known as old.
    asked: u64,
    /// Earlier prompts, newest last, and which of them is in the editor.
    history: Vec<String>,
    /// The same for what the person ran after `!`.
    own_history: Vec<String>,
    browsing: Option<usize>,
    /// The draft that waits while an earlier prompt is shown.
    unsent: Option<Composer>,
    /// What stood in the prompt when a key opened a command. It comes back afterwards.
    covered: Option<Composer>,
    /// When a letter was last put into the prompt.
    typed_at: u64,
    shortcuts: Shortcuts,
    /// The next key is a new one for this action.
    rekeying: Option<&'static str>,
    /// `u` was pressed for undo. When letters follow it was the beginning of a word.
    asked_with_u: bool,
    /// Drafts put aside for later, the newest last.
    aside: Vec<Composer>,
    /// A second Esc until then does more.
    escaping_until: u64,
    /// The mode that was asked for last, until the engine says which one holds.
    wanted_mode: Option<PermissionMode>,
    focused_at: Option<u64>,
    /// The window is in the back, as far as the terminal says.
    is_away: bool,
    places: Places,
    /// The keyboard moves through the conversation.
    reading: Option<Reading>,
    tokens_this_turn: u64,
    receipt: Option<Receipt>,
    /// The rewind that `/redo` takes back.
    redo: Option<u64>,
    panel: Option<Panel>,
    /// Commands of the person that run, the newest last.
    own: Vec<own_keys::Running>,
    own_count: u64,
    completing: Option<own_keys::Completing>,
    /// What runs in the background.
    tasks: Tasks,
    /// The folder of the session, and where its commands run now, once one of them went elsewhere.
    folder: String,
    command_folder: Option<PathBuf>,
    /// The other sessions: those of this window, and while the list is open those from the files.
    beside: Vec<Beside>,
    stored: Vec<Beside>,
    /// The ids of all sessions that are open in this window.
    open_here: Vec<String>,
    /// What this session is called: a name, or its first prompt.
    called: Option<String>,
    /// When the last turn ended, and whether it went wrong.
    rests: (u64, bool),
    /// Somebody came here from another session to have a look, and Esc leads back.
    is_visited: bool,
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
    /// Find sessions for the list; answer with [`App::found_sessions`].
    FindSessions {
        asked: u64,
        query: String,
    },
    /// Open that session, or a new one. This one stays open while anything in it is unfinished.
    Switch(Option<String>),
    /// Open that one for a look. Esc leads back here.
    Visit(String),
    /// Show another session of this window.
    Go(usize),
    /// Show the next one that needs somebody, or has ended since somebody looked.
    GoToNext,
    /// Back to where somebody came from.
    GoBack,
    /// Stop the work of a session of this window that isn't on the screen.
    StopOther(usize),
    /// These may be files that were dropped on the window; answer with [`App::dropped`].
    Drop {
        text: String,
        paths: Vec<String>,
    },
    /// Take what is in the clipboard; answer with [`App::dropped`] or a paste.
    TakeClipboard,
    /// Find files that begin with this word, for a command line in that folder or the first
    /// one; answer with [`App::found_paths`].
    FindPaths {
        asked: u64,
        folder: Option<PathBuf>,
        word: String,
    },
    /// Keep a prompt, or a command of the person's own, for the next time.
    Remember {
        text: String,
        is_own: bool,
    },
    /// Write the prompt in the person's own editor; answer with [`App::edited`].
    Edit(String),
    /// Tell somebody who looks elsewhere.
    Notify(String),
    /// Open a web address or a file of the project.
    Open(String),
    /// Put text into the person's clipboard.
    Copy {
        text: String,
        what: String,
    },
    /// Keep a setting from now on, and say so; answer with [`App::say`].
    Save {
        key: &'static str,
        value: String,
    },
    /// Find out what changed in the folder; answer with [`App::show_changes`].
    Changes(Since),
    /// Do this with the session as a whole; answer with [`App::session_replied`].
    Session(SessionWish),
    /// Do this with a server; what came of it is said with [`App::say`].
    Server {
        name: String,
        order: ServerOrder,
    },
    /// The answer to a request for a secret. `None` is a no. It goes to the session by a call.
    GiveSecret {
        request_id: String,
        given: Option<(Given, Keep)>,
    },
    /// Hand this picture to the terminal, for the characters that stand for it.
    ShowPicture(Small),
    /// Show these parts under the prompt from now on.
    SaveLine(Vec<String>),
    /// Have a line like this written; answer with [`App::send_words`].
    WriteLine(String),
    /// Read the end of what a command printed; answer with [`App::show_output`].
    ReadOutput {
        title: String,
        file: String,
    },
    /// Read the themes from files; answer with [`App::set_themes`].
    FindThemes,
    /// Collect what is known about this session; answer with [`App::show_status`].
    Status,
    /// Give an action this key from now on; answer with [`App::set_shortcuts`].
    SaveKey {
        key: String,
        action: &'static str,
    },
    /// The person said yes to these things that the project would run.
    Trust(Vec<usize>),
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
    /// What stands on each row of the conversation, and where its first column and its last are.
    spots: Vec<Point>,
    /// What can be clicked in the last frame.
    areas: Vec<Area>,
    left: usize,
    width: usize,
}

/// A screen that asks for a decision, in the place of the prompt or above it.
struct Panel {
    what: What,
    selected: usize,
    /// When it was drawn, or the last key that belonged to something else.
    quiet_since: Option<u64>,
}

enum What {
    /// The card, and over it what would be sent when the person asked for that.
    Takeover(Box<Takeover>, Option<takeover::Shown>),
    Undo(RewindPlan),
    Trust(trust::Question),
    /// One server, and how far its tools are scrolled.
    Server(Box<Server>, usize),
}

impl What {
    /// How many answers it has.
    fn count(&self) -> usize {
        match self {
            Self::Takeover(..) => 3,
            Self::Undo(plan) => undo::choices(plan).len(),
            Self::Trust(question) => question.choices().len(),
            Self::Server(server, _) => server.choices().0.len(),
        }
    }
}

impl App {
    pub fn new(options: Options) -> Self {
        let meter = Meter::new(options.budget_usd);
        Self {
            model: options.model.clone(),
            mode_is_known: !options.mode_comes,
            options,
            now: 0,
            has_clock: false,
            effort: None,
            mode: PermissionMode::Default,
            transcript: Transcript::default(),
            questions: Questions::default(),
            meter,
            turn: None,
            agents: Agents::default(),
            agent_list: None,
            shown_agent: None,
            parked: Default::default(),
            queue: Vec::new(),
            draft: Composer::default(),
            commands: Vec::new(),
            effects: Vec::new(),
            said: None,
            leaving_until: 0,
            is_command: false,
            plan: None,
            proposed: None,
            is_editing_plan: false,
            selecting: selecting::Selecting::default(),
            clicked: None,
            pointer: None,
            confirmed_message: None,
            custom: Vec::new(),
            models: Vec::new(),
            held: HeldBack::default(),
            has_no_sandbox: false,
            is_secret_on_its_way: false,
            look: Look::default(),
            themes: Vec::new(),
            servers: Vec::new(),
            own_lines: Vec::new(),
            menu: None,
            asked: 0,
            history: Vec::new(),
            own_history: Vec::new(),
            browsing: None,
            unsent: None,
            covered: None,
            typed_at: 0,
            shortcuts: Shortcuts::default(),
            rekeying: None,
            asked_with_u: false,
            aside: Vec::new(),
            escaping_until: 0,
            wanted_mode: None,
            focused_at: None,
            is_away: false,
            places: Places::default(),
            reading: None,
            tokens_this_turn: 0,
            receipt: None,
            redo: None,
            panel: None,
            own: Vec::new(),
            own_count: 0,
            completing: None,
            tasks: Tasks::default(),
            folder: String::new(),
            command_folder: None,
            beside: Vec::new(),
            stored: Vec::new(),
            open_here: Vec::new(),
            called: None,
            rests: (0, false),
            is_visited: false,
        }
    }

    /// Commands from files, skills and plugins, for the list after `/`.
    pub fn set_commands(&mut self, mut commands: Vec<CustomCommand>) {
        commands.retain(|custom| !commands::is_builtin(&custom.name));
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
        self.transcript_of(event.agent_id.as_deref()).at_event(event.seq);
        match event.body {
            EventBody::UsageUpdated { model, usage, cost, context_window } => {
                let who = event.agent_id.as_deref();
                if let Some(agent) = who.and_then(|id| self.agents.get(id)) {
                    agent.meter.add(None, &model, usage, cost);
                    (agent.meter.context, agent.meter.window) = (usage.context(), context_window);
                }
                let name =
                    who.map(|id| self.agents.get(id).map_or(id, |agent| agent.name.as_str()).to_owned());
                self.meter.add(name.as_deref(), &model, usage, cost);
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
                secret,
            } => {
                let agent = self.asker(event.agent_id);
                self.notify("A permission is needed".to_owned());
                self.questions.ask(Permission {
                    request_id,
                    agent,
                    call,
                    access,
                    reason,
                    rule: suggested_rule,
                    destructive,
                    may_free_edits: self.mode == PermissionMode::Default,
                    preview: None,
                    secret,
                });
            }
            // Whoever went on writing after `u` never meant undo.
            EventBody::RewindPlanned { .. } if self.asked_with_u && !self.draft.is_empty() => {}
            // Whoever has begun something else isn't asked any more.
            EventBody::TakeoverFound { takeover } if self.turn.is_none() && self.panel.is_none() => {
                self.open(What::Takeover(Box::new(takeover), None));
            }
            EventBody::TakeoverFound { .. } => {}
            EventBody::TakeoverShown { shown: text } => {
                if let Some(Panel { what: What::Takeover(offer, shown), .. }) = &mut self.panel
                    && offer.id == text.id
                {
                    *shown = Some(takeover::Shown::new(text));
                }
            }
            EventBody::RewindPlanned { plan } => self.open(What::Undo(plan)),
            EventBody::QuestionAsked { request_id, questions } if !questions.is_empty() => {
                let agent = self.asker(event.agent_id);
                self.notify("There is a question for you".to_owned());
                self.questions.add(Pending::Ask(Ask::new(request_id, agent, questions)));
            }
            EventBody::SecretRequested { request_id, name, label, why, page, command, reach, keep } => {
                let agent = self.asker(event.agent_id);
                self.notify("A secret is needed".to_owned());
                let card = SecretCard::new(request_id, agent, name, label, why, page, command, reach, keep);
                self.questions.add(Pending::Secret(Box::new(card)));
            }
            EventBody::SecretAnswered { request_id, name, given } => {
                self.questions.withdraw(&request_id);
                let how = if given { "was given" } else { "was not given" };
                self.transcript_of(event.agent_id.as_deref()).note(&format!("${name} {how}"), SOFT);
            }
            EventBody::PlanProposed { request_id, plan } => {
                self.notify("A plan waits for your yes".to_owned());
                let shown = Plan::new(request_id, &plan, &self.options.forbidden_modes);
                self.questions.add(Pending::Plan(shown));
                self.proposed = Some(plan);
            }
            EventBody::PlanAnswered { request_id, approved, plan } => {
                self.questions.withdraw(&request_id);
                let proposed = self.proposed.take();
                if approved {
                    self.plan = plan.or(proposed);
                    self.transcript.note("You approved the plan. /plan shows it again", SOFT);
                }
            }
            EventBody::PermissionResolved { request_id, .. }
            | EventBody::QuestionAnswered { request_id, .. } => self.questions.withdraw(&request_id),
            EventBody::AgentStarted { id, name, model, task } => {
                self.agents.add(Agent::new(id, name, model, task, self.now));
            }
            EventBody::AgentFinished { id, ok, summary } => {
                let now = self.now;
                if let Some(agent) = self.agents.get(&id) {
                    agent.ended = Some((now, ok, summary));
                }
            }
            EventBody::Rewound { to_event, files, conversation } => {
                self.rewound(event.seq, to_event, files.len() as u64, conversation);
            }
            body if is_main => self.main_event(body),
            body => self.agent_event(event.agent_id.as_deref().unwrap_or(""), body),
        }
    }

    fn asker(&mut self, id: Option<String>) -> Option<Asker> {
        let id = id?;
        let name = self.agents.get(&id).map_or(&id, |agent| &agent.name).clone();
        Some(Asker { id, name })
    }

    /// The conversation of the main agent, or of another one, wherever it is kept.
    fn transcript_of(&mut self, agent: Option<&str>) -> &mut Transcript {
        if self.shown_agent.as_deref() == agent {
            return &mut self.transcript;
        }
        let Some(id) = agent else { return &mut self.parked.0 };
        if self.agents.get(id).is_none() {
            // Heard of before it was introduced.
            self.agents.add(Agent::new(id.to_owned(), id.to_owned(), String::new(), String::new(), self.now));
        }
        match self.agents.get(id) {
            Some(agent) => &mut agent.transcript,
            None => &mut self.parked.0,
        }
    }

    /// What an agent beside the main one does goes into its own conversation.
    fn agent_event(&mut self, id: &str, body: EventBody) {
        let now = self.now;
        if let Some(agent) = self.agents.get(id) {
            agent.heard = now;
        }
        let transcript = self.transcript_of(Some(id));
        match body {
            EventBody::MessageAdded { message } => transcript.message(&message, now),
            EventBody::TextDelta { text } => transcript.text_delta(&text, now),
            EventBody::ReasoningDelta { text } => transcript.reasoning_delta(&text, now),
            EventBody::ToolCallDelta { call_id, name, .. } => transcript.tool_delta(&call_id, &name, now),
            EventBody::ToolStarted { call, access, title } => {
                transcript.tool_started(&call, &access, &title, now);
            }
            EventBody::ToolOutputDelta { call_id, text } => transcript.tool_output(&call_id, &text),
            EventBody::ToolFinished { call_id, result, duration_ms, display } => {
                transcript.tool_finished(&call_id, &result, duration_ms, display.as_ref());
            }
            EventBody::PermissionDenied { call, reason, .. } => transcript.refused(&call, &reason),
            EventBody::Retrying { .. } => transcript.void_live(),
            EventBody::TodosChanged { todos } => transcript.todos(&todos),
            EventBody::Notice { text } => transcript.note(&text, SOFT),
            EventBody::Error { message, .. } => transcript.note(&message, BAD),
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
            EventBody::SessionStarted { cwd, model, permission_mode, .. } => {
                self.transcript_of(None).set_folder(&cwd);
                (self.folder, self.command_folder) = (cwd, None);
                self.model = model;
                (self.mode, self.mode_is_known) = (permission_mode, true);
            }
            EventBody::TurnStarted { .. } => {
                if matches!(self.panel, Some(Panel { what: What::Takeover(..), .. })) {
                    self.panel = None;
                }
                self.turn = Some(Turn { since: now, heard: now, is_stopping: false, retry: None });
                self.tokens_this_turn = 0;
            }
            EventBody::TurnFinished { outcome, duration_ms, .. } => self.end_turn(outcome, duration_ms),
            EventBody::TurnReceipt { receipt, .. } => self.receipt = Some(receipt),
            EventBody::MessageAdded { message } => {
                self.transcript_of(None).message(&message, now);
                if self.called.is_none() {
                    let first = self.transcript_of(None).prompts().last();
                    self.called =
                        first.map(|(_, words)| words.trim().lines().next().unwrap_or("").to_owned());
                }
            }
            EventBody::PromptsReturned { prompts } => {
                for text in prompts.iter().flatten().filter_map(|part| match part {
                    Part::Text { text } => Some(text),
                    _ => None,
                }) {
                    let gap = if self.draft.is_empty() { "" } else { "\n" };
                    self.draft.paste(&format!("{gap}{text}"));
                }
            }
            EventBody::TextDelta { text } => self.transcript_of(None).text_delta(&text, now),
            EventBody::ReasoningDelta { text } => self.transcript_of(None).reasoning_delta(&text, now),
            EventBody::ToolCallDelta { call_id, name, .. } => {
                self.transcript_of(None).tool_delta(&call_id, &name, now)
            }
            EventBody::ToolStarted { call, access, title } => {
                self.transcript_of(None).tool_started(&call, &access, &title, now);
            }
            EventBody::ToolOutputDelta { call_id, text } => {
                if let Some(own) = self.own.iter_mut().find(|own| own.id == call_id) {
                    own.heard = now;
                }
                self.transcript_of(None).tool_output(&call_id, &text)
            }
            EventBody::OwnStarted { id, command } => self.own_started(id, command),
            EventBody::FolderChanged { folder } => {
                self.command_folder = (folder != self.folder).then(|| folder.into());
            }
            EventBody::OwnFinished { id, how, exit_code, output, duration_ms } => {
                self.own_finished(&id, how, exit_code, &output, duration_ms);
            }
            EventBody::ToolFinished { call_id, result, duration_ms, display } => {
                let known = |name: &str| display.as_ref()?.get(name)?.as_str();
                if let (Some(id), Some(file)) = (known("shell_id"), known("file")) {
                    self.tasks.writes_to(id, file);
                }
                self.transcript_of(None).tool_finished(&call_id, &result, duration_ms, display.as_ref());
            }
            EventBody::Retrying { attempt, max_attempts, delay_ms, reason, .. } => {
                self.transcript_of(None).void_live();
                if let Some(turn) = &mut self.turn {
                    turn.retry = Some(Retry { attempt, of: max_attempts, at: now + delay_ms, reason });
                }
            }
            EventBody::TodosChanged { todos } => self.transcript_of(None).todos(&todos),
            EventBody::Compacted { before_tokens, after_tokens, .. } => {
                self.meter.context = after_tokens;
                let (before, after) = (format::count(before_tokens), format::count(after_tokens));
                self.transcript
                    .note(&format!("Summarised the conversation: {before} → {after} tokens"), SOFT);
            }
            EventBody::CompactionFailed { reason } => {
                let why = format!("The conversation could not be made smaller: {reason}");
                self.transcript_of(None).note(&why, WARN);
            }
            // The effort of the new one is told right after it, if it has such a setting.
            EventBody::ModelChanged { model } => (self.model, self.effort) = (model, None),
            EventBody::EffortChanged { effort } => self.effort = Some(effort),
            EventBody::PermissionModeChanged { mode } => {
                (self.mode, self.mode_is_known, self.wanted_mode) = (mode, true, None);
            }
            EventBody::Notice { text } => self.transcript_of(None).note(&text, SOFT),
            EventBody::PermissionDenied { call, reason, .. } => {
                self.transcript_of(None).refused(&call, &reason)
            }
            EventBody::BackgroundStarted { id, title } => self.tasks.started(&id, &title, now),
            EventBody::BackgroundFinished { id, note } => {
                self.tasks.ended(&id, &note, now);
                self.transcript_of(None).note(&note, SOFT);
            }
            EventBody::Error { message, url, .. } => {
                self.transcript_of(None).end_live(now);
                self.transcript_of(None).note(&message, BAD);
                if let Some(url) = url {
                    self.transcript_of(None).note(&url, TEXT.underline());
                }
            }
            _ => {}
        }
    }

    fn rewound(&mut self, seq: u64, to_event: u64, files: u64, conversation: bool) {
        self.redo = Some(seq);
        if conversation && let Some(prompt) = self.transcript_of(None).rewind(seq, to_event) {
            // The words that led there can be changed and sent again.
            if self.draft.is_empty() {
                self.draft.set(&prompt);
            }
        }
        let now = self.now;
        self.transcript_of(None).files_are_back(files, now);
    }

    fn end_turn(&mut self, outcome: TurnOutcome, ms: u64) {
        self.notify_about_turn(outcome, ms);
        self.turn = None;
        let now = self.now;
        self.rests = (now, matches!(outcome, TurnOutcome::Failed));
        self.transcript_of(None).end_live(now);
        let took = format::took(ms);
        if let Some(receipt) = self.receipt.take() {
            {
                let now = self.now;
                self.transcript_of(None).receipt(receipt, ms, now)
            };
        }
        match outcome {
            TurnOutcome::Done => {}
            TurnOutcome::Interrupted => self.transcript_of(None).note(&format!("Stopped after {took}"), WARN),
            TurnOutcome::Failed => self.transcript_of(None).note(&format!("Failed after {took}"), BAD),
            TurnOutcome::TurnLimit => self.transcript_of(None).note("Stopped at the turn limit", WARN),
            TurnOutcome::BudgetLimit => self.transcript_of(None).note("Stopped at the budget", WARN),
        }
    }

    /// Only for somebody who looks elsewhere, and once for each thing.
    fn notify(&mut self, text: String) {
        if self.is_away {
            self.effects.push(Effect::Notify(text));
        }
    }

    fn notify_about_turn(&mut self, outcome: TurnOutcome, ms: u64) {
        if outcome == TurnOutcome::Done && self.queue.is_empty() {
            let more = match self.agents.running() {
                0 => String::new(),
                1 => ". 1 agent still works".to_owned(),
                count => format!(". {count} agents still work"),
            };
            self.notify(format!("Done after {}{more}", format::took(ms)));
        } else if outcome != TurnOutcome::Interrupted && outcome != TurnOutcome::Done {
            self.notify("Stopped before the work was done".to_owned());
        }
        // After a stop nothing goes out by itself: the person had a reason.
        if outcome == TurnOutcome::Done && !self.queue.is_empty() {
            let mut next = self.queue.remove(0);
            self.send_parts(next.take());
        }
    }

    /// For the title of the window: what it is about, and whether somebody is needed.
    pub fn title(&self) -> String {
        let folder = self.options.folder.rsplit(['/', '\\']).next().unwrap_or("");
        let state = if !self.questions.is_empty() || self.beside.iter().any(needs_somebody) {
            "needs you: "
        } else if self.turn.is_some() || self.agents.running() > 0 {
            "working: "
        } else {
            ""
        };
        format!("{state}{}", if folder.is_empty() { "Blink Code" } else { folder })
    }

    /// The text for the editor outside, and what came back from it.
    pub fn edited(&mut self, result: Result<String, String>) {
        match result {
            Ok(text) if self.is_editing_plan => {
                let plan = self.questions.planned().map(|plan| plan.change(&text));
                if let Some(Err(why)) = plan {
                    self.say(why);
                }
            }
            Ok(text) => self.draft.take_from_editor(&text),
            Err(why) => self.say(&why),
        }
        self.is_editing_plan = false;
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
                Dropped::Image(chip, small) => {
                    self.effects.extend(small.map(Effect::ShowPicture));
                    self.draft.attach(chip);
                    self.draft.type_text(" ");
                    self.warn_of_blind_model();
                }
                Dropped::File(path) if path.contains(char::is_whitespace) => {
                    self.draft.paste(&format!("@\"{path}\" "));
                }
                Dropped::File(path) => self.draft.paste(&format!("@{path} ")),
                Dropped::Refused(why) => self.say(&why),
            }
        }
    }

    /// Commands run without walls. The status line says so for as long as the session lasts.
    pub fn without_sandbox(&mut self) {
        self.has_no_sandbox = true;
    }

    /// The change that a question asks about, as a unified diff with its place in the file.
    pub fn preview(&mut self, request_id: String, path: &str, change: &str) {
        self.questions.preview(request_id, Diff::parse(path, change));
    }

    /// The project would run these, and may not yet. That stops nothing else.
    pub fn hold(&mut self, held: HeldBack) {
        if !held.things.is_empty() && !self.transcript.is_empty() {
            self.transcript.note(&trust::notice(&held), SOFT);
        }
        self.held = held;
    }

    pub fn set_look(&mut self, look: Look) {
        if let Some(file) = &look.theme_file {
            self.add_theme(file);
        }
        if let Err(why) = self.theme_named(&look.theme) {
            self.say(&why);
        }
        self.options.still |= look.still;
        self.look = look;
    }

    /// What the person's own status command printed. Nothing takes its lines away.
    pub fn set_status_line(&mut self, text: &str) {
        self.own_lines = ansi::lines(text, OWN_LINES);
    }

    /// The person's own keys, as their file has them.
    pub fn set_shortcuts(&mut self, text: &str) {
        let (shortcuts, problems) = Shortcuts::read(text);
        self.shortcuts = shortcuts;
        for problem in problems {
            self.transcript.note(&problem, WARN);
        }
    }

    /// All servers as they are now. A view of one that is open changes with it.
    pub fn set_servers(&mut self, servers: Vec<Server>) {
        self.servers = servers;
        let Some(panel) = &mut self.panel else { return };
        let What::Server(shown, _) = &mut panel.what else { return };
        match self.servers.iter().find(|server| server.name == shown.name) {
            Some(server) if **shown == *server => {}
            Some(server) => {
                **shown = server.clone();
                // Other choices may stand there now, so a key has to wait again.
                panel.selected = panel.selected.min(panel.what.count() - 1);
                panel.quiet_since = None;
            }
            None => self.panel = None,
        }
    }

    /// The colors to draw with now: while the list of themes is open, those of the marked one.
    pub fn colors(&self) -> theme::Wish {
        let marked = self.menu.as_ref().filter(|_| self.is_choosing_theme()).and_then(Menu::marked);
        let name = marked.map_or(&self.look.theme, |item| &item.label);
        self.theme_named(name).unwrap_or_default()
    }

    /// The colors with this name, or why there are none.
    pub(super) fn theme_named(&self, name: &str) -> Result<theme::Wish, String> {
        if name.is_empty() {
            return Ok(theme::Wish::default());
        }
        if let Some(wish) = theme::Wish::named(name) {
            return Ok(wish);
        }
        match self.themes.iter().find(|(file, _)| file.name == name) {
            Some((_, read)) => read.clone().map(theme::Wish::own),
            None => Err(format!("There is no theme {}. /theme lists them", text::exact(name))),
        }
    }

    fn add_theme(&mut self, file: &ThemeFile) {
        self.themes.retain(|(known, _)| known.name != file.name);
        self.themes.push((file.clone(), OwnTheme::read(file).map(Arc::new)));
    }

    /// The answer to [`Effect::FindThemes`]: all files with themes, each name only once.
    pub fn set_themes(&mut self, files: &[ThemeFile]) {
        files.iter().for_each(|file| self.add_theme(file));
        if self.is_choosing_theme() {
            self.list_again();
        }
    }

    /// The answer to [`Effect::Changes`]: a unified diff, or why there is none.
    pub fn show_changes(&mut self, since: &Since, found: Result<String, String>) {
        match found {
            Ok(unified) => self.show_files(since, changes::read(&unified)),
            Err(why) => self.say(&why),
        }
    }

    fn show_files(&mut self, since: &Since, files: Vec<changes::Changed>) {
        if files.is_empty() {
            let title = since.title();
            return self.say(&format!("Nothing {}{}", title[..1].to_lowercase(), &title[1..]));
        }
        let first = self.transcript.changes(&since.title(), files);
        // Open, close, copy and search work here as they do everywhere.
        self.read_from(first);
    }

    /// What the session runs on, together with what only the outside knows.
    pub fn show_status(&mut self, more: &[(String, String)]) {
        let mut page = String::from("**This session**\n\n| | |\n|---|---|\n");
        let mut row = |name: &str, value: &str| {
            if !value.is_empty() {
                let value = text::exact(value).replace('|', "\\|").replace('\n', " ");
                page.push_str(&format!("| {name} | {value} |\n"));
            }
        };
        row("Version", env!("CARGO_PKG_VERSION"));
        row("Folder", &self.options.folder);
        row("Branch", self.options.branch.as_deref().unwrap_or(""));
        row("Model", &self.model);
        row("Thinking", self.effort.map_or("", draw::effort_name));
        row("Mode", draw::mode_name(self.mode));
        more.iter().for_each(|(name, value)| row(name, value));
        self.transcript.page(&page);
    }

    pub fn trusted(&mut self, result: Result<trust::Trusted, String>) {
        match result {
            Ok(trust::Trusted { said, left }) => {
                self.held = left;
                self.say(&said);
            }
            Err(why) => self.say(&format!("Still off: {why}")),
        }
    }

    /// Go on with another session, or with a new one. This one stays open while it isn't finished.
    pub(crate) fn go(&mut self, session: Option<String>) {
        self.effects.push(Effect::Switch(session));
    }

    /// What came of something about the session as a whole.
    pub fn session_replied(&mut self, reply: Result<SessionReply, String>) {
        match reply {
            Ok(SessionReply::Go(id)) => self.go(Some(id)),
            Ok(SessionReply::Said(words)) => self.say(&words),
            Err(why) if why.contains('\n') => self.transcript.page(&why),
            Err(why) => self.say(&why),
        }
    }

    /// Say something that goes away by itself.
    pub fn say(&mut self, text: &str) {
        // Long enough to be read.
        self.said = Some((text.to_owned(), self.now + SAID_MS + text.len() as u64 * 40));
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
        if let Some(own) = self.own.last() {
            times.push(after(own.heard + BEAT_MS));
            times.push(after(self.now + 1_000 - self.now.saturating_sub(own.since) % 1_000));
        }
        times.push(self.selecting_wakes_at());
        if self.agent_list.is_some() || (self.shown_agent.is_some() && self.agents.running() > 0) {
            times.push(after(self.now + 1_000 - self.now % 1_000));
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
