//! The settings as they are now. A file that is saved in an editor counts at the next call.

use std::sync::{
    Arc, Mutex, MutexGuard, PoisonError,
    atomic::{AtomicUsize, Ordering},
};

use blinkcode_config::{Config, Sandbox, Severity};
use blinkcode_permissions::RuleSet;
use blinkcode_protocol::PermissionMode;

/// Shared by all that ask what holds in a session.
pub struct Live(Mutex<State>, AtomicUsize);

struct State {
    config: Arc<Config>,
    /// What the person should hear about, and has not yet.
    news: Vec<String>,
    /// The company's rules can't be read any more. Nothing goes through unasked until they can.
    broken: Option<String>,
}

/// Something that runs in the sandbox.
pub struct Runs(Arc<Live>);

impl Drop for Runs {
    fn drop(&mut self) {
        self.0.1.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Live {
    pub fn new(config: Config) -> Arc<Self> {
        let state = State { config: Arc::new(config), news: Vec::new(), broken: None };
        Arc::new(Self(Mutex::new(state), AtomicUsize::new(0)))
    }

    /// Something begins to run in the sandbox. It counts until the answer is dropped.
    pub fn begins(self: &Arc<Self>) -> Runs {
        self.1.fetch_add(1, Ordering::SeqCst);
        Runs(Arc::clone(self))
    }

    /// Whether anything of this session runs in the sandbox.
    pub fn is_busy(&self) -> bool {
        self.1.load(Ordering::SeqCst) > 0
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
                if at_the_start(&old) != at_the_start(&state.config) {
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
        self.is_broken() || careful(&config)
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

/// What of the sandbox a session takes over when it begins. The hosts are looked at before each command.
fn at_the_start(config: &Config) -> Sandbox {
    let mut sandbox = config.settings().sandbox.clone();
    sandbox.network.allowed_domains.clear();
    sandbox.network.denied_domains.clear();
    sandbox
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

/// Whether one of the settings or rules that protect the person can't be read.
pub fn careful(config: &Config) -> bool {
    RuleSet::from_config(config).careful()
}
