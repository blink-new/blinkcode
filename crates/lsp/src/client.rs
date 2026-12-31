//! One running server.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use blinkcode_api::{CommandRequest, CommandRunner, Confinement, RunningCommand, Stream};
use serde_json::{Value, json};
use tokio::{
    sync::{mpsc, watch},
    time::{Instant, sleep_until, timeout_at},
};
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::{
    Asked, Problem, Server,
    wire::{Reader, framed},
};

/// A server nobody asked for this long is ended. It costs memory, and starts again when needed.
const IDLE: Duration = Duration::from_secs(15 * 60);
/// Some send errors in two or three goes. This much silence means that was all.
const SETTLED: Duration = Duration::from_millis(300);
/// The state before the first edit is worth a moment, but not the whole time.
const FOR_THE_OLD_STATE: Duration = Duration::from_secs(1);
const MOST: usize = 10;

pub struct Client {
    name: String,
    state: Arc<Mutex<State>>,
    to_server: mpsc::UnboundedSender<Value>,
    /// Counts what the server told us.
    heard: watch::Receiver<u64>,
    asked: Asked,
}

#[derive(Default)]
struct State {
    is_ready: bool,
    has_ended: bool,
    files: HashMap<PathBuf, File>,
    /// Work the server has announced and not finished, such as a run of the compiler.
    busy: HashSet<String>,
    /// Our questions for errors, with the file and the version they are about.
    asked: HashMap<u64, (PathBuf, i64)>,
    questions: u64,
    /// Whether it can be asked for errors. Unknown until it has answered the greeting.
    offers: Option<bool>,
}

#[derive(Default)]
struct File {
    version: i64,
    lines: Vec<String>,
    /// What the server said last about this file, and how often it said something.
    errors: Vec<Found>,
    told: u64,
    /// Errors that were there before, or that the model has seen.
    known: HashSet<(String, String)>,
    /// While we don't know which errors are older than the first edit: its lines, and the
    /// text before it.
    first: Option<(std::ops::Range<usize>, Vec<String>)>,
}

#[derive(Clone)]
struct Found {
    line: usize,
    message: String,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Client {
    pub async fn start(
        server: &Server,
        program: &Path,
        root: &Path,
        commands: &Arc<dyn CommandRunner>,
        confinement: &Confinement,
        stop: CancellationToken,
    ) -> Option<Self> {
        let program = program.to_string_lossy();
        let parts = std::iter::once(&*program).chain(server.command.iter().skip(1).map(String::as_str));
        let quoted: Vec<String> = parts.map(|part| format!("'{}'", part.replace('\'', r"'\''"))).collect();
        let request = CommandRequest {
            command: format!("exec {}", quoted.join(" ")),
            cwd: root.to_owned(),
            // The stand-in that rustup puts on PATH must not fetch a toolchain.
            env: std::iter::once(("RUSTUP_AUTO_INSTALL".into(), "0".into()))
                .chain(server.env.iter().cloned())
                .collect(),
            confinement: confinement.clone(),
            terminal: None,
        };
        let command = commands.start(request).await.ok()?;
        let folder = String::from(Url::from_directory_path(root).ok()?);
        let hello = json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
            "processId": std::process::id(),
            "clientInfo": {"name": "blinkcode"},
            "rootUri": folder,
            "workspaceFolders": [{"uri": folder, "name": "project"}],
            "initializationOptions": server.settings,
            "capabilities": {
                "textDocument": {
                    "publishDiagnostics": {"versionSupport": true},
                    "synchronization": {"didSave": true},
                },
                "workspace": {"configuration": true, "workspaceFolders": true, "didChangeWatchedFiles": {}},
                "window": {"workDoneProgress": true},
            },
        }});
        let state: Arc<Mutex<State>> = Arc::default();
        let (to_server, messages) = mpsc::unbounded_channel();
        let (hear, heard) = watch::channel(0);
        let driver = Driver {
            state: Arc::clone(&state),
            hear,
            settings: server.settings.clone(),
            waiting: Vec::new(),
            refused: false,
            asked: server.asked,
        };
        tokio::spawn(async move {
            tokio::select! {
                () = driver.drive(command, hello, messages) => {}
                () = stop.cancelled() => {}
            }
        });
        Some(Self { name: server.name.clone(), state, to_server, heard, asked: server.asked })
    }

    pub fn has_ended(&self) -> bool {
        lock(&self.state).has_ended
    }

    pub async fn errors_after(
        &self,
        path: &Path,
        language: &str,
        before: Option<&str>,
        after: &str,
        wait: Duration,
    ) -> Vec<Problem> {
        let Ok(uri) = Url::from_file_path(path).map(String::from) else { return Vec::new() };
        let until = Instant::now() + wait;
        let is_new = !lock(&self.state).files.contains_key(path);
        if is_new {
            let first = before.unwrap_or(after);
            let told = self.remember(path, first);
            self.tell(
                "textDocument/didOpen",
                json!({"textDocument": {
                    "uri": uri, "languageId": language, "version": 1, "text": first,
                }}),
            );
            self.ask();
            if before.is_some() {
                self.first_errors(path, told, until, first, after).await;
            } else {
                self.tell("workspace/didChangeWatchedFiles", json!({"changes": [{"uri": uri, "type": 1}]}));
            }
        }
        let mut told = lock(&self.state).files.get(path).map_or(0, |file| file.told);
        if before.is_some() || !is_new {
            told = self.remember(path, after);
            let version = lock(&self.state).files.get(path).map_or(1, |file| file.version);
            self.tell(
                "textDocument/didChange",
                json!({
                    "textDocument": {"uri": uri, "version": version},
                    "contentChanges": [{"text": after}],
                }),
            );
        }
        self.tell("textDocument/didSave", json!({"textDocument": {"uri": uri}, "text": after}));
        self.ask();
        self.told_since(path, if is_new && before.is_none() { 0 } else { told }, until).await;
        self.new_errors()
    }

    /// Learn which errors are older than the edit. If the server is too slow for that, only
    /// errors in the changed lines count as new.
    async fn first_errors(&self, path: &Path, told: u64, until: Instant, before: &str, after: &str) {
        let is_told = self.told_since(path, told, until.min(Instant::now() + FOR_THE_OLD_STATE)).await;
        if let Some(file) = lock(&self.state).files.get_mut(path) {
            if is_told {
                file.known = file.keys();
            } else {
                file.first = Some((changed_lines(before, after), std::mem::take(&mut file.lines)));
            }
        }
    }

    /// Ask for the errors of every file we know, because an edit in one can break another.
    fn ask(&self) {
        let mut state = lock(&self.state);
        // Before it has answered nobody knows what it offers, and the question waits with the rest.
        let is_asked = match self.asked {
            Asked::Never => false,
            Asked::Always => true,
            Asked::IfItOffers => state.offers != Some(false),
        };
        if !is_asked {
            return;
        }
        let files: Vec<(PathBuf, i64)> =
            state.files.iter().map(|(path, file)| (path.clone(), file.version)).collect();
        for (path, version) in files {
            let Ok(uri) = Url::from_file_path(&path).map(String::from) else { continue };
            // Zero was the greeting.
            state.questions += 1;
            let id = state.questions;
            state.asked.insert(id, (path, version));
            let _ = self.to_server.send(json!({
                "jsonrpc": "2.0", "id": id, "method": "textDocument/diagnostic",
                "params": {"textDocument": {"uri": uri}},
            }));
        }
    }

    fn remember(&self, path: &Path, text: &str) -> u64 {
        let mut state = lock(&self.state);
        let file = state.files.entry(path.to_owned()).or_default();
        file.version += 1;
        file.lines = text.lines().map(str::to_owned).collect();
        file.told
    }

    fn tell(&self, method: &str, params: Value) {
        // A server that has ended is noticed before the next edit.
        let _ = self.to_server.send(json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    /// Wait until the server has said something about this file and is quiet again.
    async fn told_since(&self, path: &Path, before: u64, until: Instant) -> bool {
        let mut heard = self.heard.clone();
        loop {
            heard.mark_unchanged();
            let (is_told, is_busy) = {
                let state = lock(&self.state);
                if state.has_ended {
                    return false;
                }
                (state.files.get(path).is_some_and(|file| file.told > before), !state.busy.is_empty())
            };
            let limit = if is_told && !is_busy { until.min(Instant::now() + SETTLED) } else { until };
            match timeout_at(limit, heard.changed()).await {
                Ok(Ok(())) => {}
                Ok(Err(_)) | Err(_) => return is_told,
            }
        }
    }

    /// Over all files: an edit in one breaks another, and slow errors come late.
    fn new_errors(&self) -> Vec<Problem> {
        let mut problems = Vec::new();
        for (path, file) in &mut lock(&self.state).files {
            if file.told == 0 {
                continue;
            }
            let first = file.first.take();
            for error in &file.errors {
                let is_new = !file.known.contains(&file.key(error));
                if is_new && first.as_ref().is_none_or(|(lines, _)| lines.contains(&error.line)) {
                    problems.push(Problem {
                        path: path.clone(),
                        line: error.line as u64 + 1,
                        message: error.message.clone(),
                        from: self.name.clone(),
                    });
                }
            }
            file.known = file.keys();
        }
        problems.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
        problems.truncate(MOST);
        problems
    }
}

impl File {
    fn key(&self, error: &Found) -> (String, String) {
        key(&self.lines, error)
    }

    fn keys(&self) -> HashSet<(String, String)> {
        self.errors.iter().map(|error| self.key(error)).collect()
    }
}

/// An error is the same one when it says the same about the same line of text, wherever that
/// line stands now.
fn key(lines: &[String], error: &Found) -> (String, String) {
    let line = lines.get(error.line).map(|line| line.trim().to_owned()).unwrap_or_default();
    (error.message.clone(), line)
}

/// The lines of `after` that differ.
fn changed_lines(before: &str, after: &str) -> std::ops::Range<usize> {
    let (old, new): (Vec<&str>, Vec<&str>) = (before.lines().collect(), after.lines().collect());
    let same = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let rest = old.len().min(new.len()) - same;
    let same_end = old.iter().rev().zip(new.iter().rev()).take(rest).take_while(|(a, b)| a == b).count();
    same..new.len() - same_end
}

struct Driver {
    state: Arc<Mutex<State>>,
    hear: watch::Sender<u64>,
    settings: Value,
    /// Nothing may be sent before the server has answered the greeting.
    waiting: Vec<Value>,
    refused: bool,
    asked: Asked,
}

impl Driver {
    async fn drive(
        mut self,
        mut command: Box<dyn RunningCommand>,
        hello: Value,
        mut messages: mpsc::UnboundedReceiver<Value>,
    ) {
        let mut output = std::mem::replace(command.output(), mpsc::channel(1).1);
        let mut reader = Reader::default();
        let mut idle = Instant::now() + IDLE;
        let mut is_well = command.write(&framed(&hello)).await.is_ok();
        while is_well && !self.refused {
            tokio::select! {
                message = messages.recv() => match message {
                    Some(message) if lock(&self.state).is_ready => {
                        idle = Instant::now() + IDLE;
                        is_well = command.write(&framed(&message)).await.is_ok();
                    }
                    Some(message) => self.waiting.push(message),
                    None => break,
                },
                chunk = output.recv() => match chunk {
                    Some(chunk) if chunk.stream == Stream::Err => {}
                    Some(chunk) => match reader.push(&chunk.bytes) {
                        Some(found) => for answer in found.iter().flat_map(|message| self.hear(message)) {
                            is_well &= command.write(&framed(&answer)).await.is_ok();
                        },
                        None => break,
                    },
                    None => break,
                },
                () = sleep_until(idle) => break,
            }
        }
        // Dropping the command ends the server and what it started.
        drop(command);
        lock(&self.state).has_ended = true;
        self.hear.send_modify(|count| *count += 1);
    }

    /// Take in one message, and give what has to be answered.
    fn hear(&mut self, message: &Value) -> Vec<Value> {
        let method = message["method"].as_str();
        match (method, message.get("id")) {
            (None, Some(id)) if id == 0 => {
                if message.get("result").is_none() {
                    self.refused = true;
                    return Vec::new();
                }
                let offers = !message["result"]["capabilities"]["diagnosticProvider"].is_null();
                {
                    let mut state = lock(&self.state);
                    (state.is_ready, state.offers) = (true, Some(offers));
                }
                if self.asked == Asked::IfItOffers && !offers {
                    self.waiting.retain(|message| message["method"] != "textDocument/diagnostic");
                }
                self.hear.send_modify(|count| *count += 1);
                let mut out = vec![json!({"jsonrpc": "2.0", "method": "initialized", "params": {}})];
                out.append(&mut self.waiting);
                out
            }
            (None, Some(id)) => {
                let question = id.as_u64().and_then(|id| lock(&self.state).asked.remove(&id));
                if let (Some((path, version)), Some(items)) =
                    (question, message["result"]["items"].as_array())
                {
                    self.errors(&path, Some(version), items);
                }
                Vec::new()
            }
            (Some(method), Some(id)) => vec![self.answer(method, id, &message["params"])],
            (Some("textDocument/publishDiagnostics"), None) => {
                let params = &message["params"];
                let uri = params["uri"].as_str().and_then(|uri| Url::parse(uri).ok());
                if let (Some(path), Some(found)) =
                    (uri.and_then(|uri| uri.to_file_path().ok()), params["diagnostics"].as_array())
                {
                    self.errors(&path, params["version"].as_i64(), found);
                }
                Vec::new()
            }
            (Some("$/progress"), None) => {
                let token = message["params"]["token"].to_string();
                match message["params"]["value"]["kind"].as_str() {
                    Some("begin") => drop(lock(&self.state).busy.insert(token)),
                    Some("end") => drop(lock(&self.state).busy.remove(&token)),
                    _ => return Vec::new(),
                }
                self.hear.send_modify(|count| *count += 1);
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn answer(&self, method: &str, id: &Value, params: &Value) -> Value {
        let result = match method {
            "workspace/configuration" => {
                let count = params["items"].as_array().map_or(0, Vec::len);
                json!(vec![self.settings.clone(); count])
            }
            "client/registerCapability"
            | "client/unregisterCapability"
            | "window/workDoneProgress/create" => Value::Null,
            // It asks to change files or to show something. That is not its job here.
            _ => {
                let error = json!({"code": -32601, "message": "not supported"});
                return json!({"jsonrpc": "2.0", "id": id, "error": error});
            }
        };
        json!({"jsonrpc": "2.0", "id": id, "result": result})
    }

    fn errors(&self, path: &Path, version: Option<i64>, found: &[Value]) {
        let mut state = lock(&self.state);
        // Files the agent has not touched have their errors from before.
        let Some(file) = state.files.get_mut(path) else { return };
        let is_old = version.is_some_and(|version| version < file.version);
        let errors: Vec<Found> = found
            .iter()
            .filter(|found| found["severity"].as_i64().unwrap_or(1) == 1)
            .map(|found| Found {
                line: usize::try_from(found["range"]["start"]["line"].as_u64().unwrap_or(0)).unwrap_or(0),
                message: one_line(found["message"].as_str().unwrap_or("error")),
            })
            .collect();
        if is_old {
            // Late, but just what was missing: the errors before the first edit.
            if let Some((_, lines)) = file.first.take() {
                file.known = errors.iter().map(|error| key(&lines, error)).collect();
            }
            return;
        }
        file.errors = errors;
        file.told += 1;
        drop(state);
        self.hear.send_modify(|count| *count += 1);
    }
}

fn one_line(message: &str) -> String {
    message.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lines_of_an_edit_are_known() {
        assert_eq!(changed_lines("a\nb\nc\nd", "a\nb\nX\nY\nd"), 2..4);
        assert_eq!(changed_lines("a\nb", "a\nb\nc"), 2..3);
        assert_eq!(changed_lines("", "a"), 0..1);
    }

    #[test]
    fn an_error_is_the_same_one_after_it_moved() {
        let mut file = File { lines: vec!["bad()".into()], ..File::default() };
        file.errors = vec![Found { line: 0, message: "no bad".into() }];
        let known = file.keys();
        file.lines = vec!["new".into(), "  bad()".into()];
        file.errors[0].line = 1;
        assert_eq!(file.keys(), known);
    }
}
