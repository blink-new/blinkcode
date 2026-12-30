//! `blinkcode mcp list` and `get`: each server is started, so that the state is the real one.

use std::{io::IsTerminal, sync::Arc, time::Duration};

use blinkcode_config::{HeldBack, hide_secrets};
use blinkcode_mcp::{Error, Mcp, Scope, ServerState, ServerStatus, without_key_names};
use serde_json::{Value, json};
use tokio::task::JoinSet;

use super::{ServerFiles, scope, start};
use crate::{account::Failure, exit::Exit, out};

/// Longer than any server may take to start.
const PATIENCE: Duration = Duration::from_secs(60);

pub async fn list(files: &Arc<ServerFiles>, as_json: bool) -> Result<Exit, Failure> {
    let mcp = start(files);
    let count = mcp.servers().len();
    if count > 0 && std::io::stderr().is_terminal() {
        out::note(&format!("Trying {count} server{} …", if count == 1 { "" } else { "s" }));
    }
    let servers = tried(&mcp).await;
    mcp.shutdown().await;
    let waiting = files.waiting();
    if as_json {
        let all = servers.iter().map(|server| to_json(files, server)).chain(waiting.iter().map(question));
        let all: Vec<Value> = all.collect();
        out::line(&Value::Array(all).to_string());
        return Ok(Exit::Done);
    }
    if servers.is_empty() && waiting.is_empty() {
        out::line("There are no MCP servers. `blinkcode mcp add --help` shows how to add one.");
    }
    for server in &servers {
        out::line(&format!("{}: {}", server.name, state(&server.state, server.tools.len())));
        out::line(&format!("  {}  ({})", target(server), whose(server.scope)));
        for file in unused(files, server) {
            out::line(&format!("  Not used, because this one is closer: {}", file.display()));
        }
    }
    for held in &waiting {
        out::line(&format!("{}: {WAITS}", held.name));
        out::line(&format!("  {}  ({})", hide_secrets(&held.what), whose(scope(held.origin.level))));
    }
    Ok(Exit::Done)
}

pub async fn one(files: &Arc<ServerFiles>, name: &str, as_json: bool) -> Result<Exit, Error> {
    let files = files.only(name)?;
    if let Some(held) = files.waiting().first() {
        if as_json {
            out::line(&question(held).to_string());
        } else {
            ask(held);
        }
        return Ok(Exit::Done);
    }
    let mcp = start(&files);
    let servers = tried(&mcp).await;
    mcp.shutdown().await;
    let Some(server) = servers.first() else {
        return Err(Error::UnknownServer { name: name.into(), known: Vec::new() });
    };
    if as_json {
        out::line(&to_json(&files, server).to_string());
    } else {
        in_full(&files, server);
    }
    Ok(match server.state {
        ServerState::Failed { .. } | ServerState::Blocked { .. } => Exit::Failed,
        ServerState::NeedsSignIn => Exit::SignIn,
        _ => Exit::Done,
    })
}

/// The servers after each of them started or failed to.
async fn tried(mcp: &Mcp) -> Vec<ServerStatus> {
    mcp.settled(PATIENCE).await;
    let mut starts = JoinSet::new();
    // One whose tools are known from last time waits for its first use.
    for server in mcp.servers().into_iter().filter(|server| server.state == ServerState::Ready) {
        let mcp = mcp.clone();
        // Why it failed is in its state.
        starts.spawn(async move { mcp.restart(&server.name).await.ok() });
    }
    tokio::time::timeout(PATIENCE, starts.join_all()).await.ok();
    mcp.servers()
}

fn in_full(files: &ServerFiles, server: &ServerStatus) {
    out::line(&format!("{}: {}", server.name, state(&server.state, server.tools.len())));
    out::line(&format!("{}: {}", server.transport, target(server)));
    if let Some(entry) = used(files, server) {
        let file = entry.origin.file.display();
        out::line(&format!("From {file} ({})", whose(server.scope)));
        for (key, what) in [("env", "Variables"), ("headers", "Headers")] {
            let pairs = entry.value[key].as_object().into_iter().flatten();
            let pairs: Vec<String> =
                pairs.map(|(name, value)| format!("{name}={}", by_name(value))).collect();
            if !pairs.is_empty() {
                out::line(&format!("{what}: {}", pairs.join(", ")));
            }
        }
    }
    for file in unused(files, server) {
        out::line(&format!("Not used, because this one is closer: {}", file.display()));
    }
    if !server.tools.is_empty() {
        out::line("Tools:");
    }
    for tool in &server.tools {
        let about = tool.description.lines().next().unwrap_or_default();
        let off = if tool.enabled { "" } else { " (off)" };
        out::line(&format!("  {}{off}  {}", tool.name, about.chars().take(100).collect::<String>()));
    }
    for (tool, reason) in &server.skipped_tools {
        out::line(&format!("  {tool} is left out: {reason}"));
    }
    if !server.last_output.is_empty() {
        out::line("The last it said:");
        server.last_output.iter().for_each(|line| out::line(&format!("  {}", hide_secrets(line))));
    }
}

const WAITS: &str = "waits for your yes. Open `blinkcode` here and type /trust";

/// Everything a person needs for the yes, without what is only for us.
fn ask(held: &HeldBack) {
    out::line(&format!("{}: {WAITS}", held.name));
    out::line(&format!("It would run: {}", hide_secrets(&held.what)));
    out::line(&format!("From {} ({})", held.origin.file.display(), whose(scope(held.origin.level))));
    for file in &held.files {
        let how = if file.before.is_some() { "changed since your last yes" } else { "new to you" };
        out::line(&format!("It runs {}, which is {how}.", file.path.display()));
    }
    held.unclear.iter().for_each(|unclear| out::line(unclear));
}

fn question(held: &HeldBack) -> Value {
    json!({
        "name": held.name, "scope": scope(held.origin.level), "state": "needs_approval",
        "target": hide_secrets(&held.what), "file": held.origin.file, "question": held,
    })
}

fn state(state: &ServerState, tools: usize) -> String {
    match state {
        ServerState::Connected | ServerState::Ready => match tools {
            1 => "works, 1 tool".into(),
            tools => format!("works, {tools} tools"),
        },
        ServerState::Off => "switched off".into(),
        ServerState::Blocked { reason } => format!("can't run: {reason}"),
        ServerState::NeedsTrust | ServerState::NeedsApproval { .. } | ServerState::HeldBack { .. } => {
            WAITS.into()
        }
        ServerState::Connecting => "still starting".into(),
        ServerState::NeedsSignIn => "needs a sign-in. Run `blinkcode mcp login` with its name".into(),
        ServerState::Failed { reason } => format!("doesn't work: {reason}"),
    }
}

/// A value that names a variable, or the news that somebody wrote it out.
fn by_name(value: &Value) -> String {
    let named = value.as_str().filter(|text| text.contains("${"));
    named.map_or_else(|| "[written out in the file]".into(), without_key_names)
}

/// Variables stand there by name. A key somebody wrote out is not shown.
fn target(server: &ServerStatus) -> String {
    hide_secrets(&server.target)
}

fn whose(scope: Scope) -> &'static str {
    match scope {
        Scope::Managed => "your company's",
        Scope::Session => "for this run",
        Scope::Local => "yours, in this project",
        Scope::Project => "the project's",
        Scope::User => "yours",
        Scope::Plugin => "of a plugin",
    }
}

fn used(files: &ServerFiles, server: &ServerStatus) -> Option<blinkcode_config::Candidate> {
    files.places(&server.name).into_iter().find(|place| scope(place.origin.level) == server.scope)
}

/// Files with a server of the same name that doesn't count.
fn unused(files: &ServerFiles, server: &ServerStatus) -> Vec<std::path::PathBuf> {
    let places = files.places(&server.name).into_iter();
    places.filter(|place| scope(place.origin.level) > server.scope).map(|place| place.origin.file).collect()
}

fn to_json(files: &ServerFiles, server: &ServerStatus) -> Value {
    let mut all = json!(server);
    // `"state": "failed", "reason": "…"` is easier to ask for than one inside the other.
    if let Value::Object(state) = all["state"].take() {
        state.into_iter().for_each(|(key, value)| all[key] = value);
    }
    all["target"] = target(server).into();
    all["file"] = json!(used(files, server).map(|place| place.origin.file));
    all["not_used"] = json!(unused(files, server));
    all["last_output"] = server.last_output.iter().map(|line| hide_secrets(line)).collect();
    all
}
