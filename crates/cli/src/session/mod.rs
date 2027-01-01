//! Puts a session together from the command line, the settings and the crates of the program.
//! The screen and a run without it both start here.
//!
//! [`Ground`] is what is known before, [`Draft`] is the session while it is put together, and
//! `draft::add_all` lists its parts. A new part gets a file of its own and a line in that list;
//! nothing in this file changes for it.

mod around;
mod before;
mod cash_desk;
mod changes;
pub mod company;
mod draft;
mod extensions;
mod facts;
mod files;
mod ground;
mod handed;
mod live;
mod main_folder;
mod notes;
pub mod offered;
mod outputs;
mod own_models;
mod own_providers;
mod parts;
pub mod payer;
mod plan_model;
pub mod printed;
mod prompt;
mod provider;
mod rules;
mod saved;
pub mod serve;
mod servers;
mod settings;
mod stand_ins;
mod start;
mod swarm;
mod switch;
mod told_hooks;
mod tools;
mod trial;
mod used_skills;
mod walls;
mod who_pays;

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use blinkcode_config::{Config, HeldBack, Paths, Skill};
use blinkcode_engine::Session;
use blinkcode_protocol::{Masker, PermissionMode, Swarm};
use blinkcode_store::StoreError;
use serde_json::Value;
use tempfile::TempDir;

use crate::{exit::Exit, headless::args::RunArgs, out};
pub use around::SESSION_START;
use before::Before;
pub use cash_desk::in_words as spent_in_words;
use draft::{Draft, Handles};
pub use extensions::moment;
pub use facts::{asks_about_a_home, needs_trust, run_git};
pub use ground::DEFAULT_MODEL;
use ground::Ground;
pub use handed::{Handed, HandedBack};
use live::Headline;
pub use live::{Live, said as problems};
pub use own_models::{may_be_shown, zero_retention};
pub use own_providers::{complaint, other_provider};
use provider::connect;
pub use rules::{Ledger, Listed, refuses};
pub use servers::PATIENCE;
pub use swarm::homes as swarm_homes;
pub use switch::Switch;
pub use walls::Held;
#[cfg(unix)]
pub use who_pays::{Left, WhoPays};

/// The name of the Blink gateway among the providers.
pub const BLINK: &str = "blink";

/// What `/review` can look at.
pub mod reviews {
    pub use super::changes::{Subject, base, commits, subject};
}

/// Why a session can't start, in words for the person.
#[derive(Debug)]
pub struct Failure {
    pub exit: Exit,
    pub message: String,
}

impl Failure {
    pub fn usage(message: impl ToString) -> Self {
        Self { exit: Exit::Usage, message: message.to_string() }
    }
}

/// Something the person can know about a session, beside the conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub text: String,
    /// It stops the work or changes what is allowed, so it is said by itself. The others are
    /// about files and settings of the person: a screen counts them in one line, and `/doctor`
    /// shows them.
    pub speaks_up: bool,
}

/// What is found out while a session is put together. A screen shows it itself; without one it
/// goes to standard error at once.
struct Notes {
    has_screen: bool,
    kept: Mutex<Vec<Note>>,
    /// Every client that is made tells it the keys it uses.
    masker: Masker,
    headline: Mutex<Option<Headline>>,
    /// The settings of the session, as soon as it has some. Programs that print a key start by them.
    live: printed::Later,
}

impl Notes {
    fn new(has_screen: bool) -> Self {
        Self {
            has_screen,
            kept: Mutex::default(),
            masker: Masker::default(),
            headline: Mutex::default(),
            live: printed::Later::default(),
        }
    }

    /// This stops the work or changes what is allowed.
    fn speak_up(&self, text: impl Into<String>) {
        self.take(Note { text: text.into(), speaks_up: true });
    }

    /// This is worth knowing for somebody who looks after their set-up.
    fn set_up(&self, text: impl Into<String>) {
        self.take(Note { text: text.into(), speaks_up: false });
    }

    fn take(&self, note: Note) {
        if self.has_screen {
            self.kept.lock().unwrap_or_else(PoisonError::into_inner).push(note);
        } else {
            out::note(&out::short(&note.text));
        }
    }

    /// The session goes on with them.
    fn give_to(mut self, live: &Live) {
        if let Some(headline) = self.headline.get_mut().unwrap_or_else(PoisonError::into_inner).take() {
            live.begin_with(headline);
        }
        self.into_kept().into_iter().for_each(|note| live.take(note));
    }

    fn into_kept(self) -> Vec<Note> {
        self.kept.into_inner().unwrap_or_else(PoisonError::into_inner)
    }
}

fn usage(message: impl ToString) -> Failure {
    Failure::usage(message)
}

pub struct Request<'a> {
    pub args: &'a RunArgs,
    /// Whether somebody is there to answer questions.
    pub attended: bool,
    /// Without a screen, notes go to standard error at once.
    pub has_screen: bool,
    /// Somebody reads what the start has to say before anything is sent to a model.
    pub reads_first: bool,
    /// The folder to work in. Absent, the one the program is in.
    pub folder: Option<PathBuf>,
    /// Models besides that of the session whose price has to be known before anything is paid.
    pub priced: &'a [String],
    /// For a person on our screen. A script and another program say the mode with every start.
    pub goes_on: Option<GoesOn>,
}

/// What of the time before counts for the mode of a session.
#[derive(Debug, Clone, Copy, Default)]
pub struct GoesOn {
    /// The mode in which this session was left. Not when the command line that opens it names one.
    pub as_left: bool,
    /// What the person chose in the session before a new one.
    pub chosen: Option<PermissionMode>,
    /// What stood on the screen until now.
    pub shown: Option<PermissionMode>,
}

pub struct Assembled {
    pub session: Session,
    pub session_id: String,
    /// The number of the last event in its file before it began.
    pub last_event: u64,
    /// What this session has at hand, as the first line of stream-json output.
    pub start: Value,
    /// Temporary files. They are deleted when this is dropped.
    pub scratch: Option<TempDir>,
    pub config: Config,
    /// Who answers, for what is worked out before a session goes on.
    pub model: String,
    /// The same settings, as they are at any moment of the session, and what there is to say
    /// about them.
    pub live: Arc<Live>,
    /// What the project brings and the person has not said yes to. It is off.
    pub held: Vec<HeldBack>,
    /// Skills and the person's own commands.
    pub skills: Vec<Skill>,
    /// The kinds of agents, those of the person and ours, each with what it is for.
    pub kinds: [Vec<(String, String)>; 2],
    pub handles: Handles,
    /// The last swarm of the session, as it was before now.
    pub swarm: Option<Swarm>,
}

/// The settings that a session in this folder would have.
pub fn settings_at(cli: &RunArgs, folder: &Path) -> Result<Config, Failure> {
    let paths = Paths::from_env().map_err(usage)?;
    // The session says itself what is wrong with them.
    settings::load_config(cli, paths, folder.to_owned(), &Notes::new(true))
}

/// The id of the session that `--resume` or `--continue` mean, to go on with itself and not with a
/// copy.
#[cfg(unix)]
pub fn wanted_session(cli: &RunArgs, data: &Path, folder: &Path) -> Result<Option<String>, Failure> {
    if cli.fork_session || cli.resume.is_none() && !cli.continue_last {
        return Ok(None);
    }
    let store = blinkcode_store::Store::open(data).map_err(failed)?;
    Ok(saved::earlier_one(cli, &store, folder)?.map(|id| id.to_string()))
}

/// Reads the settings, signs in, opens the session file and starts the session. Nothing is
/// sent to a model.
pub async fn assemble(request: Request<'_>) -> Result<Assembled, Failure> {
    let ground = Ground::find(request).await?;
    let mut draft = Draft::new(&ground)?;
    draft::add_all(&ground, &mut draft).await?;
    let session_id = ground.session_id();
    let last_event = ground.saved.writer.last_seq();
    let Draft { parts, options, start, handles, .. } = draft;
    let Ground { notes, saved, config, live, waits, found, provider, .. } = ground;
    notes.give_to(&live);
    let kinds = extensions::kinds(&options.agents.definitions);
    Ok(Assembled {
        swarm: options.resume.as_ref().and_then(|resume| resume.swarm.clone()),
        session: Session::start(parts, options),
        session_id,
        last_event,
        start,
        scratch: saved.scratch,
        config,
        model: provider.model,
        live,
        held: waits,
        skills: found.skills().to_vec(),
        kinds,
        handles,
    })
}

fn failed(error: StoreError) -> Failure {
    match error {
        StoreError::Io { .. } => Failure { exit: Exit::Failed, message: error.to_string() },
        error => usage(error),
    }
}
