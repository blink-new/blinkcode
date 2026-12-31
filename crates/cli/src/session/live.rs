//! The settings as they are now. A file that is saved in an editor counts at the next call.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use blinkcode_config::{Config, Severity};
use blinkcode_permissions::RuleSet;
use blinkcode_protocol::PermissionMode;

/// Shared by all that ask what holds in a session.
pub struct Live(Mutex<State>);

struct State {
    config: Arc<Config>,
    /// What the person should hear about, and has not yet.
    news: Vec<String>,
    /// The company's rules can't be read any more. Nothing goes through unasked until they can.
    broken: Option<String>,
}

impl Live {
    pub fn new(config: Config) -> Arc<Self> {
        Arc::new(Self(Mutex::new(State { config: Arc::new(config), news: Vec::new(), broken: None })))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Looks at the dates of the files, and reads them only when one is new.
    pub fn now(&self) -> Arc<Config> {
        let mut state = self.state();
        match state.config.reload() {
            Ok(None) => state.broken = None,
            Ok(Some(new)) => {
                state.broken = None;
                let old = std::mem::replace(&mut state.config, Arc::new(new));
                if old.settings().sandbox != state.config.settings().sandbox {
                    state.news.push("The new settings of `sandbox` count from the next session.".into());
                }
                let known = |text: &String| said(&old).any(|old| old == *text);
                let new: Vec<String> = said(&state.config).filter(|text| !known(text)).collect();
                state.news.extend(new);
            }
            Err(error) => {
                let text = error.to_string();
                if state.broken.as_ref() != Some(&text) {
                    state.news.push(format!("{text}. Until that is mended, every call is asked about."));
                    state.broken = Some(text);
                }
            }
        }
        Arc::clone(&state.config)
    }

    /// Whether the company lets a session change to this mode now. While its rules can't be read, only
    /// to one that asks.
    pub fn may_use_mode(&self, mode: PermissionMode) -> Result<(), String> {
        let config = self.now();
        if self.is_broken() && !matches!(mode, PermissionMode::Default | PermissionMode::Plan) {
            return Err("The rules of your company can't be read right now.".into());
        }
        config.may_use_mode(mode).map_err(|refused| format!("{refused}."))
    }

    /// The company's file can't be read right now.
    pub fn is_broken(&self) -> bool {
        self.state().broken.is_some()
    }

    /// Something that protects the person can't be honoured right now, so every call is asked about.
    pub fn is_careful(&self) -> bool {
        let config = self.now();
        self.is_broken() || config.cautious() || !not_applied(&config).is_empty()
    }

    /// Something the person should hear, as soon as there is something else to show.
    pub fn tell(&self, text: String) {
        self.state().news.push(text);
    }

    /// Mistakes that came in since the last time. Each is told once.
    pub fn news(&self) -> Vec<String> {
        std::mem::take(&mut self.state().news)
    }
}

/// The problems a person should know, one line each.
pub fn said(config: &Config) -> impl Iterator<Item = String> + '_ {
    let problems = config.problems().iter().filter(|problem| problem.severity != Severity::Hint);
    let rules = RuleSet::from_config(config);
    let of_rules = rules.problems().iter().filter(|problem| problem.severity != Severity::Hint);
    let of_rules: Vec<String> =
        of_rules.map(|problem| format!("{}: {}", problem.origin, problem.message)).collect();
    problems.map(|problem| format!("{}: {}", problem.origin, problem.message)).chain(of_rules)
}

/// Settings that protect something and can't be honoured yet. Until they can, every call is a
/// question, and none is passed over in silence.
pub fn not_applied(config: &Config) -> Vec<String> {
    config.settings().sandbox.read_only.iter().map(|place| format!("sandbox.readOnly {place}")).collect()
}
