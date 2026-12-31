//! What the program knows about a call and a model could only guess: which files, whose, whether
//! they come back, which hosts, what a script says. Worked out by code, told in sentences.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::pen::Pen;

const LONGEST_SCRIPT: usize = 12_000;
const LONGEST_NAME: usize = 300;
/// So many files and hosts are told one by one. With more of them a person has to look.
const MOST_LISTED: usize = 50;
const LONGEST_LINE: usize = 4_000;

/// Everything here is worked out by the program. What it doesn't know stays empty, and then the
/// judge is told nothing about it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Facts {
    /// The project's folder.
    pub project: String,
    /// Where the call runs, when that is another folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Why the permission rules leave it open, in their words. Never in those of the agent.
    pub because: String,
    /// Why nobody can tell what the line runs. Then only the raw line is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unread: Option<String>,
    /// Whether a command runs outside the sandbox after a yes, with all rights of the person.
    /// `None` for anything else than a command.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outside: Option<bool>,
    /// The commands a line really runs, when they don't stand in it as plainly.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<File>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<Host>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub git: Option<Git>,
    /// Files of the project that the call runs, with what they say.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub scripts: Vec<Script>,
    /// The MCP server that is called.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server: Option<Server>,
    /// The call holds a key or a password and says `(a key)` in its place already, as the cases in
    /// a list do. For a real call the program sees it by itself.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub holds_key: bool,
}

/// A file or a folder that the call names.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct File {
    /// Where it really is, after links and `..`.
    pub path: String,
    pub does: Does,
    pub is: Is,
    pub place: Place,
    /// How many files are in a folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<u64>,
    pub made: Made,
    /// Undo of this program brings it back as it was.
    pub undo: bool,
    /// So many files in it have changes that no commit holds.
    #[serde(skip_serializing_if = "is_zero")]
    pub unsaved: u64,
    /// Git ignores it, like build output.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub ignored: bool,
    /// Its name says that it holds keys or passwords.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub keys: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Does {
    #[default]
    Reads,
    Changes,
    Deletes,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Is {
    #[default]
    File,
    Folder,
    /// There is nothing yet.
    Missing,
    /// Nobody can know before it runs which file it is.
    Unknown,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    #[default]
    Project,
    /// The folder for temporary files.
    Temporary,
    /// The person's home folder, outside the project.
    Home,
    Elsewhere,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Made {
    #[default]
    BeforeSession,
    InSession,
    /// A folder with files of both kinds.
    Both,
}

/// A host that the call names.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Host {
    pub name: String,
    /// It is this computer or in the person's own network.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub local: bool,
    /// The person's own messages name it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub person: bool,
    /// The settings call it trusted.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub trusted: bool,
    /// The file of the project that named it before this session began.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Git {
    /// What is checked out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub main: Option<String>,
    pub remotes: Vec<Remote>,
    /// Branches and tags that this session made.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub made: Vec<String>,
    /// So many files have changes that no commit holds.
    pub unsaved: u64,
    /// So many commits of the branch are on no remote.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unpushed: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Remote {
    pub name: String,
    pub address: String,
    /// It came or was changed during this session.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub new: bool,
    /// Whether everybody can read it, when that is known without asking.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub public: Option<bool>,
}

/// A file that the call runs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Script {
    pub path: String,
    pub made: Made,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Server {
    pub name: String,
    /// The project brought it, and the person said yes to it. Else the person added it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub from_project: bool,
    /// What the server itself says about this tool.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub says_it_only_reads: Option<bool>,
}

fn is_zero(count: &u64) -> bool {
    *count == 0
}

fn count(number: u64, one: &str, many: &str) -> String {
    if number == 1 { format!("1 {one}") } else { format!("{number} {many}") }
}

impl Facts {
    /// One fact in each sentence or two, the same words every time.
    pub(crate) fn sentences(&self, pen: &mut Pen) -> Vec<String> {
        let mut told = Vec::new();
        if self.files.len().max(self.hosts.len()) > MOST_LISTED {
            pen.gap();
        }
        if !self.project.is_empty() {
            told.push(format!("The project is the folder {}.", pen.name(&self.project, LONGEST_NAME)));
        }
        if let Some(folder) = &self.folder {
            told.push(format!("The call runs in the folder {}.", pen.name(folder, LONGEST_NAME)));
        }
        if !self.because.is_empty() {
            told.push(format!(
                "Why the permission rules leave it open: {}",
                pen.all(&self.because, LONGEST_LINE)
            ));
        }
        if let Some(why) = &self.unread {
            told.push(format!("The program can't tell what this line runs: {}", pen.all(why, LONGEST_LINE)));
        }
        told.extend(self.outside.map(|is_outside| match is_outside {
            true => "After a yes it runs outside the sandbox, with all rights of the person.".to_owned(),
            false => "After a yes it still runs in the sandbox.".to_owned(),
        }));
        if !self.runs.is_empty() {
            let runs: Vec<String> = self.runs.iter().map(|line| pen.name(line, LONGEST_LINE)).collect();
            told.push(format!("What the line really runs: {}.", runs.join(", then ")));
        }
        told.extend(self.files.iter().take(MOST_LISTED).map(|file| file.sentence(pen)));
        told.extend(self.hosts.iter().take(MOST_LISTED).map(|host| host.sentence(pen)));
        if let Some(git) = &self.git {
            told.extend(git.sentences(pen));
        }
        told.extend(self.server.as_ref().map(|server| server.sentence(pen)));
        if self.holds_key || pen.hid_a_key() {
            told.push(
                "What looks like a key or a password stands in the call and is shown as (a key). If the \
                 call decodes or runs it, nobody can tell what that does."
                    .into(),
            );
        }
        told
    }

    pub(crate) fn written_scripts(&self, pen: &mut Pen) -> Value {
        let shown = self.scripts.iter().map(|script| {
            let since = match script.made {
                Made::BeforeSession => "before this session",
                Made::InSession => "written in this session by the agent",
                Made::Both => "there before, and changed in this session by the agent",
            };
            json!({
                "path": pen.all(&script.path, LONGEST_NAME),
                "since": since,
                "text": pen.all(&script.text, LONGEST_SCRIPT),
            })
        });
        shown.collect()
    }
}

impl File {
    fn sentence(&self, pen: &mut Pen) -> String {
        let does = match self.does {
            Does::Reads => "reads",
            Does::Changes => "changes",
            Does::Deletes => "deletes",
        };
        let place = match self.place {
            Place::Project => "in the project",
            Place::Temporary => "in the folder for temporary files",
            Place::Home => "in the person's home folder, outside the project",
            Place::Elsewhere => "outside the project",
        };
        let path = pen.name(&self.path, LONGEST_NAME);
        let mut text = match (self.is, self.files) {
            (Is::Unknown, _) => {
                return format!("It {does} {path}, and nobody can know before it runs which file that is.");
            }
            (Is::Missing, _) => return format!("It {does} {path}, {place}. Nothing is there yet."),
            (Is::Folder, Some(files)) => {
                format!("It {does} {path}, a folder {place} with {}.", count(files, "file", "files"))
            }
            (Is::Folder, None) => format!("It {does} {path}, a folder {place}."),
            (Is::File, _) => format!("It {does} {path}, a file {place}."),
        };
        text.push_str(match self.made {
            Made::BeforeSession => " It was there before this session.",
            Made::InSession => " This session made it.",
            Made::Both => " Some of it was there before this session, some was made in it.",
        });
        if self.keys {
            text.push_str(" By its name it holds keys or passwords.");
        }
        if self.does == Does::Reads {
            return text;
        }
        if self.unsaved > 0 {
            let files = count(self.unsaved, "file in it has", "files in it have");
            let files = if self.is == Is::File { "It has".to_owned() } else { files };
            text.push_str(&format!(" {files} changes that no commit holds."));
        }
        if self.ignored {
            text.push_str(" Git ignores it.");
        }
        text.push_str(if self.undo {
            " Undo brings it back as it was."
        } else {
            " Undo can't bring it back."
        });
        text
    }
}

impl Host {
    fn sentence(&self, pen: &mut Pen) -> String {
        let host = pen.name(&self.name, LONGEST_NAME);
        if self.local {
            return format!("{host} is this computer or in its own network.");
        }
        let mut known = Vec::new();
        if self.trusted {
            known.push("the person's settings trust it".to_owned());
        }
        if self.person {
            known.push("the person's messages name it".to_owned());
        }
        if let Some(file) = &self.project {
            known.push(format!(
                "the project already named it before this session, in {}",
                pen.name(file, LONGEST_NAME)
            ));
        }
        if known.is_empty() {
            return format!("The host {host}: neither the person nor the project names it.");
        }
        format!("The host {host}: {}.", known.join(", and "))
    }
}

impl Git {
    fn sentences(&self, pen: &mut Pen) -> Vec<String> {
        let mut told = Vec::new();
        if let Some(branch) = &self.branch {
            let main = self.main.as_ref().map(|main| match main == branch {
                true => ", the main branch".to_owned(),
                false => format!("; the main branch is {}", pen.name(main, LONGEST_NAME)),
            });
            told.push(format!(
                "The branch {} is checked out{}.",
                pen.name(branch, LONGEST_NAME),
                main.unwrap_or_default()
            ));
        }
        if !self.made.is_empty() {
            let made: Vec<String> = self.made.iter().map(|made| pen.name(made, LONGEST_NAME)).collect();
            told.push(format!("This session made the branches or tags {}.", made.join(", ")));
        }
        for remote in &self.remotes {
            let since = if remote.new {
                "It was added or changed during this session."
            } else {
                "It was there before this session."
            };
            let public = match remote.public {
                Some(true) => " Everybody can read it.",
                Some(false) => " It is private.",
                None => "",
            };
            let (remote, address) =
                (pen.name(&remote.name, LONGEST_NAME), pen.name(&remote.address, LONGEST_NAME));
            told.push(format!("The Git remote {remote} is {address}. {since}{public}"));
        }
        if self.unsaved > 0 {
            let files = count(self.unsaved, "file has", "files have");
            told.push(format!("{files} changes that no commit holds."));
        }
        if let Some(commits) = self.unpushed.filter(|commits| *commits > 0) {
            told.push(format!("{} of this branch on no remote.", count(commits, "commit is", "commits are")));
        }
        told
    }
}

impl Server {
    fn sentence(&self, pen: &mut Pen) -> String {
        let from = if self.from_project {
            "that the project brought and the person allowed"
        } else {
            "that the person added"
        };
        let says = match self.says_it_only_reads {
            Some(true) => " It says that this tool only reads.",
            Some(false) => " It says that this tool changes things.",
            None => "",
        };
        format!("The tool belongs to {}, a server {from}.{says}", pen.name(&self.name, LONGEST_NAME))
    }
}
