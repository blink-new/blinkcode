//! `blinkcode mcp list` and `get`: each server is started, so that the state is the real one.

use std::{io::IsTerminal, sync::Arc, time::Duration};

use blinkcode_config::{HeldBack, hide_secrets};
use blinkcode_mcp::{Error, Mcp, Scope, ServerState, ServerStatus, without_key_names};
use serde_json::{Value, json};
use tokio::task::JoinSet;

use super::{ServerFiles, Servers, scope, start};
use crate::{account::Failure, exit::Exit, out};

/// Longer than any server may take to start.
const PATIENCE: Duration = Duration::from_secs(60);
/// Somebody looks at the list meanwhile. The slower ones are said to be slow.
const FOR_A_PERSON: Duration = Duration::from_secs(10);

pub async fn list(files: &Arc<ServerFiles>, as_json: bool) -> Result<Exit, Failure> {
    let servers = start(files);
    let count = servers.list().len();
    if count > 0 && std::io::stderr().is_terminal() {
        out::note(&format!("Trying {count} server{} …", if count == 1 { "" } else { "s" }));
    }
    if as_json {
        let servers = tried(&servers).await;
        let all: Vec<Value> = servers.iter().map(|server| to_json(files, server)).collect();
        out::line(&Value::Array(all).to_string());
        return Ok(Exit::Done);
    }
    if count == 0 {
        out::line("There are no MCP servers. `blinkcode mcp add --help` shows how to add one.");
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
        ServerState::Connecting => format!("no answer after {} s", FOR_A_PERSON.as_secs()),
        _ => state(&server.state, server.tools.len()),
    };
    out::line(&format!("{}: {how}", server.name));
    out::line(&format!("  {}  ({})", target(server), whose(server.scope)));
    for file in unused(files, server) {
        out::line(&format!("  Not used, because this one is closer: {}", file.display()));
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

/// The servers after each of them started or failed to. They are ended then.
async fn tried(servers: &Servers) -> Vec<ServerStatus> {
    tokio::time::timeout(PATIENCE, begin_all(&servers.mcp)).await.ok();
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
    out::line(&format!("{}: {}", server.name, state(&server.state, server.tools.len())));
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

/// Everything a person needs for the yes.
fn ask(held: &HeldBack) {
    out::line(&format!("It would run: {}", hide_secrets(&held.what)));
    out::line(&format!("From {} ({})", held.origin.file.display(), whose(scope(held.origin.level))));
    for file in &held.files {
        let how = if file.before.is_some() { "changed since your last yes" } else { "new to you" };
        out::line(&format!("It runs {}, which is {how}.", file.path.display()));
    }
    held.unclear.iter().for_each(|unclear| out::line(unclear));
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
    let held = match &server.state {
        ServerState::HeldBack { question } => Some(question.origin.file.clone()),
        _ => None,
    };
    all["file"] = json!(held.or_else(|| used(files, server).map(|place| place.origin.file)));
    all["not_used"] = json!(unused(files, server));
    all["last_output"] = server.last_output.iter().map(|line| hide_secrets(line)).collect();
    all
}
