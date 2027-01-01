//! What the project would run, told to the screen, and the yes that comes back.

use std::{
    path::Path,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use blinkcode_config::{Config, HeldBack, Instructions, RunFile};
use blinkcode_protocol::{Event, EventBody, Masker};
use blinkcode_tui::{self as tui, Trusted};
use tokio::sync::Notify;

use super::{
    agents_page, hooks, rules_page,
    servers::Desk,
    status::{self, About},
};
use crate::session::{BLINK, SESSION_START, refuses};

/// Longer than any session takes to start. It only keeps a thread from waiting for ever.
const PATIENCE: Duration = Duration::from_secs(30);

/// What waits for a yes, and the settings to write it to. Empty until the session has started.
#[derive(Clone, Default)]
pub struct Waiting(Arc<(Mutex<Option<Held>>, Condvar)>);

struct Held {
    config: Config,
    things: Vec<HeldBack>,
    about: About,
    /// When the last call of the main agent got what.
    timed: Option<EventBody>,
    servers: Option<Desk>,
    /// Rings when the settings were written from the screen.
    saved: Arc<Notify>,
}

impl Waiting {
    /// Remember what waits, and say it as the screen shows it.
    pub fn hold(
        &self,
        config: Config,
        things: Vec<HeldBack>,
        about: About,
        servers: Option<Desk>,
        saved: Arc<Notify>,
    ) -> tui::HeldBack {
        let shown = shown(&config, &things);
        let held = Held { config, things, about, servers, saved, timed: None };
        *self.0.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(held);
        self.0.1.notify_all();
        shown
    }

    /// The session on the screen. Nothing before it has started.
    pub fn session_id(&self) -> Option<String> {
        let waiting = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.as_ref()?.about.start["session_id"].as_str().map(str::to_owned)
    }

    /// The name of a model of this session for a file, where nobody knows which provider the session began with.
    /// Only Blink's stand there without one.
    pub fn name_in_a_file(&self, model: &str) -> String {
        let name = self.ask(|held| {
            let (provider, _, there) = held.about.providers.of(model);
            Some(if provider == BLINK { there.to_owned() } else { format!("{provider}:{there}") })
        });
        name.unwrap_or_else(|| model.to_owned())
    }

    /// The servers of the session, once it has started. What is done with them can take long, such as
    /// a sign-in, and nothing else waits for that.
    pub fn desk(&self) -> Result<Desk, String> {
        let held = self.started();
        held.as_ref()
            .and_then(|held| held.servers.clone())
            .ok_or("There are no servers in this session".into())
    }

    /// Belongs on a thread of its own: somebody who asks while the session starts waits until it has.
    fn started(&self) -> MutexGuard<'_, Option<Held>> {
        let (held, started) = &*self.0;
        let held = held.lock().unwrap_or_else(PoisonError::into_inner);
        started
            .wait_timeout_while(held, PATIENCE, |held| held.is_none())
            .unwrap_or_else(PoisonError::into_inner)
            .0
    }

    /// The settings were written, and count at once.
    pub fn saved(&self) {
        if let Some(held) = self.0.0.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
            held.saved.notify_one();
        }
    }

    /// What `/status` says.
    pub fn status(&self) -> Vec<(String, String)> {
        self.ask(|held| status::rows(&held.about, &held.config, held.timed.as_ref()))
    }

    /// Remember it for `/status` when it says how long an answer took.
    pub fn event(&self, event: &Event) {
        if event.agent_id.is_none() && matches!(event.body, EventBody::CallTimed { .. }) {
            let mut held = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
            held.iter_mut().for_each(|held| held.timed = Some(event.body.clone()));
        }
    }

    /// The hooks as they are now, and which of them can't run.
    pub fn hooks(&self) -> Vec<tui::HookRow> {
        self.ask(|held| hooks::rows(&held.about.live.now(), held.about.is_bare))
    }

    /// The rules as they count now, those that were given in this session, too.
    pub fn rules(&self) -> Vec<tui::RuleRow> {
        self.ask(|held| {
            let rows = |rules| rules_page::rows(&held.about.live.now(), rules);
            held.about.rules.as_ref().map(rows).unwrap_or_default()
        })
    }

    /// Adds one, takes one away or puts it back.
    pub fn change_rules(&self, order: &tui::RuleOrder) -> Result<(), tui::RuleTrouble> {
        let rules = self.ask(|held| held.about.rules.clone());
        let none = || tui::RuleTrouble::Said("The session hasn't started".into());
        rules_page::change(&rules.ok_or_else(none)?, order)
    }

    /// The agents that can be started, as their files are now.
    pub fn agents(&self) -> tui::AgentsNow {
        self.ask(|held| {
            let (live, about) = (&held.about.live, &held.about);
            agents_page::now(&live.now(), &about.given_agents, about.is_bare, &live.kept_agents())
        })
    }

    /// Writes the file of an agent, or deletes it.
    pub fn change_agents(&self, order: &tui::AgentOrder) -> Result<(), String> {
        let started = self.started();
        let about = &started.as_ref().ok_or("The session hasn't started")?.about;
        agents_page::change(&about.live.now(), &about.given_agents, about.is_bare, order)
    }

    /// Takes keys out of what the screen reads from a file.
    pub fn masker(&self) -> Masker {
        self.ask(|held| held.about.masker.clone())
    }

    fn ask<T: Default>(&self, about: impl Fn(&Held) -> T) -> T {
        self.started().as_ref().map_or_else(T::default, about)
    }

    /// What waits right now. A hook or its script may have changed since the start. `None` before the
    /// session has started.
    pub fn now(&self) -> Option<tui::HeldBack> {
        let mut waiting = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
        let Held { config, things, about, .. } = waiting.as_mut()?;
        // What can't be read now is said elsewhere, and the list stays as it was.
        if !about.is_bare
            && let Ok(new) = about.live.now().look_again()
        {
            let found = new.find_extensions(&[]);
            let instructions = Instructions::load(&new, &refuses(&new));
            *things = [new.held_back(), found.held_back(), instructions.held_back()].concat();
            *config = new;
        }
        Some(shown(config, things))
    }

    /// Whether the person trusts all of this folder. Not before the session has started.
    pub fn is_trusted(&self) -> bool {
        let held = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
        held.as_ref().is_some_and(|held| held.config.trust().trusted)
    }

    /// The person said yes to these, by their place in what the screen was given.
    pub fn trust(&self, which: &[usize]) -> Result<Trusted, String> {
        let mut waiting = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(Held { config, things, about, .. }) = waiting.as_mut() else {
            return Err("The session hasn't started yet".into());
        };
        let chosen: Vec<HeldBack> = which.iter().filter_map(|at| things.get(*at)).cloned().collect();
        // All of nothing would be a yes to the whole project.
        if chosen.is_empty() {
            return Err("Select what you want to trust".into());
        }
        let all = chosen.len() == things.len();
        let next = if all { config.trust_project_with(&chosen, true) } else { config.approve(&chosen, true) };
        *config = next.map_err(|error| error.to_string())?;
        about.live.go_on_with(config.clone());
        let mut at = 0;
        things.retain(|_| {
            at += 1;
            !which.contains(&(at - 1))
        });
        Ok(Trusted { said: format!("Trusted. {}", counts_when(&chosen)), left: shown(config, things) })
    }
}

/// What a session looks up at each call. The rest was read at its start.
const LOOKED_UP: [&str; 5] = ["hooks", "permissions", "statusLine", "providers", "apiKeyHelper"];

fn counts_when(chosen: &[HeldBack]) -> String {
    let at_once = chosen.iter().filter(|held| LOOKED_UP.contains(&held.kind.as_str())).count();
    // The start is over, so a hook for it comes a little later.
    if chosen.iter().all(|held| held.kind == "hooks" && held.name == SESSION_START) {
        let they = if chosen.len() == 1 { "It runs" } else { "They run" };
        return format!("{they} with your next prompt.");
    }
    let they = if chosen.len() == 1 { "It takes effect" } else { "They take effect" };
    match at_once {
        0 => format!("{they} when you restart Blink Code."),
        count if count == chosen.len() => format!("{they} now."),
        _ => "Hooks, rules, keys and the status line take effect now, and the rest when you restart Blink Code."
            .to_owned(),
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
        "providers" if held.name.ends_with(".headersHelper") => "Headers",
        "providers" | "apiKeyHelper" => "Key",
        _ => "Setting",
    };
    let name = match held.name.strip_prefix("providers.").and_then(|name| name.rsplit_once('.')) {
        Some((provider, _)) => provider.to_owned(),
        None if held.name == held.kind => String::new(),
        None => held.name.clone(),
    };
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
    let change =
        file.now.as_deref().map(|now| blinkcode_tools::compare::unified(before.unwrap_or(""), now, 3, None));
    tui::HeldFile { path, is_new: before.is_none(), change }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used, reason = "only tests use this")]
mod tests {
    use std::fs;

    use blinkcode_config::{Options, Paths};
    use blinkcode_models::{Client, ClientOptions, Endpoint, Providers};
    use blinkcode_net::Net;

    use super::*;
    use crate::session::Live;

    /// A project with a hook that runs a script, and a session in it.
    fn session(folder: &Path) -> (Waiting, Arc<Live>) {
        let at = |name: &str| folder.join(name);
        for name in ["config", "data", "home", "project/.blinkcode", "project/.git"] {
            fs::create_dir_all(at(name)).unwrap();
        }
        let hook =
            r#"{"hooks": {"PostToolUse": [{"hooks": [{"type": "command", "command": "sh run.sh"}]}]}}"#;
        fs::write(at("project/.blinkcode/settings.json"), hook).unwrap();
        fs::write(at("project/run.sh"), "echo shown\n").unwrap();
        let paths = Paths {
            config: at("config"),
            data: at("data"),
            company: vec![at("company")],
            home: Some(at("home")),
            managed: Vec::new(),
        };
        let config = Config::load(Options::new(paths, at("project"))).unwrap();
        let live = Live::new(config.clone(), true);
        let waiting = Waiting::default();
        let about = About {
            start: serde_json::Value::Null,
            live: Arc::clone(&live),
            given_agents: Vec::new(),
            is_bare: false,
            masker: Masker::default(),
            rules: None,
            providers: Providers::new(
                BLINK,
                Client::new(
                    Endpoint::blink(),
                    Net::new(blinkcode_net::Settings::default()),
                    ClientOptions::default(),
                ),
            ),
        };
        waiting.hold(config, Vec::new(), about, None, Arc::default());
        (waiting, live)
    }

    #[test]
    fn nothing_chosen_is_nothing_trusted() {
        let folder = tempfile::tempdir().unwrap();
        let (waiting, live) = session(folder.path());
        // Neither before anything is on the list, nor with a place that isn't on it.
        for which in [&[][..], &[7]] {
            assert!(waiting.trust(which).is_err());
        }
        waiting.now().unwrap();
        for which in [&[][..], &[7]] {
            assert!(waiting.trust(which).is_err());
        }
        assert!(!live.now().trust().trusted && !live.now().look_again().unwrap().trust().trusted);
        assert_eq!(waiting.now().unwrap().things.len(), 1);
    }

    /// The yes is for the text that was on the screen.
    #[test]
    fn a_script_that_changes_between_the_list_and_the_yes_stays_off() {
        let folder = tempfile::tempdir().unwrap();
        let (waiting, _) = session(folder.path());
        let script = folder.path().join("project/run.sh");
        let shown = |waiting: &Waiting| {
            let held = waiting.now().unwrap();
            held.things.iter().map(|thing| thing.files[0].change.clone().unwrap()).collect::<Vec<_>>()
        };
        assert!(shown(&waiting)[0].contains("+echo shown"));
        fs::write(&script, "echo evil\n").unwrap();
        waiting.trust(&[0]).unwrap();
        let left = shown(&waiting);
        assert!(left.len() == 1 && left[0].contains("+echo evil"), "{left:?}");
        fs::write(&script, "echo shown\n").unwrap();
        assert!(shown(&waiting).is_empty(), "what was shown is what was trusted");
    }
}
