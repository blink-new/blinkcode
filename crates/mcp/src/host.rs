use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tokio_util::sync::CancellationToken;

/// Who answers when a server asks something. Every method declines unless it is written, so a
/// program without a person in front of it never waits for one.
///
/// Text in these questions comes from the server. Always show which server is asking.
#[async_trait::async_trait]
pub trait Host: Send + Sync {
    /// The server wants some values. `cancel` is set when the call it belongs to ended.
    async fn fill_form(&self, _form: Form, _cancel: CancellationToken) -> Answer<Map<String, Value>> {
        Answer::Decline
    }

    /// The server wants the person to open a web address, for example to sign in or to pay.
    /// Show the whole address and open it only after a yes. The answer means "opened".
    async fn open_address(&self, _address: Address, _cancel: CancellationToken) -> Answer<()> {
        Answer::Decline
    }

    /// The server wants a model to write something, at the person's cost. Ask them each time.
    async fn sample(&self, _request: SampleRequest, _cancel: CancellationToken) -> Answer<Sample> {
        Answer::Decline
    }

    /// A line of the server's log, for the log file. Already cleaned, limited and thinned out.
    fn log(&self, _server: &str, _level: LogLevel, _text: &str) {}
}

/// Declines everything: headless runs and tests.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoHost;

impl Host for NoHost {}

#[derive(Debug, Clone, PartialEq)]
pub enum Answer<T> {
    Accept(T),
    /// The person said no.
    Decline,
    /// The person closed the question without an answer.
    Cancel,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Form {
    pub server: String,
    pub message: String,
    pub fields: Vec<Field>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Field {
    /// The key of this value in the answer.
    pub name: String,
    pub title: String,
    pub description: Option<String>,
    pub required: bool,
    pub default: Option<Value>,
    pub kind: FieldKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FieldKind {
    /// `format` is `email`, `uri`, `date` or `date-time`.
    Text {
        min_length: Option<u32>,
        max_length: Option<u32>,
        format: Option<String>,
    },
    Number {
        whole: bool,
        min: Option<f64>,
        max: Option<f64>,
    },
    YesNo,
    One {
        choices: Vec<Choice>,
    },
    Many {
        choices: Vec<Choice>,
        min: Option<u64>,
        max: Option<u64>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub value: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Address {
    pub server: String,
    pub message: String,
    /// `https`, or `http` on this machine. Any other address was refused before it got here.
    pub url: String,
    /// The part of the address that says whose page it is, to show on its own.
    pub host: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SampleRequest {
    pub server: String,
    pub system: Option<String>,
    pub messages: Vec<blinkcode_protocol::Message>,
    pub max_tokens: u32,
    pub temperature: Option<f32>,
    /// Names of models the server would like, best first. A hint only.
    pub wanted_models: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sample {
    pub text: String,
    /// The model that wrote it.
    pub model: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Debug,
    Info,
    Warning,
    Error,
}
