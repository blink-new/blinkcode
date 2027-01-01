//! Where to work, when a session comes from another folder. Without a question its commands would
//! run in a place it knows nothing about.

use std::{
    io::{self, IsTerminal, Write},
    path::Path,
};

use blinkcode_config::Paths;
use blinkcode_store::Store;

use super::folder;
#[cfg(unix)]
use crate::background::runs as runs_in_background;
use crate::{headless::args::RunArgs, out, sessions};

/// Asks, and goes there. The session remembers where it went on, so this comes once. What can't be
/// found out here is told by the start of the session.
pub fn settle(args: &RunArgs) {
    let Some(text) = args.resume.as_ref().filter(|_| !args.no_session_persistence) else { return };
    let Ok(here) = std::env::current_dir() else { return };
    let Some((title, there, runs)) = Paths::from_env().ok().and_then(|paths| {
        let store = Store::open(&paths.data).ok()?;
        let id = sessions::find(&store, text, &here).ok()?;
        let folder = store.read(&id).ok()?.folder()?;
        let runs = runs_in_background(&store, &paths.data, &id);
        Some((store.summary(&id).map(|one| one.title).unwrap_or_default(), folder, runs))
    }) else {
        return;
    };
    if there == here || there.canonicalize().is_ok_and(|there| Ok(there) == here.canonicalize().map_err(drop))
    {
        return;
    }
    if !there.is_dir() {
        return out::note(&format!("{} is gone, so it works here.", folder::name(&there)));
    }
    // One in the background goes on there, whatever anybody chooses.
    if io::stdin().is_terminal()
        && (runs || !chooses_here(&title, &there, &here))
        && let Err(error) = std::env::set_current_dir(&there)
    {
        out::error(&format!("{} can't be opened, so it works here: {error}", folder::name(&there)));
    }
}

#[cfg(not(unix))]
fn runs_in_background(_: &Store, _: &Path, _: &blinkcode_store::SessionId) -> bool {
    false
}

fn chooses_here(title: &str, there: &Path, here: &Path) -> bool {
    let (there, here) = (folder::name(there), folder::name(here));
    out::note(&format!("“{title}” worked in {there}\n\n  1  Go on there\n  2  Go on here, in {here}\n"));
    loop {
        let mut answer = String::new();
        let asked = write!(io::stderr(), "1 or 2, enter is 1 › ").and_then(|()| io::stderr().flush());
        match asked.and_then(|()| io::stdin().read_line(&mut answer)) {
            Ok(1..) if answer.trim() == "2" => return true,
            Ok(1..) if !matches!(answer.trim(), "" | "1") => {}
            _ => return false,
        }
    }
}
