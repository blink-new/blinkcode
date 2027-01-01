//! Where a key stands that the service refuses, and the one command that helps.

use blinkcode_account::{KeySource, Profiles};

/// In the middle of a sentence.
pub fn place(source: &KeySource) -> String {
    match source {
        KeySource::CommandLine => "the key given with --api-key".into(),
        KeySource::Variable => "the key in the variable BLINK_API_KEY".into(),
        KeySource::Helper => "the key that `apiKeyHelper` in the settings prints".into(),
        KeySource::Profile(name) if name == Profiles::DEFAULT => "the sign-in saved on this computer".into(),
        KeySource::Profile(name) => format!("the saved sign-in \"{name}\""),
    }
}

/// Who else has it, as a sentence.
pub fn sharing(source: &KeySource) -> &'static str {
    match source {
        KeySource::Profile(name) if name == Profiles::DEFAULT => " The `blink` command uses it too.",
        _ => "",
    }
}

/// The one thing to do now.
pub fn help(source: &KeySource) -> String {
    match source {
        KeySource::CommandLine => "Sign in: blinkcode login".into(),
        KeySource::Variable => {
            "Unset it (unset BLINK_API_KEY) and sign in (blinkcode login), or set another key.".into()
        }
        KeySource::Helper => "Run that command yourself to see what is wrong with its key.".into(),
        KeySource::Profile(name) if name == Profiles::DEFAULT => "Sign in again: blinkcode login".into(),
        KeySource::Profile(name) => format!("Sign in again: blinkcode login --profile {name}"),
    }
}
