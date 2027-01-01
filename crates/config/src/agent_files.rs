//! Agents that a person makes, changes and deletes by hand: one Markdown file each.
//!
//! A change touches only the lines it is about, so what a page doesn't know of stays as it was written.

use std::{
    fs::{self, OpenOptions},
    io::{self, Write as _},
    path::{Path, PathBuf},
};

use serde_json::Value;

use crate::{
    Config, Customization, Kind as Thing, Level, WriteError,
    files::{self, Stamp},
    front,
    instructions::markdown_in,
    jsonc::Node,
    load_extensions::{bare, check_name},
};

const LARGEST: u64 = 256 * 1024;
/// Windows has devices with these names, whatever ending a file has.
const DEVICES: [&str; 4] = ["con", "prn", "aux", "nul"];

/// What somebody writes down about an agent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentWords {
    pub name: String,
    /// When the model starts it.
    pub description: String,
    /// `None`: those of whoever starts it.
    pub tools: Option<Vec<String>>,
    /// `None`: that of whoever starts it.
    pub model: Option<String>,
    /// What it is told.
    pub prompt: String,
}

/// Who gets a new one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AgentPlace {
    /// The person, in every project.
    #[default]
    Mine,
    /// Everybody who works on this project.
    Project,
}

/// The files of the agents at one moment, without what plugins bring.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentStamps(Vec<(PathBuf, Option<Stamp>)>);

impl AgentWords {
    /// What a file says, or nothing when it can't be read.
    pub fn of(text: &str) -> Option<Self> {
        let front = front::read(text);
        let node = front.node.filter(|_| front.fault.is_none())?;
        let words = |key: &str| match value_of(&node, key)? {
            Value::String(text) => Some(text).filter(|text| !text.trim().is_empty()),
            _ => None,
        };
        let tools = match value_of(&node, "tools") {
            Some(Value::String(text)) => Some(listed(&text)),
            Some(Value::Array(items)) => {
                Some(items.iter().filter_map(|item| item.as_str().map(str::to_owned)).collect())
            }
            _ => None,
        };
        Some(Self {
            name: words("name").unwrap_or_default(),
            description: words("description").unwrap_or_default(),
            tools,
            model: words("model").filter(|model| model != "inherit"),
            prompt: front.body.replace("\r\n", "\n").trim().to_owned(),
        })
    }

    /// A whole new file.
    pub fn file(&self) -> String {
        let mut head = format!("name: {}\ndescription: {}\n", plain(&self.name), plain(&self.description));
        if let Some(tools) = &self.tools {
            head.push_str(&format!("tools: {}\n", line_of(tools)));
        }
        if let Some(model) = &self.model {
            head.push_str(&format!("model: {}\n", plain(model)));
        }
        format!("---\n{head}---\n\n{}\n", self.prompt.trim())
    }

    fn check_name(&self) -> Result<(), String> {
        check_name(&self.name, Thing::Agent).map_err(|why| format!("This name can't be used: {why}"))?;
        let stem = self.name.to_ascii_lowercase();
        let is_port = |start: &str| {
            stem.strip_prefix(start).is_some_and(|rest| matches!(rest.as_bytes(), [b'0'..=b'9']))
        };
        if self.name.contains(['<', '>', '"', '|', '?', ':'])
            || self.name.starts_with('.')
            || DEVICES.contains(&stem.as_str())
            || is_port("com")
            || is_port("lpt")
        {
            return Err(
                "A file can't have this name on every computer. Use letters, numbers and dashes".into()
            );
        }
        Ok(())
    }

    fn check(&self) -> Result<(), String> {
        if self.description.trim().is_empty() {
            return Err("Say what it is for. The model starts it by these words".into());
        }
        if self.prompt.trim().is_empty() {
            return Err("It needs instructions".into());
        }
        Ok(())
    }
}

impl Config {
    /// The file a new agent gets. It is one that other programs read, too, where the folder for them is there
    /// already; with a model of its own only we can use it.
    pub fn agent_file(&self, words: &AgentWords, place: AgentPlace) -> Result<PathBuf, String> {
        let (theirs, ours) = match place {
            AgentPlace::Mine => {
                let paths = self.paths();
                (paths.home.as_ref().map(|home| home.join(".claude")), paths.config.join("agents"))
            }
            AgentPlace::Project => {
                let root = self.read_project().root;
                if self.paths().persons().contains(&root) {
                    return Err("There is no project here".into());
                }
                (Some(root.join(".claude")), root.join(".blinkcode").join("agents"))
            }
        };
        let is_shared = self.settings().claude_files != Some(false) && words.model.is_none();
        let theirs = theirs.filter(|folder| is_shared && folder.is_dir());
        Ok(theirs.map_or(ours, |folder| folder.join("agents")).join(format!("{}.md", words.name)))
    }

    /// Writes a new one into the file that [`agent_file`](Self::agent_file) named. It never takes the place of a file.
    pub fn add_agent(&self, words: &AgentWords, place: AgentPlace, file: &Path) -> Result<(), String> {
        words.check_name()?;
        words.check()?;
        if !self.policy().may_customize(Customization::Agents) {
            return Err("Your company allows only its own agents and those of plugins".into());
        }
        let found = self.find_extensions(&[]);
        let is_it = |name: &str| name.eq_ignore_ascii_case(&words.name);
        if let Some(there) = found.agents().iter().find(|agent| is_it(&agent.entry.name)) {
            return Err(format!(
                "There is an agent {} already, in {}",
                words.name,
                there.entry.origin.file.display()
            ));
        }
        self.put_agent(place, file, &words.file())
    }

    /// The same with the whole text of a file, for one that was deleted and comes back.
    pub fn put_agent(&self, place: AgentPlace, file: &Path, text: &str) -> Result<(), String> {
        if place == AgentPlace::Project && crate::has_secret(text) {
            return Err(WriteError::Secret.to_string());
        }
        let folder = file.parent().unwrap_or(Path::new("."));
        // The person saw a place in the project, and a link that came with it must not lead somewhere else.
        let there = folder.ancestors().find(|folder| folder.exists()).unwrap_or(folder);
        if place == AgentPlace::Project && !self.read_project().holds(there) {
            return Err(format!("{} leads out of the project", folder.display()));
        }
        let why = |error: io::Error| format!("{} can't be written: {error}", folder.display());
        fs::create_dir_all(folder).map_err(why)?;
        write_new(file, text.as_bytes()).map_err(|error| match error.kind() {
            io::ErrorKind::AlreadyExists => format!("{} is there already", file.display()),
            _ => format!("{} can't be written: {error}", file.display()),
        })?;
        // Whoever writes it here has said yes to it. Nothing else in the project counts because of that.
        let found = self.find_extensions(&[]);
        let held = found.held_back().iter().filter(|held| held.origin.file == file);
        let held: Vec<_> = held.filter(|held| held.kind == Thing::Agent.key()).cloned().collect();
        if !held.is_empty() {
            self.approve(&held, true).map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    /// The files of the agents of the person, the project and the company, to see that one has come, gone or changed.
    pub fn agent_stamps(&self) -> AgentStamps {
        let folders = self.own_places().into_iter().map(|folder| folder.join("agents"));
        let files = folders.filter(|folder| folder.is_dir()).flat_map(|folder| markdown_in(&folder, 6));
        AgentStamps(files.map(|file| (file.clone(), Stamp::of(&file))).collect())
    }
}

/// The whole text of the file of an agent.
pub fn read_agent(file: &Path) -> Result<String, String> {
    let content = files::read(file, LARGEST).map_err(|why| match why {
        files::Unread::Missing => format!("{} is gone", file.display()),
        files::Unread::Unusable(why) => format!("{} can't be read: {why}", file.display()),
    })?;
    if content.is_cut() {
        return Err(format!("{} is too large to change here", file.display()));
    }
    String::from_utf8(content.bytes).map_err(|_| format!("{} isn't text in UTF-8", file.display()))
}

/// Changes what differs between `before` and `after`. `seen` is the text that somebody had before them: whatever was
/// written since stays, and they hear of it.
pub fn change_agent(
    file: &Path,
    level: Level,
    seen: &str,
    (before, after): (&AgentWords, &AgentWords),
) -> Result<String, String> {
    after.check()?;
    is_as_seen(file, seen)?;
    // Links in one's own folders are one's own, and those of a project can lead anywhere.
    if level.is_project() && is_link(file) {
        return Err(format!("{} is a link, so it isn't changed here", file.display()));
    }
    let new = changed(seen, before, after)
        .ok_or_else(|| format!("{} is written in a way that can't be changed here", file.display()))?;
    if level.is_project() && crate::has_secret(&new) && !crate::has_secret(seen) {
        return Err(WriteError::Secret.to_string());
    }
    files::write(file, new.as_bytes()).map_err(|error| error.to_string())?;
    Ok(new)
}

/// Deletes the file of an agent, as somebody saw it.
pub fn delete_agent(file: &Path, seen: &str) -> Result<(), String> {
    is_as_seen(file, seen)?;
    // What a link leads to belongs to something else, and only the link could be put back.
    if is_link(file) {
        return Err(format!("{} is a link, so it isn't deleted here", file.display()));
    }
    fs::remove_file(file).map_err(|error| format!("{} can't be deleted: {error}", file.display()))
}

fn is_link(file: &Path) -> bool {
    fs::symlink_metadata(file).is_ok_and(|meta| meta.is_symlink())
}

fn is_as_seen(file: &Path, seen: &str) -> Result<(), String> {
    match read_agent(file)? == seen {
        true => Ok(()),
        false => Err(format!("{} has changed since you opened it. Open it again", file.display())),
    }
}

fn write_new(file: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut new = OpenOptions::new().write(true).create_new(true).open(file)?;
    let done = new.write_all(bytes).and_then(|()| new.sync_all());
    drop(new);
    if done.is_err() {
        // It is ours and not whole.
        let _ = fs::remove_file(file);
    }
    done
}

fn value_of(node: &Node, key: &str) -> Option<Value> {
    node.members().iter().find(|member| bare(&member.key) == bare(key)).map(|member| member.value.to_value())
}

/// `Read, Bash(git log:*)` with the commas inside brackets left alone.
fn listed(text: &str) -> Vec<String> {
    let (mut depth, mut out) = (0i32, vec![String::new()]);
    for letter in text.chars() {
        depth += i32::from(letter == '(') - i32::from(letter == ')');
        match out.last_mut() {
            Some(last) if letter != ',' || depth > 0 => last.push(letter),
            _ => out.push(String::new()),
        }
    }
    out.iter().map(|tool| tool.trim().to_owned()).filter(|tool| !tool.is_empty()).collect()
}

fn line_of(tools: &[String]) -> String {
    if tools.is_empty() { "[]".into() } else { plain(&tools.join(", ")) }
}

/// A value on one line that YAML and we read as the same text.
fn plain(text: &str) -> String {
    let text = text.trim();
    let is_word =
        !["true", "false", "null", "yes", "no", "on", "off", "inherit"].contains(&&*text.to_lowercase());
    let is_simple = text.starts_with(|first: char| first.is_alphabetic())
        && text.chars().all(|letter| letter.is_alphanumeric() || " .,;()/_-+*'!?".contains(letter));
    if is_word && is_simple { text.to_owned() } else { Value::from(text).to_string() }
}

/// The text with only the lines changed that are about something new. `None` when it wouldn't say exactly that.
fn changed(text: &str, before: &AgentWords, after: &AgentWords) -> Option<String> {
    let mut new = text.to_owned();
    if before.description != after.description {
        new = with_line(&new, "description", Some(plain(&after.description)))?;
    }
    if before.tools != after.tools {
        new = with_line(&new, "tools", after.tools.as_deref().map(line_of))?;
    }
    if before.model != after.model {
        new = with_line(&new, "model", after.model.as_deref().map(plain))?;
    }
    if before.prompt.trim() != after.prompt.trim() {
        let body = front::read(&new).body;
        let space = &body[..body.len() - body.trim_start().len()];
        let end = if new.contains("\r\n") { "\r\n" } else { "\n" };
        let words = after.prompt.trim().replace("\r\n", "\n").replace('\n', end);
        new = format!("{}{space}{words}{end}", &new[..new.len() - body.len()]);
    }
    let wanted = AgentWords {
        name: before.name.clone(),
        description: after.description.trim().to_owned(),
        prompt: after.prompt.replace("\r\n", "\n").trim().to_owned(),
        ..after.clone()
    };
    (AgentWords::of(&new)? == wanted && others(text)? == others(&new)?).then_some(new)
}

/// What the head says beside the things a page can change.
fn others(text: &str) -> Option<Vec<(String, Value)>> {
    let node = front::read(text).node?;
    let ours = ["description", "tools", "model"];
    let others = node.members().iter().filter(|member| !ours.contains(&&*bare(&member.key)));
    Some(others.map(|member| (member.key.clone(), member.value.to_value())).collect())
}

/// The head with another value behind this key, without the key, or with it as a new last line.
fn with_line(text: &str, key: &str, value: Option<String>) -> Option<String> {
    let front = front::read(text);
    let members = front.node.as_ref()?.members();
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let is_end = |line: &&str| matches!(line.trim_end(), "---" | "...");
    let start = lines.iter().position(|line| line.trim_start_matches('\u{feff}').trim_end() == "---")?;
    let end = start + 1 + lines[start + 1..].iter().position(is_end)?;
    let there = members.iter().find(|member| bare(&member.key) == key);
    let (from, to, name) = match there {
        Some(member) => {
            let from = member.line as usize - 1;
            // Its value can go on below: further in, or as a list right under it.
            let goes_on = |line: &&&str| line.starts_with([' ', '\t']) || line.starts_with("- ");
            let to = from + 1 + lines[from + 1..end].iter().take_while(goes_on).count();
            (from, to, member.key.as_str())
        }
        None => (end, end, key),
    };
    let break_ = if lines[start].ends_with("\r\n") { "\r\n" } else { "\n" };
    let line = value.map(|value| format!("{name}: {value}{break_}")).unwrap_or_default();
    Some([&lines[..from].concat(), &line, &lines[to..].concat()].map(String::as_str).concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn critic() -> AgentWords {
        AgentWords {
            name: "critic".into(),
            description: "Finds faults: in a change, or in a \"plan\" # really\nUse it often.".into(),
            tools: Some(vec!["Read".into(), "Bash(git log:*, git show:*)".into()]),
            model: Some("deep/flash-4".into()),
            prompt: "Find the faults.\n\n---\nname: not a head\n---".into(),
        }
    }

    #[test]
    fn a_new_file_says_what_was_written() {
        let usual = AgentWords { tools: None, model: None, ..critic() };
        let none = AgentWords { tools: Some(Vec::new()), description: "yes".into(), ..critic() };
        for words in [critic(), usual, none] {
            assert_eq!(AgentWords::of(&words.file()).unwrap(), words, "{}", words.file());
        }
        let simple = AgentWords { description: "Reads a change.".into(), ..critic() }.file();
        assert!(simple.starts_with("---\nname: critic\ndescription: Reads a change.\ntools: "), "{simple}");
    }

    /// Comments, order, other keys and the ends of lines stay, whatever is changed.
    #[test]
    fn a_change_touches_only_its_own_lines() {
        let text = "---\n# ours\ndescription: >\n  Finds\n  faults.\nname: critic\nTools:\n- Read\n- Grep\n\
                    color: red # as ever\nhooks:\n  Stop: []\n---\n\n\nFind them.\n\n";
        for text in [text.to_owned(), text.replace('\n', "\r\n")] {
            let before = AgentWords::of(&text).unwrap();
            assert_eq!(
                (before.description.as_str(), before.prompt.as_str()),
                ("Finds faults.", "Find them.")
            );
            assert_eq!(before.tools, Some(vec!["Read".into(), "Grep".into()]));
            let go = |after: AgentWords| changed(&text, &before, &after).unwrap().replace("\r\n", "\n");
            let plain_text = text.replace("\r\n", "\n");
            assert_eq!(go(before.clone()), plain_text);
            let after = AgentWords { description: "Finds more.".into(), ..before.clone() };
            assert_eq!(go(after), plain_text.replace(">\n  Finds\n  faults.", "Finds more."));
            let after = AgentWords { tools: Some(vec!["Read".into()]), ..before.clone() };
            assert_eq!(go(after), plain_text.replace("Tools:\n- Read\n- Grep", "Tools: Read"));
            let after = AgentWords { tools: None, ..before.clone() };
            assert_eq!(go(after), plain_text.replace("Tools:\n- Read\n- Grep\n", ""));
            let after = AgentWords { model: Some("deep/flash-4".into()), ..before.clone() };
            assert_eq!(go(after), plain_text.replace("  Stop: []\n", "  Stop: []\nmodel: deep/flash-4\n"));
            let after = AgentWords { prompt: "Find\nall.".into(), ..before.clone() };
            assert_eq!(go(after), plain_text.replace("Find them.\n\n", "Find\nall.\n"));
        }
        assert!(changed("no head", &critic(), &AgentWords::default()).is_none());
    }

    #[test]
    fn a_name_has_to_work_as_a_file_everywhere() {
        for wrong in ["", "con", "COM1", "a b", "../up", "a:b", "-x", ".hidden", "what?"] {
            assert!(AgentWords { name: wrong.into(), ..critic() }.check_name().is_err(), "{wrong}");
        }
        for right in ["critic", "code-reviewer", "prüfer", "console"] {
            assert_eq!(AgentWords { name: right.into(), ..critic() }.check_name(), Ok(()), "{right}");
        }
        assert!(AgentWords { prompt: " ".into(), ..critic() }.check().is_err());
    }
}
