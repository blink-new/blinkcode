//! What changed in the folder, from Git: for `/diff`, and counted for the head of the window.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::Weak,
    time::Duration,
};

use blinkcode_config::git::DIFF;
use blinkcode_engine::Session;
use blinkcode_protocol::{Access, EventBody};
use blinkcode_tui::{Before, Inbox, Since};
use tokio::{
    sync::watch,
    time::{Instant, sleep},
};

use super::trust::Waiting;
use crate::session::{asks_about_a_home, needs_trust, run_git};

/// A person waits for it, and a large repository may take a moment.
const PATIENCE: Duration = Duration::from_secs(20);
/// Of files that Git doesn't know, the first ones, and only those a person would read.
const MOST_NEW: usize = 200;
const LARGEST_NEW: u64 = 256 * 1024;
/// The tree without any file, which every repository knows.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

const NO_COMMITS: &str = "This repository has no commits yet";

/// Calls and edits that end close together are one.
const SETTLED: Duration = Duration::from_millis(50);
/// Where Git takes long, it rests this many times as long before it is asked again.
const REST: u32 = 4;

/// Tells which events may have changed files: the end of every call that isn't only reading.
#[derive(Debug, Default)]
pub struct Changing(HashSet<String>);

impl Changing {
    pub fn event(&mut self, body: &EventBody) -> bool {
        match body {
            EventBody::ToolStarted { call, access, .. } => {
                if !matches!(access, Access::Read { .. } | Access::Network { .. }) {
                    self.0.insert(call.id.clone());
                }
                false
            }
            EventBody::ToolFinished { call_id, .. } => self.0.remove(call_id),
            EventBody::OwnFinished { .. } | EventBody::Rewound { .. } | EventBody::TurnFinished { .. } => {
                true
            }
            _ => false,
        }
    }

    /// How many such calls haven't ended yet.
    pub fn running(&self) -> usize {
        self.0.len()
    }
}

/// Counts whenever `changed` rings, until the session is over: what `/diff` shows, without what lay there already
/// when the session began. Git is asked for that at the start, and it may take its time: the session knows what it
/// has changed itself meanwhile. One that `goes_on` counts at once. `changed` holds how many calls are running.
pub async fn keep(
    folder: String,
    root: PathBuf,
    session: Weak<Session>,
    goes_on: bool,
    mut changed: watch::Receiver<usize>,
    inbox: Inbox,
    waiting: Waiting,
) {
    let folder = Path::new(&folder);
    // Nobody has asked for anything yet, and Git would go through all documents of the person.
    let mut is_start = !asks_about_a_home(folder);
    let mut before = (!is_start).then(Before::default);
    while is_start || changed.changed().await.is_ok() {
        if !is_start {
            sleep(SETTLED).await;
            changed.borrow_and_update();
        }
        let began = Instant::now();
        let found = find(folder, &Since::Commit, waiting.is_trusted()).await.ok().flatten();
        if let (None, Some(unified)) = (&before, &found) {
            // The beginning of a call may still be on its way here.
            sleep(SETTLED).await;
            if *changed.borrow() > 0 {
                // What it has changed so far is known only at its end, and that rings.
                is_start = false;
                continue;
            }
            let Some(session) = session.upgrade() else { return };
            let ours: Vec<_> = session.changed_files().await.iter().map(|name| root.join(name)).collect();
            before = Some(without(folder, unified, &ours).await);
        }
        if std::mem::take(&mut is_start) && (!goes_on || changed.has_changed().unwrap_or(false)) {
            // There is nothing to tell yet, or Git was asked before the work that is done by now.
            continue;
        }
        // Without an answer of Git the count of the turn stands.
        let counted = found.zip(before.as_mut()).map(|(unified, before)| before.count(&unified));
        inbox.in_folder(counted);
        sleep(began.elapsed() * REST).await;
    }
}

/// All that is different from the last commit, without the files that the session changed itself.
async fn without(folder: &Path, unified: &str, ours: &[PathBuf]) -> Before {
    let mut before = Before::of(unified);
    if !ours.is_empty()
        && let Some(top) = git(folder, &["rev-parse", "--show-toplevel"]).await
        && let Ok(top) = fs::canonicalize(top.trim_end_matches(['\n', '\r']))
    {
        let real = |path: &PathBuf| {
            // One that was deleted has no real path any more, but its folder may have one.
            let folder = fs::canonicalize(path.parent()?).ok()?;
            Some(folder.join(path.file_name()?).strip_prefix(&top).ok()?.to_owned())
        };
        let ours: HashSet<PathBuf> = ours.iter().filter_map(real).collect();
        before.forget(|path| ours.contains(Path::new(path)));
    }
    before
}

/// A unified diff as Git writes it, or `None` in a folder without Git. In a folder the person trusts, Git may do
/// what its settings say.
pub fn of(folder: &Path, since: &Since, is_trusted: bool) -> Result<Option<String>, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    runtime.block_on(find(folder, since, is_trusted))
}

async fn find(folder: &Path, since: &Since, is_trusted: bool) -> Result<Option<String>, String> {
    let Some(top) = git(folder, &["rev-parse", "--show-toplevel"]).await else { return Ok(None) };
    if !is_trusted && needs_trust(folder, PATIENCE).await {
        return Err(
            "This repository's own settings run programs on every file, or lead to the files of another \
             folder. Its changes are shown when you trust it: start blinkcode with --trust"
                .into(),
        );
    }
    let has_commits = git(folder, &["rev-parse", "--verify", "-q", "HEAD"]).await.is_some();
    let from = match since {
        Since::Branch if !has_commits => return Err(NO_COMMITS.into()),
        Since::Branch => branch_began(folder).await?,
        // Before the first commit everything is new.
        _ if !has_commits => EMPTY_TREE.to_owned(),
        _ => "HEAD".to_owned(),
    };
    let diff = [&["-c", "core.quotepath=false", "diff"], &DIFF[..], &[&from, "--"]].concat();
    let Some(mut text) = git(folder, &diff).await else {
        return Err("Git gave no answer".into());
    };
    let top = Path::new(top.trim_end_matches(['\n', '\r']));
    let list = ["ls-files", "--others", "--exclude-standard", "-z", "--full-name", ":/"];
    let new = git(folder, &list).await.unwrap_or_default();
    for name in new.split('\0').filter(|name| !name.is_empty()).take(MOST_NEW) {
        text.push_str(&new_file(top, name));
    }
    if text.is_empty() && !has_commits {
        return Err(format!("{NO_COMMITS}, and no files"));
    }
    Ok(Some(text))
}

async fn git(folder: &Path, arguments: &[&str]) -> Option<String> {
    run_git(folder, arguments, PATIENCE).await
}

/// The last commit that the main branch has too.
async fn branch_began(folder: &Path) -> Result<String, String> {
    for main in ["origin/HEAD", "origin/main", "origin/master", "main", "master"] {
        if let Some(commit) = git(folder, &["merge-base", "HEAD", main]).await {
            return Ok(commit.trim().to_owned());
        }
    }
    Err("No main branch to compare against".into())
}

fn new_file(top: &Path, name: &str) -> String {
    let head = format!("diff --git a/{name} b/{name}\nnew file mode 100644\n");
    let path = top.join(name);
    // Links and pipes are named and not opened.
    let is_small = |file: &fs::Metadata| file.is_file() && file.len() <= LARGEST_NEW;
    let text = fs::symlink_metadata(&path)
        .ok()
        .filter(is_small)
        .and_then(|_| fs::read_to_string(&path).ok())
        .filter(|text| !text.contains('\0'));
    let Some(text) = text else { return format!("{head}Binary files /dev/null and b/{name} differ\n") };
    let count = text.lines().count();
    let mut out = format!("{head}--- /dev/null\n+++ b/{name}\n");
    if count > 0 {
        out.push_str(&format!("@@ -0,0 +1,{count} @@\n"));
        text.lines().for_each(|line| out.push_str(&format!("+{line}\n")));
    }
    out
}
