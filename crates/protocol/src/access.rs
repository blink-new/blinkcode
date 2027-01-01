//! What a tool call wants to touch, and what the person allows.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::McpName;

/// What one tool call needs. A tool states this before it runs; the permission engine
/// decides on it, and the sandbox is built from it. A tool never decides for itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Access {
    /// Touches nothing outside the conversation, such as a to-do list.
    None,
    Read {
        paths: Vec<PathBuf>,
    },
    Write {
        paths: Vec<PathBuf>,
    },
    Execute {
        command: String,
        cwd: PathBuf,
        /// Why it must run outside the sandbox. Asking for that is always a question.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unconfined_reason: Option<String>,
        /// Hosts that this command asked for in the run before and that were refused to it. The program
        /// fills them in from what its own proxy saw, never the model. Older sessions have none.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        hosts: Vec<String>,
    },
    Network {
        url: String,
    },
    /// A tool of somebody else's server.
    Mcp(McpName),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PermissionMode {
    /// Ask before anything that writes, runs or reaches the network.
    #[default]
    Default,
    /// File edits inside the project go through; the rest asks.
    AcceptEdits,
    /// Read and think only; ends with a plan to approve.
    Plan,
    /// Sandboxed commands and edits go through; leaving the sandbox asks.
    Auto,
    /// Never ask; refuse whatever no rule allows. For scripts and CI.
    DontAsk,
    /// Nothing asks. Commands stay in the sandbox, unless they give a reason to leave it.
    Bypass,
}

impl PermissionMode {
    /// Whether less goes through without a person in this mode than in the other one.
    pub fn is_stricter_than(self, other: Self) -> bool {
        let freedom = |mode| match mode {
            Self::Plan => 0,
            Self::DontAsk => 1,
            Self::Default => 2,
            Self::AcceptEdits => 3,
            Self::Auto => 4,
            Self::Bypass => 5,
        };
        freedom(self) < freedom(other)
    }
}

/// A file with code that a command runs, as it is now. A yes that lasts is for exactly that.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ScriptSum {
    /// Where it really is.
    pub path: String,
    pub sha256: String,
}

/// The least that a yes to a question needs. Each one covers those before it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnsweredBy {
    /// A model that judges for the person, in the mode `auto`.
    #[default]
    Judge,
    /// A hook. It is the person's own program.
    Hook,
    /// A hook that is asked in place of the person (`PermissionRequest`). One that says yes before every call doesn't
    /// know that a rule wants this one asked about.
    RequestHook,
    /// The person, now.
    Person,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum Decision {
    Allow,
    /// Allow, and add this rule so the same thing isn't asked again.
    AllowAlways {
        rule: String,
        scope: RuleScope,
    },
    Deny {
        /// Told to the model, so it can try another way.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        feedback: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleScope {
    Session,
    ProjectLocal,
    Project,
    User,
}

/// Where a command can send what it knows, going by what really holds it and never by what the
/// model says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Reach {
    Nowhere,
    /// The sandbox lets it reach these and nothing else.
    Hosts {
        list: Vec<String>,
    },
    /// Nothing holds it: it runs outside the sandbox.
    Anywhere,
}

/// How long the yes for a secret counts, and how long the secret is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Keep {
    /// For one command, once.
    Command,
    /// In memory, until the session ends.
    Session,
    /// In the keychain of this computer, for the same folder.
    Project,
}

/// The secrets a command wants, by the names of their variables. Only a person says yes to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretUse {
    pub names: Vec<String>,
    pub reach: Reach,
    /// The answers there are. `Command` is `Allow`; the others are `AllowAlways` with the scope
    /// `Session` or `ProjectLocal`, and what its `rule` says doesn't count.
    pub keep: Vec<Keep>,
}

/// What the person says to a plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PlanAnswer {
    /// Do it, in this mode from now on.
    Approve {
        mode: PermissionMode,
        /// The plan as the person changed it. Nothing when it is as it was shown.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        plan: Option<String>,
    },
    /// Not like this. The plan is changed and shown again.
    Revise {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        feedback: Option<String>,
    },
}
