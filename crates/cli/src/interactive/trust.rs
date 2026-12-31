//! What the project would run, told to the screen, and the yes that comes back.

use std::{
    path::Path,
    sync::{Arc, Condvar, Mutex, PoisonError},
    time::Duration,
};

use blinkcode_config::{Config, HeldBack, RunFile};
use blinkcode_models::{Client, Prices};
use blinkcode_tui::{self as tui, ServerOrder, Trusted};
use serde_json::Value;
use similar::TextDiff;
use tokio::sync::Notify;

use super::{servers::Desk, status};

/// Longer than any session takes to start. It only keeps a thread from waiting for ever.
const PATIENCE: Duration = Duration::from_secs(30);

/// What waits for a yes, and the settings to write it to. Empty until the session has started.
#[derive(Clone, Default)]
pub struct Waiting(Arc<(Mutex<Option<Held>>, Condvar)>);

struct Held {
    config: Config,
    client: Client,
    things: Vec<HeldBack>,
    /// The first line of the session.
    start: Value,
    servers: Option<Desk>,
    /// Rings when the settings were written from the screen.
    saved: Arc<Notify>,
}

impl Waiting {
    /// Remember what waits, and say it as the screen shows it.
    pub fn hold(
        &self,
        config: Config,
        client: Client,
        things: Vec<HeldBack>,
        start: Value,
        servers: Option<Desk>,
        saved: Arc<Notify>,
    ) -> tui::HeldBack {
        let shown = shown(&config, &things);
        let held = Held { config, client, things, start, servers, saved };
        *self.0.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(held);
        self.0.1.notify_all();
        shown
    }

    /// What the person wants with a server. A sign-in takes as long as it takes, and nothing else
    /// waits for it.
    pub fn server(&self, name: &str, order: ServerOrder) -> Result<String, String> {
        let waiting = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
        let desk = waiting.as_ref().and_then(|held| held.servers.clone());
        drop(waiting);
        desk.ok_or("There are no servers in this session")?.do_this(name, order)
    }

    /// The settings were written, and count at once.
    pub fn saved(&self) {
        if let Some(held) = self.0.0.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
            held.saved.notify_one();
        }
    }

    /// What `/status` says. Somebody who asks while the session starts gets the answer once it has,
    /// so this belongs on a thread of its own.
    pub fn status(&self) -> Vec<(String, String)> {
        let (held, started) = &*self.0;
        let held = held.lock().unwrap_or_else(PoisonError::into_inner);
        let held = started.wait_timeout_while(held, PATIENCE, |held| held.is_none());
        let (held, _) = held.unwrap_or_else(PoisonError::into_inner);
        held.as_ref().map_or_else(Vec::new, |held| status::rows(&held.start, &held.config))
    }

    /// Whether the person trusts all of this folder. Not before the session has started.
    pub fn is_trusted(&self) -> bool {
        let held = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
        held.as_ref().is_some_and(|held| held.config.trust().trusted)
    }

    /// What the model costs that reviews when the session runs on this one.
    pub fn prices_of_reviewer(&self, model: &str) -> Option<Prices> {
        let held = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
        let Held { config, client, .. } = held.as_ref()?;
        let settings = config.settings();
        let own = settings.review.model.as_deref().or(settings.agents.model.as_deref());
        client.model(own.unwrap_or(model)).prices.clone()
    }

    /// The person said yes to these, by their place in what the screen was given.
    pub fn trust(&self, which: &[usize]) -> Result<Trusted, String> {
        let mut waiting = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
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
