//! `blinkcode mcp list` and `get`: each server is started, so that the state is the real one.

use std::{io::IsTerminal, sync::Arc, time::Duration};

use blinkcode_config::{HeldBack, hide_secrets};
use blinkcode_mcp::{Error, Mcp, Scope, ServerState, ServerStatus, without_key_names};
use serde_json::{Value, json};
use tokio::task::JoinSet;

use super::{ServerFiles, Servers, scope, start};
use crate::{account::Failure, exit::Exit, out};

/// Longer than any server may take to start.
const PATIENCE: Duration = Duration::from_secs(150);
/// Somebody looks at the list meanwhile. The slower ones are said to be slow.
const FOR_A_PERSON: Duration = Duration::from_secs(10);

pub async fn list(files: &Arc<ServerFiles>, as_json: bool) -> Result<Exit, Failure> {
    let servers = start(files);
    let count = servers.list().len();
    say_that_it_takes_time(count);
    if as_json {
        let servers = tried(&servers).await;
        let all: Vec<Value> = servers.iter().map(|server| to_json(files, server)).collect();
        out::line(&Value::Array(all).to_string());
        return Ok(Exit::Done);
    }
    if count == 0 {
        out::advice("There are no MCP servers. Run `blinkcode mcp add --help` to add one.");
        return Ok(Exit::Done);
    }
    // Each as soon as it is known, so that a slow one holds up nobody.
    let mut said: Vec<String> = Vec::new();
    let mut say = |servers: Vec<ServerStatus>, is_over: bool| {
        for server in servers {
            let waits = matches!(server.state, ServerState::Connecting | ServerState::Ready);
            if said.contains(&server.name) || waits && !is_over {
                continue;
            }
            show(files, &server);
            said.push(server.name);
        }
        said.len()
    };
    let mut changes = servers.changes();
    let trying = async {
        let begin = begin_all(&servers.mcp);
        tokio::pin!(begin);
        let mut has_begun = false;
        while say(servers.list(), false) < count {
            tokio::select! {
                () = &mut begin, if !has_begun => has_begun = true,
                changed = changes.changed() => if changed.is_err() { break },
            }
        }
    };
    tokio::time::timeout(FOR_A_PERSON, trying).await.ok();
    say(servers.list(), true);
    servers.mcp.shutdown().await;
    Ok(Exit::Done)
}

fn show(files: &ServerFiles, server: &ServerStatus) {
    let how = match server.state {
        ServerState::Connecting => format!("no response after {} s", FOR_A_PERSON.as_secs()),
        _ => state(&server.state, server.tools.len()),
    };
    out::advice(&format!("{}: {how}", server.name));
    out::line(&format!("  {}  ({})", target(server), whose(server.scope)));
    for file in unused(files, server) {
        out::line(&format!("  Overridden server definition: {}", file.display()));
    }
}

pub async fn one(files: &Arc<ServerFiles>, name: &str, as_json: bool) -> Result<Exit, Error> {
    let files = files.only(name)?;
    let servers = tried(&start(&files)).await;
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

/// For `doctor`, which tells how each is after as long as a person waits.
pub async fn tried_for_a_person(files: &Arc<ServerFiles>) -> Vec<ServerStatus> {
    let servers = start(files);
    say_that_it_takes_time(servers.list().len());
    tried_within(&servers, FOR_A_PERSON).await
}

/// On a screen only, where somebody waits.
fn say_that_it_takes_time(count: usize) {
    if count > 0 && std::io::stderr().is_terminal() {
        out::note(&format!("Checking {count} server{} …", if count == 1 { "" } else { "s" }));
    }
}

/// The servers after each of them started or failed to. They are ended then.
async fn tried(servers: &Servers) -> Vec<ServerStatus> {
    tried_within(servers, PATIENCE).await
}

async fn tried_within(servers: &Servers, limit: Duration) -> Vec<ServerStatus> {
    tokio::time::timeout(limit, begin_all(&servers.mcp)).await.ok();
    let list = servers.list();
    servers.mcp.shutdown().await;
    list
}

/// Ends when each has started or failed to.
async fn begin_all(mcp: &Mcp) {
    // One whose offer is known from last time waits for its first use. That is found out only after the start:
    // until all have looked, "ready" can also mean that a server hasn't, unless it offers something.
    let offers = |server: &ServerStatus| server.tools.len() + server.resources + server.prompts > 0;
    let mut starts = JoinSet::new();
    let mut begun: Vec<String> = Vec::new();
    let mut begin = |starts: &mut JoinSet<Option<()>>, all_looked: bool| {
        let waits =
            |server: &ServerStatus| server.state == ServerState::Ready && (all_looked || offers(server));
        for server in mcp.servers().into_iter().filter(waits) {
            if !begun.contains(&server.name) {
                begun.push(server.name.clone());
                let mcp = mcp.clone();
                // Why it failed is in its state.
                starts.spawn(async move { mcp.restart(&server.name).await.ok() });
            }
        }
    };
    let mut changes = mcp.changes();
    let settled = mcp.settled(PATIENCE);
    tokio::pin!(settled);
    loop {
        begin(&mut starts, false);
        tokio::select! {
            () = &mut settled => break,
            changed = changes.changed() => if changed.is_err() { break },
        }
    }
    begin(&mut starts, true);
    starts.join_all().await;
}

fn in_full(files: &ServerFiles, server: &ServerStatus) {
    out::advice(&format!("{}: {}", server.name, state(&server.state, server.tools.len())));
    if let ServerState::HeldBack { question } = &server.state {
        ask(question);
        return;
    }
    out::line(&format!("{}: {}", server.transport, target(server)));
    if let Some(folder) = files.starts_in(&server.name) {
        out::line(&format!("Starts in: {folder}"));
    }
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
    if !server.left_out.is_empty() {
        let names = server.left_out.join(", ");
        out::advice(&format!("Left out: {names}. It gets a key only when its own `env` names it"));
    }
    for file in unused(files, server) {
        out::line(&format!("Overridden server definition: {}", file.display()));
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
        out::advice(&format!("  Skipped {tool}: {reason}"));
    }
    if !server.last_output.is_empty() {
        out::line("Recent output:");
        server.last_output.iter().for_each(|line| out::line(&format!("  {}", hide_secrets(line))));
    }
}

const WAITS: &str = "off until you trust it. Open `blinkcode` here and run /trust.";

/// Everything a person needs for the yes.
fn ask(held: &HeldBack) {
    out::line(&format!("Command: {}", hide_secrets(&held.what)));
    out::line(&format!("From {} ({})", held.origin.file.display(), whose(scope(held.origin.level))));
    for file in &held.files {
        let how = if file.before.is_some() { "changed since you trusted it" } else { "new" };
        out::line(&format!("Runs {} ({how})", file.path.display()));
    }
    held.unclear.iter().for_each(|unclear| out::line(unclear));
}

fn state(state: &ServerState, tools: usize) -> String {
    match state {
        ServerState::Connected | ServerState::Ready => match tools {
            1 => "connected, 1 tool".into(),
            tools => format!("connected, {tools} tools"),
        },
        ServerState::Off => "disabled".into(),
        ServerState::Blocked { reason } => format!("can't run: {reason}"),
        ServerState::NeedsTrust | ServerState::NeedsApproval { .. } | ServerState::HeldBack { .. } => {
            WAITS.into()
        }
        ServerState::Connecting => "starting".into(),
        ServerState::NeedsSignIn => "sign-in required. Run `blinkcode mcp login <name>`.".into(),
        ServerState::Failed { reason } => format!("connection failed: {reason}"),
    }
}

/// A value that names a variable, or the news that somebody wrote it out.
fn by_name(value: &Value) -> String {
    let named = value.as_str().filter(|text| text.contains("${"));
    named.map_or_else(|| "[stored in plain text in the file]".into(), without_key_names)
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
        Scope::Plugin => "plugin",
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
    let held = match &server.state {
        ServerState::HeldBack { question } => Some(question.origin.file.clone()),
        _ => None,
    };
    all["file"] = json!(held.or_else(|| used(files, server).map(|place| place.origin.file)));
    all["not_used"] = json!(unused(files, server));
    all["last_output"] = server.last_output.iter().map(|line| hide_secrets(line)).collect();
    all
}
