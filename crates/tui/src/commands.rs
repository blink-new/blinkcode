//! Words that begin with a slash.

use blinkcode_protocol::{Command, Effort, PermissionMode};

/// A command that a file, a skill or a plugin brings. It is sent to the engine as it was typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomCommand {
    /// Without the slash.
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Builtin {
    pub name: &'static str,
    /// Other names people know it by. They work, and the list doesn't show them.
    also: &'static [&'static str],
    /// What may follow, as it is shown.
    pub argument: &'static str,
    pub description: &'static str,
}

const fn builtin(
    name: &'static str,
    also: &'static [&'static str],
    argument: &'static str,
    description: &'static str,
) -> Builtin {
    Builtin { name, also, argument, description }
}

pub const BUILTINS: &[Builtin] = &[
    builtin("help", &["?"], "", "Keys and commands"),
    builtin("undo", &["rewind", "checkpoint"], "", "Take back the last turn, files and conversation"),
    builtin("redo", &[], "", "Return to where you were before the last undo"),
    builtin("agents", &["tasks"], "", "The agents that work beside the main one"),
    builtin("usage", &["cost", "stats"], "", "Where the tokens and the money went"),
    builtin("model", &["models"], "name", "Go on with another model"),
    builtin(
        "effort",
        &["thinking"],
        "level",
        "How long the model thinks: off, minimal, low, medium, high, xhigh, max",
    ),
    builtin(
        "mode",
        &["permissions"],
        "mode",
        "What it may do without asking: default, accept-edits, plan, auto",
    ),
    builtin("compact", &[], "what to keep", "Summarise the conversation to make room"),
    builtin("copy", &[], "", "Copy the last answer"),
    builtin("exit", &["quit"], "", "Leave. The session can be opened again"),
];

/// What a command line asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Asked {
    Help,
    Usage,
    Copy,
    Exit,
    Redo,
    Agents,
    Engine(Command),
    /// Known, but it can't be done like this. Says what to do instead.
    Wrong(String),
    /// Not a command of ours.
    Unknown,
}

pub fn find(name: &str) -> Option<&'static Builtin> {
    BUILTINS.iter().find(|builtin| builtin.name == name || builtin.also.contains(&name))
}

/// Read `/name rest`.
pub fn read(line: &str) -> Asked {
    let line = line.trim().trim_start_matches('/');
    let (name, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let rest = rest.trim();
    let Some(builtin) = find(name) else { return Asked::Unknown };
    match builtin.name {
        "help" => Asked::Help,
        "usage" => Asked::Usage,
        "copy" => Asked::Copy,
        "exit" => Asked::Exit,
        "redo" => Asked::Redo,
        "agents" => Asked::Agents,
        "undo" => Asked::Engine(Command::PlanRewind { to_event: None }),
        "compact" => {
            Asked::Engine(Command::Compact { instructions: (!rest.is_empty()).then(|| rest.to_owned()) })
        }
        "model" if rest.is_empty() => {
            Asked::Wrong("Which model? /model deepseek/deepseek-v4.1-flash-1214".into())
        }
        "model" => Asked::Engine(Command::SetModel { model: rest.to_owned() }),
        "effort" => read_word::<Effort>(rest)
            .map_or_else(|| wrong(builtin), |effort| Asked::Engine(Command::SetEffort { effort })),
        "mode" => match read_word::<PermissionMode>(rest) {
            // The mode that never asks isn't one word away.
            Some(PermissionMode::Bypass) | None => wrong(builtin),
            Some(mode) => Asked::Engine(Command::SetPermissionMode { mode }),
        },
        _ => Asked::Unknown,
    }
}

fn wrong(builtin: &Builtin) -> Asked {
    Asked::Wrong(format!("/{} {}: {}", builtin.name, builtin.argument, builtin.description))
}

fn read_word<T: serde::de::DeserializeOwned>(word: &str) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(word.to_lowercase())).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_line_is_read() {
        assert_eq!(read("/quit"), Asked::Exit);
        assert_eq!(
            read("/compact keep the plan"),
            Asked::Engine(Command::Compact { instructions: Some("keep the plan".into()) })
        );
        assert_eq!(read("/effort High"), Asked::Engine(Command::SetEffort { effort: Effort::High }));
        assert_eq!(
            read("/mode accept-edits"),
            Asked::Engine(Command::SetPermissionMode { mode: PermissionMode::AcceptEdits })
        );
        assert!(matches!(read("/mode bypass"), Asked::Wrong(_)), "TUI-275");
        assert!(matches!(read("/effort"), Asked::Wrong(_)));
        assert_eq!(read("/etc/hosts is wrong"), Asked::Unknown, "TUI-240");
    }

    #[test]
    fn every_command_in_the_list_does_something() {
        for builtin in BUILTINS {
            assert_ne!(read(&format!("/{} x", builtin.name)), Asked::Unknown, "/{}", builtin.name);
        }
    }
}
