//! Whose key pays at Blink. Only this place decides it.

use std::{
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use blinkcode_account::{
    ActiveProfile, ChosenKey, Environment, KeyRequest, KeySource, NoKey, PastedKeyProblem, Profiles,
    choose_key, clean_pasted_key,
};
use blinkcode_config::{Config, Level};
use blinkcode_models::{PrintedKey, Renews};
use blinkcode_protocol::Secret;

use crate::session::printed::{Later, print};

const HELPER: &str = "apiKeyHelper";
const PATIENCE: Duration = Duration::from_secs(30);

/// All sessions of this program share one run of the command.
static PRINTED: PrintedKey = PrintedKey::new();
static SAID: Mutex<Said> = Mutex::new(Said { signed_out: false, no_variable: false, no_helper: false });

/// What the person said about keys since this program began. It counts for all that comes after it, also for
/// another model and another session.
#[derive(Clone, Copy)]
struct Said {
    /// The command isn't asked any more.
    signed_out: bool,
    no_variable: bool,
    no_helper: bool,
}

fn said() -> Said {
    *SAID.lock().unwrap_or_else(PoisonError::into_inner)
}

fn say(change: impl FnOnce(&mut Said)) {
    change(&mut SAID.lock().unwrap_or_else(PoisonError::into_inner));
}

#[derive(Debug, Clone)]
pub enum Chosen {
    Key(ChosenKey),
    /// The command in `apiKeyHelper`, which runs when a request needs the key.
    Helper,
}

impl Chosen {
    pub fn source(&self) -> KeySource {
        match self {
            Self::Key(chosen) => chosen.source.clone(),
            Self::Helper => KeySource::Helper,
        }
    }

    /// Known only when a saved sign-in says so.
    pub fn workspace_id(&self) -> Option<&str> {
        match self {
            Self::Key(chosen) => chosen.workspace_id.as_deref(),
            Self::Helper => None,
        }
    }
}

/// Who pays, without running anything. `profile` is the one that was named for this run.
pub fn chosen(config: &Config, profile: Option<&str>) -> Result<Chosen, NoKey> {
    match helper(config) {
        Some(_) if said().signed_out => Err(NoKey::SignedOut),
        Some(_) => Ok(Chosen::Helper),
        None => choose(config, profile, None).map(Chosen::Key),
    }
}

/// The key itself, for a command that needs it at once.
pub async fn key(config: &Config, profile: Option<&str>) -> Result<ChosenKey, NoKey> {
    match (chosen(config, profile)?, helper(config)) {
        (Chosen::Helper, Some(line)) => {
            let printed = printed(config, line, false).await.map_err(NoKey::Helper)?;
            choose(config, profile, Some(printed.expose().to_owned()))
        }
        (Chosen::Key(chosen), _) => Ok(chosen),
        (Chosen::Helper, None) => Err(NoKey::SignedOut),
    }
}

/// For a client that asks the command again when its key is too old or refused.
pub fn renews(config: &Config, later: &Later) -> Renews {
    let (first, later) = (Arc::new(config.clone()), later.clone());
    Arc::new(move |was_refused| {
        let now = later.now().filter(|now| helper(now).is_some());
        let config = now.unwrap_or_else(|| Arc::clone(&first));
        Box::pin(async move {
            let line = config.settings().api_key_helper.as_deref().unwrap_or_default();
            let printed = printed(&config, line, was_refused).await;
            printed.map_err(|why| NoKey::Helper(why).to_string())
        })
    })
}

/// Nobody is signed in to Blink, and no key of it is set.
pub fn is_signed_out(config: &Config, profile: Option<&str>) -> bool {
    matches!(chosen(config, profile), Err(NoKey::SignedOut))
}

/// The command of the company gives the key, and no sign-in of the person's own takes its place.
pub fn is_of_the_company(config: &Config) -> bool {
    helper(config).is_some() && config.origin(HELPER).is_some_and(|origin| origin.level == Level::Company)
}

/// Why nobody can sign in here.
pub fn refusal(config: &Config) -> Option<String> {
    let again = if said().signed_out { " Start Blink Code again to use it." } else { "" };
    is_of_the_company(config).then(|| format!("Your company gives the key with `apiKeyHelper`.{again}"))
}

/// From now on the command isn't asked any more, in no session of this program. `false` when there is none.
pub fn sign_out(config: &Config) -> bool {
    let has_one = helper(config).is_some();
    say(|said| said.signed_out |= has_one);
    has_one
}

/// A sign-in was saved. After a sign-out it pays, and not the command that was signed out of.
pub fn signed_in(config: &Config) {
    if is_of_the_company(config) {
        return;
    }
    say(|said| {
        said.no_helper |= said.signed_out;
        said.signed_out = false;
    });
}

/// The person wants this one not to count any more.
pub fn pass_over(source: &KeySource) {
    say(|said| match source {
        KeySource::Variable => said.no_variable = true,
        KeySource::Helper => (said.no_helper, said.signed_out) = (true, false),
        KeySource::CommandLine | KeySource::Profile(_) => {}
    });
}

/// What counts more than any saved sign-in, for whoever just changed one.
pub struct Winner {
    pub name: &'static str,
    remedy: Option<&'static str>,
}

impl Winner {
    pub fn of(config: &Config) -> Option<Self> {
        if environment().get("BLINK_API_KEY").is_some() {
            return Some(Self { name: "BLINK_API_KEY", remedy: Some("Unset it") });
        }
        helper(config)?;
        let remedy = (!is_of_the_company(config)).then_some("Take it out of your settings");
        Some(Self { name: "`apiKeyHelper`", remedy })
    }

    /// ` Unset it to …`, or nothing when that isn't up to the person.
    pub fn way(&self, to: &str) -> String {
        self.remedy.map(|remedy| format!(" {remedy} to {to}.")).unwrap_or_default()
    }
}

fn environment() -> Environment {
    if said().no_variable { Environment::default() } else { Environment::of_this_process() }
}

/// The command, where nothing before it counts.
fn helper(config: &Config) -> Option<&str> {
    let line = config.settings().api_key_helper.as_deref().filter(|line| !line.trim().is_empty())?;
    (!said().no_helper && environment().get("BLINK_API_KEY").is_none()).then_some(line)
}

fn choose(config: &Config, profile: Option<&str>, printed: Option<String>) -> Result<ChosenKey, NoKey> {
    let active = ActiveProfile::at(config.paths().data.join("profile")).get()?;
    let request = KeyRequest { key: None, profile: profile.map(str::to_owned), active, printed };
    choose_key(&request, &environment(), &Profiles::of_this_person()?)
}

async fn printed(config: &Config, line: &str, was_refused: bool) -> Result<Secret, String> {
    // The same words can mean another script in another project.
    let by = format!("{}\n{line}", config.project().root.display());
    let print = async {
        let printed = tokio::time::timeout(PATIENCE, print(config, HELPER, line)).await;
        printed.map_err(|_| "the command timed out after 30 s")?
    };
    let key = PRINTED.get(&by, config.settings().api_key_helper_ttl_ms, was_refused, print).await?;
    clean_pasted_key(key.expose()).map_err(|problem| match problem {
        PastedKeyProblem::WrongKind(what) => format!("{what} can't run models"),
        _ => "a Blink key starts with blnk_ak_".into(),
    })
}
