//! The settings as they are now. A file that is saved in an editor counts at the next call.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use blinkcode_config::{Behavior, Config, Origin, Severity};
use blinkcode_engine::{PermissionCheck, Permissions, Verdict};
use blinkcode_protocol::{PermissionMode, RuleScope};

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

    /// Mistakes that came in since the last time. Each is told once.
    pub fn news(&self) -> Vec<String> {
        std::mem::take(&mut self.state().news)
    }
}

/// The problems a person should know, one line each.
pub fn said(config: &Config) -> impl Iterator<Item = String> + '_ {
    let problems = config.problems().iter().filter(|problem| problem.severity != Severity::Hint);
    problems.map(|problem| format!("{}: {}", problem.origin, problem.message))
}

/// Rules of the settings that name a whole tool are asked before everything else.
pub struct LivePermissions {
    pub live: Arc<Live>,
    pub usual: Arc<dyn Permissions>,
    /// For the time in which something that protects the person can't be honoured.
    pub careful: Arc<dyn Permissions>,
}

impl LivePermissions {
    fn that_count(&self) -> &dyn Permissions {
        if self.live.is_careful() { &*self.careful } else { &*self.usual }
    }
}

impl Permissions for LivePermissions {
    fn check(&self, request: &PermissionCheck<'_>) -> Verdict {
        let config = self.live.now();
        match refusal(&config, request.tool) {
            Some(origin) => Verdict::Deny { reason: format!("{} is refused by {origin}.", request.tool) },
            None => self.that_count().check(request),
        }
    }

    fn rule_fits(&self, rule: &str, request: &PermissionCheck<'_>) -> bool {
        self.that_count().rule_fits(rule, request)
    }

    fn may_use(&self, mode: PermissionMode) -> Result<(), String> {
        self.usual.may_use(mode)
    }

    fn remember(&self, rule: &str, scope: RuleScope) -> Result<(), String> {
        self.usual.remember(rule, scope)
    }
}

/// The rule that takes a whole tool away.
fn refusal(config: &Config, tool: &str) -> Option<Origin> {
    let rules = config.permission_rules().into_iter();
    rules.filter(|rule| rule.behavior == Behavior::Deny && rule.rule == tool).map(|rule| rule.origin).next()
}

/// Rules that need the permission engine, which is not part of this version yet. Until it is, one
/// such rule makes every call a question, and none is passed over in silence.
pub fn not_applied(config: &Config) -> Vec<String> {
    let is_for_a_part = |rule: &str| rule.contains('(');
    let rules = config.permission_rules().into_iter().filter(|rule| match rule.behavior {
        Behavior::Allow => false,
        Behavior::Deny => is_for_a_part(&rule.rule),
        Behavior::Ask => true,
    });
    let read_only = config.settings().sandbox.read_only.iter();
    rules.map(|rule| rule.rule).chain(read_only.map(|place| format!("sandbox.readOnly {place}"))).collect()
}
