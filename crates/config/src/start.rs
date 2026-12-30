//! A yes to a command is a yes to the files it runs, with the content they had. This holds
//! back a command whose files are new or changed, at load and again right before it starts.
//!
//! It asks the same of everybody: a hook in the person's own settings that says `npm run lint`
//! runs whatever a cloned project puts there, and a file the agent changed itself is a changed
//! file.

use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::{
    Config, HeldBack, Hook, McpServer, Origin,
    check::clean,
    files::{self, Unread},
    jsonc::{Kind, Node},
    project::Project,
    pull_request::View,
    runs::{self, Line, Runs, line_of_variable, lines_of_hook, lines_of_server},
    text::show_hidden,
    trust::{Folder, Trust, fingerprint},
};

/// Nothing a person can judge is larger.
const LARGEST: u64 = 256 << 20;
/// Texts up to this size are kept, to show the difference later.
const SHOWN: usize = 512 * 1024;
/// How many contents of one file stay approved, so that going back to a branch asks nothing.
const KEPT: usize = 20;

/// Files of an installed plugin and their hashes, as they were checked.
pub(crate) type Hashes = Arc<BTreeMap<String, String>>;

/// A file of the project that a held back command runs, new or changed since the last yes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunFile {
    pub path: PathBuf,
    /// The text the person said yes to before. `None` for a file that is new here.
    pub before: Option<String>,
    /// The text it has now, with hidden characters written out. `None` when it isn't text.
    pub now: Option<String>,
    pub(crate) key: String,
    pub(crate) sha256: String,
    pub(crate) raw: Option<String>,
}

/// Something that is about to be started.
#[derive(Debug, Clone, Copy)]
pub enum Start<'a> {
    Hook(&'a Hook),
    Server(&'a McpServer),
    /// The status line, a helper that prints a key, or another line from the settings.
    Line {
        name: &'a str,
        line: &'a str,
    },
}

/// The files of a command were the approved ones a moment ago.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cleared {
    files: Vec<(PathBuf, String)>,
}

impl Cleared {
    /// Ask right after the start too. When it is false, somebody swapped a file in between:
    /// stop the command and tell the person.
    pub fn still_holds(&self) -> bool {
        self.files.iter().all(|(path, hash)| hash_of(path).is_ok_and(|(now, _)| now == *hash))
    }
}

impl Config {
    /// Call this right before a hook, an MCP server or a line of the settings is started in
    /// `folder`, each time. It reads the files the command runs as they are now. An error is
    /// what to show: say yes with [`Config::approve`], and start with the new `Config`.
    pub fn clear_to_start(&self, start: Start<'_>, folder: &Path) -> Result<Cleared, Box<HeldBack>> {
        let folders = [folder.to_owned(), self.project().root.clone()];
        match start {
            Start::Hook(hook) => self.checker().check(&Item::of_hook(hook), &folders),
            Start::Server(server) => self.checker().check(&Item::of_server(server), &folders),
            Start::Line { name, line } => {
                let origin = self.origin(name).unwrap_or_default();
                self.checker().check(&Item::of_line(name, line, origin), &folders)
            }
        }
    }

    pub(crate) fn checker(&self) -> Checker<'_> {
        Checker {
            project: self.project(),
            trust: self.trust(),
            data: &self.paths().data,
            view: self.view().map(|view| &**view),
        }
    }
}

/// A command with what is needed to talk about it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Item {
    pub kind: String,
    pub name: String,
    pub what: String,
    pub origin: Origin,
    pub lines: Vec<Line>,
    pub plugin: Option<PathBuf>,
    pub hashes: Hashes,
}

impl Item {
    pub fn of_hook(hook: &Hook) -> Self {
        let lines = lines_of_hook(&hook.handler);
        Self {
            kind: "hooks".into(),
            name: hook.event.clone(),
            what: shown(&lines),
            origin: hook.origin.clone(),
            plugin: hook.plugin.as_ref().map(|(_, folder)| folder.clone()),
            hashes: hook.hashes.clone(),
            lines,
        }
    }

    pub fn of_server(server: &McpServer) -> Self {
        let lines = lines_of_server(&server.entry);
        Self {
            kind: "mcpServers".into(),
            name: server.name.clone(),
            what: shown(&lines),
            origin: server.origin.clone(),
            plugin: server.folder.clone(),
            hashes: server.hashes.clone(),
            lines,
        }
    }

    pub fn of_line(name: &str, line: &str, origin: Origin) -> Self {
        let lines = vec![Line { text: line.into(), ..Line::default() }];
        let kind = name.split('.').next().unwrap_or(name);
        Self { kind: kind.into(), name: name.into(), what: shown(&lines), origin, lines, ..Self::default() }
    }
}

impl Item {
    pub fn of_variable(name: &str, value: &str, origin: Origin) -> Self {
        let lines = vec![line_of_variable(value)];
        Self { kind: "env".into(), name: name.into(), what: clean(value), origin, lines, ..Self::default() }
    }
}

fn shown(lines: &[Line]) -> String {
    let line = |line: &Line| match &line.args {
        Some(args) => std::iter::once(&line.text).chain(args).cloned().collect::<Vec<_>>().join(" "),
        None => line.text.clone(),
    };
    clean(&lines.iter().map(line).collect::<Vec<_>>().join("; "))
}

/// Compares files with what was approved.
pub(crate) struct Checker<'a> {
    pub project: &'a Project,
    pub trust: &'a Trust,
    pub data: &'a Path,
    /// In the build of a pull request, only files as the base branch has them can be approved.
    pub view: Option<&'a View>,
}

impl Checker<'_> {
    pub fn check(&self, item: &Item, folders: &[PathBuf]) -> Result<Cleared, Box<HeldBack>> {
        let runs = self.runs_of(item, folders);
        let mut cleared = Cleared::default();
        let mut held = HeldBack {
            kind: item.kind.clone(),
            name: item.name.clone(),
            what: item.what.clone(),
            origin: item.origin.clone(),
            fingerprint: fingerprint(
                &format!("start {}.{}", item.kind, item.name),
                &Node::new(Kind::Text(item.what.clone())),
            ),
            unclear: runs.unclear.into_iter().collect(),
            ..HeldBack::default()
        };
        let mut fine = true;
        for path in runs.files {
            let of_plugin = item
                .plugin
                .as_ref()
                .filter(|_| !item.hashes.is_empty())
                .and_then(|folder| path.strip_prefix(folder).ok());
            match (hash_of(&path), of_plugin) {
                (Ok((hash, _)), Some(inside)) if item.hashes.get(&slashed(inside)) == Some(&hash) => {
                    cleared.files.push((path, hash))
                }
                (_, Some(_)) => {
                    fine = false;
                    held.unclear.push(format!(
                        "{} changed since the plugin was installed. Install it again.",
                        path.display()
                    ));
                }
                (Ok((hash, _)), None) if self.is_approved(&path, &hash) => cleared.files.push((path, hash)),
                (Ok((hash, bytes)), None) => {
                    fine = false;
                    held.files.push(self.describe(path, hash, bytes));
                }
                (Err(why), None) => {
                    fine = false;
                    held.unclear.push(format!("{} can't be read: {why}.", path.display()));
                }
            }
        }
        if fine {
            return Ok(cleared);
        }
        self.say_foreign(&mut held);
        Err(Box::new(held))
    }

    /// Adds the files to something that is held back for its line already.
    pub fn complete(&self, held: &mut HeldBack, folders: &[PathBuf]) -> Vec<PathBuf> {
        let runs = runs::find(&held.lines, self.project, None, folders);
        held.unclear.extend(runs.unclear);
        for path in &runs.files {
            match hash_of(path) {
                Ok((hash, _)) if self.is_approved(path, &hash) => {}
                Ok((hash, bytes)) => held.files.push(self.describe(path.clone(), hash, bytes)),
                Err(why) => held.unclear.push(format!("{} can't be read: {why}.", path.display())),
            }
        }
        runs.files.into_iter().collect()
    }

    /// A yes in the build of a pull request can't cover what the pull request changed.
    fn say_foreign(&self, held: &mut HeldBack) {
        let Some(view) = self.view else { return };
        for file in held.files.iter().filter(|file| !view.is_base(&file.key, &file.sha256)) {
            held.unclear.push(format!(
                "{} is not as the base branch has it, so it doesn't run in this build.",
                file.key
            ));
        }
    }

    fn is_approved(&self, path: &Path, hash: &str) -> bool {
        let key = self.key(path);
        self.trust.has_file(&key, hash) && self.view.is_none_or(|view| view.is_base(&key, hash))
    }

    pub fn files_of(&self, item: &Item, folders: &[PathBuf]) -> Vec<PathBuf> {
        self.runs_of(item, folders).files.into_iter().collect()
    }

    fn runs_of(&self, item: &Item, folders: &[PathBuf]) -> Runs {
        runs::find(&item.lines, self.project, item.plugin.as_deref(), folders)
    }

    /// A name that is the same in every worktree.
    fn key(&self, path: &Path) -> String {
        let inside = path.strip_prefix(&self.project.root).or_else(|_| path.strip_prefix(&self.project.main));
        slashed(inside.unwrap_or(path))
    }

    fn describe(&self, path: PathBuf, sha256: String, bytes: Vec<u8>) -> RunFile {
        let key = self.key(&path);
        let raw =
            Some(bytes).filter(|bytes| bytes.len() <= SHOWN).and_then(|bytes| String::from_utf8(bytes).ok());
        let before =
            self.trust.last_file(&key).and_then(|hash| std::fs::read_to_string(kept(self.data, hash)).ok());
        let show = |text: &String| show_hidden(text).0;
        RunFile { before: before.as_ref().map(show), now: raw.as_ref().map(show), key, sha256, raw, path }
    }
}

/// Writes down that these contents were approved, and keeps them for the next difference.
pub(crate) fn approve_files(folder: &mut Folder, held: &[HeldBack]) {
    for file in held.iter().flat_map(|held| &held.files) {
        let known = folder.files.entry(file.key.clone()).or_default();
        known.retain(|hash| *hash != file.sha256);
        known.push(file.sha256.clone());
        if known.len() > KEPT {
            known.remove(0);
        }
    }
}

pub(crate) fn keep_contents(data: &Path, held: &[HeldBack]) -> io::Result<()> {
    for file in held.iter().flat_map(|held| &held.files) {
        let place = kept(data, &file.sha256);
        if let Some(text) = file.raw.as_ref().filter(|_| !place.exists()) {
            files::write(&place, text.as_bytes())?;
        }
    }
    Ok(())
}

fn kept(data: &Path, hash: &str) -> PathBuf {
    data.join("trusted").join(hash)
}

fn hash_of(path: &Path) -> Result<(String, Vec<u8>), String> {
    match files::read(path, LARGEST) {
        Ok(content) if content.is_cut() => Err(format!("it is larger than {} MB", LARGEST >> 20)),
        Ok(content) => Ok((files::hash(&content.bytes), content.bytes)),
        Err(Unread::Missing) => Err("it is gone".into()),
        Err(Unread::Unusable(why)) => Err(why),
    }
}

fn slashed(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}
