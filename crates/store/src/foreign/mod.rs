//! Sessions other agents keep on this disk. They are only ever read.
//!
//! The formats are those of the files themselves, and for Codex (Apache-2.0) and OpenCode
//! (MIT) of their public source. What a newer version adds is kept as text.

mod claude_code;
mod codex;
mod offer;
mod opencode;
mod story;

use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
};

use blinkcode_protocol::{Cost, Todo, report};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use self::story::Story;
use crate::{
    NewSession, Result, SessionReader, SessionWriter, Store, StoreError, fsio, meta, project,
    session::{Builder, Imported},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Agent {
    ClaudeCode,
    Codex,
    OpenCode,
}

impl Agent {
    pub const ALL: [Self; 3] = [Self::ClaudeCode, Self::Codex, Self::OpenCode];

    /// As it is written in our session files.
    pub fn id(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::OpenCode => "open-code",
        }
    }

    /// Whether this is the name of one, as it stands for the provider of a session that was held there.
    pub fn is_one(name: &str) -> bool {
        Self::ALL.iter().any(|agent| agent.to_string() == name)
    }
}

impl std::fmt::Display for Agent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::OpenCode => "OpenCode",
        })
    }
}

/// Where each agent keeps its sessions. Tests point these at made-up folders.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Homes {
    /// `~/.claude`, or `CLAUDE_CONFIG_DIR`.
    pub claude_code: Option<PathBuf>,
    /// `~/.codex`, or `CODEX_HOME`.
    pub codex: Option<PathBuf>,
    /// `~/.local/share/opencode`, below `XDG_DATA_HOME` when that is set.
    pub opencode: Option<PathBuf>,
    /// Where a copy of a database is put for a moment. No command may reach it, because the copy
    /// holds what was said in other folders too. Absent, it is the folder for temporary files.
    pub scratch: Option<PathBuf>,
}

/// A session of another agent, for a list beside ours.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForeignSession {
    pub agent: Agent,
    pub id: String,
    /// The name it has there, or the beginning of the first prompt. One line.
    pub title: String,
    pub cwd: Option<PathBuf>,
    pub used_at: u64,
    /// The file that holds it.
    pub path: PathBuf,
}

/// What came across.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub messages: usize,
    pub tool_calls: usize,
    /// Files the other agent edited with its own tools, in order. What its commands changed is
    /// not recorded. The old contents are not known, so undo begins with the import.
    pub edited: Vec<PathBuf>,
    /// Pieces nobody here knows. They are in the session as text. What the other agent spent is
    /// left out, because it was not spent here.
    pub unknown: usize,
    /// It was brought in before and hasn't grown since, so that session goes on.
    pub known_already: bool,
}

/// What another agent was doing and how it ended, worked out from its file alone. Nothing is
/// sent anywhere for it.
#[derive(Debug, Clone, PartialEq)]
pub struct ForeignSummary {
    /// The person's own words: the last prompt that says something, not just "go on".
    pub task: String,
    /// All prompts, oldest first.
    pub prompts: Vec<String>,
    /// How often the model answered.
    pub answers: usize,
    /// The other agent's to-do list, as it was at the end.
    pub steps: Vec<Todo>,
    pub edited: Vec<PathBuf>,
    /// The last thing that failed and was not followed by a success of the same tool.
    pub last_failure: Option<String>,
    pub stopped: Stopped,
    pub stopped_at: u64,
    /// Whether the other program has it open right now. `None` when there is no telling.
    pub still_open: Option<bool>,
    pub model: Option<String>,
    /// About how many tokens a new model reads to go on.
    pub tokens: u64,
}

/// Why it stopped, as far as the file says so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stopped {
    /// The model ended its turn.
    Finished,
    /// A limit of the plan, a rate, or a budget.
    UsageLimit,
    Interrupted,
    Error(String),
    /// It ends in the middle of the work, and the file doesn't say why.
    Unknown,
}

impl Stopped {
    /// Whether there is something left to go on with.
    pub fn unfinished(&self) -> bool {
        *self != Self::Finished
    }
}

impl ForeignSummary {
    /// The offer to go on with it, for the screen.
    pub fn takeover(
        &self,
        from: &ForeignSession,
        model: String,
        host: String,
        cost: Option<Cost>,
    ) -> report::Takeover {
        let done =
            self.steps.iter().filter(|step| step.status == blinkcode_protocol::TodoStatus::Done).count();
        report::Takeover {
            id: format!("{}/{}", from.agent.id(), from.id),
            agent: from.agent.to_string(),
            stopped_at: self.stopped_at,
            stopped_because: match &self.stopped {
                Stopped::UsageLimit => Some("at its usage limit".into()),
                Stopped::Interrupted => Some("because you stopped it".into()),
                Stopped::Error(error) => Some(format!("with an error: {error}")),
                Stopped::Finished | Stopped::Unknown => None,
            },
            still_open: self.still_open,
            task: self.task.clone(),
            steps: (!self.steps.is_empty()).then_some((done as u32, self.steps.len() as u32)),
            files_changed: self.edited.len() as u32,
            last_failure: self.last_failure.clone(),
            model,
            host,
            tokens: self.tokens,
            cost,
        }
    }
}

impl Homes {
    /// Where the agents installed here keep them, by their own environment variables.
    pub fn of_this_person() -> Self {
        let folder = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
        let home = std::env::home_dir();
        let below = |path: &str| home.as_ref().map(|home| home.join(path));
        Self {
            claude_code: folder("CLAUDE_CONFIG_DIR").or_else(|| below(".claude")),
            codex: folder("CODEX_HOME").or_else(|| below(".codex")),
            opencode: folder("XDG_DATA_HOME")
                .or_else(|| below(".local/share"))
                .map(|data| data.join("opencode")),
            scratch: None,
        }
    }

    /// The most recently used sessions, newest first. `project` limits them to a folder and
    /// what is inside it. One agent's damaged files never hide the others.
    pub fn sessions(&self, project: Option<&Path>, limit: usize) -> Vec<ForeignSession> {
        let mut all = Vec::new();
        let wanted = project.map(Wanted::new);
        let project = wanted.as_ref();
        if let Some(home) = &self.claude_code {
            all.extend(claude_code::sessions(home, project, limit));
        }
        if let Some(home) = &self.codex {
            all.extend(codex::sessions(home, project, limit));
        }
        if let Some(home) = &self.opencode {
            all.extend(opencode::sessions(home, project, limit, self.scratch.as_deref()));
        }
        all.sort_by(|a, b| b.used_at.cmp(&a.used_at).then_with(|| a.id.cmp(&b.id)));
        all.truncate(limit);
        for session in &mut all {
            session.title = meta::one_line(&session.title);
        }
        all
    }

    /// What it was about and how it ended, without any call to a model.
    pub fn summary(&self, of: &ForeignSession) -> Result<ForeignSummary> {
        let story = read(of, self.scratch.as_deref())?;
        Ok(story.summary(of, self.is_open(of)))
    }

    /// Whether the other program has it open right now. `None` when there is no telling.
    fn is_open(&self, of: &ForeignSession) -> Option<bool> {
        match of.agent {
            Agent::ClaudeCode => {
                self.claude_code.as_ref().and_then(|home| claude_code::is_open(home, &of.id))
            }
            Agent::Codex => self.codex.as_ref().and_then(|home| codex::is_open(home, &of.id)),
            // One server holds all of its sessions, and says nothing about a single one.
            Agent::OpenCode => None,
        }
    }

    /// Whether somebody may still be at work in it over there. Where the other program doesn't say, one that was
    /// written to a moment ago counts as open.
    pub fn is_being_written(&self, of: &ForeignSession) -> bool {
        self.is_open(of).unwrap_or_else(|| fsio::now_ms().saturating_sub(of.used_at) < A_MOMENT_MS)
    }
}

impl SessionReader {
    /// The program this was brought in from, and with how many prompts, as long as nothing was said in it here.
    pub fn untouched_since(&self) -> Option<(Agent, usize)> {
        let from = self.header().imported_from.as_ref()?;
        let agent = Agent::ALL.into_iter().find(|one| one.id() == from.agent)?;
        let prompts = self.prompts().ok()?;
        let is_untouched = prompts.last().is_none_or(|last| last.at < self.header().created_at);
        is_untouched.then_some((agent, prompts.len()))
    }
}

impl Store {
    /// A folder of ours that commands can't see.
    pub(super) fn scratch(&self) -> PathBuf {
        self.data().join("cache")
    }

    /// Turn a session of another agent into one of ours that can go on where it stopped, in
    /// the folder of `new`. The original is not touched. Bringing in the same one twice goes
    /// on with the first, unless it has grown.
    ///
    /// `hide` takes keys out of every text, because what the other agent read is about to be
    /// saved and sent.
    pub fn import(
        &self,
        from: &ForeignSession,
        new: NewSession,
        hide: &dyn Fn(&str) -> String,
    ) -> Result<(SessionWriter, ImportReport)> {
        let mut story = read(from, Some(&self.scratch()))?;
        story.hide(hide);
        let mut report = story.report();
        let imported = Imported { agent: from.agent.id().into(), id: from.id.clone(), used_at: from.used_at };
        if new.id.is_none()
            && let Some(known) = self.imported_before(&imported)
        {
            report.known_already = true;
            return Ok((self.resume(&known)?, report));
        }
        let title = new.title.clone().or_else(|| Some(hide(&from.title)));
        let (paths, mut header) = self.place(NewSession { title, ..new })?;
        header.imported_from = Some(imported);
        let mut builder = Builder::new(paths, &header)?;
        story.write(&mut builder, &header, from)?;
        Ok((self.resume_at(builder.finish()?)?, report))
    }
}

fn read(session: &ForeignSession, scratch: Option<&Path>) -> Result<Story> {
    let story = match session.agent {
        Agent::ClaudeCode => claude_code::read(&session.path),
        Agent::Codex => codex::read(&session.path),
        Agent::OpenCode => opencode::read(&session.path, &session.id, scratch),
    }?;
    if story.is_empty() {
        let reason = "there is no conversation in it".into();
        return Err(StoreError::Foreign { path: session.path.clone(), reason });
    }
    Ok(story)
}

/// Open a file of somebody else: only a regular one, only for reading.
fn open(path: &Path) -> Result<File> {
    let (file, _) = crate::changes::open_file(path).map_err(StoreError::io(path))?;
    Ok(file)
}

/// The objects of a JSONL file, one by one. Damaged lines are left out, as the agents
/// themselves do.
fn each_line(from: impl Read, mut run: impl FnMut(Value)) -> std::io::Result<()> {
    const LONGEST: u64 = 256 << 20;
    let mut lines = BufReader::with_capacity(1 << 16, from);
    let mut line = Vec::new();
    loop {
        line.clear();
        if lines.by_ref().take(LONGEST).read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        if let Ok(value @ Value::Object(_)) = serde_json::from_slice(&line) {
            run(value);
        }
    }
}

/// The first and the last lines of a file that may be very long.
fn ends(path: &Path, start: u64, end: u64) -> Option<Vec<Value>> {
    use std::io::{Seek, SeekFrom};
    let mut file = open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let mut lines = Vec::new();
    if len <= start + end {
        each_line(&file, |line| lines.push(line)).ok()?;
        return Some(lines);
    }
    each_line((&file).take(start), |line| lines.push(line)).ok()?;
    file.seek(SeekFrom::Start(len - end)).ok()?;
    // The first of these is cut off, and so is left out.
    each_line(&file, |line| lines.push(line)).ok()?;
    Some(lines)
}

/// Somebody may still be at work in a file that was written to since.
const A_MOMENT_MS: u64 = 60_000;
/// Older sessions than this many are not looked at for a list.
const MOST_FILES: usize = 5000;

/// Files below `folder`, newest first, with the time they last changed.
fn newest(folder: &Path, depth: usize, wanted: &dyn Fn(&str) -> bool) -> Vec<(u64, PathBuf)> {
    let mut out = Vec::new();
    let mut open = vec![(folder.to_path_buf(), 0)];
    while let Some((folder, level)) = open.pop() {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() && level < depth {
                open.push((entry.path(), level + 1));
            } else if kind.is_file() && level == depth && wanted(&entry.file_name().to_string_lossy()) {
                let time = entry.metadata().and_then(|meta| meta.modified()).ok();
                let since = time.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
                out.push((since.map_or(0, |d| d.as_millis() as u64), entry.path()));
            }
        }
    }
    out.sort_by(|a, b| b.cmp(a));
    out
}

/// The folder that a list is for, in each form that another program may have written down. Windows hands a folder out as
/// it was typed, with other capital letters or as `RUNNER~1`, and takes all of them for the same.
struct Wanted {
    forms: Vec<PathBuf>,
    any_case: bool,
}

impl Wanted {
    fn new(folder: &Path) -> Self {
        let real = if cfg!(windows) { project::real(folder).ok() } else { None };
        Self::of([Some(folder.to_owned()), real].into_iter().flatten(), cfg!(windows))
    }

    fn of(forms: impl IntoIterator<Item = PathBuf>, any_case: bool) -> Self {
        let mut wanted = Self { forms: Vec::new(), any_case };
        wanted.forms = forms.into_iter().map(|form| wanted.comparable(&form)).collect();
        wanted
    }

    fn comparable(&self, path: &Path) -> PathBuf {
        if !self.any_case {
            return path.to_owned();
        }
        project::plain(path.to_owned()).to_string_lossy().to_lowercase().into()
    }

    /// Whether this is the folder, or one inside it.
    fn has(&self, folder: &Path) -> bool {
        let folder = self.comparable(folder);
        self.forms.iter().any(|form| folder.starts_with(form))
    }
}

/// Whether a session that ran in `cwd` belongs to a project.
fn belongs(cwd: Option<&Path>, project: Option<&Wanted>) -> bool {
    project.is_none_or(|wanted| cwd.is_some_and(|cwd| wanted.has(cwd)))
}

fn text<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    value.get(name)?.as_str()
}

/// Milliseconds since 1970 of a time such as `2026-12-30T14:05:00.123Z`.
fn time(text: &str) -> Option<u64> {
    let number = |range: std::ops::Range<usize>| text.get(range)?.parse::<i64>().ok();
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
    let rest = text.get(19..)?;
    let digits: String =
        rest.strip_prefix('.').unwrap_or("").chars().take_while(char::is_ascii_digit).collect();
    let zone = &rest[if digits.is_empty() { 0 } else { digits.len() + 1 }..];
    let ms: i64 = format!("{:0<3.3}", digits).parse().unwrap_or(0);
    let offset = match zone.as_bytes().first() {
        Some(sign @ (b'+' | b'-')) => {
            let minutes = zone.get(1..3)?.parse::<i64>().ok()? * 60 + zone.get(4..6)?.parse::<i64>().ok()?;
            if *sign == b'+' { minutes } else { -minutes }
        }
        _ => 0,
    };
    // A date to days, after Howard Hinnant's `days_from_civil`. A leap second counts as the
    // one before it.
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    let seconds = days * 86_400 + hour * 3600 + (minute - offset) * 60 + second.min(59);
    u64::try_from(seconds * 1000 + ms).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// STATE-045.
    #[test]
    fn times_are_read_with_and_without_a_zone() {
        assert_eq!(time("2026-12-30T14:05:00.123Z"), Some(1_798_639_500_123));
        assert_eq!(time("2026-12-30T14:05:00.123456789Z"), Some(1_798_639_500_123));
        assert_eq!(time("2026-12-30T16:05:00+02:00"), Some(1_798_639_500_000));
        assert_eq!(time("2016-12-31T23:59:60Z"), time("2016-12-31T23:59:59Z"));
        for bad in ["", "yesterday", "2026-12-30", "1900-01-01T00:00:00Z", "2026-12-30T14:05:00+é"] {
            assert_eq!(time(bad), None, "{bad}");
        }
    }
}
