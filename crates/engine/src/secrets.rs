//! Keys and passwords the person gives to single commands. No model and no file sees them.

use blinkcode_protocol::{Keep, Secret};

/// The longest value anybody has a reason to paste, such as the key file of a service account.
const LONGEST: usize = 64 * 1024;

/// What the person typed into the hidden field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GivenSecret {
    value: Secret,
    keep: Keep,
}

impl GivenSecret {
    /// The error is a sentence for the person, and the field stays open.
    pub fn new(value: Secret, keep: Keep) -> Result<Self, &'static str> {
        let text = value.expose();
        let value = Secret::new(text.trim_end_matches(['\r', '\n']));
        if value.expose().trim().is_empty() {
            return Err("There is nothing in the field yet.");
        }
        if value.expose().contains('\0') {
            return Err("This has a character in it that no variable can hold.");
        }
        if value.expose().len() > LONGEST {
            return Err("This is longer than a variable can be.");
        }
        Ok(Self { value, keep })
    }

    /// The agent could see one of so few characters later, if something else prints it. Outside of
    /// its own command only longer ones are hidden.
    pub fn is_short(value: &str) -> bool {
        value.trim().len() < Secret::SHORTEST_HIDDEN
    }
}
