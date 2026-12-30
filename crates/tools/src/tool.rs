//! What all tools here have in common.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError, mpsc},
    time::Duration,
};

use blinkcode_api::{ToolContext, ToolError};
use blinkcode_protocol::ToolSpec;
use serde_json::{Value, json};

use crate::{ToolOptions, shell::Shells};

/// What the tools of one session share.
pub struct Shared {
    pub(crate) options: ToolOptions,
    /// Where the shell of each agent is. Absent while it is in the project folder.
    folders: Mutex<HashMap<Option<String>, PathBuf>>,
    /// Where the paths of each call led when it asked for permission.
    pub(crate) asked: Mutex<HashMap<String, Vec<PathBuf>>>,
    pub(crate) shells: Shells,
}

impl Shared {
    pub(crate) fn new(options: ToolOptions) -> Self {
        let shells = Shells::new(options.keep_running);
        Self { options, folders: Mutex::default(), asked: Mutex::default(), shells }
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

pub fn spec(name: &str, description: &str, properties: Value, required: &[&str]) -> ToolSpec {
    ToolSpec {
        name: name.to_owned(),
        description: description.to_owned(),
        input_schema: json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        }),
    }
}

/// The part of the trait that is the same for every tool with a `spec` field.
macro_rules! from_spec {
    () => {
        fn spec(&self) -> &blinkcode_protocol::ToolSpec {
            &self.spec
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
