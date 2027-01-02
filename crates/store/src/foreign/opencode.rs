//! `opencode.db`, in the form of version 2 and of version 1, and the files of the time before
//! it. Read from the public source (MIT), `packages/schema` and `packages/core`.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

use blinkcode_protocol::{Part, Role, ToolContent, ToolResult};
use rusqlite::{Connection, OpenFlags, params};
use serde_json::{Value, json};

use super::{
    Agent, ForeignSession, Stopped, Wanted, belongs, newest, open,
    story::{Step, Story, our_call, picture, stopped_by},
    text,
};
use crate::{Result, StoreError};

const DATABASE: &str = "opencode.db";

pub(super) fn sessions(
    home: &Path,
    project: Option<&Wanted>,
    limit: usize,
    scratch: Option<&Path>,
) -> Vec<ForeignSession> {
    let path = home.join(DATABASE);
    let mut found = if path.is_file() {
        in_database(&path, project, limit, scratch).unwrap_or_default()
    } else {
        Vec::new()
    };
    // After the move into the database the old files are still there, and say less.
    let known: Vec<String> = found.iter().map(|session| session.id.clone()).collect();
    let files = in_files(home, project, limit).into_iter().filter(|session| !known.contains(&session.id));
    if known.is_empty() {
        found.extend(files);
    }
    found
}

/// A database that another program may be using, opened so that not one byte of it changes.
struct Borrowed {
    db: Connection,
    /// Goes away with the connection.
    _copy: Option<Copy>,
}

struct Copy(PathBuf);

/// What a killed program left there. Nobody reads for an hour.
fn remove_left(scratch: &Path) {
    for entry in fs::read_dir(scratch).into_iter().flatten().flatten() {
        let is_copy = entry.file_name().to_string_lossy().starts_with("blinkcode-");
        let time = entry.metadata().and_then(|meta| meta.modified()).ok();
        let age = time.and_then(|time| time.elapsed().ok());
        if is_copy && age.is_some_and(|age| age > std::time::Duration::from_secs(60 * 60)) {
            // It is tried again the next time.
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Borrowed {
    fn open(path: &Path, scratch: Option<&Path>) -> Result<Self> {
        let beside = |ending: &str| {
            let mut name = path.as_os_str().to_owned();
            name.push(ending);
            PathBuf::from(name)
        };
        let written = fs::metadata(beside("-wal")).is_ok_and(|meta| meta.len() > 0);
        let (path, options, copy) = if !written {
            // Everything is in the one file.
            (path.to_owned(), "immutable=1", None)
        } else if beside("-shm").exists() {
            // A program has it open. We read along, and its shared memory is not written to.
            (path.to_owned(), "mode=ro&readonly_shm=1", None)
        } else {
            // It was left in the middle. Putting it in order is for its owner, so a copy it is.
            let name = crate::fsio::random::<8>().map_err(StoreError::io(path))?;
            if let Some(scratch) = scratch {
                remove_left(scratch);
            }
            let folder = scratch
                .map_or_else(std::env::temp_dir, Path::to_owned)
                .join(format!("blinkcode-{}", crate::fsio::hex(&name)));
            crate::fsio::private_dir(&folder).map_err(StoreError::io(&folder))?;
            let copy = Copy(folder.clone());
            let to = folder.join(DATABASE);
            fs::copy(path, &to)
                .and_then(|_| fs::copy(beside("-wal"), folder.join(format!("{DATABASE}-wal"))))
                .map_err(StoreError::io(&to))?;
            (to, "mode=rw", Some(copy))
        };
        let address = path
            .to_string_lossy()
            .replace('\\', "/")
            .replace('%', "%25")
            .replace('?', "%3f")
            .replace('#', "%23");
        let address = format!("file:{}{address}?{options}", if address.starts_with('/') { "" } else { "/" });
        let flags = OpenFlags::SQLITE_OPEN_URI
            | if copy.is_some() {
                OpenFlags::SQLITE_OPEN_READ_WRITE
            } else {
                OpenFlags::SQLITE_OPEN_READ_ONLY
            };
        let failed = |e: rusqlite::Error| StoreError::Foreign { path: path.clone(), reason: e.to_string() };
        let db = Connection::open_with_flags(address, flags).map_err(failed)?;
        db.busy_timeout(std::time::Duration::from_secs(2)).map_err(failed)?;
        Ok(Self { db, _copy: copy })
    }

    fn has(&self, table: &str) -> bool {
        let query = "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1";
        self.db.prepare(query).and_then(|mut q| q.exists([table])).unwrap_or(false)
    }

    /// The table that holds this session: version 2, or 1.
    fn table_of(&self, id: &str) -> Option<&'static str> {
        ["session_v2", "session"].into_iter().find(|table| {
            let query = format!("SELECT 1 FROM {table} WHERE id = ?1");
            self.has(table) && self.db.prepare(&query).and_then(|mut q| q.exists([id])).unwrap_or(false)
        })
    }
}

fn failed(path: &Path) -> impl Fn(rusqlite::Error) -> StoreError {
    move |e| StoreError::Foreign { path: path.into(), reason: e.to_string() }
}

fn in_database(
    path: &Path,
    project: Option<&Wanted>,
    limit: usize,
    scratch: Option<&Path>,
) -> Result<Vec<ForeignSession>> {
    let borrowed = Borrowed::open(path, scratch)?;
    let mut found: Vec<ForeignSession> = Vec::new();
    for table in ["session_v2", "session"].into_iter().filter(|table| borrowed.has(table)) {
        let mut query = borrowed
            .db
            .prepare(&format!(
                "SELECT id, directory, title, time_updated FROM {table} WHERE parent_id IS NULL ORDER BY time_updated DESC"
            ))
            .map_err(failed(path))?;
        let mut rows = query.query([]).map_err(failed(path))?;
        while let Ok(Some(row)) = rows.next() {
            let (Ok(id), Ok(folder)) = (row.get::<_, String>(0), row.get::<_, String>(1)) else { continue };
            let cwd = Some(PathBuf::from(folder));
            if found.len() >= limit * 2
                || found.iter().any(|session| session.id == id)
                || !belongs(cwd.as_deref(), project)
            {
                continue;
            }
            let title = row.get::<_, Option<String>>(2).ok().flatten().unwrap_or_else(|| "(no title)".into());
            let used_at = row.get::<_, i64>(3).unwrap_or(0).max(0) as u64;
            found.push(ForeignSession { agent: Agent::OpenCode, id, title, cwd, used_at, path: path.into() });
        }
    }
    found.sort_by_key(|session| std::cmp::Reverse(session.used_at));
    found.truncate(limit);
    Ok(found)
}

fn json_file(path: &Path) -> Option<Value> {
    serde_json::from_reader(std::io::BufReader::new(open(path).ok()?)).ok()
}

/// `storage/session/<project>/<id>.json`.
fn in_files(home: &Path, project: Option<&Wanted>, limit: usize) -> Vec<ForeignSession> {
    let named = |name: &str| name.ends_with(".json");
    let files = newest(&home.join("storage/session"), 1, &named).into_iter();
    let read = files.filter_map(|(used_at, path)| {
        let about = json_file(&path)?;
        if about.get("parentID").is_some_and(Value::is_string) {
            return None;
        }
        Some(ForeignSession {
            agent: Agent::OpenCode,
            id: text(&about, "id")?.to_owned(),
            title: text(&about, "title").unwrap_or("(no title)").to_owned(),
            cwd: text(&about, "directory").map(PathBuf::from),
            used_at: about.pointer("/time/updated").and_then(Value::as_u64).unwrap_or(used_at),
            path,
        })
    });
    read.filter(|session| belongs(session.cwd.as_deref(), project)).take(limit).collect()
}

pub(super) fn read(path: &Path, id: &str, scratch: Option<&Path>) -> Result<Story> {
    if path.extension().is_some_and(|e| e == "json") {
        return Ok(read_files(path, id));
    }
    let borrowed = Borrowed::open(path, scratch)?;
    let table = borrowed.table_of(id).ok_or_else(|| StoreError::NoSuchSession(id.into()))?;
    let mut story = Story::default();
    let about = format!("SELECT directory, revert FROM {table} WHERE id = ?1");
    let (folder, revert) = borrowed
        .db
        .query_row(&about, [id], |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)))
        .map_err(failed(path))?;
    story.cwd = Some(folder.into());
    // What was undone is still there until the next prompt.
    let revert: Option<Value> = revert.and_then(|text| serde_json::from_str(&text).ok());
    let undone_from =
        revert.as_ref().and_then(|r| text(r, "messageID").or(text(r, "boundary"))).map(str::to_owned);

    let parts = |query: &str| -> Result<HashMap<String, Vec<Value>>> {
        let mut all: HashMap<String, Vec<Value>> = HashMap::new();
        let mut query = borrowed.db.prepare(query).map_err(failed(path))?;
        let mut rows = query.query([id]).map_err(failed(path))?;
        while let Some(row) = rows.next().map_err(failed(path))? {
            let (Ok(message), Ok(data)) = (row.get::<_, String>(0), row.get::<_, String>(1)) else {
                continue;
            };
            if let Ok(value) = serde_json::from_str(&data) {
                all.entry(message).or_default().push(value);
            }
        }
        Ok(all)
    };
    if table == "session_v2" {
        let mut parts = if borrowed.has("session_part") {
            parts(
                "SELECT message_id, data FROM session_part WHERE session_id = ?1 ORDER BY message_id, ordinal",
            )?
        } else {
            HashMap::new()
        };
        let query =
            "SELECT id, type, time_created, data FROM session_message WHERE session_id = ?1 ORDER BY seq";
        let mut query = borrowed.db.prepare(query).map_err(failed(path))?;
        let mut rows = query.query(params![id]).map_err(failed(path))?;
        while let Some(row) = rows.next().map_err(failed(path))? {
            let (Ok(message), Ok(kind), Ok(data)) =
                (row.get::<_, String>(0), row.get::<_, String>(1), row.get::<_, String>(3))
            else {
                continue;
            };
            if undone_from.as_ref() == Some(&message) {
                break;
            }
            let at = row.get::<_, i64>(2).unwrap_or(0).max(0) as u64;
            let Ok(mut data) = serde_json::from_str::<Value>(&data) else { continue };
            if let (Some(parts), Some(fields)) = (parts.remove(&message), data.as_object_mut()) {
                fields.insert("content".into(), parts.into());
            }
            add_new(&mut story, at, &kind, &data);
        }
    } else {
        let mut parts = parts("SELECT message_id, data FROM part WHERE session_id = ?1 ORDER BY id")?;
        let query = "SELECT id, data FROM message WHERE session_id = ?1 ORDER BY time_created, id";
        let mut query = borrowed.db.prepare(query).map_err(failed(path))?;
        let mut rows = query.query([id]).map_err(failed(path))?;
        while let Some(row) = rows.next().map_err(failed(path))? {
            let (Ok(message), Ok(data)) = (row.get::<_, String>(0), row.get::<_, String>(1)) else {
                continue;
            };
            if undone_from.as_ref() == Some(&message) {
                break;
            }
            let Ok(data) = serde_json::from_str::<Value>(&data) else { continue };
            add_old(&mut story, &data, &parts.remove(&message).unwrap_or_default());
        }
    }
    Ok(story)
}

/// `storage/message/<session>/<id>.json` and `storage/part/<message>/<id>.json`. The ids sort
/// by time.
fn read_files(path: &Path, id: &str) -> Story {
    let about = json_file(path).unwrap_or_default();
    let mut story = Story { cwd: text(&about, "directory").map(PathBuf::from), ..Story::default() };
    let undone_from = about.pointer("/revert/messageID").and_then(Value::as_str);
    // An id from a file never leads anywhere else.
    let plain = |id: &str| id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    let Some(storage) = path.ancestors().nth(3).filter(|_| plain(id)) else { return story };
    let in_order = |folder: PathBuf| {
        let mut files: Vec<PathBuf> =
            fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).collect();
        files.sort();
        files.into_iter().filter_map(|path| json_file(&path)).collect::<Vec<_>>()
    };
    for message in in_order(storage.join("message").join(id)) {
        let Some(message_id) = text(&message, "id") else { continue };
        if undone_from == Some(message_id) {
            break;
        }
        if plain(message_id) {
            add_old(&mut story, &message, &in_order(storage.join("part").join(message_id)));
        }
    }
    story
}

/// An answer with its calls, and then the results in a message of their own.
fn add_answer(story: &mut Story, at: u64, parts: Vec<Part>, results: Vec<Part>) {
    story.say(at, Role::Assistant, parts, false);
    story.say(at, Role::Tool, results, false);
}

/// A message of version 1: who said it, and its parts beside it.
fn add_old(story: &mut Story, message: &Value, parts: &[Value]) {
    let at = message.pointer("/time/created").and_then(Value::as_u64).unwrap_or(0);
    if text(message, "role") == Some("user") {
        let mut said = Vec::new();
        for part in parts {
            match text(part, "type") {
                Some("text") if part.get("ignored") != Some(&Value::Bool(true)) => {
                    said.push(Part::Text { text: text(part, "text").unwrap_or_default().into() });
                }
                Some("file") => {
                    said.push(file_part(text(part, "url").unwrap_or_default(), text(part, "filename")))
                }
                Some("compaction" | "agent" | "text" | "snapshot" | "patch") => {}
                _ => story.unknown(at, "OpenCode", part),
            }
        }
        return story.say(at, Role::User, said, false);
    }
    if let Some(model) = text(message, "modelID") {
        story.model = Some(model.to_owned());
    }
    let (mut said, mut results) = (Vec::new(), Vec::new());
    for part in parts {
        match text(part, "type") {
            Some("text") => said.push(Part::Text { text: text(part, "text").unwrap_or_default().into() }),
            Some("reasoning") => {
                said.push(Part::Reasoning {
                    text: text(part, "text").unwrap_or_default().into(),
                    opaque: None,
                });
            }
            Some("tool") => {
                let id = text(part, "callID").unwrap_or_default();
                let state = part.get("state").cloned().unwrap_or_default();
                let input = state.get("input").cloned().unwrap_or(json!({}));
                said.push(Part::ToolCall(our_call(id, text(part, "tool").unwrap_or_default(), input)));
                let result = match text(&state, "status") {
                    Some("completed") => Some(ToolResult::ok(id, text(&state, "output").unwrap_or_default())),
                    Some("error") => Some(ToolResult::error(id, text(&state, "error").unwrap_or_default())),
                    _ => None,
                };
                results.extend(result.map(Part::ToolResult));
            }
            Some(
                "step-start" | "step-finish" | "snapshot" | "patch" | "retry" | "agent" | "compaction"
                | "subtask" | "file",
            ) => {}
            _ => story.unknown(at, "OpenCode", part),
        }
    }
    // The answer that sums up a long conversation takes its place.
    if message.get("summary") == Some(&Value::Bool(true)) {
        let summary: Vec<String> = said
            .into_iter()
            .filter_map(|part| if let Part::Text { text } = part { Some(text) } else { None })
            .collect();
        return story.add(at, Step::Summary(summary.join("\n")));
    }
    add_answer(story, at, said, results);
    if let Some(error) = message.get("error").filter(|e| e.is_object()) {
        let kind = text(error, "name").unwrap_or_default();
        let said = error.pointer("/data/message").and_then(Value::as_str).unwrap_or_default();
        let limit = error.pointer("/data/statusCode").and_then(Value::as_u64) == Some(429);
        story.stopped = Some(match kind {
            "MessageAbortedError" => Stopped::Interrupted,
            _ if limit => Stopped::UsageLimit,
            _ => stopped_by(kind, said),
        });
    }
}

fn file_part(url: &str, name: Option<&str>) -> Part {
    picture(url).unwrap_or_else(|| {
        let what = name.unwrap_or(if url.starts_with("data:") { "a file" } else { url });
        Part::Text { text: format!("[Attached: {what}]") }
    })
}

/// A message of version 2: its type is outside, and an answer holds its content.
fn add_new(story: &mut Story, at: u64, kind: &str, message: &Value) {
    match kind {
        "user" => {
            let mut said = vec![Part::Text { text: text(message, "text").unwrap_or_default().into() }];
            for file in message.get("files").and_then(Value::as_array).into_iter().flatten() {
                let (mime, data) = (text(file, "mime").unwrap_or_default(), text(file, "data"));
                let url = data.map(|data| format!("data:{mime};base64,{data}")).unwrap_or_default();
                said.push(file_part(&url, text(file, "name")));
            }
            story.say(at, Role::User, said, false);
        }
        "assistant" => add_new_answer(story, at, message),
        "shell" => {
            let command = text(message, "command").unwrap_or_default();
            let output = message.pointer("/output/output").and_then(Value::as_str).unwrap_or_default();
            story.add_note(at, format!("$ {command}\n{output}"));
        }
        "compaction" if text(message, "status") == Some("completed") => {
            story.add(at, Step::Summary(text(message, "summary").unwrap_or_default().into()));
        }
        "synthetic" | "system" | "skill" => {
            story.add_note(at, text(message, "text").unwrap_or_default().into())
        }
        "model-switched" => {
            if let Some(model) = message.pointer("/model/id").and_then(Value::as_str) {
                story.model = Some(model.to_owned());
            }
        }
        "idle" => {
            story.stopped = match text(message, "outcome") {
                Some("succeeded") => Some(Stopped::Finished),
                Some("interrupted") => Some(Stopped::Interrupted),
                // An error of the answer says more.
                _ => story.stopped.take().or_else(|| message.get("error").map(error_of)),
            };
        }
        "agent-switched" | "location-switched" | "compaction" => {}
        kind => story.unknown(at, &format!("OpenCode: {kind}"), message),
    }
}

fn error_of(error: &Value) -> Stopped {
    let limit = error.get("status").and_then(Value::as_u64) == Some(429);
    if limit {
        Stopped::UsageLimit
    } else {
        stopped_by(text(error, "type").unwrap_or_default(), text(error, "message").unwrap_or_default())
    }
}

fn add_new_answer(story: &mut Story, at: u64, message: &Value) {
    if let Some(model) = message.pointer("/model/id").and_then(Value::as_str) {
        story.model = Some(model.to_owned());
    }
    let (mut said, mut results) = (Vec::new(), Vec::new());
    for part in message.get("content").and_then(Value::as_array).into_iter().flatten() {
        match text(part, "type") {
            Some("text") => said.push(Part::Text { text: text(part, "text").unwrap_or_default().into() }),
            Some("reasoning") => {
                said.push(Part::Reasoning {
                    text: text(part, "text").unwrap_or_default().into(),
                    opaque: None,
                });
            }
            Some("tool") => {
                let id = text(part, "id").unwrap_or_default();
                let state = part.get("state").cloned().unwrap_or_default();
                let input = state.get("input").cloned().unwrap_or(json!({}));
                said.push(Part::ToolCall(our_call(id, text(part, "name").unwrap_or_default(), input)));
                let status = text(&state, "status");
                if !matches!(status, Some("completed" | "error")) {
                    continue;
                }
                let blocks = state.get("content").and_then(Value::as_array).into_iter().flatten();
                let mut content: Vec<ToolContent> = blocks
                    .map(|block| match (text(block, "text"), text(block, "uri").and_then(picture)) {
                        (Some(text), _) => ToolContent::Text { text: text.into() },
                        (_, Some(Part::Image { media_type, data })) => {
                            ToolContent::Image { media_type, data }
                        }
                        _ => ToolContent::Text { text: block.to_string() },
                    })
                    .collect();
                if let Some(error) = state.pointer("/error/message").and_then(Value::as_str) {
                    content.insert(0, ToolContent::Text { text: error.into() });
                }
                let code = state.pointer("/metadata/exit").and_then(Value::as_i64);
                let is_error = status == Some("error") || code.is_some_and(|code| code != 0);
                results.push(Part::ToolResult(ToolResult { call_id: id.into(), content, is_error }));
            }
            _ => story.unknown(at, "OpenCode", part),
        }
    }
    add_answer(story, at, said, results);
    if let Some(error) = message.get("error").filter(|e| e.is_object()) {
        story.stopped = Some(match text(error, "type") {
            Some("aborted" | "interrupted") => Stopped::Interrupted,
            _ => error_of(error),
        });
    }
}
