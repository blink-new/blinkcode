//! What a run needs from the program around it. The engine implements it with real agents; a
//! test with a few lines.

use std::{
    path::{Component, Path, PathBuf},
    pin::Pin,
    sync::Arc,
};

use blinkcode_api::Tool;
use blinkcode_protocol::{Effort, Event, SwarmStep, TurnOutcome};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use crate::{Claim, Delivered};

#[async_trait::async_trait]
pub trait Crew: Send + Sync + 'static {
    /// Makes an agent and gives its id at once. Its work begins when the future is awaited, and
    /// ends when it is dropped.
    fn hire(&self, order: Hire) -> Result<(String, Working), String>;

    /// Gives an agent that rests more to do. It remembers its work. An error when it is gone.
    fn go_on(&self, agent: &str, words: &str, stop: &CancellationToken) -> Result<Working, String>;

    /// Puts words before the agent's next step. A note wakes nobody.
    fn tell(&self, agent: &str, words: Words);

    /// Runs a command in a copy, held to that copy, and waits for its end. The person said yes to
    /// it with the plan; a rule that says no still counts. An error when it could not run at all.
    async fn run(&self, command: &str, place: &Place, stop: &CancellationToken) -> Result<Ran, String>;

    /// Why a rule forbids this command, if one does.
    fn forbids(&self, command: &str) -> Option<String>;

    /// Saves a step and shows it. When this returns, a crash can't undo it.
    fn record(&self, step: SwarmStep) -> Event;

    /// Says something to the person that is not a step.
    fn say(&self, text: String);

    /// Says why an order of the person can't be followed. Whoever gave it, such as a script, has to
    /// tell this from everything else that is said meanwhile.
    fn refuse(&self, why: String);

    /// The full name of a model, or why it can't be used.
    fn model(&self, name: &str) -> Result<String, String>;

    fn price(&self, model: &str) -> Option<Price>;

    /// A new purse for a swarm that has cost `spent` so far.
    fn open_purse(&self, limit_usd: f64, spent_usd: f64);

    fn raise_limit(&self, limit_usd: f64);

    /// What the swarm has cost, over all of its agents.
    fn spent(&self) -> f64;

    /// How often a provider has refused a call of the swarm because there were too many.
    fn refusals(&self) -> u64;

    /// Whether a call didn't fit into the purse. When an agent ends for want of money and this is
    /// false, another limit stopped it, such as the session's or the one for a day.
    fn is_at_limit(&self) -> bool;

    /// What the person's rules say about these files in their folder. A worker's command can change
    /// more than its own tools may, so nothing goes there that this hasn't let through.
    async fn may_deliver(&self, files: &[Delivered]) -> Result<(), Kept>;

    /// Writes files into the person's folder as one step that undo takes back: all, or none.
    async fn deliver(&self, files: Vec<Delivered>) -> Result<(), String>;
}

/// Why the result stays where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub reason: String,
    /// Those that stand in the way.
    pub files: Vec<String>,
}

/// The work of an agent, until it rests.
pub type Working = Pin<Box<dyn Future<Output = Done> + Send>>;

/// What came of an agent's work.
#[derive(Debug, Clone, PartialEq)]
pub struct Done {
    pub outcome: TurnOutcome,
    /// Its last words.
    pub words: String,
    /// Why it failed.
    pub error: Option<String>,
    /// Only the person can help: no credit is left, or the sign-in doesn't count any more. Nobody else
    /// would do better.
    pub needs_person: bool,
    /// The person stopped this agent.
    pub by_person: bool,
}

pub enum Words {
    /// From another worker. Read before the next step, and no reason to start one.
    Note(String),
    /// From the person.
    Person(String),
}

/// Dollars for a million tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Price {
    pub input: f64,
    pub cached_input: f64,
    pub output: f64,
}

/// How a command ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    /// Absent when it was stopped, or took too long.
    pub exit_code: Option<i32>,
    pub output: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Reads the project and proposes the plan.
    Lead,
    /// Does one task in a copy of its own.
    Worker,
    /// Does one task that changes nothing.
    Reader,
    /// Reads the finished change.
    Reviewer,
}

/// An agent to start.
pub struct Hire {
    pub role: Role,
    /// What the person sees: the name of the task.
    pub title: String,
    pub words: String,
    /// Files put behind the words, as they are now. They count as read.
    pub shows: Vec<PathBuf>,
    pub model: String,
    /// How hard it thinks at most. `None` is what the person chose.
    pub effort: Option<Effort>,
    /// Model calls until it has to be done.
    pub steps: u32,
    /// What it hears before the last of them.
    pub last_word: Option<String>,
    /// `None` is the person's own folder, which only the lead reads.
    pub place: Option<Place>,
    /// Tools of the swarm itself.
    pub tools: Vec<Arc<dyn Tool>>,
    /// Tools the plan names beyond those of the role.
    pub more: Vec<String>,
    /// Told when its first answer begins.
    pub heard: Option<Arc<Notify>>,
    pub stop: CancellationToken,
}

/// Where an agent works, and what it may change there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// The root of the copy.
    pub root: PathBuf,
    /// The same folder in it as the person works in.
    pub cwd: PathBuf,
    pub claims: Vec<Claim>,
}

impl Place {
    /// Where a path leads in the copy, seen from its root, also when nothing is there yet. `None`
    /// when it leads out of it, or nobody can tell.
    pub fn inside(&self, path: &Path) -> Option<PathBuf> {
        let real = settle(&self.cwd.join(path))?;
        real.strip_prefix(settle(&self.root)?).ok().map(Path::to_owned)
    }

    /// Why an agent may not write here. `None` when the file belongs to its task.
    pub fn refuses(&self, path: &Path) -> Option<String> {
        self.own(path).err()
    }

    /// Where a file of the task really is, seen from the root of the copy, or why an agent may not
    /// write there. Links are followed first, so none leads out of the copy.
    pub fn own(&self, path: &Path) -> Result<PathBuf, String> {
        let path = if path.is_absolute() { path.to_owned() } else { self.cwd.join(path) };
        let (Some(real), Some(root)) = (settle(&path), settle(&self.root)) else {
            return Err(format!("{} can't be told apart from other places.", path.display()));
        };
        let Ok(inside) = real.strip_prefix(&root) else {
            return Err(format!(
                "{} is outside your copy of the project, {}. Work only there.",
                path.display(),
                self.root.display()
            ));
        };
        let name = inside.to_string_lossy().replace('\\', "/");
        if self.claims.iter().any(|claim| claim.covers(&name)) {
            return Ok(inside.to_owned());
        }
        let own: Vec<&str> = self.claims.iter().map(Claim::as_str).collect();
        Err(if own.is_empty() {
            "This task only reads. It changes no file.".into()
        } else {
            format!(
                "{name} doesn't belong to your task, and another worker may be changing it now. Yours are: {}. If \
                 your task can't be done without it, say so in your last message.",
                own.join(", ")
            )
        })
    }
}

/// The real place of a path whose end may not exist yet.
fn settle(path: &Path) -> Option<PathBuf> {
    // `..` behind a link would mean something else than it says.
    if path.components().any(|part| part == Component::ParentDir) {
        return None;
    }
    let mut missing = Vec::new();
    let mut known = path;
    loop {
        match std::fs::canonicalize(known) {
            Ok(real) => return Some(missing.iter().rev().fold(real, |path, name| path.join(name))),
            // A link to nowhere: what is written there appears wherever it points.
            Err(_) if std::fs::symlink_metadata(known).is_ok() => return None,
            Err(_) => {
                missing.push(known.file_name()?);
                known = known.parent()?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(root: &Path, claims: &[&str]) -> Place {
        Place {
            root: root.to_owned(),
            cwd: root.join("app"),
            claims: claims.iter().map(|claim| Claim::parse(claim).unwrap()).collect(),
        }
    }

    #[test]
    fn a_worker_writes_only_what_is_its_own() {
        let all = tempfile::tempdir().unwrap();
        let root = all.path().join("copy");
        std::fs::create_dir_all(root.join("app/orders")).unwrap();
        let own = place(&root, &["app/orders/**", "docs/orders.md"]);
        assert_eq!(own.refuses(Path::new("orders/new/deep.rs")), None);
        assert_eq!(own.refuses(&root.join("docs/orders.md")), None);
        let other = own.refuses(Path::new("users.rs")).unwrap();
        assert!(other.contains("app/users.rs doesn't belong") && other.contains("docs/orders.md"), "{other}");
        assert!(own.refuses(&all.path().join("project/a.rs")).unwrap().contains("outside your copy"));
        assert!(own.refuses(Path::new("orders/../users.rs")).is_some());
        assert!(place(&root, &[]).refuses(Path::new("orders/a.rs")).unwrap().contains("only reads"));
        assert_eq!(own.inside(Path::new("orders/none/yet")), Some("app/orders/none/yet".into()));
        assert_eq!(own.inside(&root), Some(PathBuf::new()));
        assert_eq!(own.inside(all.path()), None);
    }

    /// AGENT-162
    #[cfg(unix)]
    #[test]
    fn no_link_leads_out_of_a_copy() {
        use std::os::unix::fs::symlink;
        let all = tempfile::tempdir().unwrap();
        let root = all.path().join("copy");
        std::fs::create_dir_all(root.join("app/orders")).unwrap();
        std::fs::create_dir_all(root.join("app/users")).unwrap();
        std::fs::create_dir_all(all.path().join("project")).unwrap();
        symlink(all.path().join("project"), root.join("app/orders/out")).unwrap();
        symlink("../users", root.join("app/orders/side")).unwrap();
        symlink(all.path().join("project/not-yet"), root.join("app/orders/nowhere")).unwrap();
        let own = place(&root, &["app/orders/**"]);
        for name in ["orders/out/a.rs", "orders/side/a.rs", "orders/nowhere"] {
            assert!(own.refuses(Path::new(name)).is_some(), "{name}");
        }
    }
}
