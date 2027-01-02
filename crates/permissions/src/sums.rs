//! Which code a command runs, with a sum of each file, for a yes that is to last. The same words
//! run something else once a script has changed.
//!
//! Shell scripts and the scripts of `package.json` are followed to what they start in turn. What a
//! script in another language loads, and what a makefile starts, isn't.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use blinkcode_protocol::ScriptSum;

use crate::{
    Places, deeds,
    facts::{Cwds, facts},
    judge::{Judged, judge},
    paths,
    syntax::{Dialect, parse},
};

/// Scripts that start scripts. More of them is something nobody follows.
const DEEPEST: u32 = 6;
const MOST: usize = 100;
const SHELLS: [&str; 6] = ["sh", "bash", "zsh", "dash", "ksh", "ash"];
/// They run code of the project, and only they know which files that is.
const RUN_THE_PROJECT: [&str; 50] = [
    "cargo run",
    "cargo test",
    "cargo bench",
    "cargo build",
    "cargo check",
    "cargo clippy",
    "cargo nextest",
    "go run",
    "go test",
    "go build",
    "go generate",
    "npx",
    "bunx",
    "pnpx",
    "npm exec",
    "npm x",
    "pnpm exec",
    "pnpm dlx",
    "yarn exec",
    "yarn dlx",
    "bun x",
    "bun test",
    "deno task",
    "deno test",
    "pytest",
    "tox",
    "nox",
    "vitest",
    "jest",
    "mocha",
    "tsc",
    "vite",
    "next",
    "webpack",
    "mvn",
    "gradle",
    "ant",
    "rake",
    "rails",
    "bundle exec",
    "poetry run",
    "uv run",
    "pipenv run",
    "dotnet run",
    "dotnet test",
    "swift run",
    "swift test",
    "mix",
    "docker compose",
    "ansible-playbook",
];

/// The files with code that this line runs. `Err`: nobody can tell which ones, and why.
pub(crate) fn of(
    line: &str,
    dialect: Dialect,
    cwd: &Path,
    places: &Places,
) -> Result<Vec<ScriptSum>, String> {
    let mut found = Found { places, files: BTreeMap::new() };
    found.line(line, dialect, &paths::real(cwd), 0)?;
    Ok(found.files.into_iter().map(|(path, sha256)| ScriptSum { path, sha256 }).collect())
}

struct Found<'a> {
    places: &'a Places,
    files: BTreeMap<String, String>,
}

impl Found<'_> {
    fn line(&mut self, line: &str, dialect: Dialect, cwd: &Path, depth: u32) -> Result<(), String> {
        let read = parse(line, dialect)
            .and_then(|tree| facts(tree, Cwds::one(cwd.to_path_buf()), self.places, depth > 0));
        let all = judge(&read.map_err(|why| format!("it can't be checked: {why}"))?, self.places);
        for part in &all {
            let done = self.part(part, cwd, depth);
            // Inside a script the rest is followed all the same.
            if depth == 0 {
                done?;
            }
        }
        Ok(())
    }

    fn part(&mut self, part: &Judged, start: &Path, depth: u32) -> Result<(), String> {
        let Some(program) = part.words.first() else { return Ok(()) };
        let Some(name) = program.literal() else {
            return Err(format!(
                "it runs `{}`, and nobody can know before it runs what that is",
                program.shown()
            ));
        };
        if let Some((variable, _)) = part.variables.first() {
            return Err(format!("it sets `{variable}`, which can change what runs"));
        }
        let base = name.rsplit('/').next().unwrap_or(name);
        let starts: Vec<&str> =
            std::iter::once(base).chain(part.path.iter().skip(1).map(String::as_str)).collect();
        let runs_project = RUN_THE_PROJECT.iter().any(|known| {
            let known: Vec<&str> = known.split(' ').collect();
            starts.starts_with(&known)
        });
        if runs_project {
            return Err(format!("`{}` runs code of the project, and only it knows which files", part.shown));
        }
        let given = given_to(part, base);
        if !name.contains('/') && given.is_none() && !deeds::runs_a_list(base) {
            // A program of the system.
            return Ok(());
        }
        let folder = match part.cwds.0.as_deref() {
            Some([folder]) => folder.clone(),
            // After `. ./env.sh` in a script it is most likely still the same one.
            _ if depth > 0 => start.to_owned(),
            _ => return Err("it runs a script, and nobody can know before it runs in which folder".into()),
        };
        match given {
            Some(Given::Code) => return Ok(()),
            Some(Given::Nothing) => return Err(format!("`{base}` runs what it reads from somewhere else")),
            Some(Given::Unknown(word)) => return Err(format!("which script it runs depends on `{word}`")),
            Some(Given::Module) => {
                return Err(format!("`{}` runs a module, and only it knows which files", part.shown));
            }
            Some(Given::File(word)) => {
                let path = there(&folder, &word, "script")?;
                return self.script(&path, &folder, SHELLS.contains(&base), depth);
            }
            None => {}
        }
        if deeds::runs_a_list(base) {
            return self.list(part, base, &folder, depth);
        }
        if deeds::is_of_the_system(name) {
            return Ok(());
        }
        let path = there(&folder, name, "program")?;
        self.script(&path, &folder, false, depth)
    }

    /// `npm run x`, `make x`.
    fn list(&mut self, part: &Judged, base: &str, folder: &Path, depth: u32) -> Result<(), String> {
        let Some(path) = deeds::list_of(base, folder) else { return Ok(()) };
        let text = self.keep(&path)?;
        let is_package = path.ends_with("package.json");
        let asked = match part.path.get(1).map(String::as_str) {
            Some("run" | "run-script") => part.path.get(2).map(String::as_str),
            asked => asked,
        };
        let (Some(asked), true) = (asked, is_package) else { return Ok(()) };
        let scripts = serde_json::from_str::<serde_json::Value>(&text).unwrap_or_default();
        for name in [format!("pre{asked}"), asked.to_owned(), format!("post{asked}")] {
            if let Some(line) = scripts["scripts"][&name].as_str() {
                self.follow(line, folder, depth);
            }
        }
        Ok(())
    }

    fn script(&mut self, path: &Path, folder: &Path, is_shell: bool, depth: u32) -> Result<(), String> {
        let is_known = self.files.contains_key(&deeds::shown(&paths::real(path)));
        let text = self.keep(path)?;
        let first = text.lines().next().unwrap_or_default();
        let by_first_line = first.starts_with("#!")
            && SHELLS.iter().any(|shell| first.split(['/', ' ']).any(|word| word.trim() == *shell));
        if !is_known && (is_shell || by_first_line) {
            self.follow(&text, folder, depth);
        }
        Ok(())
    }

    /// What a script starts in turn, as far as it can be read. Its own sum is there in any case.
    fn follow(&mut self, text: &str, folder: &Path, depth: u32) {
        if depth < DEEPEST && self.files.len() < MOST {
            // A script for `sh` with something of Bash in it is followed all the same.
            let _ = self.line(text, Dialect::Bash, folder, depth + 1);
        }
    }

    fn keep(&mut self, path: &Path) -> Result<String, String> {
        let real: PathBuf = paths::real(path);
        let name = deeds::shown(&real);
        let content = deeds::content(&real).ok_or_else(|| format!("{name} can't be read"))?;
        self.files.insert(name, deeds::sum(&content));
        Ok(String::from_utf8_lossy(&content).into_owned())
    }
}

/// A file that runs, or why nobody can say what is in it.
fn there(folder: &Path, name: &str, what: &str) -> Result<PathBuf, String> {
    let path = paths::join(folder, name);
    if path.as_deref().is_some_and(paths::is_away) {
        return Err(format!("the {what} {name} is on another computer, and nobody has looked at it"));
    }
    path.filter(|path| path.is_file()).ok_or_else(|| format!("the {what} {name} isn't there"))
}

/// What an interpreter gets to run.
enum Given {
    File(String),
    /// It stands in the words themselves.
    Code,
    Module,
    Unknown(String),
    Nothing,
}

/// `None`: this program isn't one that runs a file it is given.
fn given_to(part: &Judged, base: &str) -> Option<Given> {
    /// They take the next word, which is no script.
    const TAKE_MORE: [&str; 10] =
        ["-r", "--require", "--import", "--loader", "-W", "-X", "-I", "-o", "-O", "--env-file"];
    if !deeds::runs_a_file(base) {
        return None;
    }
    let mut words = part.words[1..].iter();
    while let Some(word) = words.next() {
        let Some(text) = word.literal() else { return Some(Given::Unknown(word.shown())) };
        match text {
            "-c" | "-e" | "--eval" | "-p" | "--print" | "--version" | "-V" | "--help" => {
                return Some(Given::Code);
            }
            "-m" => return Some(Given::Module),
            "-" | "-s" | "/dev/stdin" => return Some(Given::Nothing),
            "run" if matches!(base, "bun" | "deno") => {}
            _ if SHELLS.contains(&base)
                && text.starts_with('-')
                && !text.starts_with("--")
                && text.ends_with('c') =>
            {
                return Some(Given::Code);
            }
            _ if TAKE_MORE.contains(&text) => {
                words.next();
            }
            _ if text.starts_with('-') || text.starts_with('+') => {}
            _ => return Some(Given::File(text.to_owned())),
        }
    }
    Some(Given::Nothing)
}
