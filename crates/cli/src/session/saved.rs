//! The session file, and what an earlier session left in one.

use std::path::{Path, PathBuf};

use blinkcode_config::Paths;
use blinkcode_engine::{EarlierAgent, EarlierCommand, Opening, Resume, Spent};
use blinkcode_protocol::PermissionMode;
use blinkcode_store::{
    AgentLeft, ChangeLimits, CommandLeft, ForkPoint, NewSession, Replay, SessionId, SessionWriter, Store,
    StoreError,
};
use tempfile::TempDir;

use super::{Failure, failed, usage};
use crate::{headless::args::RunArgs, uninstall::cache_folder};

pub struct Saved {
    pub store: Store,
    pub writer: SessionWriter,
    /// Holds the whole store when the person wants no session file.
    pub scratch: Option<TempDir>,
    pub resume: Option<Resume>,
    pub left: Option<Left>,
}

/// The mode an earlier session was left in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Left {
    pub mode: PermissionMode,
    /// Somebody chose it there. Else it is only the one the session began with.
    pub was_chosen: bool,
}

pub fn open_session(cli: &RunArgs, data: &Path, cwd: PathBuf) -> Result<Saved, Failure> {
    let id = cli.session_id.as_deref().map(str::parse::<SessionId>).transpose().map_err(failed)?;
    let new = NewSession { cwd: cwd.clone(), id, title: cli.name.clone() };
    if cli.no_session_persistence {
        let scratch =
            temporary_folder().map_err(|error| usage(format!("Can't create a temporary folder: {error}")))?;
        let store = Store::open(scratch.path()).map_err(failed)?;
        let writer = store.create(new).map_err(failed)?;
        return Ok(Saved { store, writer, scratch: Some(scratch), resume: None, left: None });
    }
    let store = Store::open(data).map_err(failed)?;
    let project = store.project(&cwd).map_err(failed)?;
    let earlier = if let Some(text) = &cli.resume {
        // A whole id needs no search.
        let exact = text.parse::<SessionId>().ok().filter(|id| store.read(id).is_ok());
        Some(exact.map_or_else(|| store.find(text, Some(&project.id)), Ok).map_err(failed)?)
    } else if cli.continue_last {
        let last = store.latest(&project.id).map_err(failed)?;
        Some(last.ok_or_else(|| usage("No session to resume in this folder"))?.id)
    } else {
        None
    };
    let writer = match &earlier {
        None => store.create(new),
        Some(earlier) if cli.fork_session => {
            let title = new.title.clone().or_else(|| store.name_of_copy(earlier).ok());
            store.fork(earlier, ForkPoint::End, NewSession { title, ..new })
        }
        Some(earlier) => store.resume(earlier),
    }
    .map_err(failed)?;
    let (resume, left) = earlier.map(|_| replay(&writer)).transpose().map_err(failed)?.unzip();
    Ok(Saved { store, writer, scratch: None, resume, left: left.flatten() })
}

fn earlier(agent: AgentLeft) -> EarlierAgent {
    let AgentLeft { id, name, kind, folder, model, is_done } = agent;
    EarlierAgent { id, name, kind, folder, model, is_done }
}

fn earlier_command(CommandLeft { id, title, goes_on }: CommandLeft) -> EarlierCommand {
    EarlierCommand { id, title, goes_on }
}

/// What undo looks at. Our own folders can lie in the project, and what we write there is nobody's change.
pub fn undo_limits(paths: &Paths) -> ChangeLimits {
    ChangeLimits {
        own: [paths.data.clone()].into_iter().chain(cache_folder()).collect(),
        stands_in: blinkcode_sandbox::is_placeholder,
        ..Default::default()
    }
}

pub fn replay(writer: &SessionWriter) -> Result<(Resume, Option<Left>), StoreError> {
    let reader = writer.reader()?;
    let replay: Replay = reader.replay(None)?;
    // Of a session of another program nobody knows how it began.
    let is_known = replay.mode_was_chosen || !reader.is_imported();
    let left = replay.permission_mode.filter(|_| is_known);
    let left = left.map(|mode| Left { mode, was_chosen: replay.mode_was_chosen });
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
    let resume = Resume {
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
        mode: None,
    };
    Ok((resume, left))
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
