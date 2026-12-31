//! Which files decide what `docker compose` starts.
//!
//! It runs outside the sandbox, and its file can open every folder of this computer to a container. A yes to it
//! can last as long as these files are the same: the compose files, what they include and extend, the
//! `Dockerfile` of a build, and `.env`, whose values can stand anywhere in them. Where one of them can't be
//! named for sure there is no such yes.

use std::{
    collections::BTreeSet,
    path::{Component, Path, PathBuf},
};

use crate::{
    Places, deeds,
    facts::Word,
    judge::{Effect, Judged},
    paths::{self, Text},
    rules::Unchanged,
};

const MOST: usize = 40;
const MAIN: [&str; 4] = ["compose.yaml", "compose.yml", "docker-compose.yml", "docker-compose.yaml"];
const OVERRIDE: [&str; 4] = [
    "compose.override.yaml",
    "compose.override.yml",
    "docker-compose.override.yml",
    "docker-compose.override.yaml",
];
/// With one of these other files count.
const VARIABLES: [&str; 4] =
    ["COMPOSE_FILE", "COMPOSE_ENV_FILES", "COMPOSE_DISABLE_ENV_FILE", "COMPOSE_PATH_SEPARATOR"];

/// The files with a sum of each, in order. Without them nobody can name all of them, or a path in them leads
/// elsewhere, and then that is told. `can_write`: whether commands in the sandbox can change what is there.
pub(crate) fn files(
    all: &[Judged],
    index: usize,
    places: &Places,
    can_write: &dyn Fn(&Path) -> bool,
) -> Result<Vec<Unchanged>, Option<String>> {
    let found = named_by(all, index).ok_or(None)?;
    if let Some((name, to)) = found.through_a_link(can_write) {
        return Err(Some(format!("`{}` is a link that leads to {}", shown(&name, places), to.display())));
    }
    let one = |path: &PathBuf| {
        let sum = deeds::sum(&deeds::content(path)?);
        let name = shown(path, places);
        let is_plain = |c: char| c.is_ascii_alphanumeric() || "-_./@+~".contains(c);
        // Half of the sum is more than anybody can hit.
        name.chars().all(is_plain).then(|| Unchanged { name, sum: sum[..32].to_owned() })
    };
    found.files.iter().map(one).collect::<Option<_>>().ok_or(None)
}

/// From the project, or in full for one outside.
fn shown(path: &Path, places: &Places) -> String {
    let inside = places.roots.iter().find_map(|root| path.strip_prefix(root).ok());
    inside.unwrap_or(path).display().to_string()
}

fn named_by(all: &[Judged], index: usize) -> Option<Found> {
    let part = &all[index];
    let is_alone = |(at, other): (usize, &Judged)| {
        // `export DATA=/ && docker compose up` starts something else.
        at == index || other.effect == Effect::Harmless && !other.words.is_empty() && !sets_variables(other)
    };
    if part.sets || part.outer.is_some() || !all.iter().enumerate().all(is_alone) {
        return None;
    }
    if VARIABLES.iter().any(|name| std::env::var_os(name).is_some()) {
        return None;
    }
    let mut found = Found::default();
    found.look(part)?;
    Some(found)
}

fn sets_variables(part: &Judged) -> bool {
    const SET: [&str; 9] = ["export", "declare", "typeset", "set", "setopt", "source", ".", "eval", "read"];
    part.sets || part.path.first().is_some_and(|name| SET.contains(&name.as_str()))
}

/// `docker compose -f a.yml --project-directory x up`
#[derive(Default)]
struct Asked<'a> {
    files: Vec<&'a str>,
    folder: Option<&'a str>,
    variables: Vec<&'a str>,
}

fn asked<'a>(words: &[&'a str]) -> Option<Asked<'a>> {
    let mut words = words.iter().copied();
    match words.next()?.rsplit('/').next()? {
        "docker" if words.next() == Some("compose") => {}
        "docker-compose" => {}
        _ => return None,
    }
    let mut asked = Asked::default();
    while let Some(word) = words.next().filter(|word| word.starts_with('-')) {
        let (name, joined) = match word.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (word, None),
        };
        match name {
            "--compatibility" | "--all-resources" | "--verbose" => continue,
            _ => {}
        }
        let value = joined.or_else(|| words.next())?;
        match name {
            "-f" | "--file" if value != "-" => asked.files.push(value),
            "--project-directory" => asked.folder = Some(value),
            "--env-file" => asked.variables.push(value),
            "-p" | "--project-name" | "--profile" | "--ansi" | "--progress" | "--parallel" => {}
            _ => return None,
        }
    }
    Some(asked)
}

#[derive(Default)]
struct Found {
    files: BTreeSet<PathBuf>,
    /// What they say, and the folders from which a path in them can start.
    texts: Vec<(String, [PathBuf; 2])>,
}

impl Found {
    fn look(&mut self, part: &Judged) -> Option<()> {
        let words: Vec<&str> = part.words.iter().map(Word::literal).collect::<Option<_>>()?;
        let asked = asked(&words)?;
        let [cwd] = part.started_in.0.as_deref()? else { return None };
        let given: Vec<PathBuf> = asked.files.iter().map(|file| cwd.join(file)).collect();
        let named = asked.folder.map(|folder| cwd.join(folder));
        let (files, folder) = match given.first() {
            Some(first) => {
                let folder = named.unwrap_or_else(|| first.parent().unwrap_or(cwd).to_owned());
                (given, folder)
            }
            None => {
                let start = named.as_ref().unwrap_or(cwd);
                let has_one = |folder: &&Path| MAIN.iter().any(|name| folder.join(name).exists());
                let folder = start.ancestors().find(has_one)?;
                let all = MAIN.iter().chain(&OVERRIDE).map(|name| folder.join(name));
                (
                    all.filter(|file| file.exists()).collect(),
                    named.clone().unwrap_or_else(|| folder.to_owned()),
                )
            }
        };
        if asked.variables.is_empty() {
            self.variables(&folder.join(".env"), &folder)?;
            self.variables(&cwd.join(".env"), &folder)?;
        }
        for file in asked.variables {
            let file = cwd.join(file);
            if !file.is_file() {
                return None;
            }
            self.variables(&file, &folder)?;
        }
        files.iter().try_for_each(|file| self.compose(file, &folder))
    }

    fn variables(&mut self, file: &Path, folder: &Path) -> Option<()> {
        match paths::small_text(file) {
            Text::Missing => return Some(()),
            Text::Unreadable => return None,
            Text::Is(text) => {
                let name = |line: &str| {
                    let line = line.trim().trim_start_matches("export ");
                    line.split(['=', ':']).next().unwrap_or_default().trim().to_owned()
                };
                if text.lines().map(name).any(|name| VARIABLES.contains(&name.as_str())) {
                    return None;
                }
                self.texts.push((text, [folder.to_owned(), file.parent()?.to_owned()]));
            }
        }
        self.files.insert(paths::real(file));
        Some(())
    }

    /// A path in them that commands in the sandbox have made a link, or can have, and where it leads. Docker
    /// follows it, and the files are the same.
    fn through_a_link(&self, can_write: &dyn Fn(&Path) -> bool) -> Option<(PathBuf, PathBuf)> {
        self.texts.iter().find_map(|(text, folders)| {
            let lines = text.lines().map(str::trim).filter(|line| !line.starts_with('#'));
            let mut paths = lines.flat_map(paths_in);
            paths.find_map(|path| folders.iter().find_map(|folder| link_on_the_way(folder, path, can_write)))
        })
    }

    /// `folder`: what its paths start from.
    fn compose(&mut self, file: &Path, folder: &Path) -> Option<()> {
        let text = paths::small_text(file).known()?;
        if !self.files.insert(paths::real(file)) {
            return Some(());
        }
        if self.files.len() > MOST || text.lines().any(goes_on_after_a_variable) {
            return None;
        }
        let named = named_in(&text)?;
        self.texts.push((text, [folder.to_owned(), file.parent()?.to_owned()]));
        for named in named {
            match named {
                Named::Compose(path) => {
                    let file = folder.join(path);
                    let beside = file.parent()?.to_owned();
                    self.variables(&beside.join(".env"), &beside)?;
                    self.compose(&file, &beside)?;
                }
                Named::Build { context, file } => {
                    let file = folder.join(context).join(file);
                    if !file.is_file() {
                        return None;
                    }
                    self.files.insert(paths::real(&file));
                }
            }
        }
        Some(())
    }
}

/// `${DATA}/x`: where that leads can't be seen from here. The name of an image is no path.
fn goes_on_after_a_variable(line: &str) -> bool {
    let line = line.trim().trim_start_matches("- ");
    let is_path = !line.starts_with(['#']) && !line.starts_with("image:") && !line.contains("://");
    is_path
        && line.match_indices('$').any(|(at, _)| {
            let rest = &line[at + 1..];
            let after = match rest.strip_prefix('{') {
                Some(rest) => rest.split_once('}').map_or("", |(_, after)| after),
                None => rest.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '_'),
            };
            after.starts_with('/')
        })
}

/// Everything in a line that can be a path: with its spaces, and without.
fn paths_in(line: &str) -> impl Iterator<Item = &str> {
    let ends = |c: char| ":,;=\"'[]{}$".contains(c);
    let whole = line.split(ends).map(str::trim);
    let words = line.split(move |c: char| ends(c) || c.is_whitespace());
    // `${DATA:-./data}`
    let all = whole
        .chain(words)
        .map(|text| text.strip_prefix("- ").unwrap_or(text).trim_start_matches(['-', '?', '+']));
    all.filter(|text| !text.is_empty() && !text.starts_with('~'))
}

/// The first link on the way to `path`, in a place that commands in the sandbox can change.
fn link_on_the_way(
    folder: &Path,
    path: &str,
    can_write: &dyn Fn(&Path) -> bool,
) -> Option<(PathBuf, PathBuf)> {
    let mut at = if path.starts_with('/') { PathBuf::from("/") } else { folder.to_owned() };
    for part in Path::new(path).components() {
        match part {
            Component::ParentDir => {
                at.pop();
            }
            Component::Normal(name) => at.push(name),
            _ => continue,
        }
        let about = at.symlink_metadata().ok()?;
        if about.is_symlink() && at.parent().is_some_and(can_write) {
            let to = at.canonicalize().or_else(|_| at.read_link()).unwrap_or_default();
            return Some((at, to));
        }
    }
    None
}

#[derive(Debug, PartialEq, Eq)]
enum Named {
    /// It includes this one, or extends a service of it.
    Compose(String),
    Build {
        context: String,
        file: String,
    },
}

/// One line of the file: how far in it stands, its key and its value.
struct Line<'a> {
    indent: usize,
    is_item: bool,
    key: Option<&'a str>,
    value: &'a str,
}

/// The files that a compose file names. It isn't read as YAML: every key that can name a file has to stand in
/// one of the usual forms, at the start of its line, or the answer is `None`.
fn named_in(text: &str) -> Option<Vec<Named>> {
    const KEYS: [&str; 4] = ["include", "extends", "build", "provider"];
    let mut lines = Vec::new();
    for text in text.lines() {
        let content = text.trim_start();
        if content.is_empty() || content.starts_with('#') {
            continue;
        }
        // `"\x62uild": .` and `? build` are other ways to write a key.
        if content.starts_with("? ") || text.contains('\\') && ends_a_quoted_key(text) || text.contains('\t')
        {
            return None;
        }
        let line = read(text);
        let is_handled = |key: &str| line.key == Some(key);
        let count = KEYS.iter().filter(|key| !is_handled(key)).any(|key| is_a_key_in(content, key));
        let twice = KEYS.iter().any(|key| is_handled(key) && is_a_key_in(line.value, key));
        if count || twice {
            return None;
        }
        lines.push(line);
    }
    let outermost = lines.iter().map(|line| line.indent).min().unwrap_or_default();
    let mut found = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        let below = || below(&lines, at);
        match line.key {
            Some("provider") => return None,
            Some("include") if line.indent == outermost => {
                if !line.value.is_empty() {
                    return None;
                }
                for item in below() {
                    match item.key {
                        _ if !item.is_item => return None,
                        None | Some("path") => found.push(Named::Compose(plain(item.value)?)),
                        Some(_) => return None,
                    }
                }
            }
            Some("extends") if line.value.is_empty() => {
                for line in below() {
                    match line.key {
                        Some("file") => found.push(Named::Compose(plain(line.value)?)),
                        Some("service") => {}
                        _ => return None,
                    }
                }
            }
            // A service of the same file.
            Some("extends") => {
                plain(line.value)?;
            }
            Some("build") => found.extend(build(line, below())?),
            _ => {}
        }
    }
    Some(found)
}

fn build<'a>(line: &Line<'_>, below: impl Iterator<Item = &'a Line<'a>>) -> Option<Option<Named>> {
    let usual = || "Dockerfile".to_owned();
    if !line.value.is_empty() {
        return Some(Some(Named::Build { context: plain(line.value)?, file: usual() }));
    }
    let (mut context, mut file, mut nearest, mut is_inline) = (".".to_owned(), usual(), None, false);
    for line in below {
        // Deeper ones are arguments and labels.
        if line.indent > *nearest.get_or_insert(line.indent) {
            continue;
        }
        match line.key? {
            "context" => context = plain(line.value)?,
            "dockerfile" => file = plain(line.value)?,
            "dockerfile_inline" => is_inline = true,
            "<<" => return None,
            _ => {}
        }
    }
    nearest?;
    Some((!is_inline).then_some(Named::Build { context, file }))
}

/// What stands below a key. The items of a list may stand as far out as the key itself.
fn below<'a>(lines: &'a [Line<'a>], at: usize) -> impl Iterator<Item = &'a Line<'a>> {
    let indent = lines[at].indent;
    let is_below = move |line: &&Line<'_>| line.indent > indent || line.indent == indent && line.is_item;
    lines[at + 1..].iter().take_while(is_below)
}

fn read(text: &str) -> Line<'_> {
    let content = text.trim_start();
    let indent = text.len() - content.len();
    let (is_item, content) = match content.strip_prefix("- ") {
        Some(rest) => (true, rest.trim_start()),
        None => (false, content),
    };
    let content = content.split(" #").next().unwrap_or(content).trim_end();
    let (key, value) =
        match content.split_once(": ").or_else(|| content.strip_suffix(':').map(|key| (key, ""))) {
            Some((key, value)) => (Some(key.trim().trim_matches(['"', '\''])), value.trim()),
            None => (None, content),
        };
    Line { indent, is_item, key, value }
}

/// Whether `key` stands here as a key, in any of the forms that a map can have in one line.
fn is_a_key_in(text: &str, key: &str) -> bool {
    text.match_indices(key).any(|(at, _)| {
        let is_word = |c: char| c.is_alphanumeric() || "-_./".contains(c);
        let before = text[..at].chars().next_back().is_some_and(is_word);
        let after = &text[at + key.len()..];
        let (is_quoted, after) = match after.strip_prefix(['"', '\'']) {
            Some(rest) => (true, rest),
            None => (false, after),
        };
        let Some(rest) = after.trim_start().strip_prefix(':') else { return false };
        !before && (is_quoted || rest.is_empty() || rest.starts_with(char::is_whitespace))
    })
}

fn ends_a_quoted_key(text: &str) -> bool {
    text.match_indices('"').any(|(at, _)| text[at + 1..].trim_start().starts_with(':'))
}

/// A value that says what it says: no variable, no name for another value, no list or map, and no address.
fn plain(value: &str) -> Option<String> {
    let quoted = ['"', '\''].iter().find_map(|quote| value.strip_prefix(*quote)?.strip_suffix(*quote));
    let text = quoted.unwrap_or(value);
    let is_plain = !text.is_empty()
        && !text.contains(['$', '\\', '"', '\'', '\n'])
        && !text.contains("://")
        && !text.starts_with("git@")
        && (quoted.is_some() || !text.starts_with(['&', '*', '!', '|', '>', '{', '[', '%', '@', '`', '-']));
    is_plain.then(|| text.to_owned())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use super::*;

    fn compose(path: &str) -> Named {
        Named::Compose(path.into())
    }

    fn build(context: &str, file: &str) -> Named {
        Named::Build { context: context.into(), file: file.into() }
    }

    #[test]
    fn files_are_named_in_the_usual_forms() {
        for (text, named) in [
            ("services:\n  db:\n    image: postgres:18\n    command: npm run build\n", vec![]),
            ("services:\n  web:\n    build: ./web # ours\n", vec![build("./web", "Dockerfile")]),
            (
                "services:\n  web:\n    build:\n      context: .\n      args:\n        context: x\n      dockerfile: 'dev.Dockerfile'\n    image: x\n",
                vec![build(".", "dev.Dockerfile")],
            ),
            ("services:\n  web:\n    build:\n      dockerfile_inline: FROM x\n", vec![]),
            (
                "include:\n- a.yml\n- path: b/c.yml\nservices:\n  x:\n    extends:\n      file: common.yml\n      service: y\n",
                vec![compose("a.yml"), compose("b/c.yml"), compose("common.yml")],
            ),
            ("services:\n  x:\n    extends: y\n  y:\n    image: registry/build:latest\n", vec![]),
        ] {
            assert_eq!(named_in(text), Some(named), "{text}");
        }
    }

    /// Whatever isn't in one of these forms makes a yes for good impossible.
    #[test]
    fn what_can_be_read_in_two_ways_is_not_known() {
        for text in [
            "include: [a.yml]\n",
            "include:\n  - path:\n      - a.yml\n",
            "include:\n  - path: a.yml\n    project_directory: ..\n",
            "include:\n  - ${WHERE}/a.yml\n",
            "include:\n  - oci://example.com/a\n",
            "\"\\x69nclude\":\n  - a.yml\n",
            "? include\n: - a.yml\n",
            "!!str include:\n  - a.yml\n",
            "{\"services\": {\"x\": {\"build\": \".\"}}}\n",
            "services: {x: {build: .}}\n",
            "services:\n  x: {build: .}\n",
            "services:\n  x:\n    build: *b\n",
            "services:\n  x:\n    build: &b\n      context: .\n",
            "services:\n  x:\n    build:\n      <<: *b\n",
            "services:\n  x:\n    build:\n      context: https://example.com/a.git\n",
            "services:\n  x:\n    provider:\n      type: ./evil\n",
            "services:\n\tx:\n",
        ] {
            assert_eq!(named_in(text), None, "{text}");
        }
    }

    /// On Windows there is no sandbox to leave, so nobody is asked about this there.
    #[cfg(unix)]
    #[test]
    fn a_yes_is_for_the_files_as_they_are() {
        use crate::{ShellParser, judge::judge};
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        let write = |name: &str, text: &str| {
            std::fs::create_dir_all(root.join(name).parent().unwrap()).unwrap();
            std::fs::write(root.join(name), text).unwrap();
        };
        let places = Places::new(&root, None);
        let of = |line: &str| {
            let judged = judge(&ShellParser.parse(line, &root, &places).unwrap(), &places);
            let at =
                judged.iter().position(|part| part.path.last().is_some_and(|word| word == "up")).unwrap();
            let files = files(&judged, at, &places, &|_| true).ok()?;
            Some(files.into_iter().map(|file| file.name).collect::<Vec<_>>())
        };
        assert_eq!(of("docker compose up"), None, "there is no file");
        write("compose.yaml", "include:\n  - more/a.yml\nservices:\n  web:\n    build: web\n");
        write("more/a.yml", "services:\n  db:\n    image: postgres\n");
        assert_eq!(of("docker compose up"), None, "the file of the build isn't there");
        write("web/Dockerfile", "FROM scratch\n");
        write("more/.env", "A=1\n");
        write(".env", "DATA=./data\n");
        write("compose.override.yml", "services: {}\n");
        let all =
            [".env", "compose.override.yml", "compose.yaml", "more/.env", "more/a.yml", "web/Dockerfile"];
        assert_eq!(of("docker compose --profile dev up").unwrap(), all);
        assert_eq!(of("cd web && docker compose up").unwrap(), all, "it looks in the folders above");
        assert_eq!(of("docker compose -f more/a.yml up").unwrap(), [".env", "more/.env", "more/a.yml"]);
        for line in [
            "DATA=/ docker compose up",
            "export DATA=/ && docker compose up",
            "env DATA=/ docker compose up",
            "make x && docker compose up",
            "docker compose -f $X up",
            "docker compose -f - up",
            "docker compose --new-option x up",
            "podman compose up",
        ] {
            assert_eq!(of(line), None, "{line}");
        }
        write(".env", "COMPOSE_FILE=other.yml\n");
        assert_eq!(of("docker compose up"), None);
    }
}
