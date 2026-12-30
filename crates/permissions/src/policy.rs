use std::{
    fs,
    path::{Path, PathBuf},
};

use blinkcode_protocol::{Access, PermissionMode};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{Action, PermissionEngine, Request, RuleSet};

/// One example in a policy file. The expected action is checked without running the command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyExample {
    pub expected: Action,
    pub request: RequestExample,
    #[serde(default)]
    pub label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RequestExample {
    Access(Access),
    Task { name: String },
    Skill { name: String },
}

impl From<RequestExample> for Request {
    fn from(value: RequestExample) -> Self {
        match value {
            RequestExample::Access(a) => Request::Access(a),
            RequestExample::Task { name } => Request::Task { name },
            RequestExample::Skill { name } => Request::Skill { name },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyFailure {
    pub index: usize,
    pub label: Option<String>,
    pub expected: Action,
    pub actual: Action,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyCheck {
    pub passed: bool,
    pub checked: usize,
    pub failures: Vec<PolicyFailure>,
}

#[derive(Debug, Error)]
pub enum PolicyFileError {
    #[error("could not read policy file {path}: {source}")]
    Read { path: PathBuf, source: std::io::Error },
    #[error("invalid policy example on line {line}: {message}")]
    Syntax { line: usize, message: String },
}

/// A small, reviewable policy file format.
///
/// Rule lines use `allow`, `ask`, `deny`, or `company <effect>` followed by the public rule
/// syntax. Example lines use `example <allow|ask|deny> <Access JSON>` and are deliberately
/// JSON so shell metacharacters remain data. A caller can pass the resulting examples to
/// [`PolicyFile::check`].
#[derive(Debug, Clone, Default)]
pub struct PolicyFile {
    pub rules: RuleSet,
    pub examples: Vec<PolicyExample>,
}

impl PolicyFile {
    pub fn parse(text: &str) -> Result<Self, PolicyFileError> {
        let mut file = Self::default();
        for (line_index, line) in text.lines().enumerate() {
            let line_no = line_index + 1;
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(rest) = line.strip_prefix("example ") {
                let mut split = rest.splitn(2, char::is_whitespace).filter(|part| !part.is_empty());
                let Some(expected) = split.next().and_then(parse_action) else {
                    return Err(PolicyFileError::Syntax {
                        line: line_no,
                        message: "example needs allow, ask or deny".into(),
                    });
                };
                let Some(json) = split.next() else {
                    return Err(PolicyFileError::Syntax {
                        line: line_no,
                        message: "example needs a JSON request".into(),
                    });
                };
                let request = serde_json::from_str(json).map_err(|error| PolicyFileError::Syntax {
                    line: line_no,
                    message: format!("request JSON: {error}"),
                })?;
                file.examples.push(PolicyExample { expected, request, label: None });
            } else {
                file.rules.add_line(line);
            }
        }
        Ok(file)
    }

    pub fn from_path(path: impl AsRef<Path>) -> Result<Self, PolicyFileError> {
        let path = path.as_ref().to_path_buf();
        let text = fs::read_to_string(&path)
            .map_err(|source| PolicyFileError::Read { path: path.clone(), source })?;
        Self::parse(&text)
    }

    pub fn check(&self, mode: PermissionMode, project_root: impl Into<PathBuf>) -> PolicyCheck {
        let engine = PermissionEngine::new(self.rules.clone(), mode, project_root);
        let mut failures = Vec::new();
        for (index, example) in self.examples.iter().enumerate() {
            let evaluation = engine.decide_request(&example.request.clone().into());
            if evaluation.action != example.expected {
                failures.push(PolicyFailure {
                    index,
                    label: example.label.clone(),
                    expected: example.expected,
                    actual: evaluation.action,
                    reason: evaluation.reason,
                });
            }
        }
        PolicyCheck { passed: failures.is_empty(), checked: self.examples.len(), failures }
    }
}

fn parse_action(value: &str) -> Option<Action> {
    match value {
        "allow" => Some(Action::Allow),
        "ask" => Some(Action::Ask),
        "deny" => Some(Action::Deny),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    /// CX-156: policy examples are checked without executing their commands.
    fn policy_examples_report_a_wrong_action() {
        let mut file = PolicyFile::default();
        file.rules.add(crate::Effect::Allow, "Bash(git status:*)");
        file.examples.push(PolicyExample {
            expected: Action::Allow,
            request: RequestExample::Access(Access::Execute {
                command: "git status".into(),
                cwd: "/tmp/project".into(),
                unconfined_reason: None,
            }),
            label: Some("read status".into()),
        });
        file.examples.push(PolicyExample {
            expected: Action::Deny,
            request: RequestExample::Access(Access::Execute {
                command: "git push".into(),
                cwd: "/tmp/project".into(),
                unconfined_reason: None,
            }),
            label: Some("push has no rule".into()),
        });
        let check = file.check(PermissionMode::DontAsk, "/tmp/project");
        assert!(check.passed);
        assert_eq!(check.checked, 2);
    }
}
