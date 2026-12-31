//! Made-up sessions for the tests.
#![allow(dead_code, clippy::unwrap_used, reason = "each test file uses a part, and a panic is a failed test")]

use std::path::{Path, PathBuf};

use blinkcode_protocol::{
    Access, Cost, EventBody, Message, Part, PermissionMode, Role, ToolCall, ToolContent, ToolResult, Usage,
};
use blinkcode_store::{NewSession, SessionWriter, Store};

pub struct Place {
    pub dir: tempfile::TempDir,
    pub store: Store,
    pub project: PathBuf,
}

impl Place {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("app");
        std::fs::create_dir(&project).unwrap();
        Self { store: Store::open(dir.path().join("data")).unwrap(), project, dir }
    }

    pub fn start(&self) -> SessionWriter {
        let session = self.store.create(new_in(&self.project)).unwrap();
        add(&session, started(&self.project));
        session
    }
}

pub fn new_in(project: &Path) -> NewSession {
    NewSession { cwd: project.into(), ..NewSession::default() }
}

/// Append, and insist that it was saved. Returns its number.
pub fn add(session: &SessionWriter, body: EventBody) -> u64 {
    let done = session.append(None, body).unwrap();
    assert_eq!(done.unsaved, None);
    done.event.seq
}

pub fn started(cwd: &Path) -> EventBody {
    EventBody::SessionStarted {
        session_id: "s".into(),
        cwd: cwd.display().to_string(),
        model: "model-a".into(),
        permission_mode: PermissionMode::Default,
        mode_was_chosen: false,
        effort: None,
        provider: None,
        version: "0.1.0".into(),
        forked_from: None,
    }
}

pub fn user(text: &str) -> EventBody {
    EventBody::MessageAdded { message: Message::user(text) }
}

pub fn assistant(text: &str) -> EventBody {
    EventBody::MessageAdded { message: Message::assistant(text) }
}

pub fn call(id: &str, command: &str) -> ToolCall {
    ToolCall { id: id.into(), name: "Bash".into(), arguments: format!("{{\"command\":{command:?}}}") }
}

pub fn calls(calls: &[ToolCall]) -> EventBody {
    let parts = calls.iter().cloned().map(Part::ToolCall).collect();
    EventBody::MessageAdded { message: Message { role: Role::Assistant, parts } }
}

pub fn results(results: Vec<ToolResult>) -> EventBody {
    let parts = results.into_iter().map(Part::ToolResult).collect();
    EventBody::MessageAdded { message: Message { role: Role::Tool, parts } }
}

pub fn tool_started(call: &ToolCall) -> EventBody {
    EventBody::ToolStarted { call: call.clone(), access: Access::None, title: "run".into() }
}

pub fn tool_finished(id: &str, output: &str) -> EventBody {
    EventBody::ToolFinished {
        call_id: id.into(),
        result: ToolResult::ok(id, output),
        duration_ms: 1,
        display: None,
    }
}

pub fn spent(model: &str, output: u64, usd: Option<f64>) -> EventBody {
    EventBody::UsageUpdated {
        model: model.into(),
        usage: Usage { input: 10, output, ..Usage::default() },
        cost: usd.map(|usd| Cost { usd, reported: true }),
        context_window: 1000,
    }
}

pub fn text_of(result: &ToolResult) -> &str {
    match &result.content[0] {
        ToolContent::Text { text } => text,
        other => panic!("not text: {other:?}"),
    }
}

/// Text that doesn't repeat, so that it neither compresses to nothing nor counts as seen.
pub fn noise(bytes: usize, seed: u64) -> String {
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut out = String::with_capacity(bytes + 16);
    while out.len() < bytes {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        out.push_str(&format!("{state:x} "));
    }
    out.truncate(bytes);
    out
}

/// The only session file below the data folder.
pub fn file_of(place: &Place, session: &SessionWriter) -> PathBuf {
    let sessions = place.store.data().join("sessions");
    let name = format!("{}.jsonl", session.id());
    let mut folders = std::fs::read_dir(sessions).unwrap().map(|e| e.unwrap().path());
    folders.find_map(|dir| Some(dir.join(&name)).filter(|p| p.exists())).unwrap()
}

/// The agent reads a file, if it is there, so it knows this version. It is handed over as the tools do it, by the
/// place where it really is. Windows gives that as `\\?\C:\…`.
pub fn has_read(journal: &blinkcode_store::ChangeJournal, path: &std::path::Path) {
    use blinkcode_api::FileJournal;
    let Ok(real) = path.canonicalize() else { return };
    let plain = real.to_str().and_then(|text| text.strip_prefix(r"\\?\")).map(std::path::PathBuf::from);
    let _ = journal.read(plain.as_deref().unwrap_or(&real), &std::fs::File::open(path).unwrap());
}
