//! Conversations that other programs have on this computer. Nobody looks for them at a start. One is listed by
//! `blinkcode sessions list --from`, and opens with `blinkcode --resume` for whoever names it. Their files are only read.

use std::path::Path;

use blinkcode_config::hide_secrets;
use blinkcode_store::{
    NewSession, SessionId, Store, StoreError,
    foreign::{Agent, ForeignSession, Homes},
};

use crate::interactive::look;

/// The store looks at no more files of a program than this.
const ALL: usize = 5_000;

/// The conversations of one program, the last used first. Who asks for it by its name gets them, also when its files are
/// switched off.
pub fn of(agent: Agent, folder: Option<&Path>) -> Vec<ForeignSession> {
    all_of(&only(Homes::of_this_person(), |one| one == agent), folder)
}

/// Whose ID is one. It stands in a file that anybody may have written, and is printed.
fn all_of(homes: &Homes, folder: Option<&Path>) -> Vec<ForeignSession> {
    let is_id =
        |id: &str| !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
    let mut all = homes.sessions(folder, ALL);
    all.retain(|one| is_id(&one.id));
    all
}

/// The one that is named like this: by its whole ID, as in `claude-code/5f0c…` or without the program, or by its title.
/// `None` when there is none. An error, in words for the person, when several fit.
fn named(text: &str, here: &Path) -> Result<Option<ForeignSession>, String> {
    let by_program = text.split_once('/').and_then(|(name, id)| Some((program(name)?, id)));
    if let Some((agent, id)) = by_program {
        return match of(agent, None).into_iter().find(|one| one.id == id) {
            Some(one) => Ok(Some(one)),
            None => Err(format!("{agent} has no conversation with this ID here")),
        };
    }
    // Whoever has the files of Claude Code switched off means its conversations, too.
    let reads_claude_code = look::load(here).is_ok_and(|config| config.reads_claude_code());
    let homes = only(Homes::of_this_person(), |one| one != Agent::ClaudeCode || reads_claude_code);
    let fits =
        |one: &ForeignSession| one.id == text || title(one).to_lowercase() == text.trim().to_lowercase();
    let mut fit: Vec<ForeignSession> = all_of(&homes, None).into_iter().filter(fits).collect();
    if fit.len() > 1 {
        let all: Vec<String> = fit.iter().map(|one| format!("{}  {}", one.key(), title(one))).collect();
        return Err(format!("More than one conversation fits “{text}”. Use its id:\n\n{}", all.join("\n")));
    }
    Ok(fit.pop())
}

/// By the name that stands in front of an ID, or as people write it.
pub fn program(name: &str) -> Option<Agent> {
    Agent::ALL.into_iter().find(|one| one.id().replace('-', "") == name.replace('-', ""))
}

fn only(homes: Homes, wanted: impl Fn(Agent) -> bool) -> Homes {
    Homes {
        claude_code: homes.claude_code.filter(|_| wanted(Agent::ClaudeCode)),
        codex: homes.codex.filter(|_| wanted(Agent::Codex)),
        opencode: homes.opencode.filter(|_| wanted(Agent::OpenCode)),
        ..homes
    }
}

/// Its title, without a key that somebody typed.
pub fn title(of: &ForeignSession) -> String {
    hide_secrets(&of.title)
}

/// A session of ours with all that was said in the one of this name, or `None` when nobody has one. Keys are taken out
/// before anything is saved. One that its own program is writing right now is left alone.
pub fn bring_in(store: &Store, text: &str, here: &Path) -> Result<Option<SessionId>, String> {
    let Some(from) = named(text, here)? else { return Ok(None) };
    if Homes::of_this_person().is_being_written(&from) {
        return Err(format!("{} still has this conversation open. Close it there first", from.agent));
    }
    let cwd = from.cwd.clone().filter(|cwd| cwd.is_dir()).unwrap_or_else(|| here.to_owned());
    let new = NewSession { cwd, id: None, title: None };
    let (writer, _) = store.import(&from, new, &hide_secrets).map_err(|error| match error {
        StoreError::Foreign { reason, .. } => {
            format!("This conversation of {} can't be read: {reason}", from.agent)
        }
        error => error.to_string(),
    })?;
    writer.sync().map_err(|error| error.to_string())?;
    Ok(Some(writer.id().clone()))
}
