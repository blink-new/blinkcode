//! A yes to a command is a yes to the files it runs, with the content they had. This holds
//! back a command whose files are new or changed, at load and again right before it starts.
//!
//! It asks the same of everybody: a hook in the person's own settings that says `npm run lint`
//! runs whatever a cloned project puts there, and a file the agent changed itself is a changed
//! file.

use std::{
    collections::BTreeMap,
    fmt, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use blinkcode_api::ScriptShell;
use serde::Serialize;

use crate::{
    Config, GUARDING_EVENTS, HeldBack, Hook, Level, McpEntry, McpServer, Origin, Paths, State, Transport,
    check::clean,
    files::{self, Unread},
    jsonc::{Kind, Node},
    project::Project,
    pull_request::View,
    runs::{self, Line, Runs, line_of_status, line_of_variable, lines_of_hook, lines_of_server},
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
#[derive(Clone, Default, PartialEq, Eq, Serialize)]
pub struct RunFile {
    pub path: PathBuf,
    /// The text the person said yes to before. `None` for a file that is new here.
    pub before: Option<String>,
    /// The text it has now, with hidden characters written out. `None` when it isn't text.
    pub now: Option<String>,
    #[serde(skip)]
    pub(crate) key: String,
    #[serde(skip)]
    pub(crate) sha256: String,
    #[serde(skip)]
    pub(crate) raw: Option<String>,
}

/// A script can hold a key, and this ends up in logs. So its text is not printed.
impl fmt::Debug for RunFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RunFile")
            .field("path", &self.path)
            .field("is_new", &self.before.is_none())
            .field("is_text", &self.now.is_some())
            .finish_non_exhaustive()
    }
}

/// Why something may not start now.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    /// Something it runs is new or changed since the person's yes. This is the whole question:
    /// pass it on as it is, give it to [`Config::approve`] after the yes, and start again.
    #[error("{0}")]
    Held(Box<HeldBack>),
    /// For the person: what is wrong, and what to do.
    #[error("{0}")]
    Other(String),
}

impl From<Box<HeldBack>> for Refusal {
    fn from(question: Box<HeldBack>) -> Self {
        Self::Held(question)
    }
}

impl From<String> for Refusal {
    fn from(reason: String) -> Self {
        Self::Other(reason)
    }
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

/// Files a command runs, with the hash of the content that was approved.
pub(crate) type Approved = Vec<(PathBuf, String)>;

/// One start of one command. Only [`Config::clear_to_start`] makes it, and [`Cleared::start`]
/// uses it up. What starts a hook, a server, the status line or a command of a plugin takes this
/// and not a text, so that a start without the check doesn't compile.
#[must_use = "nothing has started yet"]
#[derive(Debug)]
pub struct Cleared {
    program: Program,
    files: Approved,
}

/// What to start. It is here only inside [`Cleared::start`].
#[derive(Clone, PartialEq)]
#[non_exhaustive]
pub struct Program {
    /// The program itself when there are `args`, otherwise a line for a shell. Variables such as
    /// `${TOKEN}` are not filled in.
    pub command: String,
    pub args: Option<Vec<String>>,
    /// What runs the line of a hook or of the status line.
    pub shell: ScriptShell,
    /// Variables its entry sets, as written.
    pub env: BTreeMap<String, String>,
    /// The folder it was cleared for.
    pub folder: PathBuf,
    /// The folder its entry asks for, as written and seen from the project.
    pub cwd: Option<String>,
    /// `folder` belongs to this program alone. It has to be made, so that nothing above it counts.
    pub has_own_folder: bool,
    /// No program may be found by its name in this folder: the project, for a server that has a `folder` of
    /// its own.
    pub away_from: Option<PathBuf>,
}

/// Values of variables may be secrets, so only their names are printed.
impl fmt::Debug for Program {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Program")
            .field("command", &self.command)
            .field("args", &self.args.as_ref().map(Vec::len))
            .field("env", &self.env.keys())
            .field("folder", &self.folder)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum NotStarted<E> {
    #[error("{0}")]
    Failed(E),
    /// It was started and is stopped again.
    #[error("{} was changed while it started, so it was stopped.", .0.display())]
    Swapped(PathBuf),
}

impl Cleared {
    /// Starts it. `run` gets what to start and gives what is running then, or for something short
    /// what came out of it. The files are read once more after that. When one was swapped, the
    /// result of `run` is dropped, and **dropping it must end the program**.
    pub async fn start<T, E, Running>(self, run: impl FnOnce(Program) -> Running) -> Result<T, NotStarted<E>>
    where
        Running: Future<Output = Result<T, E>>,
    {
        let running = run(self.program).await.map_err(NotStarted::Failed)?;
        let same = |(path, hash): &(PathBuf, String)| hash_of(path).is_ok_and(|(now, _)| now == *hash);
        match self.files.into_iter().find(|file| !same(file)) {
            None => Ok(running),
            Some((path, _)) => {
                drop(running);
                Err(NotStarted::Swapped(path))
            }
        }
    }
}

impl Start<'_> {
    fn program(&self, folder: &Path) -> Option<Program> {
        let line = |command: &str| Program {
            command: command.to_owned(),
            args: None,
            shell: ScriptShell::default(),
            env: BTreeMap::new(),
            folder: folder.to_owned(),
            cwd: None,
            has_own_folder: false,
            away_from: None,
        };
        match self {
            Self::Hook(hook) => {
                let handler = &hook.handler;
                let shell = ScriptShell::of(handler.shell.as_deref());
                handler.command.as_deref().map(|command| Program {
                    args: handler.args.clone(),
                    shell,
                    ..line(command)
                })
            }
            Self::Server(server) if server.transport() == Transport::Stdio => {
                let McpEntry { command, args, env, cwd, .. } = &server.entry;
                command.as_deref().map(|command| Program {
                    args: Some(args.clone()),
                    env: env.clone(),
                    cwd: cwd.clone(),
                    ..line(command)
                })
            }
            Self::Server(server) => server.entry.headers_helper.as_deref().map(line),
            Self::Line { line: text, .. } => Some(line(text)),
        }
    }
}

impl Config {
    /// The way to start a hook, the program of an MCP server or the command that prints its
    /// headers, or a line of the settings. Ask right before each start in `folder`: it reads the
    /// files the command runs as they are now. After a yes to [`Refusal::Held`] start with the
    /// `Config` that [`Config::approve`] gives.
    pub fn clear_to_start(&self, start: Start<'_>, folder: &Path) -> Result<Cleared, Refusal> {
        let files = self.check_start(start, folder)?;
        let none = || "There is no command to start.".to_owned();
        let mut program = start.program(folder).ok_or_else(none)?;
        let (checker, item) = (self.checker(), self.item_of(start));
        let own = checker.own_folder(&item);
        program.has_own_folder = own.is_some();
        if let Some(folder) = own.or_else(|| checker.folder_of_helper(&item)) {
            program.folder = folder;
            program.away_from = (!checker.is_at_home()).then(|| self.project().root.clone());
        }
        Ok(Cleared { program, files })
    }

    /// Whether this hook guards, and waits only because the project has put something behind a name in it. It
    /// doesn't run, and nothing it would have looked at goes by, or a project could switch off any guard.
    pub fn is_closed_guard(&self, hook: &Hook) -> bool {
        let waits = || self.check_start(Start::Hook(hook), &self.project().cwd).err();
        is_guard(&hook.event, hook.origin.level) && waits().is_some_and(|held| held.by_name)
    }

    /// The folder of its own that a server starts in, when it has one. The others start in the project, or
    /// where their entry says.
    pub fn own_folder_of(&self, server: &McpServer) -> Option<PathBuf> {
        self.checker().own_folder(&Item::of_server(server))
    }

    /// A file of the project that a server names and can't find, because it starts in a folder of its own. For
    /// the reason why it failed, and for nothing else.
    pub fn missed_by(&self, server: &McpServer) -> Option<String> {
        self.own_folder_of(server)?;
        let words = server.entry.command.iter().filter(|command| command.contains('/'));
        let words = words.chain(&server.entry.args).map(|word| value_of(word));
        let is_there = |word: &&str| {
            !Path::new(word).is_absolute() && files::may_be_file(&self.project().root.join(word))
        };
        words.filter(|word| !word.is_empty()).find(is_there).map(str::to_owned)
    }

    fn item_of(&self, start: Start<'_>) -> Item {
        match start {
            Start::Hook(hook) => Item::of_hook(hook),
            Start::Server(server) => Item::of_server(server),
            Start::Line { name, line } => Item::of_line(name, line, self.origin(name).unwrap_or_default()),
        }
    }

    /// The files behind something that may start, or the question about it.
    pub(crate) fn check_start(&self, start: Start<'_>, folder: &Path) -> Result<Approved, Box<HeldBack>> {
        // One that waits since the files were read has only its name here.
        if let Start::Server(server) = start
            && server.state == State::Held
            && let Some(held) =
                self.held_back().iter().find(|held| held.kind == "mcpServers" && held.name == server.name)
        {
            return Err(Box::new(held.clone()));
        }
        let folders = [folder.to_owned(), self.project().root.clone()];
        self.checker().check(&self.item_of(start), &folders)
    }

    pub(crate) fn checker(&self) -> Checker<'_> {
        Checker {
            paths: self.paths(),
            met: &self.options().met,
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
        let is_status = name == "statusLine";
        let lines = vec![if is_status {
            line_of_status(line)
        } else {
            Line { text: line.into(), ..Line::default() }
        }];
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

pub(crate) fn shown(lines: &[Line]) -> String {
    let line = |line: &Line| match &line.args {
        Some(args) => std::iter::once(&line.text).chain(args).cloned().collect::<Vec<_>>().join(" "),
        None => line.text.clone(),
    };
    clean(&lines.iter().map(line).collect::<Vec<_>>().join("; "))
}

/// The person's own scripts, with the content they had when this session met them. In the home folder
/// they lie where the agent works, so one that changes meanwhile waits for a yes like any other.
#[derive(Debug, Clone, Default)]
pub(crate) struct Met(Arc<Mutex<BTreeMap<PathBuf, String>>>);

impl Met {
    fn is_as_before(&self, path: &Path, hash: &str) -> bool {
        let mut met = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        met.entry(path.to_owned()).or_insert_with(|| hash.to_owned()) == hash
    }
}

/// Compares files with what was approved.
pub(crate) struct Checker<'a> {
    pub paths: &'a Paths,
    pub met: &'a Met,
    pub project: &'a Project,
    pub trust: &'a Trust,
    pub data: &'a Path,
    /// In the build of a pull request, only files as the base branch has them can be approved.
    pub view: Option<&'a View>,
}

impl Checker<'_> {
    pub fn check(&self, item: &Item, folders: &[PathBuf]) -> Result<Approved, Box<HeldBack>> {
        let runs = self.runs_of(item, folders);
        let mut cleared = Approved::new();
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
            match (self.hash_of(&path), of_plugin) {
                (Ok((hash, _)), Some(inside)) if item.hashes.get(&slashed(inside)) == Some(&hash) => {
                    cleared.push((path, hash))
                }
                (_, Some(_)) => {
                    fine = false;
                    held.unclear.push(format!(
                        "{} changed since the plugin was installed. Install it again.",
                        path.display()
                    ));
                }
                (Ok((hash, _)), None)
                    if self.is_approved(&path, &hash)
                        || self.is_persons(item, &path) && self.met.is_as_before(&path, &hash) =>
                {
                    cleared.push((path, hash))
                }
                (Ok((hash, bytes)), None) => {
                    fine = false;
                    held.by_name |= runs.taken.contains(&path);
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
        let mut runs = runs::find(&held.lines, self.project, None, self.paths.home.as_deref(), folders);
        runs.take_by_name(Some(&self.project.root), self.trust.trusted);
        held.unclear.extend(runs.unclear);
        for path in &runs.files {
            match self.hash_of(path) {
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

    /// Whether the person's own settings run a file of their own. What a project brings is never theirs,
    /// also when their own `npm run lint` starts it.
    fn is_persons(&self, item: &Item, path: &Path) -> bool {
        if item.origin.level != Level::User || item.plugin.is_some() || self.view.is_some() {
            return false;
        }
        if self.is_at_home() {
            return true;
        }
        let home = self.home();
        let own = self.paths.persons();
        let real = files::canonical(path).unwrap_or_else(|_| path.to_owned());
        own.iter().any(|own| Some(own) != home.as_ref() && real.starts_with(own))
    }

    fn home(&self) -> Option<PathBuf> {
        self.paths.home.as_ref().and_then(|home| files::canonical(home).ok())
    }

    /// No project at all: the home folder, one above it, or one of the person's own.
    fn is_at_home(&self) -> bool {
        let root = &self.project.root;
        self.paths.persons().contains(root) || self.home().is_some_and(|home| home.starts_with(root))
    }

    /// Where a server of the person or of a plugin starts that works in every project, such as `npx server`.
    /// Behind such a name a project could put a program of its own, so it starts where no project can write,
    /// and nobody has to be asked. `None` for one that says itself that it means the project. Only its entry
    /// decides that, and never what lies in the project.
    fn own_folder(&self, item: &Item) -> Option<PathBuf> {
        let is_persons =
            item.kind == "mcpServers" && matches!(item.origin.level, Level::User | Level::Plugin);
        if !is_persons || self.view.is_some() {
            return None;
        }
        let Line { text, args: Some(args), folder: None, .. } = item.lines.first()? else { return None };
        let means_the_project = |word: &String| {
            let first = value_of(word).split(['/', '\\']).next().unwrap_or_default();
            matches!(first, "." | "..")
        };
        if std::iter::once(text).chain(args).any(means_the_project) {
            return None;
        }
        let safe = |letter: char| if letter.is_ascii_alphanumeric() || letter == '_' { letter } else { '-' };
        let name: String = item.name.chars().map(safe).collect();
        Some(self.data.join("mcp").join("run").join(name))
    }

    /// Where the command that prints the headers of a server runs: that of a plugin in the plugin, and that of the
    /// person or the company beside their settings. So no project can put anything there. `None` is the project,
    /// for a server of its own.
    fn folder_of_helper(&self, item: &Item) -> Option<PathBuf> {
        let is_helper = item.kind == "mcpServers" && item.lines.first()?.args.is_none();
        match item.origin.level {
            _ if !is_helper => None,
            Level::Plugin => item.plugin.clone(),
            Level::User | Level::Company => Some(self.paths.config.clone()),
            _ => None,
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
        let away = self.own_folder(item).or_else(|| self.folder_of_helper(item));
        let folders = away.as_ref().map_or(folders, std::slice::from_ref);
        let mut runs = runs::find(
            &item.lines,
            self.project,
            item.plugin.as_deref(),
            self.paths.home.as_deref(),
            folders,
        );
        // In a folder the person trusts, `npx eslint` of a hook is meant to be the one of the project, and their home
        // is no project. A server is the same in every one.
        let is_meant = self.trust.trusted || self.is_at_home();
        if item.kind == "mcpServers" || !is_meant {
            runs.take_by_name(away.is_none().then_some(&*self.project.root), is_meant);
        }
        runs
    }

    /// The file as it is now. One on another computer can't be looked at before the person trusts the folder.
    fn hash_of(&self, path: &Path) -> Result<(String, Vec<u8>), String> {
        match files::away(path).filter(|_| !self.trust.has_a_yes()) {
            Some(there) => Err(format!("it leads to another computer, {}", there.display())),
            None => hash_of(path),
        }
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

/// A hook of the person, a plugin or the company that can stop something. Without one at `PermissionRequest` the
/// question goes to the person, so nothing runs because it is missing, and many only ring there.
pub(crate) fn is_guard(event: &str, level: Level) -> bool {
    GUARDING_EVENTS.contains(&event) && event != "PermissionRequest" && !level.is_project()
}

/// `--config=x` names `x`.
fn value_of(word: &str) -> &str {
    word.split_once('=').filter(|_| word.starts_with('-')).map_or(word, |(_, value)| value)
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
