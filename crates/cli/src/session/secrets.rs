//! Where the secrets of the person come from that single commands get.

use std::sync::Arc;

use blinkcode_engine::{GivenSecret, SecretOptions, StartAgain};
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
        start_again: start_again(ground.cli),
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

/// What the person types to come back into this session with one more secret, without the value on the line: a shell
/// keeps its lines. `None` when they aren't at a terminal, and for a script that leaves no session.
fn start_again(cli: &RunArgs) -> Option<StartAgain> {
    let is_saved = !cli.no_session_persistence;
    let how = match cli.secret_field {
        SecretField::None if cli.print && is_saved => "-p 'go on'",
        SecretField::None => return None,
        SecretField::Shown => "--plain",
        SecretField::Hidden => "",
    };
    let how = [how, if is_saved { "--continue" } else { "" }].join(" ");
    let given: Vec<String> = cli.secrets.iter().map(|(name, _)| name.clone()).collect();
    Some(Arc::new(move |name| {
        let mut names: Vec<&str> = given.iter().map(String::as_str).filter(|given| *given != name).collect();
        names.push(name);
        line(&names, how.trim(), cfg!(windows))
    }))
}

fn line(names: &[&str], how: &str, in_powershell: bool) -> String {
    let asked: Vec<String> = names
        .iter()
        .map(|name| match (in_powershell, names.len()) {
            (true, _) => format!(
                "$env:{name} = [Net.NetworkCredential]::new('', (Read-Host {name} -AsSecureString)).Password; "
            ),
            (false, 1) => format!("read -rs {name}; "),
            // Who types two has to know which one is wanted.
            (false, _) => format!("printf '{name}: '; read -rs {name}; echo; "),
        })
        .collect();
    let exported = if in_powershell { String::new() } else { format!("export {}; ", names.join(" ")) };
    let options: Vec<String> = names.iter().map(|name| format!("--secret-env {name}")).collect();
    let call: Vec<&str> = ["blinkcode", how].into_iter().filter(|part| !part.is_empty()).collect();
    format!("{}{exported}{} {}", asked.concat(), call.join(" "), options.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_has_no_value_and_leads_back_into_the_session() {
        assert_eq!(
            line(&["KEY"], "--plain --continue", false),
            "read -rs KEY; export KEY; blinkcode --plain --continue --secret-env KEY"
        );
        assert_eq!(
            line(&["ONE", "TWO"], "-p 'go on' --continue", false),
            "printf 'ONE: '; read -rs ONE; echo; printf 'TWO: '; read -rs TWO; echo; export ONE TWO; \
             blinkcode -p 'go on' --continue --secret-env ONE --secret-env TWO"
        );
        assert_eq!(
            line(&["KEY"], "--plain", true),
            "$env:KEY = [Net.NetworkCredential]::new('', (Read-Host KEY -AsSecureString)).Password; \
             blinkcode --plain --secret-env KEY"
        );
        let with = |more: RunArgs| start_again(&more).map(|start_again| start_again("KEY"));
        assert_eq!(with(RunArgs::default()), None, "an editor");
        let script = RunArgs { print: true, ..RunArgs::default() };
        assert!(with(script.clone()).unwrap().contains("blinkcode -p 'go on' --continue --secret-env KEY"));
        assert_eq!(with(RunArgs { no_session_persistence: true, ..script }), None);
    }

    /// PowerShell itself has to understand its line. It is read and not run, because it would wait for a person.
    #[cfg(windows)]
    #[test]
    fn powershell_understands_its_line() {
        let is_read = |line: &str| {
            let script =
                "$ErrorActionPreference = 'Stop'; $null = [scriptblock]::Create($env:LINE); 'understood'";
            let output = std::process::Command::new("powershell")
                .args(["-NoProfile", "-NonInteractive", "-Command", script])
                .env("LINE", line)
                .output()
                .unwrap();
            String::from_utf8_lossy(&output.stdout).contains("understood")
        };
        for names in [&["KEY"][..], &["ONE", "TWO"]] {
            for how in ["--plain --continue", "-p 'go on' --continue"] {
                let line = line(names, how, true);
                assert!(is_read(&line), "{line}");
            }
        }
        assert!(!is_read("$env:KEY = (Read-Host KEY"), "a broken one is noticed");
    }

    /// An editor's agent gets the tool only with a secret from the start. Only the full screen has a card.
    #[test]
    fn who_has_no_hidden_field_is_not_asked() {
        let given = vec![("KEY".to_owned(), Secret::new("a-secret-value"))];
        let none = RunArgs::default();
        let some = RunArgs { secrets: given, ..RunArgs::default() };
        assert!(!may_ask(&none, true) && may_ask(&some, true) && may_ask(&none, false));
        assert!(!can_ask(&none, true) && !can_ask(&some, true));
        let at = |secret_field| RunArgs { secret_field, ..RunArgs::default() };
        for (field, has_card) in [(SecretField::Shown, false), (SecretField::Hidden, SCREEN_ASKS)] {
            assert_eq!(may_ask(&at(field), true), SCREEN_ASKS, "{field:?}");
            assert_eq!(can_ask(&at(field), true), has_card, "{field:?}");
        }
    }
}
