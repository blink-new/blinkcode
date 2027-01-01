//! How another program drives sessions: `blinkcode app-server`. One JSON object a line, commands on
//! standard input and events on standard output.
//!
//! ```text
//! → {"type":"hello","version":1,"client":"my script"}
//! ← {"type":"hello","version":1,"program":"0.1.0"}
//! → {"type":"open","session":"a","cwd":"/home/me/shop"}
//! ← {"type":"opened","session":"a","id":"0198…","model":"…","permission_mode":"default",…}
//! → {"type":"send","session":"a","command":{"type":"prompt","parts":[{"type":"text","text":"Fix it"}]}}
//! ← {"type":"event","session":"a","event":{"seq":2,"at":1767052800000,"type":"turn_started","turn":1}}
//! ← {"type":"event","session":"a","event":{…,"type":"permission_requested","request_id":"1",…}}
//! → {"type":"send","session":"a","command":{"type":"permission","request_id":"1","decision":{"decision":"allow"}}}
//! ← {"type":"event","session":"a","event":{…,"type":"turn_finished","turn":1,"outcome":"done",…}}
//! → {"type":"close","session":"a"}
//! ← {"type":"closed","session":"a"}
//! ```
//!
//! What happens inside a session is a [`Command`] or an [`Event`], the same ones every front end and
//! the session file use.

use serde::{Deserialize, Serialize};

use crate::{Command, Effort, Event, PermissionMode};

/// Counts up when a client that was written for the last one would misunderstand something. New
/// kinds of events and new optional fields don't count: skip what you don't know.
pub const HOST_VERSION: u32 = 1;

/// What the other program says.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HostCommand {
    /// The first message.
    Hello {
        version: u32,
        /// The name of the other program.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        client: String,
    },
    /// Start a session, or go on with one. Several can run at the same time.
    Open(OpenSession),
    /// Something for an open session. It may be sent before `opened` has come.
    Send { session: String, command: Command },
    /// End a session: what runs is stopped, and `closed` is the last word about it.
    Close { session: String },
    /// Join a session that runs already, in the background for example. Only a program that says so
    /// in its `hello` can do that. Everything recorded after the event `after` comes first, then
    /// the answers that are on their way, joined, and then the rest as it happens.
    Attach {
        session: String,
        /// The id of the session, whole.
        id: String,
        #[serde(default)]
        after: u64,
    },
    /// Go on here with a session that was joined. Its process stops before the next step, answers with `handed_over`, and
    /// ends.
    TakeBack { session: String },
    /// Read no more of a session that was joined. It goes on, also when the connection breaks.
    Leave { session: String },
}

/// A field with a typing mistake is an error, because it could be the one that protects something.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenSession {
    /// A name of your choice. Every message about the session carries it.
    pub session: String,
    /// The folder to work in, as a whole path.
    pub cwd: String,
    #[serde(default, skip_serializing_if = "OpenFrom::is_new")]
    pub from: OpenFrom,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    /// Absent, it is the one of the person's settings. An earlier session is then never freer than it was left.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<PermissionMode>,
    /// Stop before the session costs more than this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_budget_usd: Option<f64>,
    /// More folders to read and change.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub add_dir: Vec<String>,
    /// Rules for what runs without a question, such as `Bash(git log *)`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed_tools: Vec<String>,
    /// Rules for what never runs. The bare name of a tool takes it away.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub disallowed_tools: Vec<String>,
    /// Nobody will answer questions: what needs one is refused at once.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unattended: bool,
}

/// Where a session begins.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenFrom {
    #[default]
    New,
    /// The last session of the folder.
    Last,
    /// Go on with this one: its id, the beginning of it, or its name.
    Session(String),
    /// Go on from there with a copy, and leave this one as it is.
    Fork(String),
}

impl OpenFrom {
    fn is_new(&self) -> bool {
        *self == Self::New
    }
}

/// What we say.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HostEvent {
    Hello {
        version: u32,
        /// The version of Blink Code.
        program: String,
        /// What not every program of this version can do: `attach`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        can: Vec<String>,
        /// What the session in the background behind this connection may still spend.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        may_spend_usd: Option<f64>,
    },
    Opened(Opened),
    Event {
        session: String,
        event: Event,
    },
    /// What only the process that ends now knows of the session. For Blink Code itself, and so without a form that stays.
    HandedOver {
        session: String,
        what: serde_json::Value,
    },
    /// Nothing runs and nothing waits. It comes after a `compact`, which has no turn of its own.
    Idle {
        session: String,
    },
    /// The last message about this session. Its name is free again.
    Closed {
        session: String,
    },
    /// A message that could not be followed. Everything else goes on.
    Refused {
        /// Absent when the message could not even be read.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<String>,
        /// One word for programs: `usage`, `sign_in`, `failed` and so on, as in the JSON of `-p`.
        reason: String,
        /// For the person.
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Opened {
    pub session: String,
    /// The id to go on with it another time.
    pub id: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    pub permission_mode: PermissionMode,
    /// The modes this session may change to. The others are refused, by the company or because it
    /// didn't start without limits.
    #[serde(default)]
    pub modes: Vec<PermissionMode>,
    pub tools: Vec<String>,
    /// What the person should know before they start. Of an unattended session, standard error
    /// has it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// What the folder brings and the person hasn't said yes to. It is off.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waiting: Vec<String>,
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use super::*;
    use serde_json::json;

    /// These lines are a promise to other programs. A change here needs a new `HOST_VERSION`.
    #[test]
    fn the_messages_stay_as_they_are() {
        let open = json!({"type": "open", "session": "a", "cwd": "/p", "from": {"session": "0198"},
            "permission_mode": "accept-edits", "max_budget_usd": 2.5});
        let lines = [
            json!({"type": "hello", "version": 1, "client": "x"}),
            open,
            json!({"type": "send", "session": "a", "command": {"type": "interrupt"}}),
            json!({"type": "close", "session": "a"}),
            json!({"type": "take_back", "session": "a"}),
            json!({"type": "attach", "session": "a", "id": "0198", "after": 41}),
            json!({"type": "leave", "session": "a"}),
        ];
        for line in lines {
            let command: HostCommand = serde_json::from_value(line.clone()).unwrap();
            assert_eq!(serde_json::to_value(command).unwrap(), line);
        }
        let events = [
            json!({"type": "hello", "version": 1, "program": "0.1.0"}),
            json!({"type": "hello", "version": 1, "program": "0.1.0", "can": ["attach"], "may_spend_usd": 7.5}),
            json!({"type": "opened", "session": "a", "id": "0198", "model": "m", "permission_mode": "default", "modes": ["default", "plan"], "tools": ["Read"]}),
            json!({"type": "event", "session": "a", "event": {"seq": 1, "at": 2, "type": "turn_started", "turn": 1}}),
            json!({"type": "handed_over", "session": "a", "what": {"id": "0198"}}),
            json!({"type": "idle", "session": "a"}),
            json!({"type": "closed", "session": "a"}),
            json!({"type": "refused", "reason": "usage", "message": "why"}),
        ];
        for line in events {
            let event: HostEvent = serde_json::from_value(line.clone()).unwrap();
            assert_eq!(serde_json::to_value(event).unwrap(), line);
        }
    }

    #[test]
    fn a_typing_mistake_is_not_passed_over() {
        let line = json!({"type": "open", "session": "a", "cwd": "/p", "permision_mode": "plan"});
        let error = serde_json::from_value::<HostCommand>(line).unwrap_err().to_string();
        assert!(error.contains("permision_mode"), "{error}");
    }
}
