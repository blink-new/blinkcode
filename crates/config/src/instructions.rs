//! `AGENTS.md`, `CLAUDE.md`, rules and everything they import: what the model is told about
//! how to work here.
//!
//! **Which files, in this order:** the company's; the person's (`~/.config/blinkcode`, then
//! `~/.claude`); then each folder from the root of the repository down to where we work. In a
//! folder: `AGENTS.md`, `CLAUDE.md`, the same two in `.blinkcode` and `.claude`, the rules, and
//! last `AGENTS.local.md` and `CLAUDE.local.md`. Nothing above the repository is read. Files in
//! deeper folders are read when work gets there, except in folders of dependencies.
//!
//! **What is never read:** keys and logins, whoever asks. A project's file outside the project
//! is read only after the person said yes to that very file.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fmt::Write,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use blinkcode_protocol::cut::{cut, share_of};
use globset::{GlobBuilder, GlobMatcher};

use crate::{
    Config, HeldBack, Level, Levels, Origin, Severity,
    check::{Check, clean, fields_of},
    files::{self, AWAY, Stamp, Unread},
    front,
    jsonc::{Kind, Node},
    project::folders_between,
    pull_request::View,
    shape::{Shaped, settings},
    text,
    trust::fingerprint,
};

/// The most that is taken from one file, unless the settings say otherwise.
const FILE_BYTES: u64 = 64 * 1024;
/// The most of all files together: about 40,000 tokens.
const TOTAL_BYTES: u64 = 160 * 1024;
/// How many steps imports may lead away from the first file.
const STEPS: usize = 5;
const MOST_FILES: usize = 1000;
const UNREAD: &str = "It can't be read";
const EXCLUDED: &str = "Your settings leave it out.";
const SAME: &str = "It says the same as ";
const CUT: &str = "Only the first ";
const NO_ROOM: &str = "There is no room";
/// How deep rules folders are searched.
const RULES_DEPTH: usize = 6;

const NAMES: &[&str] = &["AGENTS.md", "CLAUDE.md"];
const LOCAL_NAMES: &[&str] = &["AGENTS.local.md", "CLAUDE.local.md"];

/// Folders with other people's code. A file in there describes that code; it gives no orders.
const DEPENDENCIES: &[&str] = &[
    "node_modules",
    "bower_components",
    "vendor",
    "third_party",
    "third-party",
    ".venv",
    "venv",
    "site-packages",
    "target",
    "Pods",
    ".cargo",
    ".git",
    ".yarn",
    ".pnpm-store",
    "__pycache__",
];

settings! {
    /// The front matter of a rule.
    struct RuleHeader {
        /// Files the rule is for.
        paths "paths": Vec<String> = Replace, Anyone;
        /// The same under another name.
        globs "globs": Vec<String> = Replace, Anyone;
        /// What the rule is about.
        description "description": Option<String> = Replace, Anyone;
    }
}

/// One file the model is told about, or one that was left out and why.
#[derive(Debug, Clone, PartialEq)]
pub struct InstructionFile {
    /// The file. `line` is where another file imports it, or zero.
    pub origin: Origin,
    /// The size of the file.
    pub bytes: u64,
    /// About how many tokens it costs in each request.
    pub tokens: u64,
    pub imported_by: Option<PathBuf>,
    /// Patterns of files a rule waits for.
    pub paths: Vec<String>,
    pub state: InstructionState,
    /// What the person should know: it was cut, it holds hidden characters, and so on.
    pub notes: Vec<String>,
    /// What the model gets. Hidden characters are written out, so this is all there is.
    pub text: String,
    /// The name to show, when the text comes from a copy of the base branch.
    pub(crate) place: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstructionState {
    Loaded,
    /// A rule for certain files, none of which was touched yet.
    Waiting,
    /// Not used. The text says why.
    LeftOut(String),
    /// Outside the project. It is in [`Instructions::held_back`] and needs a yes.
    Held,
}

/// What became different in the files since the model was told.
#[derive(Debug, Clone, PartialEq)]
pub enum InstructionChange {
    /// New, or with a new text.
    Changed(InstructionFile),
    Gone(PathBuf),
}

/// The instruction files of one session.
#[derive(Clone)]
pub struct Instructions {
    files: Vec<InstructionFile>,
    held: Vec<HeldBack>,
    /// Files that were touched and brought something with them.
    touched: Vec<PathBuf>,
    /// How many of `files` are there from the start.
    start: usize,
    reader: Reader,
}

/// Decides that a file may not be read, from the person's `deny` rules.
pub type Refuses = dyn Fn(&Path) -> bool;

impl Instructions {
    /// What the person should know: a file was cut, an import leads in a circle, a pattern is
    /// wrong. What they left out themselves isn't among it.
    pub fn problems(&self) -> Vec<String> {
        self.all_problems().into_iter().map(|(_, text)| text).collect()
    }

    /// Those of [`Instructions::problems`] that say that a file is too large, so the model doesn't get
    /// something the person counts on.
    pub fn too_large(&self) -> Vec<String> {
        self.all_problems().into_iter().filter(|(is_large, _)| *is_large).map(|(_, text)| text).collect()
    }

    /// Whether it is about the size of a file, and what to say.
    fn all_problems(&self) -> Vec<(bool, String)> {
        let mut out = Vec::new();
        for file in &self.files {
            let place = |line: u32| Origin { line, ..file.origin.clone() };
            out.extend(
                file.notes.iter().map(|note| (note.starts_with(CUT), format!("{}: {note}", place(0)))),
            );
            if let InstructionState::LeftOut(why) = &file.state
                && why != EXCLUDED
                && !why.starts_with(SAME)
            {
                let by = file.imported_by.as_ref();
                let by =
                    by.map(|by| format!(", which {} imports in line {}", by.display(), file.origin.line));
                let text = format!("{}{} is left out. {why}", place(0), by.unwrap_or_default());
                out.push((why.starts_with(NO_ROOM), text));
            }
        }
        out
    }

    /// Reads what counts from the start. `refuses` is asked about every file.
    pub fn load(config: &Config, refuses: &Refuses) -> Self {
        let mut reader = Reader::new(config);
        reader.start(config, refuses);
        let files = std::mem::take(&mut reader.out);
        let held = std::mem::take(&mut reader.held);
        Self { start: files.len(), files, held, touched: Vec::new(), reader }
    }

    /// Every file, in the order the model gets them, with its size. For `/context` and `/memory`.
    pub fn files(&self) -> &[InstructionFile] {
        &self.files
    }

    /// Files outside the project that the project wants to import. Say yes with
    /// [`Config::approve`].
    pub fn held_back(&self) -> &[HeldBack] {
        &self.held
    }

    /// The text for the start of a session, and for the new start after compaction. Keep what you
    /// sent: after [`Instructions::refresh`] this gives the new text. Empty when there is nothing
    /// to tell.
    pub fn prompt(&self) -> String {
        render(&self.files[..self.start])
    }

    /// The same for a model with a small window: at most about `most` bytes, and the files that
    /// had to be shortened for it. Each keeps its start and its end, and says where it is.
    pub fn prompt_within(&self, most: usize) -> (String, Vec<PathBuf>) {
        let mut files = self.files[..self.start].to_vec();
        let is_told = |file: &InstructionFile| file.state == InstructionState::Loaded;
        let sizes: Vec<u64> =
            files.iter().filter(|file| is_told(file)).map(|file| file.text.len() as u64).collect();
        let share = usize::try_from(share_of(&sizes, most as u64)).unwrap_or(usize::MAX);
        let mut shortened = Vec::new();
        for file in files.iter_mut().filter(|file| is_told(file)) {
            let place = file.place.as_ref().unwrap_or(&file.origin.file);
            let whole = format!("The whole file is {}. Read it before you change anything.", place.display());
            if let Some(text) = cut(&file.text, share, &whole) {
                file.text = text;
                shortened.push(place.clone());
            }
        }
        (render(&files), shortened)
    }

    /// Tells that work touched some files: read, written, attached, found or named in a
    /// command. Gives what the model has to be told because of it, once.
    pub fn touch(&mut self, paths: &[PathBuf], refuses: &Refuses) -> Vec<InstructionFile> {
        let mut new = Vec::new();
        for path in paths {
            let found = self.reader.touch(path, &mut self.files, refuses);
            self.held.append(&mut self.reader.held);
            if !found.is_empty() {
                self.touched.push(path.clone());
                self.files.extend(found.iter().filter(|file| !self.reader.was_waiting(file)).cloned());
                new.extend(found);
            }
        }
        new
    }

    /// After compaction the model no longer knows what it was told on the way. The next touch
    /// tells it again.
    pub fn forget_touched(&mut self, config: &Config, refuses: &Refuses) {
        *self = Self::load(config, refuses);
    }

    /// Looks whether a file changed, came or went, also after `git checkout`. The same text
    /// saved again is no change. Add what this returns at the end of the conversation: the
    /// start of the request stays as it is, and with it the cache.
    pub fn refresh(&mut self, config: &Config, refuses: &Refuses) -> Vec<InstructionChange> {
        if config.reload_marks() == self.reader.marks
            && self.reader.stamps.iter().all(|(path, stamp)| Stamp::of(path) == *stamp)
        {
            return Vec::new();
        }
        let mut new = Self::load(config, refuses);
        for path in &self.touched {
            new.touch(std::slice::from_ref(path), refuses);
        }
        // A file that is there and can't be read just now has not lost its rules.
        for file in new.files.iter_mut() {
            let unread = matches!(&file.state, InstructionState::LeftOut(why) if why.starts_with(UNREAD));
            let old = self
                .files
                .iter()
                .find(|old| old.origin.file == file.origin.file && old.state == InstructionState::Loaded);
            if let Some(old) = old.filter(|_| unread) {
                *file = old.clone();
                file.notes.push("It can't be read now, so the text from before counts.".into());
            }
        }
        let loaded = |all: &Self| -> Vec<InstructionFile> {
            all.files.iter().filter(|file| file.state == InstructionState::Loaded).cloned().collect()
        };
        let (before, after) = (loaded(self), loaded(&new));
        let mut changes: Vec<InstructionChange> = after
            .iter()
            .filter(|file| {
                !before.iter().any(|old| old.origin.file == file.origin.file && old.text == file.text)
            })
            .cloned()
            .map(InstructionChange::Changed)
            .collect();
        changes.extend(
            before
                .iter()
                .filter(|old| !after.iter().any(|file| file.origin.file == old.origin.file))
                .map(|old| InstructionChange::Gone(old.origin.file.clone())),
        );
        *self = new;
        changes
    }

    /// Files that are probably meant as instructions and have the wrong name, such as
    /// `agents.md` or `AGENTS.md.txt`. Looks through folders, so call it for a view and not at
    /// the start.
    pub fn misnamed(&self, config: &Config) -> Vec<(PathBuf, &'static str)> {
        let mut folders = config.project().folders();
        folders.push(config.paths().config.clone());
        let mut found = Vec::new();
        for folder in folders {
            let Ok(entries) = std::fs::read_dir(&folder) else { continue };
            for name in
                entries.take(10_000).flatten().filter_map(|entry| entry.file_name().into_string().ok())
            {
                let plain = plain_letters(&name);
                let known = NAMES.iter().chain(LOCAL_NAMES).find(|known| {
                    **known != name
                        && [**known, &format!("{known}.txt"), &format!("{known}.md")]
                            .iter()
                            .any(|like| plain.eq_ignore_ascii_case(like))
                });
                found.extend(known.map(|known| (folder.join(&name), *known)));
            }
        }
        found
    }
}

/// Tells the model about files. Use it for the start and for what [`Instructions::touch`] gives.
pub fn render(files: &[InstructionFile]) -> String {
    let mut out = String::new();
    let mut left_out = Vec::new();
    for file in files {
        let name =
            clean(&file.place.as_ref().unwrap_or(&file.origin.file).display().to_string()).replace('"', "'");
        match &file.state {
            InstructionState::Loaded => {
                // A file can't end its own part and go on as somebody else.
                let text = close_tag_free(&file.text);
                let from = match file.origin.level {
                    Level::Company => "company",
                    level if level.is_project() => "project",
                    _ => "user",
                };
                // Writing to a String can't fail.
                let _ = write!(
                    out,
                    "<instructions file=\"{name}\" from=\"{from}\">\n{}\n</instructions>\n",
                    text.trim_end()
                );
            }
            InstructionState::LeftOut(why)
                if file.imported_by.is_none() && file.bytes > 0 && why.starts_with(NO_ROOM) =>
            {
                left_out.push(name);
            }
            _ => {}
        }
    }
    if !left_out.is_empty() {
        let _ = writeln!(
            out,
            "These instruction files did not fit. Read them when they matter: {}",
            left_out.join(", ")
        );
    }
    if out.is_empty() {
        return out;
    }
    format!(
        "Follow these instructions. Where two disagree, the later one counts. What the person writes in the conversation counts more than any file, except the company's.\n\n{out}"
    )
}

fn close_tag_free(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("</") {
        out.push_str(&rest[..at]);
        let is_ours = rest[at + 2..]
            .trim_start()
            .get(..12)
            .is_some_and(|word| word.eq_ignore_ascii_case("instructions"));
        out.push_str(if is_ours { "<\\/" } else { "</" });
        rest = &rest[at + 2..];
    }
    out + rest
}

/// Letters of other alphabets that look like ours, and spaces, taken for what they look like.
fn plain_letters(name: &str) -> String {
    name.chars()
        .filter(|letter| !letter.is_whitespace() && !crate::check::is_hidden(*letter))
        .map(|letter| match letter {
            'А' | 'Α' => 'A',
            'Е' | 'Ε' => 'E',
            'М' | 'Μ' => 'M',
            'Ν' => 'N',
            'Т' | 'Τ' => 'T',
            'Ѕ' => 'S',
            'С' | 'Ϲ' => 'C',
            'Ԍ' => 'G',
            'а' => 'a',
            'е' => 'e',
            'с' => 'c',
            'о' | 'ο' => 'o',
            other => other,
        })
        .collect()
}

/// Whether a file by this name holds keys or a login. No import reads these, wherever they are
/// and whoever wrote it.
pub fn holds_login(path: &Path) -> bool {
    let parts: Vec<String> = path
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(name.to_string_lossy().to_lowercase()),
            _ => None,
        })
        .collect();
    let Some((name, folders)) = parts.split_last() else { return false };
    let sample = [".example", ".sample", ".template"].iter().any(|end| name.ends_with(end));
    let folder = |wanted: &[&str]| folders.iter().any(|folder| wanted.contains(&folder.as_str()));
    folder(&[
        ".ssh",
        ".aws",
        ".gnupg",
        ".azure",
        ".kube",
        ".docker",
        "gcloud",
        ".password-store",
        "keychains",
    ]) || (name == ".env" || name.starts_with(".env.") || name.ends_with(".env")) && !sample
        || ["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"].iter().any(|key| name.starts_with(key))
        || [".pem", ".key", ".p12", ".pfx", ".jks", ".keystore", ".kdbx", ".ppk", ".asc", ".gpg"]
            .iter()
            .any(|end| name.ends_with(end))
        || [
            ".netrc",
            "_netrc",
            ".npmrc",
            ".pypirc",
            ".pgpass",
            ".git-credentials",
            "credentials",
            "credentials.json",
            "auth.json",
            "secrets.json",
            "secrets.yaml",
            "secrets.yml",
            "secrets.toml",
            ".htpasswd",
            "hosts.yml",
            "config.toml",
            "service-account.json",
        ]
        .contains(&name.as_str())
            && (name != "config.toml" || folder(&["blink", ".cargo"]))
            && (name != "hosts.yml" || folder(&["gh"]))
}

/// Whether a folder by this name holds other people's code.
pub(crate) fn is_dependency(name: &str) -> bool {
    DEPENDENCIES.contains(&name)
}

#[derive(Clone)]
struct Reader {
    /// The base branch, when that is read in place of the checkout.
    view: Option<Arc<View>>,
    cwd: PathBuf,
    root: PathBuf,
    main: PathBuf,
    home: Option<PathBuf>,
    /// Folders whose files are the person's, also when we work there.
    persons: Vec<PathBuf>,
    claude: bool,
    levels: Levels,
    file_bytes: u64,
    room: u64,
    approved: BTreeSet<String>,
    has_a_yes: bool,
    exclude: Vec<(GlobMatcher, Level)>,
    #[cfg(unix)]
    owners: Vec<u32>,
    /// Files by their true path, so that a link and its target count once.
    seen: HashSet<PathBuf>,
    /// The files whose imports are being read right now, each imported by the one before.
    open: Vec<PathBuf>,
    /// Texts, so that a copy counts once.
    texts: HashMap<String, PathBuf>,
    folders: HashSet<PathBuf>,
    rules: Vec<Rule>,
    out: Vec<InstructionFile>,
    held: Vec<HeldBack>,
    stamps: Vec<(PathBuf, Option<Stamp>)>,
    marks: u64,
}

/// A rule that waits for files.
#[derive(Clone)]
struct Rule {
    file: PathBuf,
    base: PathBuf,
    globs: Vec<GlobMatcher>,
}

/// Where a file was named.
#[derive(Clone, Copy)]
struct Step<'a> {
    level: Level,
    importer: Option<(&'a Path, u32)>,
    depth: usize,
}

impl Step<'_> {
    fn first(level: Level) -> Self {
        Self { level, importer: None, depth: 0 }
    }
}

/// What became of an import, for the words that replace it.
enum Read {
    Fine,
    Not(&'static str),
}

impl Reader {
    fn new(config: &Config) -> Self {
        let settings = config.settings();
        let project = config.read_project();
        let limits = &settings.instructions;
        let exclude = limits.exclude.iter().enumerate().filter_map(|(index, pattern)| {
            let level = config
                .origin(&format!("instructions.exclude.{index}"))
                .map_or(Level::User, |origin| origin.level);
            let pattern = if pattern.starts_with(['/', '*']) || Path::new(pattern).is_absolute() {
                pattern.clone()
            } else {
                format!("**/{pattern}")
            };
            Some((glob(&pattern).ok()?, level))
        });
        Self {
            view: config.view().cloned(),
            cwd: project.cwd.clone(),
            root: project.root.clone(),
            main: project.main.clone(),
            home: config.paths().home.clone(),
            persons: if config.view().is_none() { config.paths().persons() } else { Vec::new() },
            claude: settings.claude_files != Some(false),
            levels: config.levels(),
            file_bytes: limits.max_file_bytes.unwrap_or(FILE_BYTES),
            room: limits.max_total_bytes.unwrap_or(TOTAL_BYTES),
            approved: config.trust().approved.clone(),
            has_a_yes: config.trust().has_a_yes(),
            exclude: exclude.collect(),
            #[cfg(unix)]
            owners: owners(config),
            seen: HashSet::new(),
            open: Vec::new(),
            texts: HashMap::new(),
            folders: HashSet::new(),
            rules: Vec::new(),
            out: Vec::new(),
            held: Vec::new(),
            stamps: Vec::new(),
            marks: config.reload_marks(),
        }
    }

    fn start(&mut self, config: &Config, refuses: &Refuses) {
        for source in config.policy().sources() {
            if let Some(text) = &source.policy.instructions {
                let origin = Origin { level: Level::Company, file: PathBuf::from(&source.name), line: 0 };
                self.push(origin, None, text.len() as u64, text.clone(), Vec::new());
            }
        }
        for folder in config.paths().company.clone() {
            self.names(&folder, NAMES, Level::Company, refuses);
        }
        // A home folder can lie in the checkout of a pull request, whose author has no say here.
        let own = self.seen(&config.paths().config);
        self.names(&own, NAMES, Level::User, refuses);
        self.rules_in(&own.join("rules"), &self.root.clone(), Level::User, refuses);
        if let Some(home) = self.home.as_ref().filter(|_| self.claude).map(|home| self.seen(home)) {
            self.names(&home.join(".claude"), NAMES, Level::User, refuses);
            self.rules_in(&home.join(".claude/rules"), &self.root.clone(), Level::User, refuses);
        }
        for index in 0..config.settings().instructions.extra.len() {
            let Some(origin) = config.origin(&format!("instructions.extra.{index}")) else { continue };
            let pattern = &config.settings().instructions.extra[index];
            for file in self.extra(config, &origin, pattern) {
                let importer = (origin.file.as_path(), origin.line);
                self.file(&file, Step { importer: Some(importer), ..Step::first(origin.level) }, refuses);
            }
        }
        for folder in config.read_project().folders() {
            self.folder(&folder, refuses);
        }
    }

    /// Files of one entry of `instructions.extra`. A `*` stands for names in one folder.
    fn extra(&self, config: &Config, origin: &Origin, pattern: &str) -> Vec<PathBuf> {
        let path = self.seen(&config.paths().resolve(origin.base(), pattern));
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let (Some(folder), true) = (path.parent(), name.contains('*')) else { return vec![path] };
        let Ok(matcher) = glob(&name) else { return Vec::new() };
        let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
        let mut files: Vec<PathBuf> = entries
            .take(10_000)
            .flatten()
            .filter(|entry| matcher.is_match(entry.file_name()))
            .map(|entry| entry.path())
            .collect();
        files.sort();
        files
    }

    fn folder(&mut self, folder: &Path, refuses: &Refuses) {
        if !self.folders.insert(folder.into()) {
            return;
        }
        // Work in the home folder: what lies there is the person's own, and its `.claude` was read already.
        let is_persons = self.persons.iter().any(|own| own == folder);
        let level_of = |usual| if is_persons { Level::User } else { usual };
        let level = level_of(Level::Project);
        self.names(folder, NAMES, level, refuses);
        self.names(&folder.join(".blinkcode"), NAMES, level, refuses);
        self.rules_in(&folder.join(".blinkcode/rules"), folder, level, refuses);
        if self.claude {
            self.names(&folder.join(".claude"), NAMES, level, refuses);
            self.rules_in(&folder.join(".claude/rules"), folder, level, refuses);
        }
        self.names(folder, LOCAL_NAMES, level_of(Level::ProjectLocal), refuses);
        // Git ignores the person's own files, so a new worktree lacks them. The main folder's count
        // there, one by one, as long as the worktree has none.
        if self.main != self.root
            && let Ok(inside) = folder.strip_prefix(&self.root)
        {
            let main = self.main.join(inside);
            let missing: Vec<&str> =
                LOCAL_NAMES.iter().copied().filter(|name| !files::is_there(&folder.join(name))).collect();
            self.names(&main, &missing, Level::ProjectLocal, refuses);
        }
    }

    fn names(&mut self, folder: &Path, names: &[&str], level: Level, refuses: &Refuses) {
        // A folder that leads away as a whole is named with the skills and commands in it.
        if !self.levels.has(level) || self.away(folder, level).is_some() {
            return;
        }
        for name in names {
            let path = folder.join(name);
            let stamp = std::fs::symlink_metadata(&path).ok().filter(|_| files::is_there(&path));
            if stamp.is_none() {
                self.stamps.push((path, None));
                continue;
            }
            // Some systems find `agents.md` under this name too. All systems shall do the same.
            let is_link = stamp.is_some_and(|meta| meta.is_symlink());
            let other_case = |real: PathBuf| {
                real.file_name().is_some_and(|real| real != *name && real.eq_ignore_ascii_case(name))
            };
            if !is_link && files::canonical(&path).is_ok_and(other_case) {
                self.stamps.push((path, None));
                continue;
            }
            self.file(&path, Step::first(level), refuses);
        }
    }

    fn rules_in(&mut self, folder: &Path, base: &Path, level: Level, refuses: &Refuses) {
        let is_named = folder.parent().is_some_and(|around| self.away(around, level).is_some());
        if !self.levels.has(level) || is_named {
            return;
        }
        if self.away(folder, level).is_some() {
            self.file(folder, Step::first(level), refuses);
            return;
        }
        self.stamps.push((folder.into(), Stamp::of(folder)));
        for file in markdown_in(folder, RULES_DEPTH, !level.is_project() || self.has_a_yes) {
            self.rule(&file, base, level, refuses);
        }
    }

    /// A rule is an instruction file whose front matter can say which files it is for.
    fn rule(&mut self, file: &Path, base: &Path, level: Level, refuses: &Refuses) {
        let before = self.out.len();
        let room = self.room;
        self.file(file, Step::first(level), refuses);
        let Some(entry) = self.out.get_mut(before) else { return };
        let read = front::read(&entry.text);
        if let Some(fault) = &read.fault {
            entry.notes.push(format!(
                "Line {}: {} The rule is read as plain text, for all files.",
                fault.line, fault.message
            ));
            return;
        }
        let Some(node) = read.node else { return };
        let body = read.body.trim_start_matches('\n').to_owned();
        let mut check = Check::new(entry.origin.clone(), None);
        check.loose = true;
        let node = check.object(node, fields_of(&RuleHeader::SHAPE), "");
        let mut patterns = Vec::new();
        let mut asked = false;
        for key in ["paths", "globs"] {
            if let Some(Node { kind: Kind::List(items), .. }) = node.get(key) {
                asked = true;
                patterns.extend(items.iter().filter_map(|item| match &item.kind {
                    Kind::Text(text) => Some(text.clone()),
                    _ => None,
                }));
            }
        }
        let wrong = check.problems.iter().filter(|problem| problem.severity != Severity::Hint);
        entry.notes.extend(wrong.map(|problem| format!("Line {}: {}", problem.origin.line, problem.message)));
        entry.text = body;
        if !asked || entry.state != InstructionState::Loaded {
            return;
        }
        let mut globs = Vec::new();
        for pattern in &patterns {
            match rule_glob(pattern) {
                Ok(glob) => globs.push(glob),
                Err(why) => entry.notes.push(format!(
                    "The pattern `{}` can't be used: {why}. It matches nothing.",
                    clean(pattern)
                )),
            }
        }
        if patterns.is_empty() {
            entry.notes.push("The list of paths is empty, so this rule is never used.".into());
        }
        entry.paths = patterns;
        entry.state = InstructionState::Waiting;
        self.rules.push(Rule { file: file.into(), base: base.into(), globs });
        // It costs nothing before it is used. What it imports waits with it.
        self.room = room;
        let imports = self.out.split_off(before + 1);
        for import in imports {
            self.seen.retain(|seen| files::canonical(&import.origin.file).ok().as_ref() != Some(seen));
            self.texts.retain(|_, path| *path != import.origin.file);
        }
    }

    /// What a touched file brings with it.
    fn touch(
        &mut self,
        path: &Path,
        files: &mut [InstructionFile],
        refuses: &Refuses,
    ) -> Vec<InstructionFile> {
        let path = normal(&self.cwd.join(self.seen(path)));
        let mut ways = vec![path.clone()];
        // A new file isn't there yet, but its folder is.
        let real = files::canonical(&path)
            .ok()
            .or_else(|| Some(files::canonical(path.parent()?).ok()?.join(path.file_name()?)));
        ways.extend(real.filter(|real| *real != path));
        for way in &ways {
            let Ok(inside) = way.strip_prefix(&self.root) else { continue };
            if inside.components().any(|part| DEPENDENCIES.iter().any(|name| part.as_os_str() == *name)) {
                continue;
            }
            for folder in folders_between(&self.root, way.parent().unwrap_or(way)) {
                self.folder(&folder, refuses);
            }
        }
        let mut found = std::mem::take(&mut self.out);
        let is_for = |rule: &Rule| {
            ways.iter().any(|way| {
                let inside =
                    way.strip_prefix(&rule.base).map(|path| path.to_string_lossy().replace('\\', "/"));
                inside.is_ok_and(|inside| rule.globs.iter().any(|glob| glob.is_match(&inside)))
            })
        };
        let (used, waiting) = std::mem::take(&mut self.rules).into_iter().partition(is_for);
        self.rules = waiting;
        for rule in used {
            let there = files.iter_mut().chain(&mut found).find(|file| file.origin.file == rule.file);
            let Some(file) = there else { continue };
            file.state = InstructionState::Loaded;
            let mut file = file.clone();
            self.imports(&mut file, 0, refuses);
            let mut imports = std::mem::take(&mut self.out);
            if !found.iter().any(|there| there.origin.file == file.origin.file) {
                found.push(file);
            }
            found.append(&mut imports);
        }
        found
    }

    /// Whether this file was on the list before as a rule that waits.
    fn was_waiting(&self, file: &InstructionFile) -> bool {
        !file.paths.is_empty() && file.state == InstructionState::Loaded
    }

    /// Reads one file, and the files it imports behind it.
    fn file(&mut self, path: &Path, step: Step<'_>, refuses: &Refuses) -> Read {
        let origin =
            Origin { level: step.level, file: path.into(), line: step.importer.map_or(0, |(_, line)| line) };
        let mut entry = InstructionFile {
            origin,
            bytes: 0,
            tokens: 0,
            imported_by: step.importer.map(|(file, _)| file.into()),
            paths: Vec::new(),
            state: InstructionState::Loaded,
            notes: Vec::new(),
            text: String::new(),
            place: self.view.as_ref().map(|view| view.real(path)),
        };
        if self.out.len() >= MOST_FILES {
            return Read::Not("too many files");
        }
        // Decided by name alone, before the disk is touched.
        if step.level.is_project() && !self.is_inside(path) && !self.is_approved(path) {
            return self.hold(entry);
        }
        if holds_login(path) {
            return self.leave_out(
                entry,
                "It looks like a key or a login. Those are never read.",
                "a key or login is never read",
            );
        }
        if let Some(there) = self.away(path, step.level) {
            let why = format!("It leads to another computer, {}. {AWAY}", there.display());
            return self.leave_out(entry, &why, "it is on another computer");
        }
        self.stamps.push((path.into(), Stamp::of(path)));
        let real = match files::canonical(path) {
            Ok(real) => real,
            Err(_) => {
                let (why, told) = match files::read(path, 0) {
                    Err(Unread::Unusable(why)) => (format!("{UNREAD}: {why}."), "it can't be read"),
                    _ => ("There is no such file.".into(), "there is no such file"),
                };
                return self.leave_out(entry, &why, told);
            }
        };
        if holds_login(&real) {
            return self.leave_out(
                entry,
                "It is a link to a key or a login. Those are never read.",
                "a key or login is never read",
            );
        }
        if step.level.is_project() && !self.is_inside(&real) && !self.is_approved(&real) {
            entry.origin.file = real;
            return self.hold(entry);
        }
        if refuses(path) || refuses(&real) {
            return self.leave_out(entry, "Your rules refuse reading it.", "reading it is refused");
        }
        let inside = path.strip_prefix(&self.root).unwrap_or(path);
        let excluded = self.exclude.iter().any(|(glob, by)| {
            // A project can leave out its own files and never the person's.
            (!by.is_project() || step.level.is_project())
                && step.level != Level::Company
                && (glob.is_match(path) || glob.is_match(inside))
        });
        if excluded {
            return self.leave_out(entry, EXCLUDED, "it is left out");
        }
        if !self.seen.insert(real.clone()) {
            if step.importer.is_some()
                && step.depth > 0
                && step.importer.is_some_and(|(by, _)| files::canonical(by).is_ok_and(|by| by == real))
            {
                return self.leave_out(entry, "It imports itself.", "it is this file");
            }
            if step.depth > 0 && self.open.contains(&real) {
                let why = "The imports go round in a circle, so it is read once.";
                return self.leave_out(entry, why, "it was read already");
            }
            return Read::Fine;
        }
        #[cfg(unix)]
        if let Err(why) = self.owner(&real, &mut entry) {
            return self.leave_out(entry, &why, "it belongs to another user");
        }
        let content = match files::read(&real, self.file_bytes) {
            Ok(content) => content,
            Err(Unread::Missing) => {
                return self.leave_out(entry, "There is no such file.", "there is no such file");
            }
            Err(Unread::Unusable(why)) => {
                return self.leave_out(entry, &format!("{UNREAD}: {why}."), "it can't be read");
            }
        };
        entry.bytes = content.length;
        let bytes = if content.is_cut() { text::cut(&content.bytes) } else { &content.bytes };
        let (mut body, mut notes) = match text::decode(bytes) {
            Ok(decoded) => decoded,
            Err(why) => {
                return self.leave_out(entry, &format!("{}.", capital(&why)), "it is not a text file");
            }
        };
        entry.notes.append(&mut notes);
        body = text::without_comments(&body);
        let (shown, hidden) = text::show_hidden(&body);
        if hidden > 0 {
            entry.notes.push(format!(
                "It holds {hidden} characters that can't be seen. They are written out as `<U+…>`."
            ));
        }
        body = shown;
        if body.lines().any(|line| line.starts_with("<<<<<<< ")) {
            entry.notes.push("It holds an unsolved merge conflict (`<<<<<<<`).".into());
        }
        if body.trim().is_empty() {
            return Read::Fine;
        }
        if let Some(copy) = self.texts.get(&body) {
            let why = format!("It says the same as {}.", copy.display());
            return self.leave_out(entry, &why, "it says the same as another file");
        }
        if body.len() as u64 > self.room {
            let why = "There is no room: the instruction files together are too large. Shorten them, or raise `instructions.maxTotalBytes`.";
            return self.leave_out(entry, why, "there was no room for it");
        }
        self.room -= body.len() as u64;
        self.texts.insert(body.clone(), path.into());
        if content.is_cut() {
            let (shown, all) = (size(bytes.len() as u64), size(content.length));
            entry.notes.push(format!(
                "{CUT}{shown} of {all} are used. Shorten it, or raise `instructions.maxFileBytes`."
            ));
            let _ = write!(
                body,
                "\n[Only the first {shown} of {all} are shown here. Read the file for the rest.]\n"
            );
        }
        entry.text = body;
        let place = self.out.len();
        self.out.push(entry.clone());
        self.open.push(real);
        self.imports(&mut entry, step.depth, refuses);
        self.open.pop();
        entry.tokens = entry.text.len() as u64 / 4;
        self.out[place] = entry;
        Read::Fine
    }

    /// Reads what a file imports, and says in its text what could not be read.
    fn imports(&mut self, entry: &mut InstructionFile, depth: usize, refuses: &Refuses) {
        let text = std::mem::take(&mut entry.text);
        let mut out = String::with_capacity(text.len());
        let mut from = 0;
        let importer = entry.origin.file.clone();
        let folder = importer.parent().unwrap_or(Path::new("")).to_owned();
        for import in imports_in(&text) {
            let line = 1 + text[..import.at].bytes().filter(|byte| *byte == b'\n').count() as u32;
            let Some((path, end)) = self.find_import(&text, &import, &folder, entry, line) else { continue };
            let read = if depth + 1 > STEPS {
                entry.notes.push(format!(
                    "Line {line}: {} is left out, because imports lead more than {STEPS} steps away.",
                    path.display()
                ));
                Read::Not("imports lead too far away")
            } else {
                self.file(
                    &path,
                    Step { level: entry.origin.level, importer: Some((&importer, line)), depth: depth + 1 },
                    refuses,
                )
            };
            if let Read::Not(why) = read {
                out.push_str(&text[from..end]);
                let _ = write!(out, " (not loaded: {why})");
                from = end;
            }
        }
        out.push_str(&text[from..]);
        entry.text = out;
    }

    /// The file an `@` means and where its name ends, or `None` when it is no import.
    fn find_import(
        &self,
        text: &str,
        import: &Import,
        folder: &Path,
        entry: &mut InstructionFile,
        line: u32,
    ) -> Option<(PathBuf, usize)> {
        let name = import.name.as_str();
        if name.contains("://") || name.starts_with("//") || name.starts_with(r"\\") {
            entry.notes.push(format!(
                "Line {line}: `@{}` is an address and is not read. Only files can be imported.",
                clean(name)
            ));
            return None;
        }
        let path_of = |name: &str| {
            let rest = name.strip_prefix("~/").or_else(|| name.strip_prefix(r"~\"));
            match (rest, &self.home) {
                (Some(rest), Some(home)) => normal(&home.join(rest)),
                _ => normal(&folder.join(name)),
            }
        };
        let bare = name.trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '\'', '"', '*']);
        let end_of = |used: &str| import.end - (name.len() - used.len());
        // Files that may not be read are not even looked for.
        let level = entry.origin.level;
        let may_look = |path: &Path| {
            let is_known = !level.is_project() || self.is_inside(path) || self.is_approved(path);
            is_known && self.away(path, level).is_none()
        };
        for used in [name, bare] {
            let path = path_of(used);
            if may_look(&path) && !used.is_empty() && path.is_file() {
                return Some((path, end_of(used)));
            }
        }
        if bare.is_empty() || !is_file_name(bare) && !bare.contains(['/', '\\']) {
            return None;
        }
        // `@docs/My Notes.md`: the name goes on behind the space.
        if !import.quoted && may_look(&path_of(bare)) {
            let rest = text[import.end..].split('\n').next().unwrap_or_default();
            let ends = rest.match_indices(' ').map(|(at, _)| at).skip(1).chain([rest.len()]).take(6);
            for end in ends.filter(|end| *end > 0) {
                let longer = format!("{name}{}", &rest[..end]);
                let longer = longer.trim_end_matches(['.', ',', ';', ':', '!', '?', ')']);
                let path = path_of(longer);
                if longer.len() > name.len() && path.is_file() {
                    return Some((path, import.end + longer.len() - name.len()));
                }
            }
        }
        is_file_name(bare).then(|| (path_of(bare), end_of(bare)))
    }

    fn seen(&self, path: &Path) -> PathBuf {
        self.view.as_ref().map_or_else(|| path.to_owned(), |view| view.seen(path))
    }

    fn is_inside(&self, path: &Path) -> bool {
        path.starts_with(&self.root) || path.starts_with(&self.main)
    }

    /// Where a file or folder of a project leads on another computer, as long as nobody trusts the project.
    fn away(&self, path: &Path, level: Level) -> Option<PathBuf> {
        (level.is_project() && !self.has_a_yes).then(|| files::away(path)).flatten()
    }

    fn is_approved(&self, path: &Path) -> bool {
        self.approved.contains(&import_fingerprint(path))
    }

    fn hold(&mut self, mut entry: InstructionFile) -> Read {
        let path = &entry.origin.file;
        let by = entry.imported_by.clone().unwrap_or_else(|| path.clone());
        let login = holds_login(path);
        if !login && !self.held.iter().any(|held| held.name == path.to_string_lossy()) {
            self.held.push(HeldBack {
                kind: "imports".into(),
                name: path.to_string_lossy().into_owned(),
                what: format!("{} gives this file outside the project to the model", by.display()),
                origin: Origin { file: by, ..entry.origin.clone() },
                fingerprint: import_fingerprint(path),
                ..HeldBack::default()
            });
        }
        if login {
            return self.leave_out(
                entry,
                "It looks like a key or a login. Those are never read.",
                "a key or login is never read",
            );
        }
        entry.state = InstructionState::Held;
        self.out.push(entry);
        Read::Not("it is outside the project")
    }

    fn leave_out(&mut self, mut entry: InstructionFile, why: &str, told: &'static str) -> Read {
        entry.state = InstructionState::LeftOut(why.into());
        self.out.push(entry);
        Read::Not(told)
    }

    fn push(
        &mut self,
        origin: Origin,
        imported_by: Option<PathBuf>,
        bytes: u64,
        text: String,
        notes: Vec<String>,
    ) {
        let (text, _) = text::show_hidden(&text);
        if !text.trim().is_empty() {
            let tokens = text.len() as u64 / 4;
            self.out.push(InstructionFile {
                origin,
                bytes,
                tokens,
                imported_by,
                paths: Vec::new(),
                state: InstructionState::Loaded,
                notes,
                text,
                place: None,
            });
        }
    }

    /// On a shared computer another user could leave a file where we look.
    #[cfg(unix)]
    fn owner(&self, path: &Path, entry: &mut InstructionFile) -> Result<(), String> {
        use std::os::unix::fs::MetadataExt;
        let Ok(meta) = std::fs::metadata(path) else { return Ok(()) };
        if !self.owners.is_empty() && !self.owners.contains(&meta.uid()) {
            return Err("It belongs to another user of this computer.".into());
        }
        if meta.mode() & 0o002 != 0 {
            entry.notes.push("Every user of this computer can change it.".into());
        }
        Ok(())
    }
}

/// Us, the administrator, and whoever owns the project. Empty when we can't tell.
#[cfg(unix)]
fn owners(config: &Config) -> Vec<u32> {
    use std::os::unix::fs::MetadataExt;
    let owner = |path: &Path| std::fs::metadata(path).ok().map(|meta| meta.uid());
    let Some(us) = config.paths().home.as_deref().and_then(owner) else { return Vec::new() };
    if us == 0 {
        return Vec::new();
    }
    let root = &config.read_project().root;
    // A folder everybody may write to, such as `/tmp`, vouches for nobody.
    let shared = std::fs::metadata(root).is_ok_and(|meta| meta.mode() & 0o002 != 0);
    [Some(us), Some(0), owner(root).filter(|_| !shared)].into_iter().flatten().collect()
}

fn import_fingerprint(path: &Path) -> String {
    fingerprint("imports", &Node::new(Kind::Text(path.to_string_lossy().into_owned())))
}

struct Import {
    /// Where the `@` stands.
    at: usize,
    /// Where the name ends.
    end: usize,
    /// The name with `\ ` read as a space.
    name: String,
    quoted: bool,
}

/// Every `@name` in the text that could be an import: at the start of a word, not in code.
fn imports_in(text: &str) -> Vec<Import> {
    if !text.contains('@') {
        return Vec::new();
    }
    let code = text::code_ranges(text);
    let mut found = Vec::new();
    let mut code = code.iter().peekable();
    for (at, _) in text.match_indices('@') {
        while code.peek().is_some_and(|range| range.end <= at) {
            code.next();
        }
        let in_code = code.peek().is_some_and(|range| range.contains(&at));
        let fresh =
            text[..at].chars().next_back().is_none_or(|before| before.is_whitespace() || before == '(');
        if in_code || !fresh {
            continue;
        }
        let rest = &text[at + 1..];
        if let Some(inner) = rest.strip_prefix('"') {
            if let Some(end) = inner.find(['"', '\n']).filter(|end| inner[*end..].starts_with('"')) {
                found.push(Import { at, end: at + 1 + 1 + end + 1, name: inner[..end].into(), quoted: true });
            }
            continue;
        }
        let mut name = String::new();
        let mut end = at + 1;
        let mut letters = rest.char_indices().peekable();
        while let Some((_, letter)) = letters.next() {
            if letter == '\\' && letters.peek().is_some_and(|(_, next)| *next == ' ') {
                letters.next();
                name.push(' ');
                end += 2;
            } else if letter.is_whitespace() {
                break;
            } else {
                name.push(letter);
                end += letter.len_utf8();
            }
        }
        if !name.is_empty() {
            found.push(Import { at, end, name, quoted: name_has_space(text, at, end) });
        }
    }
    found
}

/// The files a text names with `@`, as written.
pub(crate) fn names_in(text: &str) -> Vec<String> {
    let bare = |name: &str| name.trim_end_matches(['.', ',', ';', ':', '!', '?', ')']).to_owned();
    let found = imports_in(text)
        .into_iter()
        .map(|import| if import.quoted { import.name } else { bare(&import.name) });
    found.filter(|name| !name.contains("://") && (is_file_name(name) || name.contains('/'))).collect()
}

fn name_has_space(text: &str, at: usize, end: usize) -> bool {
    text[at..end].contains("\\ ")
}

/// Whether a missing file by this name is worth a warning. `@types/node` is a package.
fn is_file_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    let drive = bytes.len() > 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/');
    let rooted = ["./", "../", "~/", "/", ".\\", "..\\", "~\\"].iter().any(|start| name.starts_with(start));
    let end = name
        .rsplit(['/', '\\'])
        .next()
        .and_then(|last| last.rsplit_once('.'))
        .map(|(_, end)| end.to_ascii_lowercase());
    let document =
        ["md", "mdx", "mdc", "markdown", "txt", "rst", "adoc", "json", "yaml", "yml", "toml", "env"];
    drive || rooted && name.len() > 3 || end.is_some_and(|end| document.contains(&end.as_str()))
}

/// Takes `.` and `..` out of a path without asking the disk.
pub(crate) fn normal(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// A glob as people know it from Git: `*` stays in one folder, `**` doesn't.
fn glob(pattern: &str) -> Result<GlobMatcher, String> {
    let ignore_case = cfg!(any(windows, target_os = "macos"));
    GlobBuilder::new(pattern)
        .literal_separator(true)
        .case_insensitive(ignore_case)
        .build()
        .map(|glob| glob.compile_matcher())
        .map_err(|error| error.kind().to_string())
}

/// `*.ts` is for every folder, `./src/*.ts` and `/src/*.ts` start beside the rules.
pub(crate) fn rule_glob(pattern: &str) -> Result<GlobMatcher, String> {
    let pattern = pattern.trim();
    if pattern.is_empty() {
        return Err("it is empty".into());
    }
    let anchored = pattern.trim_start_matches("./").trim_start_matches('/');
    let whole = if anchored.ends_with('/') { format!("{anchored}**") } else { anchored.to_owned() };
    glob(&if pattern.contains('/') { whole } else { format!("**/{whole}") })
}

/// Markdown files below a folder in a fixed order. Follows links, but no circle, and stops at a
/// depth. A link to another computer is followed only when `goes_away`.
pub(crate) fn markdown_in(folder: &Path, depth: usize, goes_away: bool) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    walk(folder, depth, goes_away, &mut seen, &mut found);
    found
}

fn walk(folder: &Path, depth: usize, goes_away: bool, seen: &mut HashSet<PathBuf>, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    if found.len() >= 10_000 || !files::canonical(folder).is_ok_and(|real| seen.insert(real)) {
        return;
    }
    let mut entries: Vec<_> = entries.take(20_000).flatten().collect();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        // `._x.md` and `.x.md.swp` are left behind by systems and editors.
        if name.starts_with('.') {
            continue;
        }
        let kind = entry.file_type().ok();
        let may_follow = || goes_away || files::away(&path).is_none();
        let is_folder = kind.is_some_and(|kind| kind.is_dir())
            || kind.is_some_and(|kind| kind.is_symlink()) && may_follow() && path.is_dir();
        if is_folder {
            if depth > 1 {
                walk(&path, depth - 1, goes_away, seen, found);
            }
        } else if name.ends_with(".md") && !name.eq_ignore_ascii_case("README.md") {
            found.push(path);
        }
    }
}

fn size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} bytes"),
        1024..1_048_576 => format!("{} KB", bytes / 1024),
        1_048_576..1_073_741_824 => format!("{} MB", bytes >> 20),
        _ => format!("{} GB", bytes >> 30),
    }
}

fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_logins_are_known_by_name() {
        for name in [
            ".env",
            "x/.env.local",
            "prod.env",
            ".ssh/config",
            "id_ed25519",
            "id_rsa.pub",
            "a/server.pem",
            ".netrc",
            ".aws/credentials",
            ".config/blink/config.toml",
            ".config/gh/hosts.yml",
        ] {
            assert!(holds_login(Path::new(name)), "{name}");
        }
        for name in [
            ".env.example",
            "docs/env.md",
            "id_mapping.md",
            "config.toml",
            "credentials.md",
            "docs/keys.md",
            "environment.txt",
        ] {
            assert!(!holds_login(Path::new(name)), "{name}");
        }
    }
}
