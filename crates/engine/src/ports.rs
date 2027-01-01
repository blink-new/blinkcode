//! What the engine needs from the rest of the program.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use blinkcode_api::{CommandRunner, Confinement, FileJournal, ModelClient, Price, Tool};
use blinkcode_protocol::{
    Access, AnsweredBy, Cost, Effort, Event, EventBody, McpName, PermissionMode, RuleScope, ScriptSum,
    ToolContent,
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
    pub commands: Arc<dyn CommandRunner>,
    /// For commands the person runs themselves. `None` when they can't.
    pub person: Option<PersonShell>,
    pub files: Arc<dyn Files>,
    pub permissions: Arc<dyn Permissions>,
    pub surroundings: Arc<dyn Surroundings>,
    pub servers: Option<Arc<dyn Servers>>,
    /// Where money is counted beyond this session. Without one only the session has a limit.
    pub till: Option<Arc<dyn Till>>,
    pub log: Arc<dyn SessionLog>,
}

/// The money of all sessions of this computer, with the limits on it. Every call may take as long
/// as the disk does.
pub trait Till: Send + Sync {
    /// Sets aside the most a call can cost. It costs at least `least_usd`, and `None` is one whose price nobody
    /// knows. `takes` says how much of the money that is free it takes.
    fn set_aside(&self, least_usd: Option<f64>, takes: &dyn Fn(f64) -> f64) -> Room;
}

/// Whether a call may be made.
pub enum Room {
    Yes(Box<dyn FromTill>),
    /// Calls that still run stand in the way, with the reason in words for the person. It is asked again a little
    /// later.
    Wait(String),
    /// Why not, until when, and what helps, in words for the person.
    No(String),
}

/// Money of the [`Till`] for one call. Dropping it gives it back.
pub trait FromTill: Send + Sync {
    /// How much it is. `None` when no limit holds.
    fn usd(&self) -> Option<f64>;

    /// Counts the finished call. Returns lines the person should read now.
    fn settle(self: Box<Self>, cost_usd: Option<f64>) -> Vec<String>;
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
            commands,
            person: None,
            files,
            permissions,
            surroundings: Arc::new(Nothing),
            servers: None,
            till: None,
            log,
        }
    }
}

/// What is known about each model.
#[async_trait::async_trait]
pub trait ModelCatalog: Send + Sync {
    /// A model nobody knows gets careful defaults, never an error.
    fn info(&self, model: &str) -> ModelInfo;

    /// The most that a request of this size can cost: a long one may be dearer, and so may be what the provider puts
    /// into its cache.
    fn dearest(&self, model: &str, _input: u64) -> Option<Price> {
        self.info(model).price
    }

    /// A limit in dollars needs the price of this model, and it isn't known. Looks for it once more, for a short
    /// time. What it finds is in the next [`info`](Self::info).
    async fn look_for_price(&self, _model: &str) {}

    /// Who pays can take more for a call than the provider's price, at which this one costs `usd` at most. Every call
    /// asks before it waits for anything, and holds the answer until it is counted, so that several at the same time
    /// don't all count on the same money.
    fn claim(&self, _model: &str, _usd: f64) -> Claim {
        Claim::default()
    }

    /// Finds out who pays, for a short time and once in a session. `has_limit` means that somebody gave this session a
    /// limit in dollars, so that the next [`claim`](Self::claim) has to be right.
    async fn look_who_pays(&self, _model: &str, _has_limit: bool) {}

    /// How many credits of a plan a dollar of the provider's price takes, when they pay for this model next. `None` when
    /// dollars do, or nobody knows yet.
    fn credits_for_a_dollar(&self, _model: &str) -> Option<f64> {
        None
    }

    /// A call cost this. Said before its claim goes. `at_price` is what it costs at the provider's price, in dollars.
    fn learn_cost(&self, _model: &str, _cost: &Cost, _at_price: Option<f64>) {}

    /// The window of a model is smaller than was known. It holds until the program ends, for
    /// every agent.
    fn learn_window(&self, _model: &str, _window: u64) {}

    /// The full name of a model somebody named, or why it can't be used: it doesn't exist, or
    /// the company doesn't allow it. Asked for every way to a model, also during a session, so
    /// there is no default.
    fn find(&self, name: &str) -> Result<String, String>;

    /// Whether this model works with a tool. Some have two for one job, each made for other models.
    fn fits(&self, _model: &str, _tool: &str) -> bool {
        true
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

/// What one call counts on.
#[derive(Default)]
pub struct Claim {
    pub surcharge: Surcharge,
    /// Gives back what it held when it is dropped.
    pub held: Option<Box<dyn Send + Sync>>,
}

/// How much more than the provider's price a call may take.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Surcharge {
    /// So many times that price.
    pub times: f64,
}

impl Default for Surcharge {
    fn default() -> Self {
        Self { times: 1.0 }
    }
}

/// The person's files, and what agents and their commands do to them. Every call may take as
/// long as the disk does.
pub trait Files: Send + Sync {
    /// The journal for one agent: what one has read, another has not seen.
    fn for_agent(&self, agent_id: Option<&str>) -> Arc<dyn FileJournal>;

    /// Somebody who may decide it has said yes to a call that changes these files. For this one call of
    /// this agent they may lie outside the folders of the session. Called again without any when the
    /// call is over, however it ended.
    fn allow(&self, _agent_id: Option<&str>, _call_id: &str, _places: &[PathBuf]) {}

    /// Somebody begins to work here. What can be got ready for `watch` is, beside everything else.
    fn prepare(&self) {}

    /// Called before a command runs that may write, with what it does. `None` when it can't be watched.
    fn watch(
        &self,
        agent_id: Option<&str>,
        call_id: &str,
        command: &str,
        does: Does,
    ) -> Option<Box<dyn Watch>>;

    /// The person runs a command of their own that may change files, beside whatever the agent does.
    fn person_begins(&self) {}

    /// It has ended, or `goes_on` in the background.
    fn person_ends(&self, _goes_on: bool) {}

    /// What this session changed since just before an event.
    fn changed_since(&self, event: u64) -> FileCount;

    /// A number for what the files hold that this session has changed. The same again when they hold the same
    /// again. `None` when nobody can tell.
    fn state(&self) -> Option<u64> {
        None
    }

    /// The files this session has changed itself, also those that are as it found them again.
    fn touched(&self) -> Touched {
        Touched::default()
    }

    /// Those of these files that are other than the session found them, as Git writes it. After that how many files
    /// more there were than it has room for.
    fn diff_of(&self, _names: &HashSet<String>) -> (String, u64) {
        (String::new(), 0)
    }

    /// The names of all files this session has changed.
    fn changed_files(&self) -> Vec<String> {
        Vec::new()
    }

    /// The same as a diff, for a reader who has not seen the files. Very long ones are cut, with
    /// the names of what is left out.
    fn diff_since(&self, _event: u64) -> String {
        String::new()
    }

    /// What going back to just before an event would do. Without one it is the last prompt.
    fn plan_rewind(&self, _to_event: Option<u64>) -> Result<RewindPlan, String> {
        Err("There is no undo in this session.".into())
    }

    /// Tells `found` for each of these prompts, the newest first, what going back to before it would bring back.
    /// It ends when `found` says no.
    fn count_rewinds(&self, _prompts: &[u64], _found: &mut dyn FnMut(u64, FileCount) -> bool) {}

    /// What changed from one event on and before another one, as Git writes it: each file as it was and as it was
    /// then. After that how many files more there were than it has room for. `None` when nothing is known of that
    /// time.
    fn diff_between(&self, _from: u64, _until: Option<u64>) -> Option<(String, u64)> {
        None
    }

    /// Goes back, files first. When this returns, the session file knows it.
    fn rewind(&self, _wish: &RewindWish) -> Result<WentBack, String> {
        Err("There is no undo in this session.".into())
    }
}

/// The files a session has changed.
#[derive(Debug, Clone, Default)]
pub struct Touched {
    /// When the session began, in milliseconds since 1970.
    pub since: u64,
    /// As the person would write them, and when each was changed last.
    pub files: Vec<(String, u64)>,
}

/// What the person wants taken back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewindWish {
    pub to_event: u64,
    pub files: bool,
    pub conversation: bool,
    /// Files somebody else changed since, to put back all the same.
    pub overwrite: Vec<String>,
    /// A redo may take away what came after the step back.
    pub new_work: bool,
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

    /// For the model, when nothing has this name: what there is instead. It may have been words about the task.
    fn no_skill(&self, name: &str) -> String {
        format!("There is no skill named {name}.")
    }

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
    fn opening(&self, _window: u64) -> Option<String> {
        None
    }

    /// Takes a note about the person's own set-up, such as a hook that did not work, to show it
    /// when they ask. False when nobody keeps it, and then it is told at once.
    fn keeps_note(&self, _text: &str) -> bool {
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
    /// Those for the start of a session that got their yes only now. They run with the next prompt.
    pub late: Vec<Hook>,
}

/// Whether an agent may have the tool with this name for the model. For one of somebody else's server the name that people
/// write comes along.
pub type MayUse = Arc<dyn Fn(&str, Option<&McpName>) -> bool + Send + Sync>;

/// The tools of other people's servers. All agents of a session share the connections.
#[async_trait::async_trait]
pub trait Servers: Send + Sync {
    /// Waits for servers that are still starting, a moment at most. Called before the first
    /// request. Gives what the person should know, such as one that doesn't answer.
    async fn ready(&self) -> Vec<String>;

    /// The tools for one agent. Its model decides how many of them stand in the list whole. It hears only of
    /// those it `may_use`, and `None` is all of them.
    fn for_agent(&self, model: &ModelInfo, may_use: Option<MayUse>) -> Arc<dyn ToolSource>;

    /// The names of those that are still starting.
    fn starting(&self) -> Vec<String> {
        Vec::new()
    }

    /// Reads what a prompt named with `@server:address`. `None` when no server has that name.
    async fn read(&self, _mention: &str) -> Option<Result<Vec<ToolContent>, String>> {
        None
    }

    /// The session is over. When this returns, nothing of theirs runs any more.
    async fn end(&self);
}

/// Tools that come and go while a session runs.
#[async_trait::async_trait]
pub trait ToolSource: Send + Sync {
    /// Takes in what changed. Called between turns, and after [`arrive`](Self::arrive). The text
    /// tells the model about it, also which servers are still starting.
    fn update(&self) -> Option<String>;

    /// Waits for servers that are still starting, as long as one may take. True when there were
    /// any. Called when the model looks for a tool, or calls one that isn't there.
    async fn arrive(&self) -> bool {
        false
    }

    /// Whether one hasn't arrived yet.
    fn is_starting(&self) -> bool {
        false
    }

    /// Whether there is a server, or was one in this session. Before that a request has nothing about
    /// them, and the first one a person adds changes the list once.
    fn has_any(&self) -> bool {
        true
    }

    /// Those that stand in the list of every request. The same from the first
    /// [`update`](Self::update) with a server to the end, whatever comes or goes on them.
    fn tools(&self) -> Vec<Arc<dyn Tool>>;

    /// Any tool there is now, listed or not, by its exact name, or the one that people write.
    fn take(&self, name: &str) -> Option<Arc<dyn Tool>>;

    /// Those that fit words, or `select:name,name`.
    fn find(&self, query: &str) -> Vec<Arc<dyn Tool>>;

    /// The conversation begins anew, so what [`update`](Self::update) told is told again.
    fn forgotten(&self) {}
}

/// A skill, ready for the model, and what it changes while it is in use.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SkillText {
    /// Begins with `<skill name="…"` and ends with `</skill>`, so that it outlives a summary.
    pub text: String,
    /// Files it names with `@`.
    pub files: Vec<String>,
    /// It wants an agent of its own, of this kind.
    pub fork: Option<Option<String>>,
    /// The model for this turn. It counts when the person started the skill, or for its own agent.
    pub model: Option<String>,
    pub effort: Option<Effort>,
    /// Hooks that count from now on.
    pub hooks: Vec<Hook>,
    /// Rules until the turn is over: what needs no question, and what is refused.
    pub allow: Vec<String>,
    pub deny: Vec<String>,
    /// Who wrote it, and the rights a yes of the person named: see [`Lending`].
    pub from: Author,
    pub approved: Option<Vec<String>>,
    /// What it allows itself, in words, when the person hasn't seen it yet. Said once it counts.
    pub rights: Option<String>,
    /// What the person should know about it.
    pub says: Vec<String>,
}

impl SkillText {
    /// What it asks for from whoever knows the rules.
    pub(crate) fn lending<'a>(&'a self, skill: &'a str) -> Lending<'a> {
        let (allow, deny) = (&self.allow[..], &self.deny[..]);
        Lending { skill, from: self.from, allow, deny, approved: self.approved.as_deref() }
    }
}

/// Who wrote a skill, as far as its rights go.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Author {
    Company,
    /// The person, in a folder that is only theirs.
    Person,
    /// Whoever can change the files of a project, or of a folder that the person's own only links to.
    #[default]
    Project,
    Plugin,
}

/// Rules a skill asks for while it is in use.
#[derive(Debug, Clone, Copy)]
pub struct Lending<'a> {
    pub skill: &'a str,
    pub from: Author,
    /// All that it wants to do without a question.
    pub allow: &'a [String],
    /// What it takes away. That counts whoever wrote it.
    pub deny: &'a [String],
    /// Those of `allow` that a yes of the person named, word for word. `None` when nobody was asked.
    pub approved: Option<&'a [String]>,
}

/// Rules that hold until this is dropped, so that no turn can leave them behind, however it ends.
pub struct Loan {
    /// Rules that can't be read, in words for the person.
    pub problems: Vec<String>,
    #[expect(dead_code, reason = "it is only dropped")]
    ends: Box<dyn Send + Sync>,
}

impl Loan {
    pub fn new(ends_when_dropped: impl Send + Sync + 'static, problems: Vec<String>) -> Self {
        Self { problems, ends: Box::new(ends_when_dropped) }
    }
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
    /// How many of them the command changed, or `None` when nobody can say in time. Called when it has ended,
    /// however it ended.
    fn finish(self: Box<Self>) -> Option<usize>;

    /// The same for a command that goes on in the background: what it has changed until now. The watch stays,
    /// and is finished when the command ends.
    fn goes_on(&mut self, _began_there: bool) -> Option<usize> {
        None
    }
}

/// What is known about a command before it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Does {
    /// It changes no file, for certain. Nothing has to be saved for undo.
    OnlyReads,
    /// It can destroy a lot, such as `rm -rf`. It is worth waiting until the project is saved once.
    Destroys,
    Anything,
}

/// Decides what a call may do. Called for every tool call, so it must answer at once.
pub trait Permissions: Send + Sync {
    fn check(&self, request: &PermissionCheck<'_>) -> Verdict;

    /// Whether a call is one a rule such as `Bash(git *)` speaks about. Used for the `if` of a
    /// hook. A rule nobody can read fits, so that a guard with a mistake in it still guards.
    fn rule_fits(&self, _rule: &str, _request: &PermissionCheck<'_>) -> bool {
        true
    }

    /// What a command does to files, for undo.
    fn does(&self, _command: &str, _cwd: &Path) -> Does {
        Does::Anything
    }

    /// Whether the company and the settings allow a mode at all. The error names who doesn't.
    /// Asked for every way into a mode, also during a session, so there is no default.
    fn may_use(&self, mode: PermissionMode) -> Result<(), String>;

    /// Why a call that would wait for somebody's yes is refused instead, where the person has set it so. Hooks are asked
    /// before. It isn't about a plan, or a question of the agent itself.
    fn refuses_questions(&self) -> Option<String> {
        None
    }

    /// Somebody has switched a running session to this mode. Not called for the mode it starts in.
    fn has_switched(&self, mode: PermissionMode) {
        let _ = mode;
    }

    /// Rules of a skill for one agent, from its next call until the loan is dropped. They never
    /// beat a rule that says no, and what a project or a plugin allows itself counts only as far as a
    /// yes named it. `None` when they can't be given.
    fn lend(&self, _agent_id: Option<&str>, _wish: &Lending<'_>) -> Option<Loan> {
        None
    }

    /// The files with code that a command runs, for a yes that has to end when one of them changes.
    /// Shell scripts are followed to those they start. `Err` says why nobody can tell which files
    /// these are, and then no earlier yes covers the command.
    fn scripts(&self, _request: &PermissionCheck<'_>) -> Result<Vec<ScriptSum>, String> {
        Err("this version can't tell which scripts it runs".into())
    }

    /// A hook of the person has set these for all commands from now on.
    fn exported(&self, _variables: &[(String, String)]) {}

    /// A call that was allowed begins now. What comes back is called when it has ended.
    fn begins(&self, request: &PermissionCheck<'_>) -> Option<Box<dyn FnOnce() + Send>>;

    /// What the model has to know about commands in this mode before it runs the first one.
    fn advice(&self, mode: PermissionMode) -> Option<String>;

    /// A command in the sandbox failed and printed this. The rule at which it failed, in a sentence for the model, when
    /// one of its lines names a file that a rule keeps closed.
    fn kept_by_a_rule(&self, said: &str) -> Option<String> {
        let _ = said;
        None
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
    /// The secrets of the person that this command gets, by the names of their variables.
    pub secrets: &'a [String],
    /// Whose call it is. `None` is the main agent.
    pub agent_id: Option<&'a str>,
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
        /// It would run outside the sandbox that is there, so a yes takes as much.
        leaves_sandbox: bool,
        /// Who may say yes, at the least.
        answered_by: AnsweredBy,
        /// Only the mode asks: no rule does, and nothing about the call itself.
        by_mode: bool,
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
    /// so are who may answer and what is known about the call, and the other opens nothing more.
    pub(crate) fn asks_the_same(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Ask {
                    reason,
                    destructive,
                    leaves_sandbox,
                    answered_by,
                    facts,
                    confinement,
                    suggested_rule: _,
                    by_mode: _,
                },
                Self::Ask {
                    reason: other_reason,
                    destructive: other_destructive,
                    leaves_sandbox: other_leaves,
                    answered_by: other_answered_by,
                    facts: other_facts,
                    confinement: other_confinement,
                    suggested_rule: _,
                    by_mode: _,
                },
            ) => {
                (reason, destructive, leaves_sandbox, answered_by, facts)
                    == (other_reason, other_destructive, other_leaves, other_answered_by, other_facts)
                    && opens_no_more(confinement, other_confinement)
            }
            _ => false,
        }
    }
}

/// Whether a command gets nothing now that it didn't have when somebody said yes to it. What was closed
/// then has to be closed still. Every field has its name here, so that a new one can't be forgotten.
pub(crate) fn opens_no_more(shown: &Confinement, now: &Confinement) -> bool {
    match (shown, now) {
        (Confinement::None, _) => true,
        (Confinement::Sandbox { .. }, Confinement::None) => false,
        (
            Confinement::Sandbox {
                writable,
                readable,
                unix_sockets,
                network,
                only_hosts,
                alone,
                local_ports,
                unreadable,
                read_only,
                without_variables,
            },
            Confinement::Sandbox {
                writable: now_writable,
                readable: now_readable,
                unix_sockets: now_sockets,
                network: now_network,
                only_hosts: now_hosts,
                alone: now_alone,
                local_ports: now_ports,
                unreadable: now_unreadable,
                read_only: now_read_only,
                without_variables: now_without,
            },
        ) => {
            let all_in = |some: &[PathBuf], all: &[PathBuf]| some.iter().all(|place| all.contains(place));
            // Without a list the rules of the session say which hosts there are, and a list only takes away.
            let hosts_are_in = match (only_hosts, now_hosts) {
                (None, _) => true,
                (Some(_), None) => false,
                (Some(before), Some(now)) => now.iter().all(|host| before.contains(host)),
            };
            let still_kept = |place| now_read_only.contains(place) || now_unreadable.contains(place);
            all_in(now_writable, writable)
                && all_in(now_readable, readable)
                && all_in(now_sockets, unix_sockets)
                && (*network || !now_network)
                && hosts_are_in
                && (*now_alone || !alone)
                && now_ports.iter().all(|port| local_ports.contains(port))
                && without_variables.iter().all(|name| now_without.contains(name))
                && all_in(unreadable, now_unreadable)
                && read_only.iter().all(still_kept)
        }
    }
}

/// Where recorded events go. The order of the calls is the order of the file.
pub trait SessionLog: Send + Sync {
    /// Gives the event its number and its time, and saves it.
    fn append(&self, agent_id: Option<&str>, body: EventBody) -> Event;

    /// What an agent of this session had read and said, also in an earlier program. `None` when
    /// nothing was kept.
    fn conversation_of(&self, _agent_id: &str) -> Option<Vec<blinkcode_protocol::Message>> {
        None
    }

    /// Keeps a text that is too long for the conversation, in a file the model can read. `None`
    /// when it can't be kept.
    fn keep(&self, _text: &str) -> Option<PathBuf> {
        None
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    /// F-0691. Between the question and the start the settings can change. Each way to get more is another
    /// question, and less is none.
    #[test]
    fn a_yes_covers_nothing_that_opens_more() {
        let walls = |change: &dyn Fn(&mut [Vec<PathBuf>; 5], &mut bool)| {
            let mut places = ["/w", "/r", "/s", "/hidden", "/kept"].map(|place| vec![PathBuf::from(place)]);
            let mut network = false;
            change(&mut places, &mut network);
            let [writable, readable, unix_sockets, unreadable, read_only] = places;
            let only_hosts = None;
            Confinement::Sandbox {
                writable,
                readable,
                unix_sockets,
                without_variables: vec!["KEPT".into()],
                unreadable,
                read_only,
                network,
                only_hosts,
                alone: false,
                local_ports: vec![5432],
            }
        };
        let shown = walls(&|_, _| {});
        assert!(opens_no_more(&shown, &shown));
        let is_covered = |change: &dyn Fn(&mut [Vec<PathBuf>; 5], &mut bool)| {
            let now = walls(change);
            assert!(opens_no_more(&shown, &now) || opens_no_more(&now, &shown), "one of them is less");
            opens_no_more(&shown, &now)
        };
        for opens in 0..3 {
            assert!(!is_covered(&|places, _| places[opens].push("/more".into())));
            assert!(is_covered(&|places, _| places[opens].clear()));
        }
        for closes in 3..5 {
            assert!(is_covered(&|places, _| places[closes].push("/more".into())));
            assert!(!is_covered(&|places, _| places[closes].clear()));
        }
        assert!(!is_covered(&|_, network| *network = true));
        assert!(is_covered(&|places, _| places[3].append(&mut places[4].clone())), "hidden is kept as well");
        assert!(opens_no_more(&Confinement::None, &shown) && !opens_no_more(&shown, &Confinement::None));

        let mut more = shown.clone();
        let Confinement::Sandbox { without_variables, .. } = &mut more else { unreachable!() };
        without_variables.push("MORE".into());
        assert!(opens_no_more(&shown, &more) && !opens_no_more(&more, &shown), "a variable comes back");

        let hosts = |hosts: Option<&[&str]>| {
            let mut walls = walls(&|_, network| *network = true);
            let Confinement::Sandbox { only_hosts, .. } = &mut walls else { unreachable!() };
            *only_hosts = hosts.map(|hosts| hosts.iter().map(|host| (*host).to_owned()).collect());
            walls
        };
        let (all, two, one, none) =
            (hosts(None), hosts(Some(&["a.com", "*.b.com"])), hosts(Some(&["a.com"])), hosts(Some(&[])));
        for (shown, now) in [(&all, &two), (&two, &one), (&one, &none), (&two, &two), (&all, &all)] {
            assert!(opens_no_more(shown, now), "{shown:?} {now:?}");
        }
        for (shown, now) in [(&two, &all), (&none, &all), (&one, &two), (&none, &one)] {
            assert!(!opens_no_more(shown, now), "{shown:?} {now:?}");
        }
        let own = |own: bool, ports: &[u16]| {
            let mut walls = walls(&|_, _| {});
            let Confinement::Sandbox { alone, local_ports, .. } = &mut walls else { unreachable!() };
            (*alone, *local_ports) = (own, ports.to_vec());
            walls
        };
        let (shared, apart) = (own(false, &[5432]), own(true, &[5432]));
        assert!(opens_no_more(&shared, &apart) && !opens_no_more(&apart, &shared));
        assert!(
            opens_no_more(&shared, &own(false, &[])) && !opens_no_more(&shared, &own(false, &[5432, 6379]))
        );

        let other = hosts(Some(&["*.a.com"]));
        assert!(!opens_no_more(&one, &other) && !opens_no_more(&other, &one), "a domain isn't its host");
    }
}
