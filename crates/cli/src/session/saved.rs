//! The session file, and what an earlier session left in one.

use std::path::{Path, PathBuf};

use blinkcode_config::Config;
use blinkcode_engine::{EarlierAgent, EarlierCommand, Opening, Resume, Spent};
use blinkcode_store::{
    AgentLeft, ChangeLimits, CommandLeft, ForkPoint, NewSession, Replay, SessionId, SessionWriter, Store,
    StoreError,
};
use tempfile::TempDir;

use super::{Before, Failure, failed, usage};
use crate::{headless::args::RunArgs, sessions, uninstall::cache_folder};

pub struct Saved {
    pub store: Store,
    pub writer: SessionWriter,
    /// Holds the whole store when the person wants no session file.
    pub scratch: Option<TempDir>,
    pub resume: Option<Resume>,
    /// What the session had that goes on.
    pub before: Option<Before>,
    /// The session is open in another program, so this one goes on in a copy that nobody asked for.
    pub is_copy: bool,
}

/// With `may_copy`, a session that is open elsewhere is there to read, and goes on in a copy.
pub fn open_session(cli: &RunArgs, data: &Path, cwd: PathBuf, may_copy: bool) -> Result<Saved, Failure> {
    let id = cli.session_id.as_deref().map(str::parse::<SessionId>).transpose().map_err(failed)?;
    let new = NewSession { cwd: cwd.clone(), id, title: cli.name.clone() };
    if cli.no_session_persistence {
        let scratch =
            temporary_folder().map_err(|error| usage(format!("Can't create a temporary folder: {error}")))?;
        let store = Store::open(scratch.path()).map_err(failed)?;
        let writer = store.create(new).map_err(failed)?;
        return Ok(Saved {
            store,
            writer,
            scratch: Some(scratch),
            resume: None,
            before: None,
            is_copy: false,
        });
    }
    let store = Store::open(data).map_err(failed)?;
    let project = store.project(&cwd).map_err(failed)?;
    let earlier = if let Some(text) = &cli.resume {
        Some(sessions::find(&store, text, &cwd).map_err(|(exit, message)| Failure { exit, message })?)
    } else if cli.continue_last {
        let last = store.latest(&project.id).map_err(failed)?;
        Some(last.ok_or_else(|| usage("No session to resume in this folder"))?.id)
    } else {
        None
    };
    let mut is_copy = false;
    let writer = match &earlier {
        None => store.create(new),
        Some(earlier) if cli.fork_session => {
            let title = new.title.clone().or_else(|| store.name_of_copy(earlier).ok());
            store.fork(earlier, ForkPoint::End, NewSession { title, ..new })
        }
        Some(earlier) => match store.resume(earlier) {
            Err(StoreError::InUse { .. }) if may_copy => {
                is_copy = true;
                let title = new.title.clone().or_else(|| store.name_of_copy(earlier).ok());
                store.fork(earlier, ForkPoint::End, NewSession { title, ..new })
            }
            other => other,
        },
    }
    .map_err(|error| match error {
        StoreError::InUse { .. } => usage(format!("{error}. With --fork-session it goes on in a copy.")),
        error => failed(error),
    })?;
    let replay = earlier.map(|_| writer.reader()?.replay(None)).transpose().map_err(failed)?;
    let before = replay.as_ref().map(Before::of);
    Ok(Saved { store, writer, scratch: None, resume: replay.map(resume), before, is_copy })
}

fn earlier(agent: AgentLeft) -> EarlierAgent {
    let AgentLeft { id, name, kind, folder, model, is_done } = agent;
    EarlierAgent { id, name, kind, folder, model, is_done }
}

fn earlier_command(CommandLeft { id, title, goes_on }: CommandLeft) -> EarlierCommand {
    EarlierCommand { id, title, goes_on }
}

/// What undo looks at, and what the settings say about it. Our own folders can lie in the project, and what we
/// write there is nobody's change.
pub fn undo_limits(config: &Config) -> ChangeLimits {
    let usual = ChangeLimits::default();
    let most = config.settings().sessions.undo_megabytes;
    ChangeLimits {
        own: [config.paths().data.clone()].into_iter().chain(cache_folder()).collect(),
        stands_in: blinkcode_sandbox::is_placeholder,
        disk: most.map_or(usual.disk, |megabytes| megabytes.saturating_mul(1 << 20)),
        ..usual
    }
}

pub fn replay(writer: &SessionWriter) -> Result<Resume, StoreError> {
    Ok(resume(writer.reader()?.replay(None)?))
}

fn resume(replay: Replay) -> Resume {
    let mut messages = replay.messages;
    if let Some(start) = replay.summary {
        messages.insert(0, blinkcode_protocol::Message::user(start));
    }
    let mut spent = Spent::default();
    for of_model in replay.spent.values() {
        spent.usage += of_model.usage;
        spent.usd += of_model.usd;
    }
    let needs_opening = !Opening::is_in(&messages);
    Resume {
        messages,
        todos: replay.todos,
        plan: replay.plan,
        folder: replay.folder,
        usage: replay.usage,
        turn: replay.turn,
        spent,
        agents: replay.agents,
        crew: replay.crew.into_iter().map(earlier).collect(),
        commands: replay.commands.into_iter().map(earlier_command).collect(),
        own: replay.own,
        schedules: replay.schedules,
        goal: replay.goal,
        swarm: replay.swarm,
        needs_opening,
        is_changed: false,
        waits_for_person: false,
    }
}

/// Commands may write to the temporary folder, also those of another session. So this is in the part of it
/// that is closed to them.
fn temporary_folder() -> std::io::Result<TempDir> {
    #[cfg(unix)]
    if let Ok(closed) = blinkcode_sandbox::temporary_folder() {
        return tempfile::tempdir_in(closed);
    }
    // Without that part the sandbox starts no command.
    tempfile::tempdir()
}
