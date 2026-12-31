//! Puts a session together from the command line, the settings and the crates of the program.
//! The screen and a run without it both start here.
//!
//! [`Ground`] is what is known before, [`Draft`] is the session while it is put together, and
//! `draft::add_all` lists its parts. A new part gets a file of its own and a line in that list;
//! nothing in this file changes for it.

mod around;
mod cash_desk;
mod changes;
pub mod company;
mod draft;
mod extensions;
mod facts;
mod files;
mod ground;
mod judge;
mod live;
mod notes;
pub mod offered;
mod outputs;
mod own_models;
mod own_providers;
mod parts;
mod plan_model;
mod prompt;
mod provider;
mod rules;
mod saved;
mod servers;
mod settings;
mod setup;
mod stand_ins;
mod start;
mod swarm;
mod switch;
mod tools;
mod trial;
mod walls;

use std::sync::{Arc, Mutex, PoisonError};

use blinkcode_config::{Config, HeldBack, Skill};
use blinkcode_engine::Session;
use blinkcode_protocol::Masker;
use blinkcode_store::StoreError;
use serde_json::Value;
use tempfile::TempDir;

use crate::{exit::Exit, headless::args::RunArgs, out};
pub use cash_desk::in_words as spent_in_words;
use draft::{Draft, Handles};
pub use facts::{needs_trust, run_git};
use ground::Ground;
pub use live::Live;
pub use own_models::{may_be_shown, zero_retention};
use own_providers::other_provider;
use provider::connect;
pub use switch::Switch;
pub use walls::Held;

/// The name of the Blink gateway among the providers.
pub const BLINK: &str = "blink";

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

/// Things the person should know. A screen shows them itself; without one they go to standard
/// error at once.
struct Notes {
    has_screen: bool,
    kept: Mutex<Vec<String>>,
    /// Every client that is made tells it the keys it uses.
    masker: Masker,
}

impl Notes {
    fn new(has_screen: bool) -> Self {
        Self { has_screen, kept: Mutex::default(), masker: Masker::default() }
    }

    fn add(&self, text: impl Into<String>) {
        let text = text.into();
        if self.has_screen {
            self.kept.lock().unwrap_or_else(PoisonError::into_inner).push(text);
        } else {
            out::note(&text);
        }
    }

    fn into_kept(self) -> Vec<String> {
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
    /// Whether the person writes at a screen that marks what they paste. Where nothing does, a long
    /// prompt may be anybody's words, and in `auto` no judge takes them for a yes.
    pub marks_pastes: bool,
}

pub struct Assembled {
    pub session: Session,
    pub session_id: String,
    /// What this session has at hand, as the first line of stream-json output.
    pub start: Value,
    /// What the person should know before they start. Without a screen it was printed already.
    pub notes: Vec<String>,
    /// Temporary files. They are deleted when this is dropped.
    pub scratch: Option<TempDir>,
    pub config: Config,
    /// Who answers, for what is worked out before a session goes on.
    pub model: String,
    /// The same settings, as they are at any moment of the session.
    pub live: Arc<Live>,
    /// What the project brings and the person has not said yes to. It is off.
    pub held: Vec<HeldBack>,
    /// Skills and the person's own commands.
    pub skills: Vec<Skill>,
    pub handles: Handles,
}

/// Reads the settings, signs in, opens the session file and starts the session. Nothing is
/// sent to a model.
pub async fn assemble(request: Request<'_>) -> Result<Assembled, Failure> {
    let ground = Ground::find(request).await?;
    let mut draft = Draft::new(&ground)?;
    draft::add_all(&ground, &mut draft).await?;
    let session_id = ground.session_id();
    let Draft { parts, options, start, handles, .. } = draft;
    let Ground { notes, saved, config, live, waits, found, provider, .. } = ground;
    Ok(Assembled {
        session: Session::start(parts, options),
        session_id,
        start,
        notes: notes.into_kept(),
        scratch: saved.scratch,
        config,
        model: provider.model,
        live,
        held: waits,
        skills: found.skills().to_vec(),
        handles,
    })
}

fn failed(error: StoreError) -> Failure {
    match error {
        StoreError::Io { .. } => Failure { exit: Exit::Failed, message: error.to_string() },
        error => usage(error),
    }
}
