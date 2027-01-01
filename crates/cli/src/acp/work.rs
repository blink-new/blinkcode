//! What happens in a session, as updates an editor can show.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use agent_client_protocol_schema::v1::{
    ContentBlock, ContentChunk, CurrentModeUpdate, Diff, Error, ErrorCode, ImageContent, MessageId, Notice,
    NoticeSeverity, PermissionOption, PermissionOptionKind, Plan, PlanEntry, PlanEntryPriority,
    PlanEntryStatus, SessionMode, SessionModeState, SessionUpdate, StopReason, ToolCall as Shown,
    ToolCallContent, ToolCallLocation, ToolCallStatus, ToolCallUpdate, ToolCallUpdateFields, ToolKind,
    UsageUpdate,
};
use blinkcode_protocol::{
    Access, Command, Decision, ErrorKind, Event, EventBody, Message, Part, PermissionMode, PlanAnswer, Role,
    RuleScope, SettingsRow, TodoStatus, ToolCall, ToolContent, ToolResult, TurnOutcome,
};
use serde_json::Value;

/// A larger file is shown by the lines that change.
const WHOLE_FILE: u64 = 1024 * 1024;

pub struct Work {
    cwd: PathBuf,
    /// What the person should know, until it was said.
    pub notes: Vec<String>,
    /// Counts the messages, so that an editor sees where one ends.
    message: u64,
    /// Calls the editor knows, and those it has a difference for.
    shown: HashSet<String>,
    compared: HashSet<String>,
    error: Option<(ErrorKind, String)>,
    usd: f64,
}

/// What one event means.
#[derive(Default)]
pub struct Step {
    pub updates: Vec<SessionUpdate>,
    pub asks: Vec<Question>,
    /// Questions that no longer need an answer.
    pub settled: Vec<String>,
    pub end: Option<End>,
}

/// What it means for the prompts that wait for an answer.
pub enum End {
    /// They are part of the conversation now.
    Read,
    /// So many were given back, unread.
    Returned(usize),
    Turn(Result<StopReason, Error>),
    /// Room was made, or could not be.
    Rest(Result<StopReason, Error>),
    /// The session is over.
    Gone,
}

pub struct Question {
    pub about: ToolCallUpdate,
    pub options: Vec<PermissionOption>,
    pub asked: Asked,
}

/// What we asked the editor, and what its answers mean.
pub enum Asked {
    Permission { request_id: String, rule: Option<String> },
    Plan { request_id: String },
}

const YES: &str = "allow";
const ALWAYS: &str = "allow-always";
const NO: &str = "reject";

impl Asked {
    pub fn is(&self, id: &str) -> bool {
        let (Self::Permission { request_id, .. } | Self::Plan { request_id }) = self;
        request_id == id
    }

    /// Everything but a yes is a no.
    pub fn answer(self, picked: Option<&str>) -> Command {
        match self {
            Self::Permission { request_id, rule } => {
                let decision = match (picked, rule) {
                    (Some(YES), _) => Decision::Allow,
                    (Some(ALWAYS), Some(rule)) => {
                        Decision::AllowAlways { rule, scope: RuleScope::ProjectLocal }
                    }
                    _ => Decision::Deny { feedback: None },
                };
                Command::Permission { request_id, decision }
            }
            Self::Plan { request_id } => {
                let answer = match picked {
                    Some(YES) => PlanAnswer::Approve { mode: PermissionMode::Default, plan: None },
                    Some(ALWAYS) => PlanAnswer::Approve { mode: PermissionMode::AcceptEdits, plan: None },
                    _ => PlanAnswer::Revise { feedback: None },
                };
                Command::AnswerPlan { request_id, answer }
            }
        }
    }
}

impl Work {
    pub fn new(cwd: PathBuf) -> Self {
        Self {
            cwd,
            notes: Vec::new(),
            message: 0,
            shown: HashSet::new(),
            compared: HashSet::new(),
            error: None,
            usd: 0.0,
        }
    }

    /// What was said and done before, for an editor that opens the session again.
    pub fn again(mut self, events: Vec<Event>) -> Vec<SessionUpdate> {
        let mut updates = Vec::new();
        for event in events.into_iter().filter(|event| event.agent_id.is_none()) {
            match event.body {
                EventBody::MessageAdded { message } => updates.extend(self.said(&message)),
                body @ (EventBody::ToolStarted { .. }
                | EventBody::ToolFinished { .. }
                | EventBody::TodosChanged { .. }) => {
                    let event = Event {
                        body,
                        ..Event { seq: 0, at: 0, agent_id: None, body: EventBody::CompactionStarted }
                    };
                    updates.extend(self.step(event, false).updates);
                }
                _ => {}
            }
        }
        updates
    }

    /// A whole message of before. While it is written, its pieces come instead.
    fn said(&mut self, message: &Message) -> Vec<SessionUpdate> {
        self.message += 1;
        let mut updates = Vec::new();
        match message.role {
            Role::User => {
                for words in message.words_of_person() {
                    updates.push(SessionUpdate::UserMessageChunk(self.chunk(words)));
                }
            }
            Role::Assistant => {
                for part in &message.parts {
                    match part {
                        Part::Text { text } => {
                            updates.push(SessionUpdate::AgentMessageChunk(self.chunk(text)))
                        }
                        Part::Reasoning { text, .. } if !text.is_empty() => {
                            updates.push(SessionUpdate::AgentThoughtChunk(self.chunk(text)));
                        }
                        _ => {}
                    }
                }
            }
            Role::System | Role::Tool => {}
        }
        updates
    }

    fn chunk(&self, text: &str) -> ContentChunk {
        let id = MessageId::new(format!("m{}", self.message));
        ContentChunk::new(ContentBlock::from(text)).message_id(id)
    }

    /// What waits to be said, each as a message of its own.
    pub fn notes(&mut self) -> Vec<SessionUpdate> {
        let notes = std::mem::take(&mut self.notes);
        notes.iter().map(|note| self.note(note, false)).collect()
    }

    fn note(&mut self, text: &str, as_notice: bool) -> SessionUpdate {
        if as_notice {
            return SessionUpdate::Notice(Notice::new(NoticeSeverity::Info, text));
        }
        self.message += 1;
        let update = SessionUpdate::AgentMessageChunk(self.chunk(&format!("*{}*\n\n", text.trim())));
        self.message += 1;
        update
    }

    pub fn step(&mut self, event: Event, shows_notices: bool) -> Step {
        let Event { agent_id, body, .. } = event;
        let mut step = Step::default();
        // What an agent says and does is in the call that started it. Its questions are for the person.
        let is_ours = agent_id.is_none();
        let id =
            |call: &str| agent_id.as_ref().map_or_else(|| call.to_owned(), |agent| format!("{agent}/{call}"));
        match body {
            EventBody::TextDelta { text } if is_ours => {
                step.updates.push(SessionUpdate::AgentMessageChunk(self.chunk(&text)));
            }
            EventBody::ReasoningDelta { text } if is_ours => {
                step.updates.push(SessionUpdate::AgentThoughtChunk(self.chunk(&text)));
            }
            EventBody::MessageAdded { message } if is_ours => {
                self.message += 1;
                step.end = (message.role == Role::User).then_some(End::Read);
            }
            EventBody::TurnStarted { .. } if is_ours => {
                self.error = None;
            }
            EventBody::ToolStarted { call, access, title } if is_ours => {
                let fields = ToolCallUpdateFields::new().status(ToolCallStatus::InProgress);
                step.updates.push(if self.shown.contains(&call.id) {
                    SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(call.id, fields))
                } else {
                    SessionUpdate::ToolCall(self.show(
                        &call.id,
                        &call,
                        &access,
                        title,
                        ToolCallStatus::InProgress,
                    ))
                });
            }
            EventBody::ToolFinished { call_id, result, display, .. }
                if self.shown.contains(&id(&call_id)) =>
            {
                step.updates.push(self.finished(id(&call_id), &result, display.as_ref()));
            }
            // A call that never started was refused, and the model knows why.
            EventBody::ToolFinished { .. } => {}
            EventBody::PermissionRequested {
                request_id,
                call,
                access,
                reason,
                suggested_rule,
                destructive,
                ..
            } => {
                let id = id(&call.id);
                let title = title_of(&call, &access);
                if !self.shown.contains(&id) {
                    let shown = self.show(&id, &call, &access, title.clone(), ToolCallStatus::Pending);
                    step.updates.push(SessionUpdate::ToolCall(shown));
                }
                let mut content: Vec<ToolCallContent> = Vec::new();
                if let Some(diff) = self.compare(&call) {
                    self.compared.insert(id.clone());
                    content.push(diff.into());
                }
                content.push(reason.as_str().into());
                // One careless click must not allow for ever what can destroy something.
                let rule = suggested_rule.filter(|_| !destructive);
                step.asks.push(Question {
                    about: about(id, title, kind(&call, &access), content, &access),
                    options: options(rule.as_deref()),
                    asked: Asked::Permission { request_id, rule },
                });
            }
            EventBody::PlanProposed { request_id, plan } => {
                let id = format!("plan-{request_id}");
                self.shown.insert(id.clone());
                let title = "Carry out this plan?".to_owned();
                let content: Vec<ToolCallContent> = vec![plan.as_str().into()];
                let shown = Shown::new(id.clone(), title.clone()).kind(ToolKind::SwitchMode);
                step.updates.push(SessionUpdate::ToolCall(shown.content(content.clone())));
                let option =
                    |id: &str, name: &str, kind| PermissionOption::new(id.to_owned(), name.to_owned(), kind);
                step.asks.push(Question {
                    about: about(id, title, ToolKind::SwitchMode, content, &Access::None),
                    options: vec![
                        option(YES, "Yes, and ask before each change", PermissionOptionKind::AllowOnce),
                        option(
                            ALWAYS,
                            "Yes, and edit files without asking",
                            PermissionOptionKind::AllowAlways,
                        ),
                        option(NO, "No, keep planning", PermissionOptionKind::RejectOnce),
                    ],
                    asked: Asked::Plan { request_id },
                });
            }
            EventBody::PlanAnswered { request_id, approved, .. } => {
                let status = if approved { ToolCallStatus::Completed } else { ToolCallStatus::Failed };
                let fields = ToolCallUpdateFields::new().status(status);
                let update = ToolCallUpdate::new(format!("plan-{request_id}"), fields);
                step.updates.push(SessionUpdate::ToolCallUpdate(update));
                step.settled.push(request_id);
            }
            EventBody::PermissionResolved { request_id, .. } => step.settled.push(request_id),
            EventBody::PermissionModeChanged { mode } => {
                step.updates.push(SessionUpdate::CurrentModeUpdate(CurrentModeUpdate::new(mode_id(mode))));
            }
            EventBody::TodosChanged { todos } if is_ours => {
                let entries = todos.into_iter().map(|todo| {
                    let status = match todo.status {
                        TodoStatus::Pending => PlanEntryStatus::Pending,
                        TodoStatus::InProgress => PlanEntryStatus::InProgress,
                        TodoStatus::Done => PlanEntryStatus::Completed,
                    };
                    PlanEntry::new(todo.text, PlanEntryPriority::Medium, status)
                });
                step.updates.push(SessionUpdate::Plan(Plan::new(entries.collect())));
            }
            EventBody::UsageUpdated { usage, cost, context_window, .. } => {
                self.usd += cost.map_or(0.0, |cost| cost.usd);
                if is_ours {
                    let cost = agent_client_protocol_schema::v1::Cost::new(self.usd, "USD");
                    let update = UsageUpdate::new(usage.context(), context_window).cost(cost);
                    step.updates.push(SessionUpdate::UsageUpdate(update));
                }
            }
            EventBody::Notice { text } => step.updates.push(self.note(&text, shows_notices)),
            EventBody::Error { kind, message, url } if is_ours => {
                let message = url.map_or(message.clone(), |url| format!("{message} {url}"));
                self.error = Some((kind, message));
            }
            EventBody::PromptsReturned { prompts, reason } => {
                step.updates.extend(reason.map(|reason| self.note(&reason, shows_notices)));
                step.end = Some(End::Returned(prompts.len()));
            }
            EventBody::TurnFinished { outcome, .. } if is_ours => {
                if outcome == TurnOutcome::BudgetLimit {
                    step.updates
                        .push(self.note("The spending limit of this session is reached.", shows_notices));
                }
                step.end = Some(End::Turn(self.answer(outcome)));
            }
            _ => {}
        }
        step
    }

    /// How it went when the person asked to make room.
    pub fn rest(&mut self, was_stopped: bool) -> End {
        End::Rest(self.answer(match (was_stopped, &self.error) {
            (true, _) => TurnOutcome::Interrupted,
            (false, Some(_)) => TurnOutcome::Failed,
            (false, None) => TurnOutcome::Done,
        }))
    }

    /// How a turn ended.
    fn answer(&mut self, outcome: TurnOutcome) -> Result<StopReason, Error> {
        match outcome {
            TurnOutcome::Done => Ok(StopReason::EndTurn),
            TurnOutcome::Interrupted => Ok(StopReason::Cancelled),
            TurnOutcome::TurnLimit | TurnOutcome::BudgetLimit => Ok(StopReason::MaxTurnRequests),
            TurnOutcome::Failed => match self.error.take() {
                Some((ErrorKind::Refused, _)) => Ok(StopReason::Refusal),
                Some((ErrorKind::SignIn, message)) => {
                    Err(Error::new(ErrorCode::AuthRequired.into(), message))
                }
                Some((_, message)) => Err(Error::new(ErrorCode::InternalError.into(), message)),
                None => Err(Error::internal_error()),
            },
        }
    }

    fn show(
        &mut self,
        id: &str,
        call: &ToolCall,
        access: &Access,
        title: String,
        status: ToolCallStatus,
    ) -> Shown {
        self.shown.insert(id.to_owned());
        let title = if title.trim().is_empty() { title_of(call, access) } else { title };
        Shown::new(id.to_owned(), title)
            .name(call.name.clone())
            .kind(kind(call, access))
            .status(status)
            .locations(locations(access))
            .raw_input(serde_json::from_str::<Value>(&call.arguments).ok())
    }

    fn finished(&mut self, id: String, result: &ToolResult, display: Option<&Value>) -> SessionUpdate {
        let status = if result.is_error { ToolCallStatus::Failed } else { ToolCallStatus::Completed };
        let mut fields = ToolCallUpdateFields::new().status(status);
        let diff = display.filter(|_| !result.is_error).and_then(|display| self.compared_lines(display));
        if let Some(diff) = diff.filter(|_| !self.compared.contains(&id)) {
            fields = fields.content(vec![diff.into()]);
        } else if !self.compared.contains(&id) || result.is_error {
            // The editor keeps the difference it has. Everything else shows what came of it.
            let content = result.content.iter().map(|content| match content {
                ToolContent::Text { text } => ToolCallContent::from(text.as_str()),
                ToolContent::Image { media_type, data } => {
                    let image = ImageContent::new(data.clone(), media_type.clone());
                    ToolCallContent::from(ContentBlock::Image(image))
                }
            });
            fields = fields.content(content.collect::<Vec<_>>());
        }
        SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(id, fields))
    }

    /// The whole file before and after a change that nobody has said yes to yet.
    fn compare(&self, call: &ToolCall) -> Option<Diff> {
        let input: Value = serde_json::from_str(&call.arguments).ok()?;
        let path = self.cwd.join(input["file_path"].as_str()?);
        let small = std::fs::metadata(&path).is_ok_and(|file| file.len() <= WHOLE_FILE);
        let now = small.then(|| std::fs::read_to_string(&path).ok()).flatten();
        match call.name.as_str() {
            "Write" => Some(Diff::new(path, input["content"].as_str()?).old_text(now)),
            "Edit" => {
                let (old, new) = (input["old_string"].as_str()?, input["new_string"].as_str()?);
                let whole = now.filter(|now| !old.is_empty() && now.contains(old));
                let Some(now) = whole else { return Some(Diff::new(path, new).old_text(old.to_owned())) };
                let then = if input["replace_all"] == true {
                    now.replace(old, new)
                } else {
                    now.replacen(old, new, 1)
                };
                Some(Diff::new(path, then).old_text(now))
            }
            _ => None,
        }
    }

    /// The lines around a change that was made.
    fn compared_lines(&self, display: &Value) -> Option<Diff> {
        let (path, unified) = (display["path"].as_str()?, display["diff"].as_str()?);
        let (mut old, mut new) = (String::new(), String::new());
        for line in unified.lines().filter(|line| !line.starts_with("@@")) {
            let (sign, text) = line.split_at(line.chars().next().map_or(0, char::len_utf8));
            for (goes, side) in [(sign != "+", &mut old), (sign != "-", &mut new)] {
                if goes && matches!(sign, "+" | "-" | " ") {
                    side.push_str(text);
                    side.push('\n');
                }
            }
        }
        Some(Diff::new(self.cwd.join(path), new).old_text(old))
    }
}

fn about(
    id: String,
    title: String,
    kind: ToolKind,
    content: Vec<ToolCallContent>,
    access: &Access,
) -> ToolCallUpdate {
    let fields =
        ToolCallUpdateFields::new().title(title).kind(kind).content(content).locations(locations(access));
    ToolCallUpdate::new(id, fields.status(ToolCallStatus::Pending))
}

fn options(rule: Option<&str>) -> Vec<PermissionOption> {
    let option = |id: &str, name: String, kind| PermissionOption::new(id.to_owned(), name, kind);
    let mut options = vec![option(YES, "Allow once".into(), PermissionOptionKind::AllowOnce)];
    // The name says how far it goes.
    let always = rule.map(|rule| {
        option(ALWAYS, format!("Always allow {rule} in this project"), PermissionOptionKind::AllowAlways)
    });
    options.extend(always);
    options.push(option(NO, "Reject".into(), PermissionOptionKind::RejectOnce));
    options
}

/// The command or the path in full, because this is what a person says yes to.
fn title_of(call: &ToolCall, access: &Access) -> String {
    let paths = |paths: &[PathBuf]| {
        let names: Vec<String> = paths.iter().map(|path| path.display().to_string()).collect();
        format!("{} {}", call.name, names.join(", "))
    };
    match access {
        Access::Read { paths: all } | Access::Write { paths: all } => paths(all),
        Access::Execute { command, .. } => command.clone(),
        Access::Network { url } => format!("{} {url}", call.name),
        Access::Mcp { server, tool } => format!("{tool} of {server}"),
        // An editor shows only this line, so all of it stands here.
        Access::Settings { rows, opens, idle, .. } => {
            let row = |row: &SettingsRow| match (&row.before, &row.after) {
                (Some(before), Some(after)) => format!("{}: {before} → {after}", row.key),
                (Some(before), None) => format!("{}: {before} goes away", row.key),
                (None, after) => format!("{}: {}", row.key, after.as_deref().unwrap_or_default()),
            };
            let lines = rows.iter().map(row).chain(opens.iter().chain(idle).cloned());
            format!("Change your settings? {}", lines.collect::<Vec<_>>().join(" · "))
        }
        Access::None => call.name.clone(),
    }
}

fn kind(call: &ToolCall, access: &Access) -> ToolKind {
    match (call.name.as_str(), access) {
        ("Grep" | "Glob" | "WebSearch" | "ToolSearch", _) => ToolKind::Search,
        ("Task" | "TodoWrite", _) => ToolKind::Think,
        (_, Access::Read { .. }) => ToolKind::Read,
        (_, Access::Write { .. } | Access::Settings { .. }) => ToolKind::Edit,
        (_, Access::Execute { .. }) => ToolKind::Execute,
        (_, Access::Network { .. }) => ToolKind::Fetch,
        _ => ToolKind::Other,
    }
}

fn locations(access: &Access) -> Vec<ToolCallLocation> {
    let (Access::Read { paths } | Access::Write { paths }) = access else { return Vec::new() };
    paths
        .iter()
        .filter(|path| path.is_absolute())
        .map(|path: &PathBuf| ToolCallLocation::new(Path::new(path)))
        .collect()
}

fn mode_id(mode: PermissionMode) -> String {
    serde_json::to_value(mode).ok().and_then(|word| word.as_str().map(str::to_owned)).unwrap_or_default()
}

pub fn mode_named(id: &str) -> Option<PermissionMode> {
    serde_json::from_value(Value::String(id.into())).ok()
}

pub fn mode_state(now: PermissionMode, modes: &[PermissionMode]) -> SessionModeState {
    let shown = modes.iter().map(|mode| {
        let (name, about) = match mode {
            PermissionMode::Default => ("Ask", "Asks before it writes, runs or reaches the network"),
            PermissionMode::AcceptEdits => ("Edit", "Edits inside the project go through, the rest asks"),
            PermissionMode::Plan => ("Plan", "Reads and thinks, and ends with a plan"),
            PermissionMode::Auto => ("Auto", "Works in the sandbox by itself, asks to leave it"),
            PermissionMode::DontAsk => ("Never ask", "Refuses what no rule allows"),
            PermissionMode::Bypass => ("No limits", "Asks nothing and holds nothing back"),
        };
        SessionMode::new(mode_id(*mode), name).description(about.to_owned())
    });
    SessionModeState::new(mode_id(now), shown.collect())
}
