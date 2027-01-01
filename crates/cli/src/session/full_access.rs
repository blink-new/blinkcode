//! What full access says once in a session, and the one switch that takes its last question of ours away.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use blinkcode_config::{Behavior, Config, Extensions, Level};
use blinkcode_permissions::RuleSet;

use super::Live;

/// The switch of Claude Code, under its name and by its rules: it counts only from where the program was started, never
/// from the `env` of a settings file, and not beside something else that protects the person. See
/// <https://code.claude.com/docs/en/permission-modes#turn-off-the-critical-path-removal-prompt-in-bypasspermissions-mode>.
const SWITCH: &str = "CLAUDE_CODE_EVEN_MORE_DANGEROUSLY_SKIP_PERMISSIONS";

pub(super) struct FullAccess {
    /// The switch.
    is_set: bool,
    told_about_switch: AtomicBool,
    told_about_rules: AtomicBool,
    told_about_places: AtomicBool,
}

impl FullAccess {
    pub fn new() -> Self {
        Self {
            is_set: std::env::var_os(SWITCH).is_some_and(|value| value == "1"),
            told_about_switch: AtomicBool::default(),
            told_about_rules: AtomicBool::default(),
            told_about_places: AtomicBool::default(),
        }
    }

    /// Whether a critical path goes without a question.
    pub fn skips_critical_paths(&self, config: &Config, found: &Arc<Extensions>) -> bool {
        self.is_set && protects(config, found).is_none()
    }

    /// Full access begins, at the start or later. The switch is told, because it takes a protection away.
    pub fn begins(&self, config: &Config, found: &Arc<Extensions>, live: &Live) {
        if self.is_set && !self.told_about_switch.swap(true, Ordering::Relaxed) {
            live.tell(match protects(config, found) {
                None => format!("{SWITCH} is set, so full access can delete this project or your home folder without asking."),
                Some(why) => format!("{SWITCH} has no effect in this session, because {why}."),
            });
        }
    }

    /// Somebody switches to it in a session. Whoever has it as their mode knows their rules, and reads nothing at the
    /// start.
    pub fn is_switched_to(&self, config: &Config, found: &Arc<Extensions>, live: &Live) {
        if !self.told_about_rules.swap(true, Ordering::Relaxed) {
            let own =
                config.permission_rules().into_iter().filter(|rule| rule.origin.level != Level::Company);
            let (asks, others): (Vec<_>, Vec<_>) = own
                .filter(|rule| rule.behavior != Behavior::Allow)
                .partition(|rule| rule.behavior == Behavior::Ask);
            if !asks.is_empty() {
                let deny = if others.is_empty() { "" } else { " Your deny rules hold." };
                let count = asks.len();
                live.tell(format!(
                    "Full access asks nothing but what your own rules ask for ({count}).{deny}"
                ));
            }
        }
        self.begins(config, found, live);
    }

    /// A command ran outside the sandbox, and nobody was asked about that.
    pub fn ran_outside(&self, live: &Live) {
        if !self.told_about_places.swap(true, Ordering::Relaxed) {
            live.tell(
                "With full access a command outside the sandbox can reach the places that `sandbox.readOnly` and \
                 `sandbox.unreadable` close."
                    .into(),
            );
        }
    }
}

/// What keeps the question about critical paths, whatever the switch says.
fn protects(config: &Config, found: &Arc<Extensions>) -> Option<&'static str> {
    let rules = RuleSet::from_config(config);
    if config.cautious() || rules.careful() {
        return Some("a setting or a rule that protects you can't be read");
    }
    if rules.rules().iter().any(|rule| rule.behavior != Behavior::Allow && rule.is_about_files_or_commands())
    {
        return Some("a deny or ask rule is about Bash, Read or Edit");
    }
    let answers = |hook: &blinkcode_config::Hook| hook.event == "PermissionRequest";
    config.hooks(found).iter().any(answers).then_some("a PermissionRequest hook answers questions")
}
