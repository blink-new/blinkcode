//! Which changes a stranger must not make for a person: the same line that the settings of a project
//! have, asked before something of a project is written where the person's own settings are.

use blinkcode_protocol::PermissionMode;
use serde_json::Value;

use crate::{
    check::fields_of,
    config::Config,
    jsonc::Edit,
    settings::Settings,
    shape::{Shape, Shaped, Who},
};

impl Config {
    /// Whether a project could make this change only after the person trusted it: it allows, opens,
    /// runs or pays for something. A value that only tightens doesn't, and what isn't known does.
    pub fn needs_trust(&self, edit: &Edit) -> bool {
        let (Edit::Set(path, value) | Edit::Add(path, value)) = edit else { return true };
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        match (&path[..], value) {
            (["sandbox", "autoAllow" | "allowUnconfined"], Value::Bool(false)) => false,
            (["permissions", "defaultMode"], Value::String(mode)) => {
                let now = self.settings().permissions.default_mode;
                openness(mode) > now.map_or(ASKS, openness_of)
            }
            _ => !anyone_may_set(&path),
        }
    }
}

/// How much goes through without the person. A session without a mode in its settings starts with
/// questions, or with more than that.
const ASKS: u8 = 2;

fn openness_of(mode: PermissionMode) -> u8 {
    match mode {
        PermissionMode::Plan => 0,
        PermissionMode::DontAsk => 1,
        PermissionMode::Default => ASKS,
        _ => 3,
    }
}

fn openness(mode: &str) -> u8 {
    match mode {
        "plan" => 0,
        "dont-ask" => 1,
        "default" => ASKS,
        _ => 3,
    }
}

fn anyone_may_set(path: &[&str]) -> bool {
    let mut fields = fields_of(&Settings::SHAPE);
    let mut parts = path.iter();
    while let Some(part) = parts.next() {
        let Some(field) = fields.iter().find(|field| field.key == *part) else { return false };
        if field.who != Who::Anyone {
            return false;
        }
        match field.shape {
            Shape::Object(inner) => fields = inner,
            // A name of the person's choice has nothing to say here.
            Shape::Map(_) | Shape::Names(_) => return parts.next().is_some() && parts.next().is_none(),
            _ => return parts.next().is_none(),
        }
    }
    // A whole group at once can have anything in it.
    false
}
