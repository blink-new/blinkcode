//! What is known before a session is put together: the settings, who answers, and the session
//! file. The parts of a session read it, and none of them changes it.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use blinkcode_config::{Config, Extensions, HeldBack, Instructions, Level, Paths};
use blinkcode_models::Profile;

use super::{
    Failure, Live, Notes, Request, other_provider, own_providers,
    provider::{Provider, connect},
    saved::{Saved, open_session},
    settings::{Loaded, load, load_config},
    trial::Trial,
    usage,
};
use crate::{exit::Exit, headless::args::RunArgs};

/// Good at calling tools, a million tokens of context, and cheap enough to try things.
pub const DEFAULT_MODEL: &str = "deepseek/deepseek-v4.1-flash-1214";
/// The model list is asked for again when it is older than this. It holds the prices, and those are
/// the gateway's to say.
const MODELS_FRESH: Duration = Duration::from_secs(10 * 60);

pub struct Ground<'a> {
    pub cli: &'a RunArgs,
    /// Whether somebody is there to answer questions.
    pub attended: bool,
    pub notes: Notes,
    pub cwd: PathBuf,
    /// The settings at the start.
    pub config: Config,
    /// The settings as they are at any moment. A file that is saved counts at the next call.
    pub live: Arc<Live>,
    pub found: Arc<Extensions>,
    pub instructions: Instructions,
    /// What the project brings and the person has not said yes to. It is off.
    pub waits: Vec<HeldBack>,
    pub provider: Provider,
    pub saved: Saved,
    /// Where long outputs go. They are deleted with the session.
    pub outputs: PathBuf,
    /// The project, the working folder, and the folders the person added, in this order.
    pub roots: Vec<PathBuf>,
    /// Whether commands can be confined on this computer.
    pub trial: Trial,
}

impl<'a> Ground<'a> {
    /// Reads the settings, signs in and opens the session file.
    pub async fn find(request: Request<'a>) -> Result<Self, Failure> {
        let Request { args: cli, attended, has_screen, folder } = request;
        let is_for_program = folder.is_some();
        let notes = Notes::new(has_screen);
        let cwd = folder.map_or_else(std::env::current_dir, Ok);
        let cwd = cwd.map_err(|error| usage(format!("This folder can't be read: {error}")))?;
        let paths = Paths::from_env().map_err(usage)?;
        let trial = Trial::start(&paths.data, !cli.no_session_persistence);
        let Loaded { config, found, instructions } =
            load(load_config(cli, paths, cwd.clone(), &notes)?, cli, &notes)?;
        let config = crate::servers::keys::put_away(config, |line| notes.set_up(line)).await;
        if let Some(mode) = cli.mode() {
            config.may_use_mode(mode).map_err(usage)?;
        }
        let provider = who_answers(cli, &config, &notes).await?;
        let saved = open_session(cli, &config.paths().data, cwd.clone())?;
        let waits = [config.held_back(), found.held_back(), instructions.held_back()].concat();
        let outputs = saved.writer.output_folder();
        let roots = roots(&config, &cwd);
        let found = Arc::new(found);
        // A program gets each note in its own words: `/doctor` is a page of the screen.
        let live = Live::new(config.clone(), has_screen && !is_for_program);
        Ok(Self {
            cli,
            attended,
            notes,
            cwd,
            config,
            live,
            found,
            instructions,
            waits,
            provider,
            saved,
            outputs,
            roots,
            trial,
        })
    }

    pub fn session_id(&self) -> String {
        self.saved.writer.id().to_string()
    }

    /// What is known about working with the model of this session.
    pub fn profile(&self) -> Profile {
        self.provider.client.profile(&self.provider.model)
    }
}

/// What somebody chose in an earlier session may be gone, with the key or the provider itself. Then the usual
/// model answers, and a note says why. A wish for this session fails instead.
async fn connect_to_model(cli: &RunArgs, config: &Config, notes: &Notes) -> Result<Provider, Failure> {
    let named = config.settings().model.as_deref().unwrap_or(DEFAULT_MODEL);
    let was_chosen = config.origin("model").is_some_and(|origin| origin.level == Level::User);
    let other = named.split_once(':').map(|(name, _)| name).filter(|name| was_chosen && !name.contains('/'));
    let Some(other) = other else { return connect(cli, config, named, notes).await };
    let mut why = None;
    if other_provider(config, other).is_some() || own_providers::complaint(config, other).is_some() {
        match connect(cli, config, named, notes).await {
            Err(failure) if failure.exit == Exit::SignIn => why = Some(failure),
            done => return done,
        }
    }
    let usual = connect(cli, config, DEFAULT_MODEL, notes).await;
    if usual.is_ok() {
        notes.speak_up(format!("{other} isn't connected any more, so this session uses {DEFAULT_MODEL}"));
    }
    // Without any sign-in, the key of what was chosen is what is missing.
    usual.map_err(|failure| why.unwrap_or(failure))
}

async fn who_answers(cli: &RunArgs, config: &Config, notes: &Notes) -> Result<Provider, Failure> {
    let settings = config.settings();
    let provider = connect_to_model(cli, config, notes).await?;
    config.policy().model(&provider.name, provider.client.name_there(&provider.model)).map_err(usage)?;
    let client = &provider.client;
    // While the rest of the session gets ready and the person still types.
    client.open_early();
    let has_limit = settings.budget.session_usd.is_some() || !config.spending_limits().is_empty();
    if has_limit && client.model(&provider.model).prices.is_none() {
        // A limit in dollars needs the price. Without it the engine says so and stops.
        client.refresh_models().await.ok();
    } else {
        client.keep_models_fresh(MODELS_FRESH);
    }
    Ok(provider)
}

pub fn roots(config: &Config, cwd: &Path) -> Vec<PathBuf> {
    let added = config.settings().permissions.additional_directories.iter();
    let added = added.map(|folder| config.paths().resolve(cwd, folder));
    [config.project().root.clone(), cwd.to_owned()].into_iter().chain(added).collect()
}
