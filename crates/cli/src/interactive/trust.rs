//! What the project would run, told to the screen, and the yes that comes back.

use std::{
    path::Path,
    sync::{Arc, Mutex, PoisonError},
};

use blinkcode_config::{Config, HeldBack, RunFile};
use blinkcode_engine::{GivenSecret, Session};
use blinkcode_protocol::{Keep, Secret};
use blinkcode_tui::{self as tui, ServerOrder, Trusted};
use serde_json::Value;
use similar::TextDiff;
use tokio::sync::Notify;

use super::{servers::Desk, status};

/// What waits for a yes, and the settings to write it to. Empty until the session has started.
#[derive(Clone, Default)]
pub struct Waiting(Arc<Mutex<Option<Held>>>);

struct Held {
    config: Config,
    things: Vec<HeldBack>,
    /// The first line of the session.
    start: Value,
    servers: Option<Desk>,
    /// Rings when the settings were written from the screen.
    saved: Arc<Notify>,
    session: Arc<Session>,
}

impl Waiting {
    /// Remember what waits, and say it as the screen shows it.
    pub fn hold(
        &self,
        config: Config,
        things: Vec<HeldBack>,
        start: Value,
        servers: Option<Desk>,
        saved: Arc<Notify>,
        session: Arc<Session>,
    ) -> tui::HeldBack {
        let shown = shown(&config, &things);
        let held = Held { config, things, start, servers, saved, session };
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(held);
        shown
    }

    /// The session on the screen. Nothing before it has started.
    pub fn session_id(&self) -> Option<String> {
        let waiting = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.as_ref()?.start["session_id"].as_str().map(str::to_owned)
    }

    /// What the person wants with a server. A sign-in takes as long as it takes, and nothing else
    /// waits for it.
    pub fn server(&self, name: &str, order: ServerOrder) -> Result<String, String> {
        let waiting = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let desk = waiting.as_ref().and_then(|held| held.servers.clone());
        drop(waiting);
        desk.ok_or("There are no servers in this session")?.do_this(name, order)
    }

    /// Hands it to the session, which is the only one that ever has it.
    pub fn give_secret(&self, request_id: &str, given: Option<(Secret, Keep)>) -> Result<(), String> {
        let waiting = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let session = &waiting.as_ref().ok_or("The session hasn't started yet")?.session;
        let (given, wrong) = match given.map(|(value, keep)| GivenSecret::new(value, keep)) {
            Some(Err(why)) => (None, Some(why)),
            Some(Ok(given)) => (Some(given), None),
            None => (None, None),
        };
        session.give_secret(request_id, given);
        wrong.map_or(Ok(()), |why| Err(why.to_owned()))
    }

    /// The settings were written, and count at once.
    pub fn saved(&self) {
        if let Some(held) = self.0.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
            held.saved.notify_one();
        }
    }

    /// What `/status` says. Nothing before the session has started.
    pub fn status(&self) -> Vec<(String, String)> {
        let waiting = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.as_ref().map_or_else(Vec::new, |held| status::rows(&held.start, &held.config))
    }

    /// The person said yes to these, by their place in what the screen was given.
    pub fn trust(&self, which: &[usize]) -> Result<Trusted, String> {
        let mut waiting = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(Held { config, things, .. }) = waiting.as_mut() else {
            return Err("the session hasn't started yet".into());
        };
        let chosen: Vec<HeldBack> = which.iter().filter_map(|at| things.get(*at)).cloned().collect();
        let all = chosen.len() == things.len();
        let next = if all { config.trust_project_with(&chosen, true) } else { config.approve(&chosen, true) };
        *config = next.map_err(|error| error.to_string())?;
        let mut at = 0;
        things.retain(|_| {
            at += 1;
            !which.contains(&(at - 1))
        });
        let said = if chosen.len() == 1 { "It counts" } else { "They count" };
        Ok(Trusted {
            said: format!("Trusted. {said} from the next start of blinkcode"),
            left: shown(config, things),
        })
    }
}

fn shown(config: &Config, held: &[HeldBack]) -> tui::HeldBack {
    let root = &config.project().root;
    tui::HeldBack {
        things: held.iter().map(|held| thing(held, root)).collect(),
        only_now: !config.trust().can_be_kept,
    }
}

pub fn thing(held: &HeldBack, root: &Path) -> tui::Held {
    // A plugin's or an agent's own rights have the name of who asks for them.
    let kind = match held.kind.as_str() {
        "hooks" => "Hook",
        "mcpServers" => "Server",
        "statusLine" => "Status",
        "env" => "Variable",
        "permissions" => "Rule",
        "plugins" => "Plugin",
        "skills" => "Skill",
        "agents" => "Agent",
        "commands" => "Command",
        "imports" => "File",
        "rights" => "Rights",
        _ => "Setting",
    };
    let name = if held.name == held.kind { String::new() } else { held.name.clone() };
    tui::Held {
        kind: kind.into(),
        name,
        what: held.what.clone(),
        files: held.files.iter().map(|file| changed(file, root)).collect(),
        unclear: held.unclear.clone(),
    }
}

fn changed(file: &RunFile, root: &Path) -> tui::HeldFile {
    let path = file.path.strip_prefix(root).unwrap_or(&file.path).display().to_string();
    let before = file.before.as_deref();
    let change = file
        .now
        .as_deref()
        .map(|now| TextDiff::from_lines(before.unwrap_or(""), now).unified_diff().to_string());
    tui::HeldFile { path, is_new: before.is_none(), change }
}
