//! What all tools here have in common.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc},
    time::Duration,
};

use blinkcode_api::{Confinement, ToolContext, ToolError};
use blinkcode_protocol::ToolSpec;
use serde_json::{Value, json};

use crate::{Helper, ToolOptions, place::Place, shell::Shells};

/// Some models count the ids of their calls from the start in every conversation, so two agents have
/// the same one at the same time.
pub(crate) type CallOfAgent = (Option<String>, String);

/// What the tools of one session share.
pub struct Shared {
    pub(crate) options: ToolOptions,
    /// Where the shell of each agent is. Absent while it is in the project folder.
    folders: Mutex<HashMap<Option<String>, PathBuf>>,
    /// Where the paths of each call led when it asked for permission.
    pub(crate) asked: Mutex<HashMap<CallOfAgent, Vec<Place>>>,
    /// The agents that were told which folders the sandbox keeps empty.
    pub(crate) know_kept_empty: Mutex<HashSet<Option<String>>>,
    pub(crate) shells: Arc<Shells>,
}

impl Shared {
    pub(crate) fn new(options: ToolOptions) -> Self {
        let shells = Shells::new(options.keep_running, &options.background);
        Self {
            options,
            folders: Mutex::default(),
            asked: Mutex::default(),
            know_kept_empty: Mutex::default(),
            shells,
        }
    }

    /// What holds for a program that runs by itself after an edit. An edit that is held to a place
    /// of its own, such as a worker's in its copy of the project, takes the program along: it reads
    /// settings that the same worker can change.
    pub(crate) fn hold(&self, context: &ToolContext, helper: Helper) -> Option<Confinement> {
        let usual = (self.options.helpers)(context.session.permission_mode(), helper)?;
        Some(match &context.confinement {
            own @ Confinement::Sandbox { .. } => own.clone(),
            Confinement::None => usual,
        })
    }

    /// The folder relative paths start from: where the agent's last command left the shell.
    pub fn folder(&self, context: &ToolContext) -> PathBuf {
        lock(&self.folders).get(&context.agent_id).cloned().unwrap_or_else(|| context.cwd.clone())
    }

    pub(crate) fn set_folder(&self, context: &ToolContext, folder: &Path) {
        let mut folders = lock(&self.folders);
        if folder == context.cwd {
            folders.remove(&context.agent_id);
        } else {
            folders.insert(context.agent_id.clone(), folder.to_owned());
        }
    }
}

/// A panic in one call must not take the others with it.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A tool's definition, twice: as it is sent, and with all that is understood besides. Every request carries the first,
/// so it leaves out what an answer to a mistake can say when it matters.
///
/// Some providers hold a model to the form that was sent: it can't write a field that isn't in there, and when our words
/// name one, it writes nonsense beside it. So whatever we tell a model about a tool comes from `sent`.
#[cfg_attr(test, derive(Clone))]
pub struct Form {
    sent: ToolSpec,
    understood: Value,
}

impl Form {
    pub fn sent(&self) -> &ToolSpec {
        &self.sent
    }

    #[cfg(test)]
    pub(crate) fn of(schema: Value) -> Self {
        let sent = ToolSpec { name: "odd".into(), description: String::new(), input_schema: schema.clone() };
        Self { sent, understood: schema }
    }

    /// To read and repair arguments with, and never to explain them.
    pub(crate) fn understood(&self) -> &Value {
        &self.understood
    }
}

/// An argument that is understood and not sent: models that were trained on it send it, and the others don't need it.
/// No text of ours may name it.
pub fn quiet(mut schema: Value) -> Value {
    schema["quiet"] = Value::Bool(true);
    schema
}

/// How many of a list are wanted, sent too. Up to `taken` are no mistake.
pub fn counted(mut list: Value, least: u64, most: u64, taken: u64) -> Value {
    (list["minItems"], list["maxItems"], list["taken"]) = (least.into(), most.into(), taken.into());
    list
}

pub fn spec(name: &str, description: &str, properties: Value, required: &[&str]) -> Form {
    let understood = json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    });
    let mut input_schema = understood.clone();
    if let Some(schema) = input_schema.as_object_mut() {
        schema.shift_remove("additionalProperties");
        shorten(&mut schema["properties"]);
    }
    let sent = ToolSpec { name: name.to_owned(), description: description.to_owned(), input_schema };
    let form = Form { sent, understood };
    #[cfg(test)]
    MADE.with_borrow_mut(|made| made.push(form.clone()));
    form
}

#[cfg(test)]
thread_local! {
    /// Every form that this thread has made, so that a test can look at all of them.
    pub(crate) static MADE: std::cell::RefCell<Vec<Form>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// What is sent keeps names, types and what is required. Most limits are only checked here, and the answer to a mistake
/// says them.
fn shorten(properties: &mut Value) {
    let Some(fields) = properties.as_object_mut() else { return };
    fields.retain(|_, schema| schema["quiet"] != true);
    for schema in fields.values_mut() {
        let Some(schema) = schema.as_object_mut() else { continue };
        if schema.shift_remove("taken").is_none() {
            schema.retain(|key, _| !matches!(key.as_str(), "minItems" | "maxItems" | "minimum" | "maximum"));
        }
        if let Some(inner) = schema.get_mut("items").and_then(|items| items.get_mut("properties")) {
            shorten(inner);
        }
    }
}

/// The part of the trait that is the same for every tool with a `spec` field.
macro_rules! from_spec {
    () => {
        fn spec(&self) -> &blinkcode_protocol::ToolSpec {
            self.spec.sent()
        }

        fn prepare(&self, input: serde_json::Value) -> Result<serde_json::Value, blinkcode_api::ToolError> {
            crate::args::prepare(&self.spec, input)
        }
    };
}
pub(crate) use from_spec;

/// An argument as text for a title, on one line, with characters that hide something shown.
pub fn shown(input: &Value, name: &str) -> String {
    let text = input[name].as_str().unwrap_or_default();
    let mut words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.len() > 200 {
        words.truncate(floor(&words, 200));
        words.push('…');
    }
    crate::paths::printable(&words)
}

/// The largest cut at or below `at` that does not split a character.
pub fn floor(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

pub fn size(bytes: u64) -> String {
    match bytes {
        0..1_024 => format!("{bytes} bytes"),
        1_024..1_048_576 => format!("{:.1} KB", bytes as f64 / 1_024.0),
        1_048_576..1_073_741_824 => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
        _ => format!("{:.1} GB", bytes as f64 / 1_073_741_824.0),
    }
}

/// Run what reads and writes files away from the threads that serve everything else.
pub async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, ToolError> + Send + 'static,
) -> Result<T, ToolError> {
    match tokio::task::spawn_blocking(work).await {
        Ok(done) => done,
        Err(error) => Err(ToolError::Failed(format!("the tool stopped unexpectedly: {error}"))),
    }
}

/// Read a document somebody else made. One made to do harm can nest without end or never
/// finish, so it gets a thread with room and a limit of time, and can't take the program along.
pub fn guarded<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    const ROOM: usize = 32 * 1024 * 1024;
    const LONGEST: Duration = Duration::from_secs(30);
    let (done, wait) = mpsc::sync_channel(1);
    let thread = std::thread::Builder::new().name("document".into()).stack_size(ROOM);
    // When the time is up nobody listens any more.
    thread.spawn(move || drop(done.send(work()))).ok()?;
    wait.recv_timeout(LONGEST).ok()
}
