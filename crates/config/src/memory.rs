//! Notes the agent keeps between sessions, as plain Markdown a person can read and edit.
//!
//! Each kind of note has a folder in the data folder, never in the repository: one for the
//! person, one for each project, one for each agent that asks for it. A folder holds one file
//! for a note and `MEMORY.md`, a list with one line for each, newest first. The model gets the
//! list at the start and reads a note when it needs it.
//!
//! A project is known by the place of its main folder, so worktrees share their notes, and two
//! clones don't. When a project was moved, [`Memory::moved_from`] finds the old notes.

use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{
    Config, MemoryScope,
    files::{self, Unread},
    front,
    jsonc::Kind,
    secrets::has_secret,
    text,
};

/// What of the list the model gets at the start.
const MOST_LINES: usize = 200;
const MOST_BYTES: usize = 25 * 1024;
/// A note is a fact, not a document.
const LARGEST_NOTE: usize = 16 * 1024;
const INDEX: &str = "MEMORY.md";

/// The notes of one kind.
#[derive(Debug, Clone)]
pub struct Memory {
    folder: PathBuf,
    data: PathBuf,
    /// The main folder of the project, for project notes.
    project: Option<PathBuf>,
    enabled: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Note {
    /// The name of its file without `.md`.
    pub name: String,
    /// One line for the list.
    pub summary: String,
    pub text: String,
    /// The day it was saved, such as `2026-12-30`.
    pub saved: String,
    pub by: Author,
}

/// Who wrote a note. What the model wrote by itself can be wrong, and is marked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Author {
    #[default]
    Person,
    Model,
}

/// What the model is told about the notes at the start.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemoryIndex {
    pub text: String,
    /// Older lines that did not fit. The text says so too.
    pub left_out: usize,
}

#[derive(Debug, thiserror::Error)]
pub enum MemoryError {
    #[error("Notes are switched off. Nothing was saved.")]
    Off,
    #[error(
        "This looks like it holds a key or password. Notes are plain files, so it was not saved. Put it in an environment variable or a password manager."
    )]
    Secret,
    #[error("{0}")]
    Refused(String),
    #[error("could not change the notes: {0}")]
    Io(#[from] io::Error),
}

impl Config {
    /// The notes for every project, or for this one.
    pub fn memory(&self, scope: MemoryScope) -> Memory {
        self.memory_in(scope, None)
    }

    /// The notes one agent keeps for itself.
    pub fn agent_memory(&self, agent: &str, scope: MemoryScope) -> Memory {
        self.memory_in(scope, Some(agent))
    }

    fn memory_in(&self, scope: MemoryScope, agent: Option<&str>) -> Memory {
        let settings = &self.settings().memory;
        let paths = self.paths();
        let base = match &settings.directory {
            Some(own) => paths.resolve(&paths.config, own),
            None => paths.data.join("memory"),
        };
        let project = (scope == MemoryScope::Project).then(|| self.project().main.clone());
        let mut folder = match &project {
            Some(project) => base.join("projects").join(folder_name(project)),
            None => base.join("user"),
        };
        if let Some(agent) = agent {
            folder = folder.join("agents").join(slug(agent, agent));
        }
        Memory { folder, data: paths.data.clone(), project, enabled: settings.enabled != Some(false) }
    }

    /// What the model is told about all notes: the person's, then the project's. Empty when
    /// there are none or they are switched off.
    pub fn memory_prompt(&self) -> String {
        let parts: Vec<String> = [
            (MemoryScope::User, "about this person, for every project"),
            (MemoryScope::Project, "about this project"),
        ]
        .into_iter()
        .filter_map(|(scope, about)| {
            let memory = self.memory(scope);
            let index = memory.index();
            (!index.text.is_empty()).then(|| format!("## Notes {about}\n\n{}", index.text))
        })
        .collect();
        if parts.is_empty() {
            return String::new();
        }
        format!(
            "# Notes from earlier sessions\nRead one with Notes when it matters, by its name without `.md`. A note can be out of date: check names and commands against the project before you use them, and correct a wrong note instead of adding another. Where notes disagree, the project's count more than the person's, and instruction files count more than notes.\n\n{}\n",
            parts.join("\n")
        )
    }
}

impl Memory {
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The list, for the person to open in an editor.
    pub fn index_file(&self) -> PathBuf {
        self.folder.join(INDEX)
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// The list as the model gets it, newest first, held to a limit.
    pub fn index(&self) -> MemoryIndex {
        if !self.enabled {
            return MemoryIndex::default();
        }
        let Ok(all) = read(&self.index_file()) else { return MemoryIndex::default() };
        let (all, _) = text::show_hidden(&all);
        let mut index = MemoryIndex::default();
        let lines: Vec<&str> =
            all.lines().filter(|line| !line.trim().is_empty() && !line.starts_with("# ")).collect();
        for (count, line) in lines.iter().enumerate() {
            if count >= MOST_LINES || index.text.len() + line.len() > MOST_BYTES {
                index.left_out = lines.len() - count;
                index.text.push_str(&format!(
                    "({} older notes are not listed here. They are in {INDEX}.)\n",
                    index.left_out
                ));
                break;
            }
            index.text.push_str(line);
            index.text.push('\n');
        }
        index
    }

    /// Every note, newest first, and what is wrong with files that can't be read.
    pub fn notes(&self) -> (Vec<Note>, Vec<String>) {
        let (mut notes, mut problems) = (Vec::new(), Vec::new());
        let index = read(&self.index_file()).unwrap_or_default();
        let listed: Vec<String> = index.lines().filter_map(linked).map(str::to_owned).collect();
        let mut names: Vec<String> = fs::read_dir(&self.folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| name != INDEX && !name.starts_with('.'))
            .filter_map(|name| Some(name.strip_suffix(".md")?.to_owned()))
            .collect();
        for name in listed.iter().filter(|name| !names.contains(name)) {
            problems.push(format!("{INDEX} lists {name}.md, which isn't there."));
        }
        names.sort_by_key(|name| {
            (listed.iter().position(|there| there == name).unwrap_or(usize::MAX), name.clone())
        });
        for name in names {
            match self.note(&name) {
                Ok(note) => notes.push(note),
                Err(why) => problems.push(format!("{name}.md: {why}")),
            }
        }
        (notes, problems)
    }

    /// One note, by its name.
    pub fn read(&self, name: &str) -> Result<Note, MemoryError> {
        let name = name.trim().trim_end_matches(".md");
        if !self.enabled {
            return Err(MemoryError::Off);
        }
        if !is_name(name) {
            return Err(MemoryError::Refused("This is not the name of a note.".into()));
        }
        self.note(name).map_err(|why| MemoryError::Refused(format!("The note {name}: {why}.")))
    }

    fn note(&self, name: &str) -> Result<Note, String> {
        let text = read(&self.folder.join(format!("{name}.md"))).map_err(|error| match error {
            Unread::Missing => "it isn't there".to_owned(),
            Unread::Unusable(why) => why,
        })?;
        let front = front::read(&text);
        if let Some(fault) = front.fault {
            return Err(format!("line {}: {}", fault.line, fault.message));
        }
        let value =
            |key: &str| match front.node.as_ref().and_then(|node| node.get(key)).map(|node| &node.kind) {
                Some(Kind::Text(text)) => text.clone(),
                _ => String::new(),
            };
        let body = front.body.trim().to_owned();
        let summary =
            Some(value("description")).filter(|text| !text.is_empty()).unwrap_or_else(|| first_line(&body));
        let by = if value("by") == "model" { Author::Model } else { Author::Person };
        Ok(Note { name: name.into(), summary, saved: value("saved"), by, text: body })
    }

    /// Saves a note, and gives the one it replaces, so that a change can be undone. A note with
    /// the same name, or with the same words, is replaced and not doubled.
    pub fn save(&self, summary: &str, body: &str, by: Author) -> Result<(Note, Option<Note>), MemoryError> {
        let summary = first_line(&text::show_hidden(summary).0);
        let body = text::show_hidden(body.trim()).0;
        if !self.enabled {
            return Err(MemoryError::Off);
        }
        if has_secret(&summary) || has_secret(&body) {
            return Err(MemoryError::Secret);
        }
        if summary.is_empty() {
            return Err(MemoryError::Refused("A note needs a line that says what it is about.".into()));
        }
        if body.len() > LARGEST_NOTE || summary.len() > 400 {
            return Err(MemoryError::Refused(
                "The note is too long. Keep one fact, in under 16 KB, and a short first line.".into(),
            ));
        }
        let note = Note {
            name: slug(&summary, &format!("{summary}\n{body}")),
            summary,
            text: body,
            saved: today(),
            by,
        };
        let old = self.changing(|| {
            let index = read_or_empty(&self.index_file())?;
            let same = |line: &&str| {
                linked(line).is_some()
                    && summary_of(line).is_some_and(|there| there.eq_ignore_ascii_case(&note.summary))
            };
            let name = index.lines().find(same).and_then(linked).map_or(note.name.clone(), str::to_owned);
            let note = Note { name, ..note.clone() };
            let old = self.note(&note.name).ok();
            self.put(&note, &index)?;
            Ok((note, old))
        })?;
        Ok(old)
    }

    /// Puts a note back as it was, after [`Memory::save`] or [`Memory::forget`].
    pub fn restore(&self, note: &Note) -> Result<(), MemoryError> {
        if !is_name(&note.name) {
            return Err(MemoryError::Refused("This is not the name of a note.".into()));
        }
        self.changing(|| self.put(note, &read_or_empty(&self.index_file())?))
    }

    /// Deletes a note and its line in the list, and gives it back for an undo. Sessions saved
    /// earlier can still hold what it said; tell the person so.
    pub fn forget(&self, name: &str) -> Result<Option<Note>, MemoryError> {
        if !is_name(name) {
            return Err(MemoryError::Refused("This is not the name of a note.".into()));
        }
        self.changing(|| {
            let note = self.note(name).ok();
            match fs::remove_file(self.folder.join(format!("{name}.md"))) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
            let index = read_or_empty(&self.index_file())?;
            let kept: String = index
                .lines()
                .filter(|line| linked(line) != Some(name))
                .map(|line| format!("{line}\n"))
                .collect();
            if kept.lines().count() < index.lines().count() {
                files::write(&self.index_file(), kept.as_bytes())?;
            }
            Ok(note)
        })
    }

    /// Another folder of notes that belonged to this project before it was moved: it has the
    /// same remote, and its own place no longer exists. Offer it to the person.
    pub fn moved_from(&self) -> Option<PathBuf> {
        let project = self.project.as_ref().filter(|_| self.enabled && !self.folder.exists())?;
        let remote = remote_of(project)?;
        let entries = fs::read_dir(self.folder.parent()?).ok()?;
        entries.flatten().take(10_000).map(|entry| entry.path()).find(|folder| {
            let Ok(about) = fs::read_to_string(folder.join(".project")) else { return false };
            let mut lines = about.lines();
            let gone = lines.next().is_some_and(|place| !Path::new(place).exists());
            gone && lines.next() == Some(&remote)
        })
    }

    /// Takes over the notes [`Memory::moved_from`] found.
    pub fn adopt(&self, old: &Path) -> Result<(), MemoryError> {
        files::locked(&self.data, &self.index_file(), || {
            if self.folder.exists() {
                return Err(io::Error::new(io::ErrorKind::AlreadyExists, "this project already has notes"));
            }
            fs::rename(old, &self.folder)?;
            self.describe()
        })?;
        Ok(())
    }

    fn changing<T>(&self, work: impl FnOnce() -> io::Result<T>) -> Result<T, MemoryError> {
        Ok(files::locked(&self.data, &self.index_file(), work)?)
    }

    fn put(&self, note: &Note, index: &str) -> io::Result<()> {
        if !self.folder.exists() {
            fs::create_dir_all(&self.folder)?;
            private(&self.folder)?;
            self.describe()?;
        }
        let by = if note.by == Author::Model { "model" } else { "person" };
        let description = serde_json::to_string(&note.summary)?;
        let file =
            format!("---\ndescription: {description}\nsaved: {}\nby: {by}\n---\n{}\n", note.saved, note.text);
        files::write(&self.folder.join(format!("{}.md", note.name)), file.as_bytes())?;
        // What a person wrote between the lines stays where it is. The new line goes on top.
        let line = format!(
            "- [{}]({}.md) ({}{})",
            note.summary.replace(['[', ']'], ""),
            note.name,
            note.saved,
            if by == "model" { ", by the model" } else { "" }
        );
        let mut lines: Vec<&str> = index.lines().filter(|there| linked(there) != Some(&note.name)).collect();
        if lines.is_empty() {
            lines.push("# Notes");
        }
        let place = lines.iter().position(|line| linked(line).is_some()).unwrap_or(lines.len());
        lines.insert(place, &line);
        files::write(&self.index_file(), format!("{}\n", lines.join("\n")).as_bytes())
    }

    /// Remembers which project a folder is for, to find it again after a move.
    fn describe(&self) -> io::Result<()> {
        let Some(project) = &self.project else { return Ok(()) };
        let about = format!("{}\n{}\n", project.display(), remote_of(project).unwrap_or_default());
        files::write(&self.folder.join(".project"), about.as_bytes())
    }
}

fn read(path: &Path) -> Result<String, Unread> {
    let content = files::read(path, 4 << 20)?;
    text::decode(&content.bytes).map(|(text, _)| text).map_err(Unread::Unusable)
}

/// Before a change: a list that can't be read must not be replaced by an empty one.
fn read_or_empty(path: &Path) -> io::Result<String> {
    match read(path) {
        Ok(text) => Ok(text),
        Err(Unread::Missing) => Ok(String::new()),
        Err(Unread::Unusable(why)) => Err(io::Error::other(format!("{}: {why}", path.display()))),
    }
}

/// The note a line of the list points to.
fn linked(line: &str) -> Option<&str> {
    let start = line.find("](")? + 2;
    let end = line[start..].find(')')? + start;
    line[start..end].strip_prefix("./").unwrap_or(&line[start..end]).strip_suffix(".md")
}

fn summary_of(line: &str) -> Option<&str> {
    Some(&line[line.find('[')? + 1..line.find("](")?])
}

fn first_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .chars()
        .filter(|letter| !letter.is_control())
        .collect()
}

fn is_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains(['/', '\\', ':', '\0'])
        && format!("{name}.md") != INDEX
}

/// A file name from the first words, made unique by a hash when words were lost.
fn slug(words: &str, whole: &str) -> String {
    let mut out = String::new();
    for letter in words.chars().take(200) {
        if letter.is_ascii_alphanumeric() {
            out.push(letter.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= 48 {
            break;
        }
    }
    let out = out.trim_end_matches('-');
    let hash = &files::hash(whole.as_bytes())[..6];
    if out.is_empty() { format!("note-{hash}") } else { format!("{out}-{hash}") }
}

/// A name a person recognises, and a hash of the whole path so that no two projects meet.
fn folder_name(project: &Path) -> String {
    let path = project.to_string_lossy();
    let path = if cfg!(windows) { path.to_lowercase() } else { path.into_owned() };
    let name: String = project
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .chars()
        .map(|letter| if letter.is_alphanumeric() || matches!(letter, '-' | '_') { letter } else { '-' })
        .take(40)
        .collect();
    format!("{name}-{}", &files::hash(path.as_bytes())[..12])
}

/// The address of the repository's `origin`, without a login.
fn remote_of(project: &Path) -> Option<String> {
    let config = fs::read_to_string(project.join(".git/config")).ok()?;
    let part = config.split("[remote \"origin\"]").nth(1)?;
    let part = part.split("\n[").next()?;
    let url =
        part.lines().find_map(|line| line.trim().strip_prefix("url")?.trim_start().strip_prefix('='))?.trim();
    let bare = url.split_once("://").map_or(url, |(_, rest)| rest);
    let bare = bare.rsplit_once('@').map_or(bare, |(_, rest)| rest);
    Some(bare.trim_end_matches('/').trim_end_matches(".git").replacen(':', "/", 1).to_lowercase())
}

/// Notes are for this person only.
fn private(folder: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(folder, fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(not(unix))]
    let _ = folder;
    Ok(())
}

fn today() -> String {
    let days = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs() / 86_400);
    date_of(days as i64)
}

/// The date of a day counted from 1970-01-01 (days to civil, Howard Hinnant's public algorithm).
fn date_of(days: i64) -> String {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_right() {
        assert_eq!(
            [date_of(0), date_of(19_782), date_of(20_817)],
            ["1970-01-01", "2024-02-29", "2026-12-30"]
        );
    }

    /// AGENT-337: names that look alike never share a folder.
    #[test]
    fn projects_never_share_a_folder() {
        let paths = ["/w/a-b", "/w/a/b", "/w/한글", "/w/문서", "/x/a-b"];
        let names: std::collections::HashSet<_> =
            paths.iter().map(|path| folder_name(Path::new(path))).collect();
        assert_eq!(names.len(), paths.len());
    }
}
