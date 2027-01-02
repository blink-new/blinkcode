//! What a front end can ask of a running session.

use serde::{Deserialize, Serialize};

use crate::{Decision, Part, PermissionMode, PlanAnswer, SwarmOrder, model::Effort};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    /// Start a turn, or steer the running one: it is read before the next model call.
    Prompt {
        parts: Vec<Part>,
    },
    /// Every prompt that waits is read at once, and not after this step. A command, a server's call or an agent that
    /// runs goes on in the background, and an answer that is being written ends where it is. The turn goes on with
    /// the words. Nothing happens when nothing waits.
    ReadNow {
        /// What was written to this agent, in place of the main one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent_id: Option<String>,
    },
    /// Put these prompts in the place of those the model hasn't read yet: changed, in another order, or fewer. All at
    /// once, and only if `was` is still what waits. Otherwise nothing happens, because the model has read some of
    /// them. `EventBody::Unread` says which it was.
    ChangeUnread {
        request_id: String,
        was: Vec<Vec<Part>>,
        now: Vec<Vec<Part>>,
        /// What was written to this agent, in place of the main one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent_id: Option<String>,
    },
    /// Stop the running turn. What was done stays done and is recorded.
    Interrupt,
    /// What stands behind `/loop`: a prompt that comes again and again, with how often in front
    /// (`5m check the build`) or without, or `stop`. `for 2h` and `max $3` before the prompt
    /// change when it ends.
    Loop {
        words: String,
    },
    /// What stands behind `/goal`: the goal, with `for 2h` and `max $3` before it when the usual
    /// limits don't fit, or `stop`, `go on`, or nothing to hear how far it is.
    Goal {
        words: String,
    },
    /// What stands behind `/schedule`: when and what (`17:30 write the summary`, `in 2h …`,
    /// `daily 9:00 …`), `stop s1`, or nothing for the list.
    Schedule {
        words: String,
    },
    /// A question beside the work. It is answered from what the conversation holds, with
    /// `EventBody::Beside`, and is not part of it afterwards.
    Beside {
        question: String,
    },
    /// The turn has ended and the prompt is empty: guess what the person may say next. The guess comes as
    /// `EventBody::Suggested`, and most of the time there is none. Any prompt ends it.
    SuggestNext,
    /// They write something themselves, so nobody needs the guess any more.
    DropSuggestion,
    /// Say what the session cost so far, and for what, with `EventBody::Usage`.
    Usage,
    /// Say what fills the context window, with `EventBody::Context`. Asks no model.
    Context,
    /// Don't wait any longer to send a failed call again.
    RetryNow,
    Permission {
        request_id: String,
        decision: Decision,
    },
    Answer {
        request_id: String,
        answers: Vec<String>,
    },
    /// The answer to `PlanProposed`.
    AnswerPlan {
        request_id: String,
        answer: PlanAnswer,
    },
    SetModel {
        model: String,
    },
    SetEffort {
        effort: Effort,
    },
    SetPermissionMode {
        mode: PermissionMode,
    },
    Compact {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        instructions: Option<String>,
    },
    /// Go back to just before an earlier prompt, or, to redo, before the `Rewound` event.
    Rewind {
        to_event: u64,
        files: bool,
        conversation: bool,
        /// Files of the plan's `conflicts` to put back all the same. Their present content
        /// is saved first.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        overwrite: Vec<String>,
        /// A redo may take away what the plan has as `new_work`. Without this yes it isn't made.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        new_work: bool,
    },
    /// Ask what a rewind would do. `RewindPlanned` answers. Without an event it means the
    /// last prompt.
    PlanRewind {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to_event: Option<u64>,
    },
    /// Ask what going back to before each of these prompts would take back, the newest first. `RewindCounted`
    /// answers, once for each. It ends what was asked for before, and with no prompt it only does that.
    CountRewinds {
        prompts: Vec<u64>,
    },
    /// Ask what this session changed from one event on, and before another one if there is one. `TurnDiffed`
    /// answers.
    DiffTurn {
        from: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        until: Option<u64>,
    },
    /// Go on with the session offered in `TakeoverFound`. Only now may anything of it leave
    /// this machine.
    TakeOver {
        id: String,
    },
    /// Show what `TakeOver` would send. `TakeoverShown` answers; nothing leaves this machine.
    ShowTakeover {
        id: String,
    },
    /// Start fresh, and don't offer this session again.
    DeclineTakeover {
        id: String,
    },
    /// Run what the person typed as their own terminal would: outside the sandbox and without a
    /// question. It shows as `EventBody::OwnStarted` and `OwnFinished`, and the next request has
    /// what it printed.
    ///
    /// No line that another program wrote can become this: [`OwnCommand`] can't be read.
    #[serde(skip)]
    RunOwn(OwnCommand),
    /// End what has this id, with everything it started: a command of the person, a call that
    /// runs, or an agent.
    Stop {
        id: String,
    },
    /// Let it go on without anybody waiting for it: a command of the person, a command or agent
    /// of a call, or an agent by its own id.
    ToBackground {
        id: String,
    },
    /// Message, or stop, one agent of a swarm or a subagent.
    AgentMessage {
        agent_id: String,
        text: String,
    },
    AgentStop {
        agent_id: String,
    },
    /// Plan, start, steer or end a swarm.
    Swarm(SwarmOrder),
    Shutdown,
}

/// A command line the person typed themselves. It runs outside the sandbox and asks nobody, so it
/// must never hold words of a model, a skill, a hook or a file.
///
/// It has no `Deserialize`, on purpose: runs without a screen and servers for editors read
/// [`Command`]s from lines other programs write, and none of them may run something this way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnCommand {
    id: String,
    line: String,
}

impl OwnCommand {
    /// Only for keys pressed at a screen. `id` is what the events about it have.
    pub fn typed_by_the_person(id: impl Into<String>, line: impl Into<String>) -> Self {
        Self { id: id.into(), line: line.into() }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn line(&self) -> &str {
        &self.line
    }
}

#[cfg(test)]
mod own_command_tests {
    use super::*;

    #[test]
    fn no_line_becomes_a_command_of_the_person() {
        for line in [
            r#"{"type":"run_own","id":"1","command":"rm -rf ."}"#,
            r#"{"type":"run_own","id":"1","line":"rm -rf ."}"#,
            r#"{"type":"RunOwn","id":"1","line":"rm -rf ."}"#,
            r#"{"type":"run_own"}"#,
        ] {
            let error = serde_json::from_str::<Command>(line).unwrap_err().to_string();
            assert!(error.contains("unknown variant"), "{error}");
        }
    }

    /// The one place that may make them is where keys are pressed.
    #[test]
    fn only_the_screen_makes_one() {
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("the crates");
        let mut folders = vec![crates.to_owned()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).expect("a folder").flatten() {
                let path = entry.path();
                let name = path.strip_prefix(crates).expect("inside").to_string_lossy().replace('\\', "/");
                if path.is_dir() {
                    folders.push(path);
                } else if name.contains("/src/")
                    && !name.starts_with("tui/")
                    && name != "protocol/src/command.rs"
                {
                    let text = std::fs::read(&path).unwrap_or_default();
                    let text = String::from_utf8_lossy(&text);
                    assert!(!text.contains("typed_by_the_person"), "{name} makes a command of the person");
                }
            }
        }
    }
}
