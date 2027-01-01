//! Where a value came from, and what was wrong with a file.

use std::{
    fmt,
    path::{Path, PathBuf},
};

use serde::Serialize;

/// How strong a source is. A later one wins over an earlier one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Comes with the program.
    #[default]
    BuiltIn,
    /// Part of an installed plugin.
    Plugin,
    /// The person's own, for every project.
    User,
    /// Shared in the project.
    Project,
    /// The person's own, for this project.
    ProjectLocal,
    /// `BLINKCODE_*` variables.
    Environment,
    CommandLine,
    Company,
}

impl Level {
    /// Whether the text was written by whoever wrote the project. That includes the local
    /// file: a cloned repository can bring one.
    pub fn is_project(self) -> bool {
        matches!(self, Self::Project | Self::ProjectLocal)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::BuiltIn => "built in",
            Self::Plugin => "plugin",
            Self::User => "user",
            Self::Project => "project",
            Self::ProjectLocal => "project, only you",
            Self::Environment => "environment",
            Self::CommandLine => "command line",
            Self::Company => "company",
        }
    }
}

/// Whose files count: settings, servers, instructions, skills, agents and commands. The company's,
/// the variables and the command line always do.
///
/// A file that is left out still gives everything that can only protect: refusals, questions, the
/// limits of the sandbox and the budgets. Nobody gets around a refusal by not reading it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Levels {
    /// The person's own, for every project.
    pub user: bool,
    /// Shared in the project.
    pub project: bool,
    /// The person's own, for this project.
    pub local: bool,
}

impl Levels {
    pub const ALL: Self = Self { user: true, project: true, local: true };
    pub const NONE: Self = Self { user: false, project: false, local: false };

    /// `user,project,local`, or some of them. Nothing at all leaves out all three.
    pub fn read(text: &str) -> Result<Self, String> {
        let mut levels = Self::NONE;
        for name in text.split(',').map(str::trim).filter(|name| !name.is_empty()) {
            match name {
                "user" => levels.user = true,
                "project" => levels.project = true,
                "local" => levels.local = true,
                _ => return Err(format!("there is no source {name}. There is: user, project, local")),
            }
        }
        Ok(levels)
    }

    pub fn has(self, level: Level) -> bool {
        match level {
            Level::User => self.user,
            Level::Project => self.project,
            Level::ProjectLocal => self.local,
            _ => true,
        }
    }
}

impl Default for Levels {
    fn default() -> Self {
        Self::ALL
    }
}

/// The file and line a value was read from.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize)]
pub struct Origin {
    pub level: Level,
    /// A file, or a name in brackets such as `<command line>`.
    pub file: PathBuf,
    /// Counts from one. Zero when there is no line.
    pub line: u32,
}

impl Origin {
    /// Whether whoever wrote the project can have brought this file. A file for one person lies in the project, and
    /// only when Git says that it doesn't track it nobody else has put it there. Starts Git for such a file.
    pub fn is_of_project(&self) -> bool {
        match self.level {
            Level::ProjectLocal => !crate::git::is_untracked(&self.file),
            level => level.is_project(),
        }
    }

    /// The folder that relative paths in this file start from. For a file in `.blinkcode` or
    /// `.claude` that is the project folder around it.
    pub fn base(&self) -> &Path {
        let folder = self.file.parent().unwrap_or(Path::new(""));
        let hidden = folder
            .file_name()
            .is_some_and(|name| [".blinkcode", ".claude", ".agents"].iter().any(|known| name == *known));
        if hidden { folder.parent().unwrap_or(folder) } else { folder }
    }
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.file.display())?;
        if self.line > 0 { write!(f, ":{}", self.line) } else { Ok(()) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// Everything works. Something could be better.
    Hint,
    /// Something protects in another way than its file says. Said once for each state of the file.
    Once,
    /// Something was left out.
    Warning,
    /// What was left out was meant to refuse something. All else works as usual.
    Gap,
    /// Something that protects the person could not be read. See [`crate::Config::cautious`].
    Unsafe,
}

/// Something in a file that did not work. It never stops the program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub severity: Severity,
    pub origin: Origin,
    /// What happened and what to do. Never holds a value that looks like a secret.
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.origin, self.message)
    }
}
