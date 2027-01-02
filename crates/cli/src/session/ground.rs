//! What is known before a session is put together: the settings, who answers, and the session
//! file. The parts of a session read it, and none of them changes it.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use blinkcode_config::{Config, Extensions, HeldBack, Instructions, Level, Paths};
use blinkcode_models::Profile;
use blinkcode_permissions::Led;

use super::{
    BLINK, Before, Failure, GoesOn, Live, Notes, Request, named, other_provider, own_models, own_providers,
    parts::{look_for, look_for_new, not_there},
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
    pub goes_on: Option<GoesOn>,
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
    /// Where the folders lead that the person named.
    pub led: Led,
    /// Whether commands can be confined on this computer.
    pub trial: Trial,
}

impl<'a> Ground<'a> {
    /// Reads the settings, signs in and opens the session file.
    pub async fn find(request: Request<'a>) -> Result<Self, Failure> {
        let Request { args: cli, attended, has_screen, reads_first, folder, priced, goes_on } = request;
        let is_for_program = folder.is_some();
        let notes = Notes::new(has_screen);
        cli.began.iter().for_each(|text| notes.speak_up(text));
        // Whoever has a program between them and us wouldn't read that they are in a copy.
        let may_copy = has_screen && folder.is_none();
        let cwd = folder.map_or_else(std::env::current_dir, Ok);
        let cwd = cwd.map_err(|error| usage(format!("This folder can't be read: {error}")))?;
        let paths = Paths::from_env().map_err(usage)?;
        let trial = Trial::start(&paths.data, !cli.no_session_persistence);
        let Loaded { config, found, instructions } =
            load(load_config(cli, paths, cwd.clone(), &notes)?, cli, &notes)?;
        let config = crate::servers::keys::put_away(config, |line| notes.set_up(line)).await;
        let led = named::at_the_start(&config, &notes);
        if let Some(mode) = cli.mode() {
            config.may_use_mode(mode).map_err(usage)?;
        }
        let data = config.paths().data.clone();
        let open = || open_session(cli, &data, cwd.clone(), may_copy);
        // One that goes on says which model it had. A new one leaves no file when nobody answers.
        let earlier = (cli.resume.is_some() || cli.continue_last).then(open).transpose()?;
        let before = earlier.as_ref().and_then(|saved| saved.before.as_ref());
        let provider = match who_answers(cli, &config, before, reads_first, &notes, priced).await {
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
        let roots = roots(&config, &cwd, &led, &notes);
        let found = Arc::new(found);
        // A program gets each note in its own words: `/doctor` is a page of the screen.
        let live = Live::new(config.clone(), has_screen && !is_for_program);
        notes.live.is(&live);
        Ok(Self {
            cli,
            attended,
            goes_on,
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
            led,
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

/// Somebody chose a model for all sessions, and by now it or its provider is gone. A wish for this session, and one
/// of the project or the company, fails with its reason instead.
struct Gone {
    /// `anthropic isn't connected any more`
    what: String,
    /// For whoever has to do something about it.
    help: String,
    exit: Exit,
    /// Blink, when it only has no such model.
    blink: Option<Provider>,
}

enum Asked {
    Answers(Provider),
    Gone(Gone),
}

/// `reads_first` means that somebody reads what is said here before anything goes out. Only then the usual model
/// takes the place of one that is gone: a model can be chosen so that the code goes nowhere else.
async fn connect_to_model(
    cli: &RunArgs,
    config: &Config,
    reads_first: bool,
    notes: &Notes,
) -> Result<Provider, Failure> {
    let named = config.settings().model.as_deref().unwrap_or(DEFAULT_MODEL);
    if config.origin("model").is_none_or(|origin| origin.level != Level::User) {
        return connect(cli, config, named, notes).await;
    }
    let gone = match ask_chosen(cli, config, named, notes).await? {
        Asked::Answers(provider) => return Ok(provider),
        Asked::Gone(gone) => gone,
    };
    let failure = |gone: &Gone| Failure {
        exit: gone.exit,
        message: format!("{}, and your settings name {named}. {}", gone.what, gone.help),
    };
    if !reads_first {
        return Err(failure(&gone));
    }
    let said = format!("{}, so this session uses {DEFAULT_MODEL}", gone.what);
    let provider = match gone.blink {
        Some(blink) => Provider { model: DEFAULT_MODEL.into(), ..blink },
        // Without any sign-in, the key of what was chosen is what is missing.
        None => connect(cli, config, DEFAULT_MODEL, notes).await.map_err(|_| failure(&gone))?,
    };
    notes.speak_up(said);
    Ok(Provider { is_stand_in: true, ..provider })
}

async fn ask_chosen(cli: &RunArgs, config: &Config, named: &str, notes: &Notes) -> Result<Asked, Failure> {
    let other = named.split_once(':').map(|(name, _)| name);
    let other = other.filter(|name| *name != BLINK && !name.contains('/'));
    let gone = |name: &str, help: String, exit| {
        let what = format!("{name} isn't connected any more");
        Ok(Asked::Gone(Gone { what, help, exit, blink: None }))
    };
    if let Some(name) = other
        && other_provider(config, name).is_none()
        && own_providers::complaint(config, name).is_none()
    {
        let help = format!("Set up `providers.{name}` again, or use another model with `--model`.");
        return gone(name, help, Exit::Usage);
    }
    let provider = match (connect(cli, config, named, notes).await, other) {
        (Err(failure), Some(name)) if failure.exit == Exit::SignIn => {
            return gone(name, failure.message, Exit::SignIn);
        }
        (done, _) => done?,
    };
    look_for_new(&provider.client, &provider.model).await;
    let is_own = own_models::settings(config, &provider.name).contains_key(&provider.model);
    if provider.name != BLINK || is_own {
        return Ok(Asked::Answers(provider));
    }
    Ok(match not_there(&provider.client, &provider.model) {
        None => Asked::Answers(provider),
        Some(near) => Asked::Gone(Gone {
            what: format!("Blink doesn't have {} any more", provider.model),
            help: format!("{near}Use another model with `--model`."),
            exit: Exit::Usage,
            blink: Some(provider),
        }),
    })
}

/// Whether the company lets this model answer.
fn allowed(config: &Config, provider: &Provider) -> Result<(), Failure> {
    config.policy().model(&provider.name, provider.client.name_there(&provider.model)).map_err(usage)?;
    provider.client.retention_problem(&provider.model).map_or(Ok(()), |problem| Err(usage(problem)))
}

/// The model a session had before, or why it can't have it again.
async fn as_before(cli: &RunArgs, config: &Config, named: &str, notes: &Notes) -> Result<Provider, Failure> {
    match ask_chosen(cli, config, named, notes).await? {
        Asked::Answers(provider) => allowed(config, &provider).map(|()| provider),
        Asked::Gone(Gone { what, help, exit, .. }) => {
            Err(Failure { exit, message: format!("{what}. {help}") })
        }
    }
}

/// A session of 0.1.3 or before has a model and doesn't say whose. So it goes on with whoever answers today, as it did
/// then, and keeps its model when that provider has it. `None` when nobody can tell: then the one chosen today answers.
/// It never goes to another provider because of its name.
async fn still_there(config: &Config, provider: &Provider, model: &str) -> Result<Option<String>, Failure> {
    let Provider { name, client, .. } = provider;
    let model = if name == BLINK { client.full_name(model) } else { model.to_owned() };
    if model == provider.model {
        return Ok(None);
    }
    look_for(client, &model).await;
    let is_own = own_models::settings(config, name).contains_key(&model);
    if !is_own {
        if client.catalog().age().is_none() {
            return Ok(None);
        }
        if let Some(near) = not_there(client, &model) {
            let (whose, help) = (client.endpoint().title(), "Use another model with `--model`.");
            return Err(usage(format!("{whose} doesn't have it. {near}{help}")));
        }
    }
    config.policy().model(name, client.name_there(&model)).map_err(usage)?;
    client.retention_problem(&model).map_or(Ok(()), |problem| Err(usage(problem)))?;
    Ok(Some(model))
}

async fn who_answers(
    cli: &RunArgs,
    config: &Config,
    before: Option<&Before>,
    reads_first: bool,
    notes: &Notes,
    priced: &[String],
) -> Result<Provider, Failure> {
    let settings = config.settings();
    let named = settings.model.as_deref().unwrap_or(DEFAULT_MODEL);
    // What the company set beats what a session had.
    let is_company = config.origin("model").is_some_and(|origin| origin.level == Level::Company);
    let earlier =
        before.filter(|_| cli.model.is_none() && !is_company).and_then(|before| before.model(config));
    let (earlier, mut lost) = match earlier.filter(|earlier| earlier != named) {
        None => (None, None),
        Some(earlier) => match as_before(cli, config, &earlier, notes).await {
            Ok(provider) => (Some(provider), None),
            // Else what was said in it would go to somebody else, and nobody knew before.
            Err(Failure { exit, message }) if !reads_first => {
                let message = format!("This session had the model {earlier}. {message}");
                return Err(Failure { exit, message });
            }
            Err(failure) => (None, Some((earlier, failure.message))),
        },
    };
    let of_somebody = before
        .filter(|_| cli.model.is_none() && !is_company)
        .and_then(|before| before.model_of_somebody(config));
    let mut provider = match earlier {
        Some(provider) => provider,
        None => connect_to_model(cli, config, reads_first, notes).await?,
    };
    if let Some(model) = of_somebody.filter(|_| !provider.is_stand_in) {
        match still_there(config, &provider, model).await {
            Ok(Some(model)) => provider.model = model,
            Ok(None) => {}
            Err(Failure { exit, message }) if !reads_first => {
                return Err(Failure {
                    exit,
                    message: format!("This session had the model {model}. {message}"),
                });
            }
            Err(failure) => lost = Some((model.to_owned(), failure.message)),
        }
        if provider.name != BLINK && lost.is_none() && notes.has_screen {
            notes.speak_up(format!("{} answers with {}", provider.client.endpoint().title(), provider.model));
        }
    }
    allowed(config, &provider)?;
    let is_stand_in = provider.is_stand_in || lost.is_some();
    let provider = Provider { is_stand_in, ..provider };
    if let Some((earlier, why)) = lost {
        notes.speak_up(format!("Not {earlier} as before, but {}: {why}", provider.model));
    }
    let client = &provider.client;
    // While the rest of the session gets ready and the person still types.
    client.open_early();
    let own = format!("{}:", provider.name);
    let others = priced.iter().map(|name| name.strip_prefix(&own).unwrap_or(name));
    let has_price = |name: &str| client.model(name).prices.is_some();
    let has_limit = settings.budget.session_usd.is_some() || !config.spending_limits().is_empty();
    if (has_limit || !priced.is_empty()) && !others.chain([provider.model.as_str()]).all(has_price) {
        // A limit in dollars needs the price. Without it the engine says so and stops.
        client.refresh_models().await.ok();
    } else {
        client.keep_models_fresh(MODELS_FRESH);
    }
    // On a new computer nobody knows yet which levels this model has, and the one that was named would be left out of
    // the first request without a word.
    let is_lost = |level| client.effort(&provider.model, Some(level)).level().is_none();
    if provider.name == BLINK && client.catalog().age().is_none() && settings.effort.is_some_and(is_lost) {
        look_for(client, &provider.model).await;
    }
    Ok(provider)
}

/// The project, and the folders beside it. One that isn't there now is passed over and said: the same settings are for
/// other computers, too. One that was named for this run was looked for before.
pub fn roots(config: &Config, cwd: &Path, led: &Led, notes: &Notes) -> Vec<PathBuf> {
    let added = config.settings().permissions.additional_directories.iter();
    let added = added.filter_map(|folder| {
        led.leads_to(&config.paths().resolve(&config.project().cwd, folder))?;
        let place = config.paths().resolve(cwd, folder);
        if place.is_dir() {
            return Some(place);
        }
        notes.set_up(format!(
            "The folder {folder} in `permissions.additionalDirectories` isn't there, so it isn't open."
        ));
        None
    });
    [config.project().root.clone(), cwd.to_owned()].into_iter().chain(added).collect()
}
