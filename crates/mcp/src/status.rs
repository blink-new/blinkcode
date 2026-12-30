use blinkcode_config::HeldBack;
use serde::{Serialize, Serializer};
use serde_json::json;

use crate::Scope;

/// One server, for `/mcp` and `blinkcode mcp list`. Holds no secret: values from the
/// environment are shown by the name of their variable.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ServerStatus {
    pub name: String,
    pub scope: Scope,
    /// `stdio`, `http` or `sse`.
    pub transport: String,
    /// The command line or the address, as it is configured.
    pub target: String,
    pub state: ServerState,
    pub tools: Vec<ToolStatus>,
    /// Tools the server offers that can't be used, each with the reason.
    pub skipped_tools: Vec<(String, String)>,
    /// Tools held back because their description changed since the person last saw it.
    pub changed_tools: Vec<ToolChange>,
    pub resources: usize,
    pub prompts: usize,
    /// The last lines it wrote to its error output, when it failed.
    pub last_output: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ServerState {
    /// Switched off by the person.
    Off,
    /// The company doesn't allow it, or its entry has a mistake.
    Blocked {
        reason: String,
    },
    /// It comes from a project whose folder isn't trusted yet.
    NeedsTrust,
    /// It comes from a trusted project, and the person hasn't approved this very command or
    /// address. Show the review, then call [`Mcp::approve_server`](crate::Mcp::approve_server).
    NeedsApproval {
        review: ServerReview,
    },
    /// Something it runs is new or changed since the person's yes, so it was not started. Show
    /// this, give it to `Config::approve`, then call [`Mcp::reload`](crate::Mcp::reload).
    HeldBack {
        #[serde(serialize_with = "write_question")]
        question: Box<HeldBack>,
    },
    /// Its tools are known from last time. It starts when one of them is used.
    Ready,
    Connecting,
    Connected,
    NeedsSignIn,
    Failed {
        reason: String,
    },
}

/// What the person must see before a project's server runs for the first time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ServerReview {
    /// The whole command line, or the address.
    pub target: String,
    /// A command that is run to make the headers.
    pub headers_command: Option<String>,
    /// Variables of the person's environment the server would get.
    pub reads_variables: Vec<String>,
    /// The person approved another version of it before.
    pub changed: bool,
    pub fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToolStatus {
    /// `mcp__server__tool`, as the model calls it.
    pub name: String,
    /// What the server calls it.
    pub original_name: String,
    pub description: String,
    pub enabled: bool,
    /// The server says it changes nothing. A hint, never a reason to skip a permission.
    pub read_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToolChange {
    pub name: String,
    pub before: String,
    pub after: String,
}

/// What a person needs to judge it.
fn write_question<S: Serializer>(question: &HeldBack, to: S) -> Result<S::Ok, S::Error> {
    let files = question.files.iter();
    let files = files.map(|file| json!({"path": file.path, "before": file.before, "now": file.now}));
    let files: Vec<_> = files.collect();
    json!({"what": question.what, "files": files, "unclear": question.unclear}).serialize(to)
}
