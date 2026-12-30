//! Where the secrets of the person come from that single commands get.

use blinkcode_engine::{GivenSecret, SecretOptions};
use blinkcode_protocol::{Keep, Secret};
use blinkcode_tools::secret_name_problem;

use super::{Draft, Ground};

/// The screen has no hidden field yet. Until it does, the agent doesn't get the tool there, so
/// that nothing waits for a card that never comes.
const SCREEN_ASKS: bool = false;

/// Takes the variables that `--secret-env` names out of our own environment, so that no hook, server or
/// other command inherits them.
///
/// # Safety
///
/// No other thread may run yet.
pub unsafe fn take_from_environment(names: &[String]) -> Result<Vec<(String, Secret)>, String> {
    let mut taken: Vec<(String, Secret)> = Vec::new();
    for name in names {
        if taken.iter().any(|(known, _)| known == name) {
            continue;
        }
        if let Some(problem) = secret_name_problem(name) {
            return Err(format!("--secret-env {name}: {}.", problem.replace("`name`", "The name")));
        }
        let value = std::env::var(name).map_err(|_| {
            format!(
                "--secret-env {name}: there is no variable {name}, or it holds something that is no text."
            )
        })?;
        let value = Secret::new(value);
        GivenSecret::new(value.clone(), Keep::Session).map_err(|_| {
            format!("--secret-env {name}: the variable {name} is empty, or nothing a command could be given.")
        })?;
        // SAFETY: the caller promises that there is no other thread.
        unsafe { std::env::remove_var(name) };
        taken.push((name.clone(), value));
    }
    Ok(taken)
}

pub fn add(ground: &Ground<'_>, draft: &mut Draft) {
    leave_no_memory_behind();
    let can_ask = ground.attended && SCREEN_ASKS;
    draft.options.secrets = SecretOptions { can_ask, given: ground.cli.secrets.clone(), safe: None };
    crate::debug_log::hide_too(&draft.options.masker);
}

/// The system can write the memory of a program that crashes to the disk, with every key in it.
fn leave_no_memory_behind() {
    #[cfg(unix)]
    {
        use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
        let maximum = getrlimit(Resource::Core).maximum;
        // Lowering it is always allowed.
        setrlimit(Resource::Core, Rlimit { current: Some(0), maximum }).ok();
    }
}

/// Whether the agent gets the tool that asks for one. In a script it ends the run with the name.
pub fn may_ask(given: &[(String, Secret)], attended: bool) -> bool {
    !attended || SCREEN_ASKS || !given.is_empty()
}
