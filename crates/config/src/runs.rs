//! Which files of the project a command line runs.
//!
//! `bash guard.sh` is a harmless line until somebody changes `guard.sh`. So a yes to a line is
//! also a yes to the files behind it, with the content they had. This finds those files: the
//! program itself, the script of an interpreter, `package.json` and the script it names, and
//! what those scripts start or import in turn.
//!
//! It reads a line and never runs it, so it can't know everything. It rather takes a file too
//! many than one too few, and what it can't tell it says, for the question to the person.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use blinkcode_api::ScriptShell;

use crate::{
    HookHandler, McpEntry,
    by_name::{ByName, Looks, MANAGERS, is_of_python},
    check::clean,
    files,
    instructions::{is_dependency, normal},
    jsonc,
    project::{Project, folders_between},
};

const DEEPEST: usize = 8;
const MOST_FILES: usize = 300;
const MOST_NOTES: usize = 5;
/// A script that somebody wrote has fewer texts in quotes.
const MOST_TEXTS: usize = 3000;
/// Larger files are taken as a whole and not searched for more.
const SEARCHED: u64 = 1 << 20;

/// Words in front of the real program.
const WRAPPERS: &[&str] = &[
    "env",
    "command",
    "exec",
    "nohup",
    "time",
    "nice",
    "sudo",
    "timeout",
    "xargs",
    "caffeinate",
    "stdbuf",
    "setsid",
    "builtin",
];
const SHELLS: &[&str] = &["sh", "bash", "zsh", "dash", "ksh", "fish", "source", "."];
const INTERPRETERS: &[&str] = &[
    "node",
    "nodejs",
    "deno",
    "bun",
    "tsx",
    "ts-node",
    "python",
    "pypy",
    "py",
    "ruby",
    "perl",
    "php",
    "lua",
    "osascript",
    "pwsh",
    "powershell",
    "Rscript",
    "java",
    "groovy",
    "elixir",
    "swift",
    "cmd",
];
/// Options of interpreters that take a value which is no script.
const VALUED: &[&str] = &[
    "--max-old-space-size",
    "-W",
    "-X",
    "--env-file",
    "-I",
    "--inspect-port",
    "-ExecutionPolicy",
    "-cp",
    "-classpath",
    "--config",
    "-c",
];
/// Programs that run whatever a project file tells them, and the usual names of that file.
const RUNNERS: &[(&str, &[&str])] = &[
    ("make", &["GNUmakefile", "makefile", "Makefile"]),
    ("gmake", &["GNUmakefile", "makefile", "Makefile"]),
    ("just", &["justfile", "Justfile", ".justfile"]),
    ("task", &["Taskfile.yml", "Taskfile.yaml"]),
    ("rake", &["Rakefile"]),
    ("bundle", &["Gemfile"]),
    ("bundler", &["Gemfile"]),
    ("docker", &["compose.yaml", "compose.yml", "docker-compose.yml", "docker-compose.yaml", "Dockerfile"]),
    ("docker-compose", &["compose.yaml", "compose.yml", "docker-compose.yml", "docker-compose.yaml"]),
    ("cargo", &["Cargo.toml", "build.rs", ".cargo/config.toml"]),
    ("go", &["go.mod"]),
    ("gradle", &["build.gradle", "build.gradle.kts", "settings.gradle", "settings.gradle.kts"]),
    ("mvn", &["pom.xml"]),
    ("tox", &["tox.ini"]),
    ("nox", &["noxfile.py"]),
    ("pytest", &["conftest.py", "pyproject.toml", "pytest.ini"]),
    ("poetry", &["pyproject.toml"]),
    ("pipenv", &["Pipfile"]),
    ("hatch", &["pyproject.toml", "hatch.toml"]),
    ("pdm", &["pyproject.toml"]),
    ("composer", &["composer.json"]),
    ("npx", &[]),
    ("bunx", &[]),
    ("pnpx", &[]),
    ("pipx", &[]),
    ("lefthook", &["lefthook.yml"]),
    ("pre-commit", &[".pre-commit-config.yaml"]),
    ("turbo", &["turbo.json", "package.json"]),
    ("nx", &["nx.json", "package.json"]),
];
const ENDS_OF_PYTHON: &[&str] = &[".py", "/__init__.py"];
/// With one of these Bun runs code, and no script of a package.
const BUN_LIKE_NODE: &[&str] = &["-e", "--eval", "-p", "--print", "-r", "--require", "--import"];
/// Endings of files that hold code.
const CODE: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "fish",
    "js",
    "mjs",
    "cjs",
    "jsx",
    "ts",
    "mts",
    "cts",
    "tsx",
    "py",
    "rb",
    "pl",
    "php",
    "lua",
    "ps1",
    "psm1",
    "bat",
    "cmd",
    "mk",
    "jar",
    "exe",
    "dll",
    "so",
    "dylib",
    "node",
    "wasm",
    "R",
    "groovy",
    "swift",
    "exs",
    "scpt",
    "applescript",
];

/// What was found out about a command.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Runs {
    /// Files inside the project, or inside the plugin.
    pub files: BTreeSet<PathBuf>,
    /// What can't be told, in words for the person.
    pub unclear: BTreeSet<String>,
    /// Programs that look around in the folder they start in, such as `npx thing` for `thing`.
    pub by_name: Vec<ByName>,
    /// Files of the project that the line doesn't name: a program from elsewhere starts them, such as a script in the
    /// person's home.
    pub taken: BTreeSet<PathBuf>,
}

impl Runs {
    /// Counts among the files what the line doesn't name, too.
    pub fn take_by_name(&mut self, project: Option<&Path>, is_trusted: bool) {
        self.taken.extend(self.by_name.iter().flat_map(|one| one.taken(project, is_trusted)));
        self.taken.retain(|file| !self.files.contains(file));
        self.files.extend(self.taken.iter().cloned());
    }
}

/// How the shell of a line reads it. What a person looks at has to be what runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reads {
    Posix,
    PowerShell,
    /// A `\` is part of a path there.
    Cmd,
}

/// As the shell of the system does, which runs helpers and the scripts of `package.json`.
impl Default for Reads {
    fn default() -> Self {
        if cfg!(windows) { Self::Cmd } else { Self::Posix }
    }
}

impl Reads {
    /// A line of a hook or of the status line. `asked` is the shell that stands beside it.
    pub fn script(asked: Option<&str>) -> Self {
        if ScriptShell::of(asked).is_powershell() { Self::PowerShell } else { Self::Posix }
    }

    /// What a program of this name reads.
    fn by(shell: &str) -> Self {
        match shell {
            "cmd" => Self::Cmd,
            "pwsh" | "powershell" => Self::PowerShell,
            _ => Self::Posix,
        }
    }
}

/// A command as a hook, a server or the status line has it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Line {
    pub text: String,
    /// With arguments no shell reads the text.
    pub args: Option<Vec<String>>,
    pub reads: Reads,
    /// The folder a server asks to start in, from the root of the project.
    pub folder: Option<String>,
}

pub(crate) fn lines_of_hook(handler: &HookHandler) -> Vec<Line> {
    let text = handler.command.clone();
    let reads = Reads::script(handler.shell.as_deref());
    text.map(|text| Line { text, args: handler.args.clone(), reads, folder: None }).into_iter().collect()
}

pub(crate) fn lines_of_server(entry: &McpEntry) -> Vec<Line> {
    let own = entry.command.clone().map(|text| Line {
        text,
        args: Some(entry.args.clone()),
        folder: entry.cwd.clone(),
        ..Line::default()
    });
    let helper = entry.headers_helper.clone().map(|text| Line { text, ..Line::default() });
    own.into_iter().chain(helper).chain(entry.env.values().map(|value| line_of_variable(value))).collect()
}

pub(crate) fn line_of_status(text: &str) -> Line {
    Line { text: text.into(), reads: Reads::script(None), ..Line::default() }
}

/// `NODE_OPTIONS=--require ./x.js` and `BASH_ENV=./x.sh` run a file with every program.
pub(crate) fn line_of_variable(value: &str) -> Line {
    let words = value.split([' ', ':', ';', ',']).filter(|word| !word.is_empty()).map(str::to_owned);
    Line { text: "a variable".into(), args: Some(words.collect()), ..Line::default() }
}

/// Finds what some lines run when they are started in one of `folders`.
pub(crate) fn find(
    lines: &[Line],
    project: &Project,
    plugin: Option<&Path>,
    home: Option<&Path>,
    folders: &[PathBuf],
) -> Runs {
    let mut finder = Finder { home, ..Finder::new(project, plugin) };
    for line in lines {
        let own = line.folder.as_ref().map(|own| normal(&project.root.join(own)));
        let all: BTreeSet<&PathBuf> = folders.iter().chain(&own).collect();
        for folder in all {
            finder.names.clear();
            match &line.args {
                Some(args) => {
                    let words = std::iter::once(&line.text).chain(args);
                    let words = words.map(|word| finder.expand(word, folder)).collect::<Vec<_>>();
                    finder.program(&words, folder, 0);
                }
                None => finder.shell(&line.text, folder, 0, line.reads),
            }
        }
    }
    let mut out = finder.out;
    while out.unclear.len() > MOST_NOTES {
        out.unclear.pop_last();
    }
    out
}

/// The script a line starts with, when there is none. Only what can be told without running anything: a
/// program named without a folder is somewhere in `PATH`.
pub(crate) fn missing(
    line: &Line,
    project: &Project,
    plugin: Option<&Path>,
    home: Option<&Path>,
) -> Option<PathBuf> {
    // No shell reads arguments, so nobody knows the home folder in them.
    let home = home.filter(|_| line.args.is_none());
    let names = home.map(|home| ("HOME".to_owned(), home.display().to_string())).into_iter().collect();
    let mut finder = Finder { names, ..Finder::new(project, plugin) };
    let folder = &project.cwd;
    let words: Vec<Word> = match &line.args {
        Some(args) => {
            std::iter::once(&line.text).chain(args).map(|word| finder.expand(word, folder)).collect()
        }
        None => {
            let first = finder.commands(&line.text, folder, 0, line.reads).into_iter().next()?;
            finder.unwrapped(first, line.reads)
        }
    };
    let program = plain_name(&words.first()?.text);
    let is_given_one = SHELLS.contains(&program) || INTERPRETERS.contains(&program);
    let script = words.get(usize::from(is_given_one)).filter(|word| !word.open)?;
    let is_path = script.text.contains(['/', '\\'])
        || is_given_one && !script.text.starts_with('-') && Path::new(&script.text).extension().is_some();
    // A folder of the Bash of Git itself.
    if cfg!(windows) && script.text.starts_with('/') {
        return None;
    }
    let path = match (script.text.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => folder.join(&script.text),
    };
    let is_gone = || {
        files::away(&path).is_none()
            && path.metadata().is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
    };
    (is_path && !script.text.starts_with('-') && is_gone()).then_some(path)
}

/// The Bash of Git writes `/c/work/x.sh` for `C:\work\x.sh`.
fn of_windows(text: String) -> String {
    let mut letters = text.chars();
    match (letters.next(), letters.next(), letters.next()) {
        (Some('/'), Some(drive), Some('/')) if drive.is_ascii_alphabetic() => {
            format!("{drive}:/{}", letters.as_str())
        }
        _ => text,
    }
}

/// `python` for `/usr/bin/python3.12`.
fn plain_name(program: &str) -> &str {
    let name = program.rsplit(['/', '\\']).next().unwrap_or_default();
    let name = name.strip_suffix(".exe").or_else(|| name.strip_suffix(".cmd")).unwrap_or(name);
    let plain = name.trim_end_matches(|letter: char| letter.is_ascii_digit() || letter == '.');
    if plain.is_empty() { name } else { plain }
}

#[derive(Debug, Clone, Default)]
struct Word {
    text: String,
    /// Part of it is known only when it runs.
    open: bool,
    /// It is a file that the program reads as its input.
    is_input: bool,
}

impl Word {
    fn of(text: &str) -> Self {
        Self { text: text.to_owned(), ..Self::default() }
    }
}

struct Finder<'a> {
    project: &'a Project,
    plugin: Option<&'a Path>,
    /// The person's. Only a shell fills it in.
    home: Option<&'a Path>,
    /// The script being read, for `$0`.
    script: Option<PathBuf>,
    /// Variables a script sets to something that can be told.
    names: Vec<(String, String)>,
    /// The line or script being read. Code for a program that reads its input stands in it, too.
    source: String,
    /// What is read lies neither in the project nor in the plugin, and is the person's.
    is_elsewhere: bool,
    /// Files that were read already, each with the folder that what it starts was looked for in.
    read: BTreeSet<(PathBuf, PathBuf)>,
    out: Runs,
}

impl<'a> Finder<'a> {
    fn new(project: &'a Project, plugin: Option<&'a Path>) -> Self {
        Self {
            project,
            plugin,
            home: None,
            script: None,
            names: Vec::new(),
            source: String::new(),
            is_elsewhere: false,
            read: BTreeSet::new(),
            out: Runs::default(),
        }
    }

    /// Where a word leads that stands for a file.
    fn place(&self, folder: &Path, word: &str) -> PathBuf {
        match (word.strip_prefix("~/"), self.home) {
            (Some(rest), Some(home)) => home.join(rest),
            _ => folder.join(word),
        }
    }

    fn looks(&mut self, folder: &Path, looks: Looks) {
        let one = ByName { folder: folder.to_owned(), looks };
        if !self.out.by_name.contains(&one) {
            self.out.by_name.push(one);
        }
    }
}

impl Finder<'_> {
    fn unclear(&mut self, note: String) {
        self.out.unclear.insert(note);
    }

    /// Reads a line, or a whole script, as a shell would.
    fn shell(&mut self, text: &str, folder: &Path, depth: usize, reads: Reads) {
        if depth > DEEPEST {
            self.unclear("These scripts call each other too many times to check them all".into());
            return;
        }
        let mut folder = folder.to_owned();
        let outer = std::mem::replace(&mut self.source, text.to_owned());
        for command in self.commands(text, &folder, depth, reads) {
            let words = self.unwrapped(command, reads);
            let Some(first) = words.first() else { continue };
            if matches!(first.text.as_str(), "cd" | "pushd" | "Set-Location") {
                match words.iter().skip(1).find(|word| !word.text.starts_with('-')) {
                    Some(to) if !to.open => folder = normal(&folder.join(&to.text)),
                    _ => self.unclear("The destination folder isn't known until the command runs".into()),
                }
                continue;
            }
            self.program(&words, &folder, depth);
        }
        self.source = outer;
    }

    /// Splits text into commands and their words. What stands in `$(…)` is read on its own.
    fn commands(&mut self, text: &str, folder: &Path, depth: usize, reads: Reads) -> Vec<Vec<Word>> {
        let mut commands = vec![Vec::new()];
        let mut word: Option<Word> = None;
        let mut quote = None;
        let mut skip_next = false;
        let mut input_next = false;
        let letters: Vec<char> = text.chars().collect();
        let mut at = 0;
        let end_word =
            |word: &mut Option<Word>, commands: &mut Vec<Vec<Word>>, skip: &mut bool, input: &mut bool| {
                if let Some(word) = word.take()
                    && !std::mem::take(skip)
                    && let Some(last) = commands.last_mut()
                {
                    last.push(Word { is_input: std::mem::take(input), ..word });
                }
            };
        while at < letters.len() {
            let letter = letters[at];
            at += 1;
            match (quote, letter) {
                (Some('\''), '\'') | (Some('"'), '"') => quote = None,
                (Some('\''), _) => word.get_or_insert_default().text.push(letter),
                (None, '\'' | '"') => {
                    quote = Some(letter);
                    word.get_or_insert_default();
                }
                (_, '\\') if reads == Reads::Posix || letter == '\\' && letters.get(at) == Some(&'\n') => {
                    if let Some(next) = letters.get(at).filter(|next| **next != '\n') {
                        word.get_or_insert_default().text.push(*next);
                    }
                    at += 1;
                }
                (_, '$') if letters.get(at) == Some(&'(') => {
                    let inner = until_closing(&letters, at + 1);
                    at = (at + 2 + inner.chars().count()).min(letters.len());
                    self.inner(&inner, folder, depth, word.get_or_insert_default(), reads);
                }
                // Not in `cmd`, where it is only a sign. One file too many is better than one too few.
                (_, '`') if reads != Reads::PowerShell => {
                    let inner: String = letters[at..].iter().take_while(|letter| **letter != '`').collect();
                    at = (at + 1 + inner.chars().count()).min(letters.len());
                    self.inner(&inner, folder, depth, word.get_or_insert_default(), reads);
                }
                (_, '$') => {
                    let (name, length) = variable(&letters[at..], reads);
                    at += length;
                    let value = self.variable(&name, folder);
                    let word = word.get_or_insert_default();
                    match value {
                        Some(value) => word.text.push_str(&value),
                        None if name.is_empty() => word.text.push('$'),
                        None => word.open = true,
                    }
                }
                (Some(_), _) => word.get_or_insert_default().text.push(letter),
                (None, '#') if word.is_none() => {
                    while at < letters.len() && letters[at] != '\n' {
                        at += 1;
                    }
                }
                (None, ';' | '\n' | '&' | '|' | '(' | ')') => {
                    end_word(&mut word, &mut commands, &mut skip_next, &mut input_next);
                    skip_next = false;
                    self.assign(&mut commands, &None);
                    commands.push(Vec::new());
                }
                (None, '>') => {
                    // Where output goes is not run, and neither is the `2` in `2>`.
                    if word
                        .as_ref()
                        .is_some_and(|word| word.text.chars().all(|letter| letter.is_ascii_digit()))
                    {
                        word = None;
                    }
                    end_word(&mut word, &mut commands, &mut skip_next, &mut input_next);
                    while matches!(letters.get(at), Some('>' | '&' | '|')) {
                        at += 1;
                    }
                    skip_next = true;
                }
                (None, '<') => {
                    end_word(&mut word, &mut commands, &mut skip_next, &mut input_next);
                    // `<< EOF` only says where the text ends, and `<<< text` is the text.
                    let is_text = letters.get(at) == Some(&'<');
                    while matches!(letters.get(at), Some('<')) || is_text && letters.get(at) == Some(&'-') {
                        at += 1;
                    }
                    (skip_next, input_next) = (is_text, !is_text);
                }
                (None, letter) if letter.is_whitespace() => {
                    end_word(&mut word, &mut commands, &mut skip_next, &mut input_next)
                }
                (None, _) => word.get_or_insert_default().text.push(letter),
            }
            self.assign(&mut commands, &word);
        }
        end_word(&mut word, &mut commands, &mut skip_next, &mut input_next);
        self.assign(&mut commands, &None);
        commands.retain(|command| !command.is_empty());
        if cfg!(windows) && reads == Reads::Posix {
            for word in commands.iter_mut().flatten() {
                word.text = of_windows(std::mem::take(&mut word.text));
            }
        }
        commands
    }

    /// Remembers `DIR=/some/path`, which many scripts use to find the others.
    fn assign(&mut self, commands: &mut [Vec<Word>], open: &Option<Word>) {
        let Some(command) = commands.last_mut().filter(|_| open.is_none()) else { return };
        if let [word] = &command[..]
            && let Some((name, value)) = assignment(&word.text)
        {
            self.names.retain(|(known, _)| known != name);
            if !word.open {
                self.names.push((name.to_owned(), value.to_owned()));
            }
            command.clear();
        }
    }

    /// `$(…)`: what can be worked out is put in its place, and what it runs counts too.
    fn inner(&mut self, inner: &str, folder: &Path, depth: usize, word: &mut Word, reads: Reads) {
        let trimmed = inner.trim();
        let (start, wants_folder) = match trimmed
            .strip_suffix("pwd")
            .or_else(|| trimmed.strip_suffix("pwd -P"))
        {
            Some(start) => (start.trim_end().trim_end_matches("&&").trim_end().trim_end_matches(';'), true),
            None => (trimmed, false),
        };
        let commands =
            if depth < DEEPEST { self.commands(start, folder, depth + 1, reads) } else { Vec::new() };
        let text = |word: &Word| (!word.open).then(|| word.text.clone());
        let last =
            |words: &Vec<Word>| words.iter().skip(1).rfind(|word| !word.text.starts_with('-')).and_then(text);
        let value = match &commands[..] {
            [] if wants_folder => Some(folder.display().to_string()),
            [words] if wants_folder && words[0].text == "cd" => {
                last(words).map(|to| normal(&folder.join(to)).display().to_string())
            }
            [words] if words[0].text == "dirname" => last(words)
                .map(|path| Path::new(&path).parent().unwrap_or(Path::new("")).display().to_string()),
            [words] if matches!(words[0].text.as_str(), "realpath" | "readlink" | "echo") => last(words),
            [words]
                if words.iter().map(|word| word.text.as_str()).eq([
                    "git",
                    "rev-parse",
                    "--show-toplevel",
                ]) =>
            {
                Some(self.project.root.display().to_string())
            }
            _ => None,
        };
        match value {
            Some(value) => word.text.push_str(&value),
            None => {
                word.open = true;
                self.shell(inner, folder, depth + 1, reads);
            }
        }
    }

    fn variable(&self, name: &str, folder: &Path) -> Option<String> {
        if let Some((_, value)) = self.names.iter().find(|(known, _)| known == name) {
            return Some(value.clone());
        }
        let path = |path: &Path| Some(path.display().to_string());
        match name {
            "CLAUDE_PROJECT_DIR" | "BLINKCODE_PROJECT_DIR" => path(&self.project.root),
            "HOME" if self.home.is_some() => path(self.home?),
            "CLAUDE_PLUGIN_ROOT" | "BLINKCODE_PLUGIN_ROOT" => path(self.plugin?),
            "PWD" => path(folder),
            "0" | "BASH_SOURCE" | "BASH_SOURCE[0]" => path(self.script.as_deref()?),
            "0%/*" | "BASH_SOURCE%/*" | "BASH_SOURCE[0]%/*" => path(self.script.as_deref()?.parent()?),
            _ => None,
        }
    }

    /// Fills in the variables of a word that no shell reads.
    fn expand(&mut self, word: &str, folder: &Path) -> Word {
        let mut out = Word::default();
        let mut rest = word;
        while let Some(at) = rest.find("${") {
            let end = rest[at..].find('}').map_or(rest.len(), |end| at + end);
            out.text.push_str(&rest[..at]);
            let name = rest[at + 2..end].split(":-").next().unwrap_or_default();
            // Nobody but a shell knows the home folder.
            match self.variable(name, folder).filter(|_| name != "HOME") {
                Some(value) => out.text.push_str(&value),
                None => out.open = true,
            }
            rest = rest.get(end + 1..).unwrap_or_default();
        }
        out.text.push_str(rest);
        out
    }

    /// Takes away `if`, `A=b`, `env`, `timeout 5` and the like, down to the program.
    fn unwrapped(&mut self, mut words: Vec<Word>, reads: Reads) -> Vec<Word> {
        loop {
            let Some(first) = words.first() else { return words };
            let text = first.text.as_str();
            let keyword = matches!(
                text,
                "if" | "then"
                    | "else"
                    | "elif"
                    | "do"
                    | "while"
                    | "until"
                    | "!"
                    | "{"
                    | "}"
                    | "fi"
                    | "done"
                    | "esac"
            );
            if keyword
                || reads == Reads::PowerShell && text == "&"
                || !first.open && assignment(text).is_some()
            {
                words.remove(0);
            } else if WRAPPERS.contains(&text) {
                words.remove(0);
                while words.first().is_some_and(|word| {
                    word.text.starts_with('-')
                        || word.text.starts_with(|letter: char| letter.is_ascii_digit())
                        || assignment(&word.text).is_some()
                }) {
                    words.remove(0);
                }
            } else {
                return words;
            }
        }
    }

    /// One program with its arguments.
    fn program(&mut self, words: &[Word], folder: &Path, depth: usize) {
        let Some(first) = words.first() else { return };
        if first.open {
            self.unclear(format!(
                "The full program name `{}…` isn't known until the command runs",
                clean(&first.text)
            ));
            return;
        }
        let plain = plain_name(&first.text);
        if first.text.contains(['/', '\\']) {
            self.file(&self.place(folder, &first.text), folder, depth);
        }
        let args = &words[1..];
        let known = || args.iter().filter(|arg| !arg.open).map(|arg| arg.text.clone());
        if plain == "uv" {
            self.uv(args, folder, depth);
        } else if MANAGERS.contains(&plain) {
            self.looks(folder, Looks::ForPackage { runner: plain.to_owned(), args: known().collect() });
            self.behind_a_manager(args, folder, depth);
        } else if matches!(plain, "R" | "Rscript") && !known().any(|arg| arg == "--vanilla") {
            // `Rscript` brings nothing back that an earlier session left.
            let restores = plain == "R" && !known().any(|arg| arg.starts_with("--no-restore"));
            self.looks(folder, Looks::ForR { restores });
        } else if plain == "uvx" {
            self.behind_a_manager(args, folder, depth);
        } else if matches!(plain, "tsx" | "ts-node") {
            // `ts-node` goes by the settings beside a script, unless it runs none.
            let here = |arg: String| {
                matches!(
                    arg.as_str(),
                    "-e" | "--eval" | "-p" | "--print" | "-pe" | "--cwdMode" | "--cwd-mode" | "--cwd"
                )
            };
            if plain == "tsx" || known().any(here) || !known().any(|arg| !arg.starts_with('-')) {
                self.looks(folder, Looks::ForSettings(&["tsconfig.json"]));
            }
        } else if matches!(plain, "lua" | "luajit") {
            self.looks(
                folder,
                Looks::ForLua(
                    known()
                        .flat_map(|arg| {
                            [vec![arg.trim_start_matches("-l").to_owned()], quoted(&arg)].concat()
                        })
                        .collect(),
                ),
            );
        }
        // Code among the arguments counts for every program: `eslint -c ./rules.js`.
        for arg in args.iter().filter(|arg| !arg.open) {
            let value = arg.text.rsplit_once('=').map_or(arg.text.as_str(), |(_, value)| value);
            for value in [arg.text.as_str(), value] {
                let path = self.place(folder, value);
                if !value.starts_with('-') && files::may_be_file(&path) && holds_code(&path) {
                    self.file(&path, folder, depth);
                }
            }
        }
        if SHELLS.contains(&plain) || matches!(plain, "cmd" | "eval" | "pwsh" | "powershell") {
            self.shell_program(plain, args, folder, depth);
        } else if matches!(plain, "npm" | "pnpm" | "yarn" | "bun")
            && !(plain == "bun" && args.iter().any(|arg| BUN_LIKE_NODE.contains(&arg.text.as_str())))
            && self.package_script(plain, args, folder, depth)
        {
        } else if INTERPRETERS.contains(&plain) {
            self.interpreter(plain, args, folder, depth);
        } else if let Some((_, usual)) = RUNNERS.iter().find(|(known, _)| *known == plain) {
            for file in usual.iter() {
                for place in folders_between(&self.project.root, folder) {
                    self.file(&place.join(file), folder, depth);
                }
            }
            for pair in args
                .windows(2)
                .filter(|pair| matches!(pair[0].text.as_str(), "-f" | "--file" | "-C" | "--directory"))
            {
                self.file(&folder.join(&pair[1].text), folder, depth);
            }
            self.unclear(format!("`{plain}` can run any code from this project or its packages"));
        }
    }

    fn shell_program(&mut self, name: &str, args: &[Word], folder: &Path, depth: usize) {
        let powershell = matches!(name, "pwsh" | "powershell");
        let inline = |arg: &Word| match name {
            // `cmd //c` in the Bash of Git, which takes `/c` for a path.
            "cmd" => ["/c", "/k", "//c", "//k"].iter().any(|flag| arg.text.eq_ignore_ascii_case(flag)),
            "eval" => true,
            _ if powershell => arg.text.to_ascii_lowercase().starts_with("-c"),
            // Also as part of `-lc`.
            _ => arg.text.starts_with('-') && !arg.text.starts_with("--") && arg.text.contains('c'),
        };
        if let Some(at) = args.iter().position(inline) {
            let rest = if name == "eval" { args } else { &args[at + 1..] };
            if rest.iter().any(|arg| arg.open) {
                self.unclear("Some shell input isn't known until the command runs".into());
            }
            let text = rest.iter().map(|arg| arg.text.as_str());
            let text = if matches!(name, "cmd" | "eval") || powershell {
                text.collect::<Vec<_>>().join(" ")
            } else {
                text.take(1).collect()
            };
            self.shell(&text, folder, depth + 1, Reads::by(name));
            return;
        }
        let option = |arg: &&Word| !arg.text.starts_with('-') && !arg.text.starts_with('+');
        match args.iter().find(option) {
            Some(script) if script.open => {
                self.unclear("The script name isn't known until the command runs".into())
            }
            Some(script) => self.file(&self.place(folder, &script.text), folder, depth),
            None if !args.is_empty() || matches!(name, "sh" | "bash" | "zsh") => {
                self.unclear("The shell runs commands from standard input".into());
            }
            None => {}
        }
    }

    /// `npx tsx x.ts` runs `tsx`, with all that one looks for.
    fn behind_a_manager(&mut self, args: &[Word], folder: &Path, depth: usize) {
        let is_program =
            |word: &&Word| INTERPRETERS.contains(&plain_name(&word.text)) || plain_name(&word.text) == "uv";
        let at = args.iter().position(|word| is_program(&word));
        if let Some(at) = at.filter(|_| depth < DEEPEST) {
            self.program(&args[at..], folder, depth + 1);
        }
    }

    /// `uv run` takes the project and its `.venv`, with all that Python loads from there, and then runs what stands
    /// behind it. For a script that names its own packages in its head it only looks for a Python, and begins with
    /// the one in a `.venv`.
    fn uv(&mut self, args: &[Word], folder: &Path, depth: usize) {
        const WITH_VALUE: &[&str] = &[
            "--with",
            "--with-editable",
            "--with-requirements",
            "--extra",
            "--no-extra",
            "--group",
            "--no-group",
            "--only-group",
            "--env-file",
            "--index",
            "--default-index",
            "--index-url",
            "-i",
            "--extra-index-url",
            "--find-links",
            "-f",
            "--python",
            "-p",
            "--package",
            "--project",
            "--directory",
            "--config-file",
            "--cache-dir",
            "--link-mode",
            "--resolution",
            "--prerelease",
            "--index-strategy",
            "--keyring-provider",
            "--color",
            "--refresh-package",
            "--upgrade-package",
            "-P",
            "--reinstall-package",
            "--config-setting",
            "-C",
            "--no-build-package",
            "--no-binary-package",
            "--exclude-newer",
        ];
        let whole = Looks::ForUv { in_project: true };
        let Some(run) = args.iter().position(|arg| arg.text == "run").filter(|_| depth < DEEPEST) else {
            // `uv tool run` is `uvx`.
            if args.first().is_some_and(|arg| arg.text == "tool") {
                return self.behind_a_manager(args, folder, depth);
            }
            return self.looks(folder, whole);
        };
        let mut rest = &args[run + 1..];
        let (mut is_module, mut is_script) = (false, false);
        while let Some(option) = rest.first().filter(|word| word.text.starts_with('-') && word.text != "-") {
            is_module |= matches!(option.text.as_str(), "-m" | "--module");
            is_script |= matches!(option.text.as_str(), "-s" | "--script");
            rest =
                rest.get(1 + usize::from(WITH_VALUE.contains(&option.text.as_str()))..).unwrap_or_default();
        }
        let Some(first) = rest.first() else { return self.looks(folder, whole) };
        let path = self.place(folder, &first.text);
        let is_script = is_script || path.extension().is_some_and(|end| end == "py" || end == "pyw");
        if is_script && !first.open && has_own_packages(&path) {
            self.looks(folder, Looks::ForUv { in_project: false });
            return self.file(&path, folder, depth);
        }
        self.looks(folder, whole);
        let of_python = |more: &[&str]| -> Vec<Word> {
            let more = more.iter().map(|text| Word::of(text));
            std::iter::once(Word::of("python")).chain(more).chain(rest.iter().cloned()).collect()
        };
        match first.text.as_str() {
            _ if is_module => self.program(&of_python(&["-m"]), folder, depth + 1),
            "-" => self.program(&of_python(&[]), folder, depth + 1),
            _ if is_script => self.program(&of_python(&[]), folder, depth + 1),
            _ => self.program(rest, folder, depth + 1),
        }
    }

    /// Python has the folder it starts in before everything of its own, unless it runs a script: that has its own.
    fn python(&mut self, args: &[Word], folder: &Path, depth: usize) {
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let Some(options) = arg.text.strip_prefix('-').filter(|options| !options.is_empty()) else {
                if arg.open {
                    self.unclear("The script name isn't known until the command runs".into());
                } else if arg.text != "-" {
                    self.file_or_import(&arg.text, folder, depth);
                    if !arg.is_input {
                        return;
                    }
                }
                break;
            };
            if options.starts_with('-') {
                continue;
            }
            // `-uc code` is `-u -c code`, and what follows a letter with a value is that value.
            for (at, letter) in options.char_indices() {
                if matches!(letter, 'I' | 'P') {
                    return;
                }
                if !matches!(letter, 'c' | 'm' | 'W' | 'X') {
                    continue;
                }
                let rest = &options[at + 1..];
                let value = if rest.is_empty() {
                    args.next().cloned()
                } else {
                    Some(Word { text: rest.into(), ..arg.clone() })
                };
                match (letter, value) {
                    ('c', Some(code)) => {
                        // What only the shell knows can import anything.
                        if code.open {
                            self.looks(folder, Looks::ForPython(None));
                        }
                        return self.python_code(&code.text, folder, depth);
                    }
                    ('m', Some(module)) if !module.open => {
                        self.python_module(&module.text, folder, depth);
                        let first = module.text.split('.').next().unwrap_or_default();
                        // Nobody knows what somebody else's program imports.
                        let names = is_of_python(first).then(Vec::new);
                        return self.looks(folder, Looks::ForPython(names));
                    }
                    ('m', _) => {
                        self.unclear("The module name isn't known until the command runs".into());
                        return self.looks(folder, Looks::ForPython(None));
                    }
                    _ => {}
                }
                break;
            }
        }
        // It reads its code from its input.
        self.looks(folder, Looks::ForPython(None));
    }

    fn python_code(&mut self, code: &str, folder: &Path, depth: usize) {
        // Also `import a; import b`.
        let imports = imports_of("python", &code.replace(';', "\n"));
        imports.iter().for_each(|import| self.import_with(import, folder, folder, depth, ENDS_OF_PYTHON));
        let is_known = |import: &String| is_of_python(import.split('/').next().unwrap_or_default());
        let words = code.split(|letter: char| !letter.is_alphanumeric() && letter != '_');
        let words = words.filter(|word| !word.is_empty()).map(str::to_owned).collect();
        self.looks(folder, Looks::ForPython(imports.iter().all(is_known).then_some(words)));
        self.started_by(code, folder, depth);
    }

    /// Commands that code starts stand in it as text: `execSync("npx x")`, or `run(["npx", "x"])`.
    fn started_by(&mut self, code: &str, folder: &Path, depth: usize) {
        if depth > DEEPEST {
            return;
        }
        let outer = std::mem::replace(&mut self.is_elsewhere, true);
        // `include 'x.php'`, or `exec(open('x.py').read())`.
        for path in quoted(code).iter().map(|text| folder.join(text)) {
            if self.is_ours(&path) && holds_code(&path) {
                self.file(&path, folder, depth);
            }
        }
        let texts = texts_in(code);
        for (at, (text, _)) in texts.iter().enumerate() {
            let first = plain_name(text.split_whitespace().next().unwrap_or_default());
            let is_manager = MANAGERS.contains(&first);
            if !is_manager && !INTERPRETERS.contains(&first) && !SHELLS.contains(&first) {
                continue;
            }
            if text.contains(char::is_whitespace) {
                self.shell(text, folder, depth + 1, Reads::default());
                continue;
            }
            // The rest of a list, as far as nothing else stands between.
            let more = texts[at + 1..].iter().take_while(|(_, follows)| *follows).map(|(text, _)| text);
            let words: Vec<Word> = std::iter::once(text)
                .chain(more)
                .map(|text| Word { open: text.contains("${"), ..Word::of(text) })
                .collect();
            if is_manager
                || words.get(1).is_some_and(|word| word.text.starts_with('-') || word.text.contains('/'))
            {
                self.program(&words, folder, depth + 1);
            }
        }
        self.is_elsewhere = outer;
    }

    fn interpreter(&mut self, name: &str, args: &[Word], folder: &Path, depth: usize) {
        if matches!(name, "python" | "pypy" | "py") {
            return self.python(args, folder, depth);
        }
        let is_node = matches!(name, "node" | "nodejs" | "bun" | "tsx" | "ts-node");
        let mut at = 0;
        while let Some(arg) = args.get(at) {
            at += 1;
            let text = arg.text.as_str();
            let next = args.get(at);
            let inline = matches!(text, "-e" | "--eval" | "-p" | "--print" | "-pe" | "eval")
                || name == "php" && text == "-r";
            if inline {
                if let Some(code) = next {
                    let runs = imports_of(name, &code.text);
                    runs.iter().for_each(|import| self.import(import, folder, folder, depth));
                    if is_node {
                        self.looks(folder, Looks::ForNode((!code.open).then(|| quoted(&code.text))));
                    }
                    self.started_by(&code.text, folder, depth);
                }
                return;
            }
            // `node --run lint` is `npm run lint`.
            if let (true, "--run", Some(script)) = (is_node, text, next) {
                let words = ["run".to_owned(), script.text.clone()]
                    .map(|text| Word { open: script.open, ..Word::of(&text) });
                self.package_script("npm", &words, folder, depth);
                return;
            }
            if let (true, Some((_, module))) = (is_node && text.starts_with('-'), text.split_once('=')) {
                self.looks(folder, Looks::ForNode(Some(vec![module.to_owned()])));
            }
            if matches!(text, "-r" | "--require" | "--import" | "--loader" | "--experimental-loader" | "-jar")
            {
                if let Some(file) = next {
                    self.file_or_import(&file.text, folder, depth);
                    if is_node {
                        self.looks(folder, Looks::ForNode(Some(vec![file.text.clone()])));
                    }
                }
                at += usize::from(text != "-jar");
                if text == "-jar" {
                    return;
                }
                continue;
            }
            if VALUED.contains(&text) {
                at += 1;
                continue;
            }
            if text.starts_with('-')
                || matches!(
                    (name, text),
                    ("deno" | "bun", "run") | ("node", "inspect") | ("deno", "task") | ("tsx", "watch")
                )
            {
                if text == "task" {
                    ["deno.json", "deno.jsonc"]
                        .iter()
                        .for_each(|file| self.file(&folder.join(file), folder, depth));
                    self.unclear("`deno task` runs tasks defined in the project's deno.json".into());
                    return;
                }
                continue;
            }
            if arg.open {
                self.unclear("The script name isn't known until the command runs".into());
            } else {
                self.file_or_import(text, folder, depth);
            }
            if !arg.is_input {
                return;
            }
            break;
        }
        if is_node {
            // It reads its code from its input. Where that is another file nobody knows here what it wants.
            let is_here = ["require", "import"].iter().any(|word| self.source.contains(word));
            self.looks(folder, Looks::ForNode(is_here.then(|| quoted(&self.source))));
        }
    }

    fn python_module(&mut self, module: &str, folder: &Path, depth: usize) {
        let path = folder.join(module.replace('.', "/"));
        let files = [path.with_extension("py"), path.join("__main__.py"), path.join("__init__.py")];
        let ours: Vec<_> = files.into_iter().filter(|file| self.is_ours(file)).collect();
        ours.iter().for_each(|file| self.file(file, folder, depth));
        if let Some((_, usual)) = RUNNERS.iter().find(|(known, _)| *known == module) {
            usual.iter().for_each(|file| self.file(&folder.join(file), folder, depth));
            self.unclear(format!("`{module}` can run any code from this project or its packages"));
        }
    }

    /// `npm run lint`: `package.json`, and what its script starts. False when it is something else.
    fn package_script(&mut self, name: &str, args: &[Word], folder: &Path, depth: usize) -> bool {
        let mut folder = folder.to_owned();
        let mut words = Vec::new();
        let mut args = args.iter().peekable();
        while let Some(arg) = args.next() {
            let text = arg.text.as_str();
            if matches!(text, "--prefix" | "-C" | "--cwd" | "--dir") {
                if let Some(to) = args.next() {
                    folder = normal(&folder.join(&to.text));
                }
            } else if text == "--" {
                break;
            } else if !text.starts_with('-') {
                words.push(arg.clone());
            }
        }
        let Some(first) = words.first().map(|word| word.text.clone()) else { return name != "bun" };
        let script = match first.as_str() {
            "run" | "run-script" | "rum" => words.get(1).cloned(),
            "test" | "t" | "tst" => Some(Word::of("test")),
            "start" | "stop" | "restart" => words.first().cloned(),
            "exec" | "x" | "dlx" | "create" | "init" => {
                self.unclear(format!("`{name} {first}` runs a program from a package it may download"));
                return true;
            }
            "install" | "i" | "ci" | "add" | "update" | "rebuild" => {
                self.unclear(format!("`{name} {first}` runs install scripts from the project's packages"));
                None
            }
            // `bun x.ts` runs a file; `yarn lint` runs a script.
            _ if name == "bun" && first.contains('.') => return false,
            _ if name == "npm" => return true,
            _ => words.first().cloned(),
        };
        let Some(package) = folders_between(&self.project.root, &folder)
            .into_iter()
            .rev()
            .map(|at| at.join("package.json"))
            .find(|file| files::may_be_file(file))
        else {
            return true;
        };
        let Some(script) = script.filter(|_| files::away(&package).is_none()) else {
            self.take(&package);
            return true;
        };
        if script.open {
            self.take(&package);
            self.unclear("The script name in package.json isn't known until the command runs".into());
            return true;
        }
        let text = files::read(&package, SEARCHED)
            .map(|content| String::from_utf8_lossy(&content.bytes).into_owned());
        let scripts = jsonc::parse(&text.unwrap_or_default())
            .root
            .map(|root| root.to_value()["scripts"].clone())
            .unwrap_or_default();
        let place = package.parent().unwrap_or(&folder).to_owned();
        let mut found = false;
        for key in [format!("pre{}", script.text), script.text.clone(), format!("post{}", script.text)] {
            if let Some(line) = scripts.get(&key).and_then(|line| line.as_str()) {
                found = true;
                self.shell(line, &place, depth + 1, Reads::default());
                let program = line.split_whitespace().next().unwrap_or_default();
                let program_file = place.join("node_modules/.bin").join(program);
                if files::away(&program_file).is_some() || program_file.exists() {
                    self.unclear(format!("`{}` comes from the project's packages", clean(program)));
                }
            }
        }
        // Without it `yarn eslint` is the program of a package, and this file is nothing it runs.
        if found || name == "npm" {
            self.take(&package);
        }
        if !found {
            self.unclear(format!("package.json has no script named `{}`", clean(&script.text)));
        }
        true
    }

    fn file_or_import(&mut self, text: &str, folder: &Path, depth: usize) {
        let path = self.place(folder, text);
        if files::may_be_file(&path) {
            self.file(&path, folder, depth)
        } else {
            self.import(text, folder, folder, depth)
        }
    }

    /// A module another file names, with the ending it left out.
    fn import(&mut self, name: &str, beside: &Path, folder: &Path, depth: usize) {
        self.import_with(
            name,
            beside,
            folder,
            depth,
            &[
                "",
                ".js",
                ".mjs",
                ".cjs",
                ".ts",
                ".mts",
                ".tsx",
                ".jsx",
                ".json",
                ".py",
                ".rb",
                "/index.js",
                "/index.ts",
                "/index.mjs",
                "/__init__.py",
            ],
        );
    }

    fn import_with(&mut self, name: &str, beside: &Path, folder: &Path, depth: usize, ends: &[&str]) {
        let path = normal(&beside.join(name));
        for end in ends {
            let mut file = path.clone().into_os_string();
            file.push(end);
            let file = PathBuf::from(file);
            let is_there = || files::away(&file).is_none() && file.is_file();
            if self.is_ours(&file) || self.is_elsewhere && is_there() {
                self.file(&file, folder, depth);
                return;
            }
        }
        // `./x.js` in TypeScript means `x.ts`.
        if let Some(source) = path
            .extension()
            .is_some_and(|end| end == "js")
            .then(|| path.with_extension("ts"))
            .filter(|file| self.is_ours(file))
        {
            self.file(&source, folder, depth);
        }
    }

    /// A normal file that belongs to the project or the plugin, by its name or where it leads.
    fn is_ours(&self, path: &Path) -> bool {
        let path = normal(path);
        let inside = |path: &Path| {
            [Some(self.project.root.as_path()), Some(self.project.main.as_path()), self.plugin]
                .into_iter()
                .flatten()
                .any(|root| path.starts_with(root))
        };
        // Where it leads on another computer nobody knows yet, so there only its name says it.
        match files::away(&path) {
            Some(_) => inside(&path),
            None => {
                path.is_file() && (inside(&path) || files::canonical(&path).is_ok_and(|real| inside(&real)))
            }
        }
    }

    fn take(&mut self, path: &Path) -> bool {
        let mut path = normal(path);
        if !self.is_ours(&path) {
            return false;
        }
        // Where case doesn't count, `makefile` and `Makefile` are one file with one name.
        let real = files::away(&path).is_none().then(|| files::canonical(&path).ok()).flatten();
        if let Some(name) = real.as_ref().and_then(|real| real.file_name())
            && path.file_name().is_some_and(|own| own.eq_ignore_ascii_case(name))
        {
            path.set_file_name(name);
        }
        let all = if self.is_elsewhere { &mut self.out.taken } else { &mut self.out.files };
        all.insert(path)
    }

    /// Takes a file, and reads it for what it starts in turn.
    fn file(&mut self, path: &Path, folder: &Path, depth: usize) {
        if self.out.files.len() >= MOST_FILES || depth > DEEPEST {
            self.unclear("This command runs more files than Blink Code can check".into());
            return;
        }
        let is_ours = self.is_ours(path);
        if is_ours {
            self.take(path);
        }
        let may_look = files::away(path).is_none();
        if may_look && path.is_file() && self.read.insert((normal(path), folder.to_owned())) {
            // What is the person's own needs no yes, and what it starts may be the project's.
            let outer = self.is_elsewhere;
            self.is_elsewhere |= !is_ours;
            self.follow(&normal(path), folder, depth);
            self.is_elsewhere = outer;
        }
    }

    /// Reads a file for what it starts in turn.
    fn follow(&mut self, path: &Path, folder: &Path, depth: usize) {
        let inside = path.strip_prefix(&self.project.root).unwrap_or(path);
        if inside.iter().any(|part| is_dependency(&part.to_string_lossy())) {
            if !self.is_ours(path) {
                return;
            }
            let name = clean(&inside.display().to_string());
            self.unclear(format!(
                "{name} comes from the project's packages. Blink Code doesn't check the other files in those packages."
            ));
            return;
        }
        let Ok(content) = files::read(path, SEARCHED) else { return };
        let Ok(text) = std::str::from_utf8(&content.bytes) else { return };
        let beside = path.parent().unwrap_or(folder).to_owned();
        let end = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        let first = text.lines().next().filter(|line| line.starts_with("#!")).unwrap_or_default();
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        let is_shell =
            matches!(end.as_str(), "sh" | "bash" | "zsh") || end.is_empty() && first.ends_with("sh");
        if is_shell || name.contains("makefile") || name == "justfile" || end == "mk" {
            let recipes = |line: &str| {
                line.trim_start_matches([' ', '\t']).trim_start_matches(['@', '-', '+']).to_owned()
            };
            let text = if is_shell {
                text.to_owned()
            } else {
                text.lines()
                    .filter(|line| line.starts_with([' ', '\t']))
                    .map(recipes)
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            let outer = self.script.replace(path.to_owned());
            let names = std::mem::take(&mut self.names);
            self.shell(&text, folder, depth + 1, Reads::Posix);
            self.names = names;
            self.script = outer;
            return;
        }
        if end == "lua" {
            self.looks(folder, Looks::ForLua(quoted(text)));
        }
        // `#!/usr/bin/env bun` starts that program, with all it looks for.
        let starts: Vec<&str> = first.trim_start_matches("#!").split_whitespace().collect();
        if let Some(at) = starts.iter().position(|word| {
            matches!(plain_name(word), "R" | "Rscript") || MANAGERS.contains(&plain_name(word))
        }) {
            let words = starts[at..].iter().map(|word| Word::of(word));
            let words: Vec<Word> = words.chain([Word::of(&path.display().to_string())]).collect();
            self.program(&words, folder, depth + 1);
        }
        let language = match end.as_str() {
            "js" | "mjs" | "cjs" | "jsx" | "ts" | "mts" | "cts" | "tsx" => "node",
            "py" => "python",
            "rb" => "ruby",
            "" if first.contains("node") || first.contains("bun") || first.contains("deno") => "node",
            "" if first.contains("python") => "python",
            "" if first.contains("ruby") => "ruby",
            _ => return,
        };
        for import in imports_of(language, text) {
            match language {
                "python" => self.import_with(&import, &beside, folder, depth + 1, ENDS_OF_PYTHON),
                _ => self.import(&import, &beside, folder, depth + 1),
            }
        }
        self.started_by(text, folder, depth + 1);
    }
}

/// Files of the same project that a program imports by a relative name.
fn imports_of(language: &str, text: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    if matches!(language, "python" | "pypy") {
        for line in text.lines().map(str::trim) {
            let names = match (line.strip_prefix("import "), line.strip_prefix("from ")) {
                (Some(names), _) => names,
                (_, Some(rest)) => rest.split(" import").next().unwrap_or_default(),
                _ => continue,
            };
            for name in names.split(',').filter_map(|name| name.split_whitespace().next()) {
                let up = name.len() - name.trim_start_matches('.').len();
                let start = "../".repeat(up.saturating_sub(1));
                found.insert(format!("{start}{}", name.trim_start_matches('.').replace('.', "/")));
            }
        }
        return found;
    }
    // Every quoted `./x`, however it is imported or started.
    for quote in ['"', '\'', '`'] {
        for part in text.split(quote) {
            if (part.starts_with("./") || part.starts_with("../"))
                && part.len() < 300
                && !part.contains(['\n', '$', ' '])
            {
                found.insert(part.to_owned());
            }
        }
    }
    found
}

/// Whether a script of Python says in its head which packages it needs: `# /// script`.
fn has_own_packages(script: &Path) -> bool {
    if files::away(script).is_some() {
        return false;
    }
    let Ok(content) = files::read(script, SEARCHED) else { return false };
    String::from_utf8_lossy(&content.bytes).lines().any(|line| line.trim_end() == "# /// script")
}

/// The texts in quotes, and whether each follows the one before as in a list.
fn texts_in(code: &str) -> Vec<(String, bool)> {
    let mut found: Vec<(String, bool)> = Vec::new();
    let (mut rest, mut between) = (code, String::new());
    while let Some(at) = rest.find(['"', '\'', '`']) {
        between.push_str(&rest[..at]);
        let quote = rest[at..].chars().next().unwrap_or('"');
        let after = &rest[at + 1..];
        // One in a comment, as in `don't`, begins nothing. Only the last of the three goes over lines.
        let line = if quote == '`' { after } else { after.split('\n').next().unwrap_or_default() };
        let Some(end) = line.find(quote).filter(|_| found.len() < MOST_TEXTS) else {
            rest = after;
            continue;
        };
        let follows = !found.is_empty()
            && between.chars().all(|letter| letter.is_whitespace() || ",[]()frbu".contains(letter));
        found.push((after[..end].to_owned(), follows));
        between.clear();
        rest = &after[end + 1..];
    }
    found
}

/// The same alone.
fn quoted(code: &str) -> Vec<String> {
    let short = |text: &String| !text.is_empty() && text.len() < 200 && !text.contains(char::is_whitespace);
    let all: Vec<String> = texts_in(code).into_iter().map(|(text, _)| text).collect();
    // `node -e "require('x')"` in quotes of the shell: they stand in each other.
    let inner = all.iter().flat_map(|text| texts_in(text)).map(|(text, _)| text);
    all.iter().cloned().chain(inner).filter(short).collect()
}

fn holds_code(path: &Path) -> bool {
    // Nobody may look, so it can be.
    if files::away(path).is_some() {
        return true;
    }
    if path.extension().is_some_and(|end| CODE.iter().any(|code| end.eq_ignore_ascii_case(code))) {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::metadata(path).is_ok_and(|meta| meta.permissions().mode() & 0o111 != 0) {
            return true;
        }
    }
    files::read(path, 2).is_ok_and(|content| content.bytes == b"#!")
}

/// `NAME=value`.
fn assignment(word: &str) -> Option<(&str, &str)> {
    let (name, value) = word.split_once('=')?;
    let fine = !name.is_empty()
        && !name.starts_with(|letter: char| letter.is_ascii_digit())
        && name.chars().all(|letter| letter.is_ascii_alphanumeric() || letter == '_');
    fine.then_some((name, value))
}

/// Reads the name behind a `$` and how many letters it took.
fn variable(letters: &[char], reads: Reads) -> (String, usize) {
    // `$env:NAME` and `${env:NAME}` in PowerShell, where `$NAME` is another thing.
    let is_braced = letters.first() == Some(&'{');
    let start: String = letters.iter().skip(usize::from(is_braced)).take(4).collect();
    if reads == Reads::PowerShell && start.eq_ignore_ascii_case("env:") {
        let (name, length) = if is_braced {
            let (name, length) = variable(letters, Reads::Posix);
            (name.chars().skip(4).collect(), length)
        } else {
            let (name, length) = variable(&letters[4..], Reads::Posix);
            (name, length + 4)
        };
        return (name, length);
    }
    if letters.first() == Some(&'{') {
        let name: String = letters[1..].iter().take_while(|letter| **letter != '}').collect();
        let length = (name.chars().count() + 2).min(letters.len());
        let bare = name.split(":-").next().unwrap_or_default().to_owned();
        return (bare, length);
    }
    if letters
        .first()
        .is_some_and(|letter| letter.is_ascii_digit() || matches!(letter, '@' | '*' | '#' | '?' | '$' | '!'))
    {
        return (letters[0].to_string(), 1);
    }
    let name: String =
        letters.iter().take_while(|letter| letter.is_ascii_alphanumeric() || **letter == '_').collect();
    let length = name.len();
    (name, length)
}

/// The text up to the bracket that closes `$(`.
fn until_closing(letters: &[char], from: usize) -> String {
    let mut depth = 1;
    let mut quote = None;
    let rest = letters.get(from..).unwrap_or_default();
    let end = rest.iter().position(|letter| {
        match (quote, letter) {
            (Some(open), letter) if open == *letter => quote = None,
            (Some('\''), _) => {}
            (None, '\'') => quote = Some('\''),
            (_, '(') => depth += 1,
            (_, ')') => depth -= 1,
            _ => {}
        }
        depth == 0
    });
    rest[..end.unwrap_or(rest.len())].iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Folder {
        _temp: tempfile::TempDir,
        project: Project,
    }

    fn project(names: &[(&str, &str)]) -> Folder {
        let temp = tempfile::tempdir().unwrap();
        let root = files::canonical(temp.path()).unwrap();
        for (name, text) in names {
            let path = name.split('/').fold(root.clone(), |at, part| at.join(part));
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        Folder { _temp: temp, project: Project { cwd: root.clone(), main: root.clone(), root } }
    }

    fn found(folder: &Folder, line: &str) -> (Vec<String>, usize) {
        let runs = find(
            &[Line { text: line.into(), ..Line::default() }],
            &folder.project,
            None,
            None,
            std::slice::from_ref(&folder.project.root),
        );
        let name = |path: &PathBuf| {
            path.strip_prefix(&folder.project.root).unwrap().to_string_lossy().replace('\\', "/")
        };
        (runs.files.iter().map(name).collect(), runs.unclear.len())
    }

    /// A yes is for the script that runs, so each line is read as its own shell reads it, on every computer.
    #[test]
    fn a_line_is_read_as_its_shell_reads_it() {
        let folder = project(&[("a b.sh", "echo"), ("check.ps1", "exit 2"), ("x.sh", "echo")]);
        let root = &folder.project.root;
        for (reads, line, file) in [
            (Reads::Posix, r"sh a\ b.sh", "a b.sh"),
            (Reads::Posix, r#"sh "$CLAUDE_PROJECT_DIR"/a\ b.sh"#, "a b.sh"),
            (Reads::PowerShell, r#"& "$env:CLAUDE_PROJECT_DIR/check.ps1""#, "check.ps1"),
            (Reads::PowerShell, r#"& "${env:CLAUDE_PROJECT_DIR}/check.ps1""#, "check.ps1"),
            (Reads::PowerShell, r#"& "${CLAUDE_PROJECT_DIR}/check.ps1""#, "check.ps1"),
            (Reads::Posix, r#"powershell -Command "& \"$CLAUDE_PROJECT_DIR/check.ps1\"""#, "check.ps1"),
            (Reads::Posix, r#"cmd //c "x.sh""#, "x.sh"),
            (Reads::PowerShell, r#"bash -c 'sh ./x.sh'"#, "x.sh"),
        ] {
            let line = Line { text: line.into(), reads, ..Line::default() };
            let runs =
                find(std::slice::from_ref(&line), &folder.project, None, None, std::slice::from_ref(root));
            let files: Vec<_> = runs.files.iter().map(|file| file.strip_prefix(root).unwrap()).collect();
            assert_eq!(files, [Path::new(file)], "{line:?}: {:?}", runs.unclear);
        }
    }

    /// In PowerShell and `cmd` a path has its own sign, which in `sh` takes the meaning from the next letter.
    #[test]
    #[cfg(windows)]
    fn a_path_of_windows_is_read_where_it_is_one() {
        let folder = project(&[("hooks/check.ps1", "exit 2")]);
        let root = &folder.project.root;
        for (reads, line, is_there) in [
            (Reads::PowerShell, r#"& "$env:CLAUDE_PROJECT_DIR\hooks\check.ps1""#, true),
            (Reads::PowerShell, r"hooks\check.ps1", true),
            (Reads::Cmd, r"hooks\check.ps1", true),
            (Reads::Posix, r"hooks\check.ps1", false),
        ] {
            let line = Line { text: line.into(), reads, ..Line::default() };
            let runs =
                find(std::slice::from_ref(&line), &folder.project, None, None, std::slice::from_ref(root));
            assert_eq!(runs.files.len(), usize::from(is_there), "{line:?}");
        }
    }

    #[test]
    fn a_drive_as_the_bash_of_git_writes_it() {
        for (text, path) in [
            ("/c/work/x.sh", "c:/work/x.sh"),
            ("/usr/bin/x", "/usr/bin/x"),
            ("/c", "/c"),
            ("//c", "//c"),
            ("", ""),
        ] {
            assert_eq!(of_windows(text.into()), path);
        }
    }

    /// Said only when it is sure, because it is read as a mistake of the person.
    #[test]
    fn a_script_that_is_not_there_is_named() {
        let folder = project(&[("x.sh", "echo"), ("home/a b.sh", "echo")]);
        let root = &folder.project.root;
        let of = |line: Line| missing(&line, &folder.project, None, Some(&root.join("home")));
        let line = |text: &str| Line { text: text.into(), ..Line::default() };
        for (text, gone) in [
            ("$HOME/gone.sh", "home/gone.sh"),
            ("~/gone.sh --fast", "home/gone.sh"),
            ("\"$CLAUDE_PROJECT_DIR\"/dir/gone.sh", "dir/gone.sh"),
            ("bash gone.sh", "gone.sh"),
            ("A=1 timeout 5 python3 ./gone.py x.sh", "gone.py"),
        ] {
            let gone = gone.split('/').fold(root.clone(), |at, part| at.join(part));
            assert_eq!(of(line(text)).map(|path| normal(&path)), Some(normal(&gone)), "{text}");
        }
        for text in [
            "./x.sh gone.sh",
            "\"$HOME/a b.sh\"",
            "bash x.sh",
            "gone.sh",
            "say done",
            "$WHERE/gone.sh",
            "bash -c './gone.sh'",
            "bun run gone",
            "python3 -m gone.main",
            "[ -x ./gone.sh ] && ./gone.sh",
            "cd gone && ./x.sh",
            "",
        ] {
            assert_eq!(of(line(text)), None, "{text}");
        }
        let args = |text: &str, args: &[&str]| Line {
            args: Some(args.iter().map(|arg| (*arg).to_owned()).collect()),
            ..line(text)
        };
        assert_eq!(of(args("${CLAUDE_PROJECT_DIR}/x.sh", &["gone.sh"])), None);
        assert!(of(args("node", &["${CLAUDE_PROJECT_DIR}/gone.js"])).is_some());
        assert_eq!(of(args("node", &["${HOME}/gone.js"])), None, "nobody fills that in");
    }

    /// The forms in which a line names a file of the project.
    #[test]
    fn the_file_behind_a_line_is_found() {
        let folder = project(&[
            ("x.sh", "echo"),
            ("dir/y.sh", "echo"),
            ("a b.sh", "echo"),
            ("x.js", "1"),
            ("t.ts", "1"),
            ("tool.py", "1"),
            ("pkg/mod/__main__.py", "1"),
            ("run", "#!/bin/sh\necho"),
            ("conf.json", "{}"),
            ("notes.md", "x"),
        ]);
        for (line, files) in [
            ("bash x.sh", vec!["x.sh"]),
            ("./x.sh --fast", vec!["x.sh"]),
            (". ./x.sh", vec!["x.sh"]),
            ("bash -eu x.sh", vec!["x.sh"]),
            ("bash -lc './x.sh && dir/y.sh'", vec!["dir/y.sh", "x.sh"]),
            ("\"$CLAUDE_PROJECT_DIR\"/dir/y.sh", vec!["dir/y.sh"]),
            ("${CLAUDE_PROJECT_DIR}/x.sh", vec!["x.sh"]),
            ("cd dir && ./y.sh", vec!["dir/y.sh"]),
            ("cd \"$(git rev-parse --show-toplevel)\" && sh x.sh", vec!["x.sh"]),
            ("bash 'a b.sh'", vec!["a b.sh"]),
            ("true; FOO=1 env BAR=2 timeout 5 bash x.sh 2>&1 | tee out.sh", vec!["x.sh"]),
            ("if true; then ./x.sh; fi", vec!["x.sh"]),
            ("echo $(bash x.sh)", vec!["x.sh"]),
            ("echo `./x.sh`", vec!["x.sh"]),
            ("node x.js", vec!["x.js"]),
            ("node --max-old-space-size 9 -r ./t.ts ./x", vec!["t.ts", "x.js"]),
            ("python3.12 -u tool.py", vec!["tool.py"]),
            ("python3 -m tool", vec!["tool.py"]),
            ("cd pkg; python -m mod", vec!["pkg/mod/__main__.py"]),
            ("bun t.ts", vec!["t.ts"]),
            ("./run", vec!["run"]),
            ("prettier --config=x.js notes.md conf.json", vec!["x.js"]),
            ("cat notes.md > x.sh", vec![]),
            ("npx-like --help", vec![]),
        ] {
            let (names, unclear) = found(&folder, line);
            assert_eq!(names, files, "{line}");
            assert_eq!(unclear, 0, "{line}");
        }
    }

    #[test]
    fn what_a_script_starts_belongs_to_it() {
        let folder = project(&[
            (
                "a.sh",
                "#!/bin/bash\nDIR=\"$(cd \"$(dirname \"$0\")\" && pwd)\"\nsource \"$DIR/lib/b.sh\"\n# ./no.sh\nnode \"$DIR/c.js\"\n",
            ),
            ("no.sh", ""),
            ("lib/b.sh", "bash \"${BASH_SOURCE[0]%/*}/d.sh\""),
            ("lib/d.sh", "./a.sh"),
            ("c.js", "import x from './lib/e';\nconst y = require(\"./lib/f.js\")"),
            ("lib/e.ts", ""),
            ("lib/f.js", ""),
            ("t.py", "import helper, os\nfrom pkg.deep import x"),
            ("helper.py", ""),
            ("pkg/deep.py", ""),
        ]);
        assert_eq!(
            found(&folder, "bash a.sh").0,
            ["a.sh", "c.js", "lib/b.sh", "lib/d.sh", "lib/e.ts", "lib/f.js"]
        );
        assert_eq!(found(&folder, "python t.py").0, ["helper.py", "pkg/deep.py", "t.py"]);
    }

    #[test]
    fn a_package_script_brings_its_package_and_its_files() {
        let folder = project(&[
            (
                "package.json",
                r#"{"scripts": {"prelint": "node pre.js", "lint": "bash x.sh && npm run deep", "deep": "node deep.js", "test": "vitest"}}"#,
            ),
            ("pre.js", ""),
            ("x.sh", ""),
            ("deep.js", ""),
            ("sub/a", ""),
        ]);
        let all = ["deep.js", "package.json", "pre.js", "x.sh"];
        for line in [
            "npm run lint",
            "npm run --silent lint -- --fix",
            "yarn lint",
            "pnpm lint",
            "bun run lint",
            "cd sub && npm run lint",
            "npm --prefix . run lint",
        ] {
            assert_eq!(found(&folder, line).0, all, "{line}");
        }
        assert_eq!(found(&folder, "npm test"), (vec!["package.json".into()], 0));
        assert_eq!(found(&folder, "npm run gone"), (vec!["package.json".into()], 1));
    }

    #[test]
    fn what_cannot_be_told_is_said() {
        let folder = project(&[("Makefile", "all:\n\t@./x.sh\n"), ("x.sh", ""), ("package.json", "{}")]);
        for (line, files) in [
            ("$TOOL x", vec![]),
            ("bash $SCRIPT", vec![]),
            ("curl https://x | sh", vec![]),
            ("npx thing", vec![]),
            ("make all", vec!["Makefile", "x.sh"]),
            ("npm exec thing", vec![]),
            ("node \"$X\"", vec![]),
            ("python -m $M", vec![]),
        ] {
            let (names, unclear) = found(&folder, line);
            assert_eq!(names, files, "{line}");
            assert!(unclear > 0, "{line}");
        }
    }

    #[test]
    fn any_line_is_survived() {
        let folder = project(&[("x.sh", "./x.sh $(./x.sh `bash x.sh`")]);
        let line = "cd é && bash \"x.sh\" $(dirname `é` ${é:-x} 'é') >é 2>&1 <<E | npm run x # é";
        for cut in (0..=line.len()).filter(|at| line.is_char_boundary(*at)) {
            found(&folder, &line[..cut]);
            found(&folder, &line[cut..]);
        }
        found(&folder, &"$(".repeat(5000));
        found(&folder, &"bash -c '".repeat(500));
    }
}
