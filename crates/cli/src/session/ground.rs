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
    Before, Failure, Live, Notes, Request,
    provider::{Provider, connect},
    saved::{Saved, open_session},
    settings::{Loaded, load, load_config},
    trial::Trial,
    usage,
};
use crate::headless::args::RunArgs;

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
        // Whoever has a program between them and us wouldn't read that they are in a copy.
        let may_copy = has_screen && folder.is_none();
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
        let data = config.paths().data.clone();
        let open = || open_session(cli, &data, cwd.clone(), may_copy);
        // One that goes on says which model it had. A new one leaves no file when nobody answers.
        let earlier = (cli.resume.is_some() || cli.continue_last).then(open).transpose()?;
        let before = earlier.as_ref().and_then(|saved| saved.before.as_ref());
        let provider = match who_answers(cli, &config, before, &notes).await {
            Err(failure) => {
                if let Some(copy) = earlier.filter(|saved| cli.fork_session || saved.is_copy) {
                    copy.writer.discard().ok();
                }
                return Err(failure);
            }
            Ok(provider) => provider,
        };
        let saved = earlier.map_or_else(open, Ok)?;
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

async fn who_answers(
    cli: &RunArgs,
    config: &Config,
    before: Option<&Before>,
    notes: &Notes,
) -> Result<Provider, Failure> {
    let settings = config.settings();
    let named = settings.model.clone().unwrap_or_else(|| DEFAULT_MODEL.into());
    // What the company set beats what a session had.
    let is_company = config.origin("model").is_some_and(|origin| origin.level == Level::Company);
    let earlier =
        before.filter(|_| cli.model.is_none() && !is_company).and_then(|before| before.model(config));
    let provider = match earlier.filter(|earlier| *earlier != named) {
        None => reach(cli, config, &named, notes).await?,
        Some(earlier) => match reach(cli, config, &earlier, notes).await {
            Ok(provider) => provider,
            Err(failure) => {
                let provider = reach(cli, config, &named, notes).await?;
                notes.speak_up(format!("Not {earlier} as before, but {named}: {}", failure.message));
                provider
            }
        },
    };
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

async fn reach(cli: &RunArgs, config: &Config, named: &str, notes: &Notes) -> Result<Provider, Failure> {
    let provider = connect(cli, config, named, notes).await?;
    config.policy().model(&provider.name, provider.client.name_there(&provider.model)).map_err(usage)?;
    Ok(provider)
}

pub fn roots(config: &Config, cwd: &Path) -> Vec<PathBuf> {
    let added = config.settings().permissions.additional_directories.iter();
    let added = added.map(|folder| config.paths().resolve(cwd, folder));
    [config.project().root.clone(), cwd.to_owned()].into_iter().chain(added).collect()
}
