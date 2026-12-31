//! Files the person wants to hear about, whoever changes them: a tool, a command, or an editor.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering},
    time::{Duration, SystemTime},
};

use serde_json::json;

use super::{HookSet, matches};
use crate::{host::AgentHost, lock};

const EVENT: &str = "FileChanged";
/// How often they are looked at. There are a few at most, and a look costs a few microseconds.
const PAUSE: Duration = Duration::from_millis(500);
/// A list from a script can be any length.
const MOST: usize = 500;

type State = Option<(SystemTime, u64)>;

impl HookSet {
    /// The files the matchers name, in this folder, and those a hook asked for.
    fn watched(&self, folder: &Path) -> Vec<PathBuf> {
        let hooks = Arc::clone(&lock(&self.hooks));
        let matchers =
            hooks.iter().filter(|hook| hook.event == EVENT).filter_map(|hook| hook.matcher.as_deref());
        let names = matchers.flat_map(|matcher| matcher.split('|')).map(str::trim);
        let named = names.filter(|name| !name.is_empty() && *name != "*").map(|name| folder.join(name));
        let mut all: Vec<PathBuf> = named.chain(lock(&self.watched).iter().cloned()).collect();
        all.sort_unstable();
        all.dedup();
        all.truncate(MOST);
        all
    }
}

async fn state(path: &Path) -> State {
    let about = tokio::fs::metadata(path).await.ok()?;
    Some((about.modified().unwrap_or(SystemTime::UNIX_EPOCH), about.len()))
}

impl AgentHost {
    /// Begins to look at these files, if there are any and nobody does yet.
    pub(crate) fn watch_files(self: &Arc<Self>) {
        let set = &self.shared.hooks;
        if !set.has(EVENT) || set.watched(&self.shared.cwd).is_empty() {
            return;
        }
        if set.is_watching.swap(true, Ordering::Relaxed) {
            return;
        }
        let host = Arc::clone(self);
        tokio::spawn(async move {
            host.look_at_files().await;
            host.shared.hooks.is_watching.store(false, Ordering::Relaxed);
        });
    }

    /// Ends when nothing is left to look at, or with the session.
    async fn look_at_files(self: &Arc<Self>) {
        let set = Arc::clone(&self.shared.hooks);
        let mut known: Vec<(PathBuf, State)> = Vec::new();
        for path in set.watched(&self.shared.cwd) {
            let now = state(&path).await;
            known.push((path, now));
        }
        while !set.aside.is_closed() {
            tokio::time::sleep(PAUSE).await;
            let paths = set.watched(&self.shared.cwd);
            if paths.is_empty() {
                return;
            }
            let mut next = Vec::with_capacity(paths.len());
            for path in paths {
                let now = state(&path).await;
                let before = known.iter().find(|(known, _)| *known == path);
                let event = match (before.map(|(_, before)| before), &now) {
                    // New on the list, so there is nothing to compare it with.
                    (None, _) => None,
                    (Some(None), Some(_)) => Some("add"),
                    (Some(Some(_)), None) => Some("unlink"),
                    (Some(before), now) => (before != now).then_some("change"),
                };
                if let Some(event) = event {
                    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    self.hooks_aside(EVENT, name, json!({"file_path": path, "event": event}));
                }
                next.push((path, now));
            }
            known = next;
        }
    }

    /// A hook named the files it wants to hear about from now on.
    pub(super) fn watch_these(self: &Arc<Self>, paths: Vec<PathBuf>) {
        *lock(&self.shared.hooks.watched) = paths.into_iter().filter(|path| path.is_absolute()).collect();
        self.watch_files();
    }
}

/// Whether a hook for changed files is for this one. Here `|` alone parts names, because a file can
/// have a space or a comma in its name.
pub(super) fn names_file(matcher: Option<&str>, name: &str) -> bool {
    match matcher {
        Some(names) if names.split('|').any(|one| one.trim() == name) => true,
        matcher => matches(matcher, name),
    }
}
