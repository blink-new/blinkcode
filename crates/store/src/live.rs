//! What the sessions of this person are doing right now, in this program and in others on this
//! computer.
//!
//! No program tells another anything. Each open session has a small file in a register, and what
//! it does is read from the end of its own file, which every program writes as it happens. The
//! other way, an answer lies in a folder of the session until its program takes it.

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::PathBuf,
};

use blinkcode_protocol::{
    Access, Command, EventBody, Part, PermissionMode, PlanAnswer, Question, Role, ToolCall, TurnOutcome,
};
use serde::Serialize;

use crate::{
    ListQuery, ProjectId, Result, SessionId, SessionReader, SessionSummary, Store, StoreError, fsio, meta,
    session::{Lock, Paths},
};

/// Beside the folders of the projects.
const REGISTER: &str = ".open";
/// So many events are looked at from the end. The state is nearly always in the last few.
const LOOK_BACK: usize = 4_000;
const PIECE: usize = 64;
/// An answer from another window is a few words.
const LARGEST_MESSAGE: u64 = 1 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    /// It waits for an answer of the person.
    NeedsYou,
    Works,
    /// The last turn ended by itself, or there was none.
    Done,
    /// The last turn was interrupted or failed, or the program ended in the middle of it.
    Stopped,
}

/// What a session waits for.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WaitsFor {
    Permission {
        request_id: String,
        /// The command, the file or the address, on one line and cut when it is long. Nobody may
        /// be asked for a yes with only this: that takes `call`.
        title: String,
        /// Everything that would run or change.
        call: ToolCall,
        access: Access,
        reason: String,
        destructive: bool,
    },
    Questions {
        request_id: String,
        questions: Vec<Question>,
    },
    /// What it wants to do, in Markdown.
    Plan {
        request_id: String,
        plan: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct LiveSession {
    pub summary: SessionSummary,
    pub state: SessionState,
    /// The last thing that was said or done, on one line.
    pub line: String,
    /// The oldest one first.
    pub waits_for: Vec<WaitsFor>,
    /// When the turn began that works or waits.
    pub since: Option<u64>,
    /// A program has it open.
    pub is_open: bool,
    pub folder: PathBuf,
}

/// The register's entry of a session that this program has open.
#[derive(Debug)]
pub(crate) struct Registered(PathBuf);

impl Registered {
    /// Without the register a session is only missing in the live list.
    pub fn new(paths: &Paths) -> Option<Self> {
        let project = paths.dir().file_name()?;
        let entry = paths.dir().parent()?.join(REGISTER).join(paths.id().as_str());
        fsio::private_dir(&entry).ok()?;
        fs::write(entry.join("project"), project.as_encoded_bytes()).ok()?;
        Some(Self(entry))
    }

    /// What other windows said to this session, in the order it came.
    pub fn take_messages(&self) -> Vec<Command> {
        let mut names: Vec<PathBuf> = fs::read_dir(&self.0)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ending| ending == "json"))
            .collect();
        names.sort();
        let read = |path: PathBuf| {
            let file = fsio::open_ours(&path, fsio::private_file().read(true)).ok()?;
            let command = serde_json::from_reader(std::io::Read::take(file, LARGEST_MESSAGE)).ok();
            fs::remove_file(path).ok()?;
            command.filter(may_be_told)
        };
        names.into_iter().filter_map(read).collect()
    }
}

impl Drop for Registered {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// What one window may say to another: what a person there could type, and no settings. The mode
/// without limits is never one message away.
fn may_be_told(command: &Command) -> bool {
    if let Command::AnswerPlan { answer: PlanAnswer::Approve { mode, .. }, .. } = command {
        return *mode != PermissionMode::Bypass;
    }
    matches!(
        command,
        Command::Prompt { .. }
            | Command::Permission { .. }
            | Command::Answer { .. }
            | Command::AnswerPlan { .. }
            | Command::Interrupt
    )
}

/// The list, for as long as somebody looks at it. Making it costs nothing; each look reads only
/// what is new.
#[derive(Debug)]
pub struct LiveList {
    store: Store,
    project: Option<ProjectId>,
    open: HashMap<SessionId, Followed>,
    /// Sessions nobody has open, by the time they were last used.
    ended: HashMap<SessionId, (u64, Seen)>,
}

#[derive(Debug)]
struct Followed {
    reader: SessionReader,
    seen: Seen,
}

#[derive(Debug, Clone)]
struct Seen {
    since: Option<u64>,
    state: SessionState,
    line: String,
    waits_for: Vec<WaitsFor>,
}

impl Store {
    /// The sessions of one project, or of all.
    pub fn live(&self, project: Option<ProjectId>) -> LiveList {
        LiveList { store: self.clone(), project, open: HashMap::new(), ended: HashMap::new() }
    }

    /// Say something to a session that is open, here or in another program. It hears it within a
    /// second or so.
    pub fn tell(&self, id: &SessionId, command: &Command) -> Result<()> {
        let entry = self.register().join(id.as_str());
        if !self.is_open(id) || !may_be_told(command) {
            return Err(StoreError::NotOpen(id.to_string()));
        }
        let random = fsio::random::<8>().map_err(StoreError::io(&entry))?;
        let path = entry.join(format!("{:015}-{}.json", fsio::now_ms(), fsio::hex(&random)));
        let text = serde_json::to_vec(command).map_err(|error| StoreError::io(&path)(error.into()))?;
        fsio::replace(&path, &text).map_err(StoreError::io(&path))
    }

    /// Whether some program has the session open.
    pub fn is_open(&self, id: &SessionId) -> bool {
        self.project_in_register(id).is_some_and(|project| {
            let paths = Paths::new(self.sessions().join(project), id.clone());
            Lock::is_held(&paths.lock())
        })
    }

    fn register(&self) -> PathBuf {
        self.sessions().join(REGISTER)
    }

    fn project_in_register(&self, id: &SessionId) -> Option<String> {
        let project = fs::read_to_string(self.register().join(id.as_str()).join("project")).ok()?;
        // It becomes a part of a path.
        let is_name = !project.starts_with('.') && !project.contains(['/', '\\', ':', '\0']);
        (is_name && !project.is_empty()).then_some(project)
    }
}

impl LiveList {
    /// As it is now: who needs the person first, then who works, then the rest by time. Besides
    /// the open ones up to `limit` in all, those that ended; with 0 only the open ones.
    pub fn look(&mut self, limit: usize) -> Result<Vec<LiveSession>> {
        let mut list = Vec::new();
        let open = self.look_at_open();
        for id in &open {
            let Ok(summary) = self.store.summary(id) else { continue };
            if self.project.as_ref().is_some_and(|project| *project != summary.project) {
                continue;
            }
            let Some(followed) = self.open.get(id) else { continue };
            list.push(self.live(summary, followed.seen.clone(), true));
        }
        let query = ListQuery { project: self.project.clone(), limit, ..ListQuery::default() };
        let page = if limit == 0 { Vec::new() } else { self.store.list(&query)?.sessions };
        let mut ended = HashMap::new();
        for summary in page.into_iter().filter(|summary| !open.contains(&summary.id)) {
            let known = self.ended.remove(&summary.id).filter(|(used_at, _)| *used_at == summary.used_at);
            let seen = match known {
                Some((_, seen)) => seen,
                None => {
                    self.store.read(&summary.id).map_or_else(|_| Seen::nothing(), |r| Seen::of(&r, false))
                }
            };
            ended.insert(summary.id.clone(), (summary.used_at, seen.clone()));
            list.push(self.live(summary, seen, false));
        }
        self.ended = ended;
        let rank = |session: &LiveSession| match session.state {
            SessionState::NeedsYou => 0,
            SessionState::Works => 1,
            _ => 2,
        };
        list.sort_by_key(|session| (rank(session), std::cmp::Reverse(session.summary.used_at)));
        list.truncate(limit.max(open.len()));
        Ok(list)
    }

    fn live(&self, summary: SessionSummary, seen: Seen, is_open: bool) -> LiveSession {
        let folder = self.store.project_path(&summary.project).unwrap_or_default();
        LiveSession {
            summary,
            state: seen.state,
            line: seen.line,
            waits_for: seen.waits_for,
            since: seen.since,
            is_open,
            folder,
        }
    }

    /// Reads what is new in every open session.
    fn look_at_open(&mut self) -> HashSet<SessionId> {
        let entries = fs::read_dir(self.store.register()).into_iter().flatten().flatten();
        let ids = entries.filter_map(|entry| entry.file_name().to_str()?.parse::<SessionId>().ok());
        let mut open = HashSet::new();
        for id in ids {
            if !self.store.is_open(&id) {
                // Its program was killed.
                let _ = fs::remove_dir_all(self.store.register().join(id.as_str()));
                continue;
            }
            let followed = match self.open.remove(&id) {
                Some(mut followed) => {
                    if followed.reader.refresh().is_ok_and(|new| new > 0) {
                        followed.seen = Seen::of(&followed.reader, true);
                    }
                    followed
                }
                None => {
                    let Ok(reader) = self.store.read(&id) else { continue };
                    let seen = Seen::of(&reader, true);
                    Followed { reader, seen }
                }
            };
            self.open.insert(id.clone(), followed);
            open.insert(id);
        }
        self.open.retain(|id, _| open.contains(id));
        open
    }
}

impl Seen {
    fn nothing() -> Self {
        Self { since: None, state: SessionState::Done, line: String::new(), waits_for: Vec::new() }
    }

    /// From the end back to where the last turn of the main agent began or ended.
    fn of(reader: &SessionReader, is_open: bool) -> Self {
        let mut seen = Self::nothing();
        let mut answered: HashSet<String> = HashSet::new();
        let mut turn = None;
        let mut end = reader.len();
        let last = end.saturating_sub(LOOK_BACK);
        while end > last && (turn.is_none() || seen.line.is_empty()) {
            let start = end.saturating_sub(PIECE).max(last);
            let Ok(records) = reader.records(start..end) else { break };
            for record in records.iter().rev() {
                let of_main = record.agent_id.is_none();
                let Some(body) = record.known() else { continue };
                if of_main && seen.line.is_empty() {
                    seen.line = line_of(body);
                }
                if turn.is_some() {
                    continue;
                }
                match body {
                    EventBody::TurnFinished { outcome, .. } if of_main => turn = Some(Some(*outcome)),
                    EventBody::TurnStarted { .. } if of_main => {
                        turn = Some(None);
                        seen.since = Some(record.at);
                    }
                    EventBody::PermissionResolved { request_id, .. }
                    | EventBody::QuestionAnswered { request_id, .. }
                    | EventBody::PlanAnswered { request_id, .. } => {
                        answered.insert(request_id.clone());
                    }
                    body => {
                        let waits_for = waits_for(body);
                        seen.waits_for.extend(waits_for.filter(|one| !answered.contains(one.request_id())));
                    }
                }
            }
            end = start;
        }
        seen.waits_for.reverse();
        seen.state = match turn {
            Some(Some(TurnOutcome::Done)) | None => SessionState::Done,
            Some(None) if is_open && seen.waits_for.is_empty() => SessionState::Works,
            Some(None) if is_open => SessionState::NeedsYou,
            Some(_) => SessionState::Stopped,
        };
        if seen.state != SessionState::NeedsYou {
            seen.waits_for.clear();
        }
        if !matches!(seen.state, SessionState::NeedsYou | SessionState::Works) {
            seen.since = None;
        }
        seen
    }
}

impl WaitsFor {
    pub fn request_id(&self) -> &str {
        match self {
            Self::Permission { request_id, .. }
            | Self::Questions { request_id, .. }
            | Self::Plan { request_id, .. } => request_id,
        }
    }
}

fn waits_for(body: &EventBody) -> Option<WaitsFor> {
    match body {
        EventBody::PermissionRequested { request_id, call, access, reason, destructive, .. } => {
            let input: serde_json::Value = serde_json::from_str(&call.arguments).unwrap_or_default();
            let subject =
                ["command", "file_path", "url", "path"].iter().find_map(|name| input[*name].as_str());
            let whole = format!("{} {}", call.name, subject.unwrap_or_default());
            let mut title = meta::one_line(&whole);
            if title != whole.trim() {
                title.push_str(" …");
            }
            Some(WaitsFor::Permission {
                request_id: request_id.clone(),
                title,
                call: call.clone(),
                access: access.clone(),
                reason: reason.clone(),
                destructive: *destructive,
            })
        }
        EventBody::QuestionAsked { request_id, questions } => {
            Some(WaitsFor::Questions { request_id: request_id.clone(), questions: questions.clone() })
        }
        EventBody::PlanProposed { request_id, plan } => {
            Some(WaitsFor::Plan { request_id: request_id.clone(), plan: plan.clone() })
        }
        _ => None,
    }
}

/// What an event says to somebody who looks in for a moment.
fn line_of(body: &EventBody) -> String {
    match body {
        EventBody::MessageAdded { message } if message.role == Role::Assistant => {
            let texts = message.parts.iter().rev().filter_map(|part| match part {
                Part::Text { text } => text.lines().rev().find(|line| !line.trim().is_empty()),
                _ => None,
            });
            texts.map(meta::one_line).next().unwrap_or_default()
        }
        EventBody::MessageAdded { message } if message.role == Role::User => {
            let words: Vec<&str> = message.words_of_person().collect();
            meta::one_line(&words.join(" "))
        }
        EventBody::ToolStarted { call, title, .. } => meta::one_line(&format!("{} {title}", call.name)),
        EventBody::Error { message, .. } => meta::one_line(message),
        EventBody::QuestionAsked { questions, .. } => {
            questions.first().map(|question| meta::one_line(&question.question)).unwrap_or_default()
        }
        _ => String::new(),
    }
}
