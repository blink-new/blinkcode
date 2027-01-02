//! What a prompt names with `@`: files and folders, lines of a file, things a server offers,
//! and agents. Files go through the `Read` tool, so refusals, the journal of what was read and
//! the instructions of folders hold for them as for a call.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};

use blinkcode_protocol::{Access, EventBody, Part, ToolContent, away};
use serde_json::{Value, json};
use tokio::task::spawn_blocking;

use crate::{
    Verdict,
    agent::from_program,
    crew::{TASK, defang},
    host::AgentHost,
    record::SKILL,
};

/// More things than this in one prompt are no mentions any more, but a pasted list.
const MOST: usize = 50;
/// Said to the model of a file that a skill names and that isn't attached.
const LATER: &str = "Read it if you need it.";
/// A name can come from a text that somebody pasted, so it is no yes to go there.
const AWAY: &str = "It is on another computer, and looking there can send it your sign-in, so it wasn't attached. The agent can \
                    ask you to read it.";
/// What a name may not end with when it is only the end of a sentence.
const ENDS: [char; 10] = ['.', ',', ';', ':', '!', '?', ')', ']', '}', '\''];

/// One `@` in a text.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Mention {
    /// Without the `@`, quotes and lines.
    name: String,
    /// The same with the lines, for a file that is really called like that.
    whole: String,
    /// First and last line, counted from 1.
    lines: Option<(u64, u64)>,
    /// It was in quotes, so nothing at its end belongs to a sentence.
    quoted: bool,
}

/// Finds them outside of code blocks. An `@` inside a word, as in an address, is none.
fn mentions(text: &str) -> Vec<Mention> {
    let mut found = Vec::new();
    let mut in_code = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
            continue;
        }
        let mut before = ' ';
        let mut rest = line;
        while let Some(c) = rest.chars().next().filter(|_| !in_code) {
            let after = &rest[c.len_utf8()..];
            let starts = before.is_whitespace() || matches!(before, '(' | '[' | '{' | '"' | '\'' | ',');
            if c == '@' && starts {
                let (whole, quoted, left) = one(after);
                if !whole.is_empty() {
                    let (name, lines) = split_lines(&whole);
                    found.push(Mention { name, whole, lines, quoted });
                }
                (before, rest) = (' ', left);
            } else {
                (before, rest) = (c, after);
            }
        }
    }
    found
}

/// The name behind an `@`, whether it was in quotes, and what is left of the line.
fn one(text: &str) -> (String, bool, &str) {
    let end_of_word = |text: &str| text.find(char::is_whitespace).unwrap_or(text.len());
    if let Some(inner) = text.strip_prefix('"')
        && let Some(end) = inner.find('"')
    {
        // `@"a file"#3-5`
        let behind = &inner[end + 1..];
        let lines = if behind.starts_with('#') { &behind[..end_of_word(behind)] } else { "" };
        return (format!("{}{lines}", &inner[..end]), true, &behind[lines.len()..]);
    }
    let end = end_of_word(text);
    (text[..end].to_owned(), false, &text[end..])
}

/// `#20-45`, `#L20-L45`, `#20`.
fn split_lines(whole: &str) -> (String, Option<(u64, u64)>) {
    let read = |text: &str| text.trim_start_matches('L').trim_end_matches(ENDS).parse::<u64>().ok();
    if let Some((name, lines)) = whole.rsplit_once('#')
        && let (first, last) = lines.split_once('-').unwrap_or((lines, lines))
        && let (Some(first), Some(last)) = (read(first), read(last))
    {
        return (name.to_owned(), Some((first, last)));
    }
    (whole.to_owned(), None)
}

/// What stands at a path.
enum Place {
    File(PathBuf),
    Folder(PathBuf),
    /// On another computer, where nobody looks before the person said yes.
    Away,
    /// A device, a pipe or a socket, which could be read for ever.
    Other,
}

/// Looks at the disk. Also gives the lines, which a file that is really called `a#3` has not.
fn look(cwd: &Path, home: Option<&Path>, mention: &Mention) -> Option<(Place, Option<(u64, u64)>)> {
    let at = |name: &str| {
        let path = match (name.strip_prefix("~/"), home) {
            (Some(rest), Some(home)) => home.join(rest),
            _ => cwd.join(name),
        };
        // Windows finds `a.rs` under the name `a.rs.` too, and the dot belongs to the sentence.
        if cfg!(windows) && path.file_name().is_some_and(|name| name.to_string_lossy().ends_with('.')) {
            return None;
        }
        if away(&path).is_some() {
            return Some(Place::Away);
        }
        let meta = std::fs::metadata(&path).ok()?;
        Some(if meta.is_file() {
            Place::File(path)
        } else if meta.is_dir() {
            Place::Folder(path)
        } else {
            Place::Other
        })
    };
    if let Some(place) = at(&mention.whole) {
        return Some((place, None));
    }
    if let Some(place) = at(&mention.name) {
        return Some((place, mention.lines));
    }
    let mut name = mention.name.as_str();
    while let Some(shorter) = name.strip_suffix(ENDS).filter(|name| !mention.quoted && !name.is_empty()) {
        name = shorter;
        if let Some(place) = at(name) {
            return Some((place, mention.lines));
        }
    }
    None
}

/// Whether it can only have been meant as a file: its folder is there.
fn is_probably_a_file(cwd: &Path, name: &str) -> bool {
    let path = cwd.join(name);
    name.contains(['/', '.']) && path.parent().is_some_and(Path::is_dir) && path.file_name().is_some()
}

impl AgentHost {
    /// The parts to put behind a prompt for what it names. What can't be attached is said to
    /// the person, and the prompt goes on without it.
    pub async fn attach_mentions(self: &Arc<Self>, parts: &[Part]) -> Vec<Part> {
        let texts = parts.iter().filter_map(|part| match part {
            // Words of a skill aren't the person's.
            Part::Text { text } if !text.starts_with(SKILL) => Some(text.as_str()),
            _ => None,
        });
        let mut seen = HashSet::new();
        let found: Vec<Mention> =
            texts.flat_map(mentions).filter(|mention| seen.insert(mention.clone())).take(MOST).collect();
        let mut attached = Vec::new();
        for mention in found {
            match self.attach(&mention).await {
                Ok(parts) => attached.extend(parts),
                Err(problem) => {
                    self.emit(EventBody::Notice {
                        text: format!("@{} is not attached. {problem}", mention.whole),
                    });
                }
            }
        }
        attached
    }

    /// The files a skill or a command names. Whoever wrote it isn't the person, so only what needs
    /// no question is attached. Of the rest the model hears, and can ask to read it.
    pub async fn attach_for_skill(self: &Arc<Self>, files: &[String]) -> Vec<Part> {
        let mut attached = Vec::new();
        for name in files.iter().take(MOST) {
            let mention = Mention { name: name.clone(), whole: name.clone(), lines: None, quoted: true };
            let (cwd, home) = (self.place.cwd.clone(), std::env::home_dir());
            let place = spawn_blocking(move || look(&cwd, home.as_deref(), &mention)).await.ok().flatten();
            let parts = match place {
                Some((Place::File(path), _)) => self.attach_read("file", &path, None, false).await,
                Some((Place::Folder(_) | Place::Away, _)) => Err(LATER.into()),
                _ => Err("It isn't there.".into()),
            };
            attached.extend(parts.unwrap_or_else(|why| {
                vec![Part::Text { text: from_program(&format!("The skill names the file {name}. {why}")) }]
            }));
        }
        attached
    }

    async fn attach(self: &Arc<Self>, mention: &Mention) -> Result<Vec<Part>, String> {
        let (cwd, home) = (self.place.cwd.clone(), std::env::home_dir());
        let wanted = mention.clone();
        let place = spawn_blocking(move || {
            let place = look(&cwd, home.as_deref(), &wanted);
            let is_missing = place.is_none() && is_probably_a_file(&cwd, &wanted.name);
            (place, is_missing)
        });
        let (place, is_missing) = place.await.map_err(|error| error.to_string())?;
        match place {
            Some((Place::File(path), lines)) => return self.attach_read("file", &path, lines, true).await,
            Some((Place::Folder(path), _)) => return self.attach_read("folder", &path, None, true).await,
            Some((Place::Away, _)) => return Err(AWAY.into()),
            Some((Place::Other, _)) => return Err("It is a device, a pipe or a socket, not a file.".into()),
            None => {}
        }
        if let Some(servers) = &self.shared.parts.servers
            && let Some(read) = servers.read(&mention.whole).await
        {
            return Ok(as_parts(&format!("from=\"{}\"", mention.whole), read?));
        }
        let name = mention.name.trim_end_matches(ENDS);
        if self.shared.crew.has(name) && self.tools.has(TASK) {
            let note = format!("The person names the agent {name}. Start it with {TASK} for this.");
            return Ok(vec![Part::Text { text: from_program(&note) }]);
        }
        if is_missing { Err("There is no such file.".into()) } else { Ok(Vec::new()) }
    }

    /// When the person named it, that answers every question, and a rule that says no still counts. What
    /// anybody else names has to need no question.
    fn may_read(&self, input: &Value, access: &Access, by_person: bool) -> Result<(), String> {
        match self.verdict(&self.check("Read", input, access)) {
            Verdict::Allow { .. } => Ok(()),
            _ if !by_person => Err(LATER.into()),
            Verdict::Ask { .. } => Ok(()),
            Verdict::Deny { reason } => Err(reason),
        }
    }

    async fn attach_read(
        self: &Arc<Self>,
        what: &str,
        path: &Path,
        lines: Option<(u64, u64)>,
        by_person: bool,
    ) -> Result<Vec<Part>, String> {
        let tool =
            self.tools.take("Read").map_err(|_| "The tool that reads files is switched off.".to_owned())?;
        let mut input = json!({"file_path": path});
        let mut label = format!("{what}=\"{}\"", path.display());
        if let Some((first, last)) = lines {
            if first == 0 || last < first {
                return Err(format!("Lines {first} to {last} are no lines. Write #20-45."));
            }
            input["offset"] = json!(first);
            input["limit"] = json!(last - first + 1);
            label.push_str(&format!(" lines=\"{first}-{last}\""));
        }
        let input = tool.prepare(input).map_err(|error| error.to_string())?;
        let context = self.context_for("mention");
        // As for a call: the tool keeps where this leads, and opens nothing else after the answer.
        let access = tool.access(&input, &context).map_err(|error| error.to_string())?;
        self.may_read(&input, &access, by_person)?;
        let output = tool.run(input, context).await.map_err(|error| error.to_string())?;
        let mut parts = as_parts(&label, output.content);
        if let Some(text) = self.told_by(&[path.to_path_buf()]).await {
            parts.push(Part::Text { text: from_program(&text) });
        }
        Ok(parts)
    }
}

fn attached(label: &str, text: &str) -> Part {
    let label = label.replace(['\n', '<', '>'], " ");
    Part::Text { text: format!("<attached {label}>\n{}\n</attached>", defang(text).trim_end()) }
}

fn as_parts(label: &str, content: Vec<ToolContent>) -> Vec<Part> {
    let mut parts = Vec::new();
    for content in content {
        match content {
            ToolContent::Text { text } => parts.push(attached(label, &text)),
            ToolContent::Image { media_type, data } => parts.push(Part::Image { media_type, data }),
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(text: &str) -> Vec<(String, Option<(u64, u64)>)> {
        mentions(text).into_iter().map(|mention| (mention.name, mention.lines)).collect()
    }

    /// AGENT-401, AGENT-414
    #[test]
    fn only_an_at_sign_before_a_word_is_a_mention() {
        let text = "look at @src/main.rs#20-45, (@b.txt) and @\"docs/My Plan.md\"#L3 for me@host.com";
        assert_eq!(
            names(text),
            [
                ("src/main.rs".into(), Some((20, 45))),
                ("b.txt)".into(), None),
                ("docs/My Plan.md".into(), Some((3, 3))),
            ]
        );
        assert_eq!(names("```\n@Injectable()\n```\nx@y @"), []);
        assert_eq!(names("@a.rs#L20-L10"), [("a.rs".into(), Some((20, 10)))]);
    }

    /// AGENT-401, AGENT-404, AGENT-410
    #[test]
    fn what_is_on_the_disk_decides() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        for name in ["a.rs", "a.rs#7", "end."] {
            std::fs::write(root.join(name), "x").unwrap();
        }
        std::fs::create_dir(root.join("sub")).unwrap();
        let find = |text: &str| {
            let mention = mentions(text).remove(0);
            look(root, None, &mention).map(|(place, lines)| match place {
                Place::File(path) | Place::Folder(path) => {
                    (path.file_name().unwrap().to_string_lossy().into_owned(), lines)
                }
                Place::Other | Place::Away => panic!("none of these is a device, and all are here"),
            })
        };
        assert_eq!(find("@a.rs#3-5"), Some(("a.rs".into(), Some((3, 5)))));
        assert_eq!(find("@a.rs#7"), Some(("a.rs#7".into(), None)), "a file with that name wins");
        assert_eq!(find("@a.rs."), Some(("a.rs".into(), None)));
        assert_eq!(find("@sub/"), Some(("sub".into(), None)));
        assert_eq!(find("@nothing.rs"), None);
        assert!(is_probably_a_file(root, "nothing.rs") && !is_probably_a_file(root, "types/node"));
        assert!(!is_probably_a_file(root, "Injectable"));
        #[cfg(unix)]
        for (name, is_away) in [("@/dev/zero", false), ("@/net/fileserver.invalid/x.md", true)] {
            let found = look(root, None, &mentions(name)[0]);
            let is_right = if is_away {
                matches!(found, Some((Place::Away, _)))
            } else {
                matches!(found, Some((Place::Other, _)))
            };
            assert!(is_right, "{name}");
        }
    }
}
