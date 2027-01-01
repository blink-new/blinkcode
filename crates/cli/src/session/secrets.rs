//! Where the secrets of the person come from that single commands get.

use blinkcode_engine::{GivenSecret, SecretOptions};
use blinkcode_protocol::{Keep, Secret};
use blinkcode_tools::secret_name_problem;
#[cfg(unix)]
use zeroize::Zeroize;

use super::{Draft, Ground};
use crate::headless::args::{RunArgs, SecretField};

/// The agent of the full screen has the tool that asks for a secret, and a key in a prompt can go out as a name. With
/// `false` the screen does neither.
pub const SCREEN_ASKS: bool = true;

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
        unsafe {
            wipe(name);
            std::env::remove_var(name);
        }
        taken.push((name.clone(), value));
    }
    Ok(taken)
}

/// Writes zeros over the value where the program was started with it. The system shows that place to
/// other programs of the person, and removing a variable only makes us forget where it is.
///
/// # Safety
///
/// No other thread may run yet, and nothing may still read this variable.
#[cfg(unix)]
unsafe fn wipe(name: &str) {
    // SAFETY: the list ends with a null, and each entry is a text that ends with a zero. All of it is
    // memory of ours that may be written to.
    unsafe {
        let mut entry = environment();
        while !entry.is_null() && !(*entry).is_null() {
            let text = std::ffi::CStr::from_ptr(*entry).to_bytes();
            let value = text.strip_prefix(name.as_bytes()).and_then(|rest| rest.strip_prefix(b"="));
            if let Some(length) = value.map(<[u8]>::len) {
                let start = (*entry).add(text.len() - length);
                std::slice::from_raw_parts_mut(start.cast::<u8>(), length).zeroize();
            }
            entry = entry.add(1);
        }
    }
}

#[cfg(not(unix))]
unsafe fn wipe(_: &str) {}

#[cfg(target_vendor = "apple")]
unsafe fn environment() -> *const *mut libc::c_char {
    // SAFETY: it gives the place of the list, which is there as long as the program.
    unsafe { *libc::_NSGetEnviron() }
}

#[cfg(all(unix, not(target_vendor = "apple")))]
unsafe fn environment() -> *const *mut libc::c_char {
    unsafe extern "C" {
        static environ: *const *mut libc::c_char;
    }
    // SAFETY: nobody changes it meanwhile.
    unsafe { environ }
}

pub fn add(ground: &Ground<'_>, draft: &mut Draft) {
    leave_no_memory_behind();
    draft.options.secrets = SecretOptions {
        can_ask: can_ask(ground.cli, ground.attended),
        given: ground.cli.secrets.clone(),
        safe: None,
        own_folder: Some(ground.outputs.clone()),
    };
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

/// Whether the person has a field to type one in.
fn can_ask(cli: &RunArgs, attended: bool) -> bool {
    attended && cli.secret_field == SecretField::Hidden && SCREEN_ASKS
}

/// Whether the agent gets the tool that asks for one. In a script it ends the run with the name, and in plain lines
/// it says how to start with one. An editor could do neither.
pub fn may_ask(cli: &RunArgs, attended: bool) -> bool {
    let is_our_terminal = cli.secret_field != SecretField::None;
    !attended || is_our_terminal && SCREEN_ASKS || !cli.secrets.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An editor's agent gets the tool only with a secret from the start. Only the full screen has a card.
    #[test]
    fn who_has_no_hidden_field_is_not_asked() {
        let given = vec![("KEY".to_owned(), Secret::new("a-secret-value"))];
        let none = RunArgs::default();
        let some = RunArgs { secrets: given, ..RunArgs::default() };
        assert!(!may_ask(&none, true) && may_ask(&some, true) && may_ask(&none, false));
        assert!(!can_ask(&none, true) && !can_ask(&some, true));
        let at = |secret_field| RunArgs { secret_field, ..RunArgs::default() };
        assert!(may_ask(&at(SecretField::Shown), true) && !can_ask(&at(SecretField::Shown), true));
        assert!(may_ask(&at(SecretField::Hidden), true) && can_ask(&at(SecretField::Hidden), true));
    }
}
