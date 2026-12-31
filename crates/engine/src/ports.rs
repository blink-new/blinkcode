//! What the engine needs from the rest of the program.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use blinkcode_api::{CommandRunner, Confinement, FileJournal, ModelClient, Tool};
use blinkcode_protocol::{
    Access, AnsweredBy, Cost, Effort, Event, EventBody, PermissionMode, RuleScope, ToolContent, ToolSpec,
    Usage,
    report::{FileCount, RewindPlan},
};
use serde_json::Value;

use crate::{Hook, PersonShell, Resume};

/// Everything a session is assembled from.
#[derive(Clone)]
pub struct Parts {
    pub model: Arc<dyn ModelClient>,
    pub catalog: Arc<dyn ModelCatalog>,
    /// Sent with every request.
    pub tools: Vec<Arc<dyn Tool>>,
    /// Only named at the start, and brought in when the model wants one.
    pub later_tools: Vec<Arc<dyn Tool>>,
    pub commands: Arc<dyn CommandRunner>,
    /// For commands the person runs themselves. `None` when they can't.
    pub person: Option<PersonShell>,
    pub files: Arc<dyn Files>,
    pub permissions: Arc<dyn Permissions>,
    pub surroundings: Arc<dyn Surroundings>,
    pub servers: Option<Arc<dyn Servers>>,
    /// Answers in place of the person in the mode `auto`. Without one they are asked.
    pub judge: Option<Arc<dyn Judge>>,
    pub log: Arc<dyn SessionLog>,
}

impl Parts {
    /// Without tools, servers, skills and files of instructions. Those are added to the fields.
    pub fn new(
        model: Arc<dyn ModelClient>,
        catalog: Arc<dyn ModelCatalog>,
        commands: Arc<dyn CommandRunner>,
        files: Arc<dyn Files>,
        permissions: Arc<dyn Permissions>,
        log: Arc<dyn SessionLog>,
    ) -> Self {
        Self {
            model,
            catalog,
            tools: Vec::new(),
            later_tools: Vec::new(),
            commands,
            person: None,
            files,
            permissions,
            surroundings: Arc::new(Nothing),
            servers: None,
            judge: None,
            log,
        }
    }
}

/// What is known about each model.
pub trait ModelCatalog: Send + Sync {
    /// A model nobody knows gets careful defaults, never an error.
    fn info(&self, model: &str) -> ModelInfo;

    /// The full name of a model somebody named, or why it can't be used: it doesn't exist, or
    /// the company doesn't allow it.
    fn find(&self, name: &str) -> Result<String, String> {
        Ok(name.to_owned())
    }

    /// The effort this model really works at when somebody chose this one, or none.
    fn effort(&self, _model: &str, chosen: Option<Effort>) -> Option<Effort> {
        chosen
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelInfo {
    pub context_window: u64,
    pub max_output_tokens: Option<u32>,
    /// `None` when nobody knows it. That is never shown as free.
    pub price: Option<Price>,
    /// Make the conversation smaller at this size, though the window is larger.
    pub compact_at: Option<u64>,
    /// Tell it after a change that nothing has checked it yet.
    pub remind_to_check: bool,
}

impl Default for ModelInfo {
    fn default() -> Self {
        Self {
            context_window: 128_000,
            max_output_tokens: None,
            price: None,
            compact_at: None,
            remind_to_check: false,
        }
    }
}

/// Dollars for a million tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Price {
    pub input: f64,
    pub cached_input: f64,
    pub output: f64,
}

/// The person's files, and what agents and their commands do to them. Every call may take as
/// long as the disk does.
pub trait Files: Send + Sync {
    /// The journal for one agent: what one has read, another has not seen.
    fn for_agent(&self, agent_id: Option<&str>) -> Arc<dyn FileJournal>;

    /// Called before a command runs that may write. `None` when it can't be watched.
    fn watch(&self, agent_id: Option<&str>, call_id: &str) -> Option<Box<dyn Watch>>;

    /// What this session changed since just before an event.
    fn changed_since(&self, event: u64) -> FileCount;

    /// The names of all files this session has changed.
    fn changed_files(&self) -> Vec<String> {
        Vec::new()
    }

    /// The same as a diff, for a reader who has not seen the files. Very long ones are cut, with
    /// the names of what is left out.
    fn diff_since(&self, _event: u64) -> String {
        String::new()
    }

    /// How many files at this path or below it undo could bring back, whatever happens to them.
    fn saved_at(&self, _path: &Path) -> usize {
        0
    }

    /// What going back to just before an event would do. Without one it is the last prompt.
    fn plan_rewind(&self, _to_event: Option<u64>) -> Result<RewindPlan, String> {
        Err("There is no undo in this session.".into())
    }

    /// Goes back, files first. When this returns, the session file knows it.
    fn rewind(&self, _wish: &RewindWish) -> Result<WentBack, String> {
        Err("There is no undo in this session.".into())
    }
}

/// What the person wants taken back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewindWish {
    pub to_event: u64,
    pub files: bool,
    pub conversation: bool,
    /// Files somebody else changed since, to put back all the same.
    pub overwrite: Vec<String>,
}

/// The session after it went back.
pub struct WentBack {
    /// The event the session file got.
    pub event: Event,
    pub now: Resume,
}

/// What files around a session have for its agents: skills, and instructions of subfolders.
/// Every call may take as long as the disk does.
pub trait Surroundings: Send + Sync {
    /// The instructions of a skill or a command, filled in. `None` when nothing has this name.
    /// Some are only for the person, others only for the model.
    fn skill(&self, name: &str, arguments: &str, by_person: bool) -> Option<Result<SkillText, String>>;

    /// What an agent has to be told because its work touched these files. Told once.
    fn touched(&self, agent_id: Option<&str>, paths: &[PathBuf]) -> Option<String>;

    /// What changed in the instruction files since this agent was told.
    fn changed(&self, agent_id: Option<&str>) -> Option<String>;

    /// The hooks that count from now on, when the settings changed since the last look. Asked
    /// before calls run, so it only looks at file dates when nothing changed.
    fn hooks(&self) -> Option<HooksNow> {
        None
    }

    /// What a conversation begins with, as the files are now: facts, instructions, notes, skills.
    /// `None` leaves it as it was at the start of the session.
    fn opening(&self) -> Option<String> {
        None
    }

    /// Whether the person should hear that their own set-up adds so much to every request. It
    /// remembers the answer: once is enough, until it has grown.
    fn tells_setup(&self, _tokens: u64) -> bool {
        false
    }

    /// The conversation of this agent was summarised: it no longer knows what it was told on
    /// the way.
    fn forgotten(&self, agent_id: Option<&str>);
}

/// What a change of the settings means for hooks.
#[derive(Debug, Clone, Default)]
pub struct HooksNow {
    pub list: Vec<Hook>,
    /// What the person should know, such as one that waits for their yes.
    pub notes: Vec<String>,
}

/// The tools of other people's servers. All agents of a session share the connections.
#[async_trait::async_trait]
pub trait Servers: Send + Sync {
    /// Waits for servers that are still starting, a moment at most. Called before the first
    /// request. Gives what the person should know, such as one that doesn't answer.
    async fn ready(&self) -> Vec<String>;

    /// The tools for one agent, whose model reads this many tokens at once.
    fn for_agent(&self, context_window: u64) -> Arc<dyn ToolSource>;

    /// Reads what a prompt named with `@server:address`. `None` when no server has that name.
    async fn read(&self, _mention: &str) -> Option<Result<Vec<ToolContent>, String>> {
        None
    }

    /// The session is over. When this returns, nothing of theirs runs any more.
    async fn end(&self);
}

/// Tools that come and go while a session runs.
pub trait ToolSource: Send + Sync {
    /// Takes in what changed. Called between turns only. The text tells the model about it.
    fn update(&self) -> Option<String>;

    /// Those to send with a request, new ones at the end.
    fn tools(&self) -> Vec<Arc<dyn Tool>>;

    /// Loads what fits words, or `select:name,name`, and gives it back.
    fn find(&self, query: &str) -> Vec<ToolSpec>;
}

/// A skill, ready for the model.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SkillText {
    /// Begins with `<skill name="…"` and ends with `</skill>`, so that it outlives a summary.
    pub text: String,
    /// It wants an agent of its own, of this kind.
    pub fork: Option<Option<String>>,
}

/// No skills and no files.
pub struct Nothing;

impl Surroundings for Nothing {
    fn skill(&self, _: &str, _: &str, _: bool) -> Option<Result<SkillText, String>> {
        None
    }
    fn touched(&self, _: Option<&str>, _: &[PathBuf]) -> Option<String> {
        None
    }
    fn changed(&self, _: Option<&str>) -> Option<String> {
        None
    }
    fn forgotten(&self, _: Option<&str>) {}
}

/// The files as they were before a command.
pub trait Watch: Send {
    /// How many of them the command changed. Called when it has ended, however it ended.
    fn finish(self: Box<Self>) -> usize;
}

/// Decides what a call may do. Called for every tool call, so it must answer at once.
pub trait Permissions: Send + Sync {
    fn check(&self, request: &PermissionCheck<'_>) -> Verdict;

    /// Whether a call is one a rule such as `Bash(git *)` speaks about. Used for the `if` of a
    /// hook. A rule nobody can read fits, so that a guard with a mistake in it still guards.
    fn rule_fits(&self, _rule: &str, _request: &PermissionCheck<'_>) -> bool {
        true
    }

    /// Keep a rule the person chose with "always allow".
    fn remember(&self, rule: &str, scope: RuleScope) -> Result<(), String>;
}

#[derive(Debug, Clone, Copy)]
pub struct PermissionCheck<'a> {
    pub tool: &'a str,
    pub input: &'a Value,
    pub access: &'a Access,
    pub mode: PermissionMode,
    pub cwd: &'a Path,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    Allow {
        /// The rule or mode that allowed it, for the record.
        by: String,
        confinement: Confinement,
    },
    Ask {
        reason: String,
        /// The rule "always allow" would add.
        suggested_rule: Option<String>,
        /// It can destroy something, so a yes should take more than one careless key.
        destructive: bool,
        /// Who may say yes, at the least.
        answered_by: AnsweredBy,
        /// What the call does, worked out by whoever asks, for a judge. Only in the mode `auto`.
        facts: serde_json::Value,
        /// What applies when the person says yes.
        confinement: Confinement,
    },
    Deny {
        /// Told to the model, so it can find another way.
        reason: String,
    },
}

impl Verdict {
    /// Whether a yes to this question is a yes to the other one too: the reason is the same, and
    /// so are who may answer, what is known about the call, and the places it opens. What is hidden
    /// may have changed, because that opens nothing.
    pub(crate) fn asks_the_same(&self, other: &Self) -> bool {
        let question = |verdict: &Self| match verdict {
            Self::Ask { reason, destructive, answered_by, facts, confinement, .. } => {
                let opens = match confinement {
                    Confinement::None => None,
                    Confinement::Sandbox { writable, readable, unix_sockets, network, .. } => {
                        Some((writable.clone(), readable.clone(), unix_sockets.clone(), *network))
                    }
                };
                Some((reason.clone(), *destructive, *answered_by, facts.clone(), opens))
            }
            _ => None,
        };
        matches!(self, Self::Ask { .. }) && question(self) == question(other)
    }
}

/// Answers permission questions in place of the person, in the mode `auto`.
#[async_trait::async_trait]
pub trait Judge: Send + Sync {
    /// The models that one answer may ask, each once. Money is set aside for all of them.
    fn models(&self) -> Vec<String>;

    /// Dropping the future hangs up.
    async fn judge(&self, call: &CallToJudge) -> Judgement;
}

/// A call that the rules leave open, with all a judge may know about it.
#[derive(Debug, Clone, PartialEq)]
pub struct CallToJudge {
    pub tool: String,
    pub input: Value,
    pub access: Access,
    pub cwd: PathBuf,
    /// Those of [`Verdict::Ask`].
    pub facts: Value,
    /// What would hold it after a yes.
    pub confinement: Confinement,
    /// What the person wrote in this session, oldest first. Never the words of an agent.
    pub person: Vec<String>,
    /// For an agent: what another agent gave it to do. It is nobody's yes.
    pub task: Option<String>,
    /// The calls that ran before it, by tool and input, oldest first.
    pub before: Vec<(String, Value)>,
    /// So many ran before those.
    pub skipped: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Judgement {
    pub ruling: Ruling,
    /// Each model that was asked, with what it used. `None` when nobody said what it cost.
    pub paid: Vec<(String, Usage, Option<Cost>)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ruling {
    Run,
    /// The agent is told why.
    Stop {
        reason: String,
    },
    /// The person is asked. Without one it doesn't run.
    Ask {
        why: String,
    },
}

/// Where recorded events go. The order of the calls is the order of the file.
pub trait SessionLog: Send + Sync {
    /// Gives the event its number and its time, and saves it.
    fn append(&self, agent_id: Option<&str>, body: EventBody) -> Event;

    /// Why some events are only in memory at the moment, after trying once more to save them.
    /// No paid call is made while there is a reason.
    fn unsaved(&self) -> Option<String>;
}

/// Numbers events and keeps nothing, for a run that leaves no session behind.
#[derive(Debug, Default)]
pub struct Unrecorded {
    seq: AtomicU64,
}

impl SessionLog for Unrecorded {
    fn append(&self, agent_id: Option<&str>, body: EventBody) -> Event {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed) + 1;
        let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64);
        Event { seq, at, agent_id: agent_id.map(str::to_owned), body }
    }

    fn unsaved(&self) -> Option<String> {
        None
    }
}
