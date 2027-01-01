//! Settings that are known and do nothing in this version. Whoever sets one has to hear that.

use serde_json::Value;

use crate::{Config, Settings};

/// A setting without effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Idle {
    /// Such as `screen.editorMode`. A group stands for all in it.
    pub path: &'static str,
    /// The value that says what happens anyway, so there is nothing to tell about it.
    usual: Option<&'static str>,
    /// Better words than the usual ones.
    says: Option<&'static str>,
    /// Somebody relies on it for their protection, so it is said by itself.
    pub is_relied_on: bool,
}

const fn idle(path: &'static str) -> Idle {
    Idle { path, usual: None, says: None, is_relied_on: false }
}

/// Take one out of here with the change that makes it count. A test compares the list with the code.
pub const IDLE: &[Idle] = &[
    idle("smallModel"),
    idle("pluginOptions"),
    idle("announcements"),
    idle("language"),
    idle("outputStyle"),
    Idle {
        says: Some("Blink Code sends no records to anybody, so `telemetry` has no effect."),
        ..idle("telemetry")
    },
    Idle {
        is_relied_on: true,
        says: Some(
            "`sessions.keepDays` has no effect in this version. Old sessions stay until you delete them.",
        ),
        ..idle("sessions.keepDays")
    },
    idle("commands.maxOutput"),
    Idle { usual: Some("normal"), ..idle("screen.editorMode") },
];

/// Settings that an earlier version knew and that never had an effect. They aren't in the schema any more, and a
/// file that still has one is no mistake: a company's file would stop everybody after an update.
const RETIRED: &[Idle] = &[
    idle("plansDirectory"),
    idle("screen.syntaxColors"),
    idle("screen.autoScroll"),
    idle("screen.tips"),
    idle("screen.workingWords"),
    idle("screen.turnTime"),
    idle("screen.suggestions"),
    idle("screen.timeFormat"),
    idle("screen.reasoning"),
];

pub(crate) fn is_retired(path: &str) -> bool {
    RETIRED.iter().any(|idle| idle.path == path)
}

/// Why this value of a setting would do nothing.
pub(crate) fn why_idle(key: &str, value: &Value) -> Option<String> {
    let is_in = |idle: &&Idle| {
        key.strip_prefix(idle.path).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    };
    let idle = IDLE.iter().find(is_in)?;
    (idle.usual.is_none() || value.as_str() != idle.usual).then(|| idle.says())
}

impl Idle {
    fn is_set(&self, settings: &Value) -> bool {
        let value = settings.pointer(&format!("/{}", self.path.replace('.', "/")));
        // What says nothing isn't written at all.
        value.is_some_and(|value| self.usual.is_none_or(|usual| value != usual))
    }

    pub fn says(&self) -> String {
        self.says.map_or_else(|| format!("`{}` has no effect in this version.", self.path), str::to_owned)
    }
}

impl Config {
    /// What somebody set although it does nothing.
    pub fn idle_settings(&self) -> Vec<&'static Idle> {
        let ours = self.set_for_us();
        let is_ours = |idle: &&Idle| ours.iter().any(|settings| idle.is_set(settings));
        idle_in(self.settings()).into_iter().chain(RETIRED).filter(is_ours).collect()
    }
}

fn idle_in(settings: &Settings) -> Vec<&'static Idle> {
    let settings = serde_json::to_value(settings).unwrap_or_default();
    IDLE.iter().filter(|idle| idle.is_set(&settings)).collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "only tests use this")]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_what_is_set_and_would_change_something_is_named() {
        let named = |text: Value| -> Vec<String> {
            idle_in(&serde_json::from_value(text).unwrap()).iter().map(|idle| idle.says()).collect()
        };
        assert!(
            named(json!({"model": "a/b", "screen": {"editorMode": "normal", "theme": "dark"}})).is_empty()
        );
        assert_eq!(
            named(json!({"screen": {"editorMode": "vim"}, "telemetry": {"endpoint": "https://a.example"}})),
            [
                "Blink Code sends no records to anybody, so `telemetry` has no effect.",
                "`screen.editorMode` has no effect in this version."
            ]
        );
    }
}
