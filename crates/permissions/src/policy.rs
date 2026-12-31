//! A file of rules with examples, so that a team can check its rules before anyone relies on them.

use std::path::{Path, PathBuf};

use blinkcode_config::{Behavior, Level, Origin};
use blinkcode_protocol::{Access, PermissionMode};
use serde_json::Value;
use thiserror::Error;

use crate::{Action, Call, PermissionEngine, Places, RuleSet};

/// ```text
/// # Lines with # are remarks.
/// deny  Read(.env)
/// allow Bash(git log:*)
/// company deny Bash(git push:*)
///
/// example allow Bash(git log -5)
/// example deny  Read(.env)
/// ```
///
/// An example is a call, written like a rule: `Bash(command)`, `Read(file)`, `Edit(file)`,
/// `WebFetch(address)` or `mcp__server__tool`. Nothing in it is run.
#[derive(Debug, Clone, Default)]
pub struct PolicyFile {
    pub rules: RuleSet,
    pub examples: Vec<PolicyExample>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyExample {
    pub line: u32,
    pub expected: Action,
    pub call: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyFailure {
    pub example: PolicyExample,
    pub got: Action,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PolicyCheck {
    pub checked: usize,
    pub failures: Vec<PolicyFailure>,
}

#[derive(Debug, Error)]
pub enum PolicyFileError {
    #[error("{} can't be read: {source}", path.display())]
    Read { path: PathBuf, source: std::io::Error },
    #[error("line {line}: {message}")]
    Line { line: u32, message: String },
}

impl PolicyFile {
    pub fn open(path: &Path) -> Result<Self, PolicyFileError> {
        let text = std::fs::read_to_string(path)
            .map_err(|source| PolicyFileError::Read { path: path.to_path_buf(), source })?;
        Self::parse(&text, path)
    }

    /// `path` is where the rules say they come from.
    pub fn parse(text: &str, path: &Path) -> Result<Self, PolicyFileError> {
        let mut file = Self::default();
        for (line, text) in (1..).zip(text.lines()) {
            let text = text.trim();
            if text.is_empty() || text.starts_with('#') {
                continue;
            }
            let wrong = |message: &str| PolicyFileError::Line { line, message: message.into() };
            let (first, rest) = split(text);
            if first == "example" {
                let (expected, call) = split(rest);
                let expected = match expected {
                    "allow" => Action::Allow,
                    "ask" => Action::Ask,
                    "deny" => Action::Deny,
                    _ => return Err(wrong("after `example` comes `allow`, `ask` or `deny`")),
                };
                if access(call, Path::new("/")).is_none() {
                    return Err(wrong("an example looks like `example ask Bash(git push)`"));
                }
                file.examples.push(PolicyExample { line, expected, call: call.to_owned() });
                continue;
            }
            let (level, first, rest) = match first {
                "company" => {
                    let (first, rest) = split(rest);
                    (Level::Company, first, rest)
                }
                _ => (Level::User, first, rest),
            };
            let behavior = match first {
                "allow" => Behavior::Allow,
                "ask" => Behavior::Ask,
                "deny" => Behavior::Deny,
                _ => return Err(wrong("a line starts with `allow`, `ask`, `deny`, `company` or `example`")),
            };
            file.rules.add(behavior, rest, Origin { level, file: path.to_path_buf(), line });
        }
        Ok(file)
    }

    /// Whether each example gets the answer it says.
    pub fn check(&self, mode: PermissionMode, project: &Path) -> PolicyCheck {
        let engine = PermissionEngine::new(self.rules.clone(), Places::new(project, None));
        let mut check = PolicyCheck { checked: self.examples.len(), failures: Vec::new() };
        for example in &self.examples {
            let Some((tool, access)) = access(&example.call, project) else { continue };
            let evaluation = engine.decide(&Call { tool: &tool, input: &Value::Null, access: &access, mode });
            if evaluation.action != example.expected {
                check.failures.push(PolicyFailure {
                    example: example.clone(),
                    got: evaluation.action,
                    reason: evaluation.reason,
                });
            }
        }
        check
    }
}

fn split(text: &str) -> (&str, &str) {
    text.split_once(char::is_whitespace).map_or((text, ""), |(first, rest)| (first, rest.trim()))
}

fn access(call: &str, project: &Path) -> Option<(String, Access)> {
    if let Some(rest) = call.strip_prefix("mcp__") {
        let (server, tool) = rest.split_once("__")?;
        return Some((call.into(), Access::Mcp { server: server.into(), tool: tool.into() }));
    }
    let (tool, inside) = call.strip_suffix(')')?.split_once('(')?;
    let paths = || vec![project.join(inside)];
    let access = match tool {
        "Bash" => Access::Execute {
            command: inside.into(),
            cwd: project.into(),
            unconfined_reason: None,
            hosts: Vec::new(),
        },
        "Read" => Access::Read { paths: paths() },
        "Edit" | "Write" => Access::Write { paths: paths() },
        "WebFetch" => Access::Network { url: inside.into() },
        _ => return None,
    };
    Some((tool.into(), access))
}
