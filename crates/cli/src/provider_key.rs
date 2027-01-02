//! `blinkcode login openai`: the key of a provider other than Blink.

use std::{
    collections::BTreeMap,
    ffi::OsStr,
    io::{self, IsTerminal, Read},
    path::Path,
    sync::{Arc, LazyLock, Mutex, PoisonError},
};

use blinkcode_account::{
    Environment, Looked, ProviderKey, ProviderKeyError, ProviderKeySource, ProviderKeys, Wanted,
    usual_variable,
};
use blinkcode_config::{Config, Edit, Level};
use blinkcode_models::{Endpoint, Key, Renews};
use blinkcode_protocol::Secret;
use serde_json::json;
use url::Url;

use crate::{
    account::{Failure, Here},
    exit::Exit,
    first, out,
    provider_check::{models_with, to_begin},
    secret_field::{Input, SecretField},
    session::{complaint, other_provider},
};

pub const NOT_A_KEY: &str = "Keys can't contain spaces. Copy the key again.";

/// What to do with the key of a provider that we have never heard of.
const ANOTHER: &str = "For another provider, set its name and `baseUrl` under `providers` in your settings \
     first. Then: blinkcode login NAME";

/// The name of the file for people without a keychain.
pub const FILE: &str = "provider-keys.json";

/// What was read of them so far. Sessions, lists and pages of this program share it.
static LOOKED: LazyLock<Arc<Looked>> = LazyLock::new(Arc::default);

/// A list is fetched once more: keys may have been saved and removed in other windows.
pub async fn look_again() {
    LOOKED.again().await;
}

/// The saved keys. Their file lies in the data folder, which no command of a model can see. It was
/// beside the settings before, and is moved from there. The words say why that did not work.
pub fn saved(environment: &Environment, config: &Config) -> (ProviderKeys, Option<String>) {
    let (paths, before) = (config.paths(), config.clone());
    let is_at = move |provider: &str, home: &Url| {
        // What can't be read now says nothing about where a key may go.
        let Ok(new) = before.reload() else { return false };
        let now = other_provider(new.as_ref().unwrap_or(&before), provider);
        let place = now.and_then(|one| one.base_url.parse::<Url>().ok());
        place.is_some_and(|place| place.origin() == home.origin())
    };
    let keys = ProviderKeys::new(environment.clone(), paths.data.join(FILE), is_at);
    let keys = keys.sharing(&LOOKED, Wanted::Now);
    let trouble = keys.take_over(&paths.config.join(FILE)).err();
    (keys, trouble.map(|error| format!("Couldn't move saved keys to {}: {error}", paths.data.display())))
}

/// Keys that were pasted where no keychain keeps them. They are gone with the program.
static IN_THIS_RUN: Mutex<BTreeMap<String, Secret>> = Mutex::new(BTreeMap::new());

pub fn use_in_this_run(provider: &str, key: Secret) {
    IN_THIS_RUN.lock().unwrap_or_else(PoisonError::into_inner).insert(provider.into(), key);
}

pub fn of_this_run(provider: &str) -> Option<Secret> {
    IN_THIS_RUN.lock().unwrap_or_else(PoisonError::into_inner).get(provider).cloned()
}

pub async fn keep(here: &Here, provider: &str, key: &Secret) -> Result<(), ProviderKeyError> {
    keys(here).save_in_keychain(provider, key).await
}

fn keys(here: &Here) -> ProviderKeys {
    let (keys, trouble) = saved(&here.environment, &here.config);
    trouble.iter().for_each(|words| out::note(words));
    keys
}

/// What a model of another provider is asked with.
pub struct Found {
    /// `None` where none is needed.
    pub key: Option<Secret>,
    /// `OPENAI_API_KEY`, `keychain`, `file` and so on.
    pub source: String,
    /// Something to say once, such as that the keychain did not answer.
    pub note: Option<String>,
    /// Where it is saved, for when it was refused.
    pub reads: Option<Renews>,
}

/// The source of a key that nobody asks for.
pub const NONE_NEEDED: &str = "none needed";

impl Found {
    fn new(key: Secret, source: impl Into<String>) -> Self {
        Self { key: Some(key), source: source.into(), note: None, reads: None }
    }

    /// Behind the name of the key, in the middle of a sentence.
    pub fn place(&self) -> String {
        match &*self.source {
            "keychain" => "saved in the system keychain".into(),
            "file" => "saved in a file only you can read".into(),
            variable => format!("from {variable}"),
        }
    }
}

/// The key for a provider: a variable, else what was pasted or saved.
pub async fn of(
    config: &Config,
    environment: &Environment,
    endpoint: &Endpoint,
    wanted: Wanted,
) -> Result<Found, Failure> {
    let none = |source: &str| Ok(Found { key: None, source: source.into(), note: None, reads: None });
    let none_needed = || none(NONE_NEEDED);
    let variables = match &endpoint.key {
        Key::Env(variables) => variables.as_slice(),
        // The client asks the command itself, whenever it needs the key.
        Key::Command(_) => return none("apiKeyHelper"),
        // An address of the person's own: it may want a key, and then they have saved one.
        Key::None if Endpoint::preset(&endpoint.id).is_none() => &[],
        _ => return none_needed(),
    };
    for name in variables {
        if let Some(key) = environment.get(name) {
            return Ok(Found::new(Secret::new(key), name));
        }
    }
    if let Some(key) = of_this_run(&endpoint.id) {
        return Ok(Found::new(key, "what you pasted"));
    }
    let home = endpoint.base_url.parse().map_err(|error| {
        Failure::new(format!("The address of {} can't be used: {error}", endpoint.title()), Exit::Usage)
    })?;
    let (saved, _) = saved(environment, config);
    let saved = saved.sharing(&LOOKED, wanted);
    match saved.get(&endpoint.id, &ProviderKeySource::Auto, &home).await {
        Ok(key) => {
            let found = Found { note: key.note.clone(), ..Found::new(key.secret().clone(), &*key.source) };
            let saved = saved.sharing(&LOOKED, Wanted::Now);
            Ok(Found { reads: Some(reads_again(saved, endpoint.id.clone(), key, home)), ..found })
        }
        // It may need none. Then it works, and otherwise this says why it doesn't.
        Err(ProviderKeyError::Unread { why, .. }) if variables.is_empty() => {
            let note =
                format!("System keychain unavailable: {why}. Asking {} without a key.", endpoint.title());
            Ok(Found { note: Some(note), ..none_needed()? })
        }
        Err(error @ (ProviderKeyError::BlinkKey(_) | ProviderKeyError::Moved(_))) => {
            Err(Failure::new(error.to_string(), Exit::SignIn))
        }
        Err(_) if variables.is_empty() => none_needed(),
        Err(error) => Err(Failure::new(error.to_string(), Exit::SignIn)),
    }
}

/// Every provider whose key is saved on this computer, in the order of our list. None of the keys is read for it.
pub async fn who_is_saved(config: &Config) -> Vec<Endpoint> {
    let own = config.settings().providers.keys().map(String::as_str);
    let known = first::providers().map(|one| one.id.as_str());
    let mut names: Vec<&str> = known.collect();
    names.extend(own.filter(|name| Endpoint::preset(name).is_none()));
    names.retain(|name| config.policy().provider(name).is_ok() && other_provider(config, name).is_some());
    let (keys, _) = saved(&Environment::default(), config);
    let there = keys.sharing(&LOOKED, Wanted::ForList).saved(&names).await;
    there.iter().filter_map(|name| other_provider(config, name)).collect()
}

/// The key that is saved for this provider, whatever a variable says.
pub async fn read_saved(config: &Config, endpoint: &Endpoint) -> Option<Found> {
    let (keys, _) = saved(&Environment::default(), config);
    let home = endpoint.base_url.parse::<Url>().ok()?;
    let key = keys.get(&endpoint.id, &ProviderKeySource::Auto, &home).await.ok()?;
    Some(Found::new(key.secret().clone(), key.source))
}

/// For a client whose saved key was refused: somebody may have saved another one meanwhile, here or in another window.
fn reads_again(keys: ProviderKeys, provider: String, key: ProviderKey, home: Url) -> Renews {
    let (keys, last) = (Arc::new(keys), Arc::new(tokio::sync::Mutex::new(key)));
    Arc::new(move |_| {
        let (keys, last, provider, home) =
            (Arc::clone(&keys), Arc::clone(&last), provider.clone(), home.clone());
        Box::pin(async move {
            let mut last = last.lock().await;
            keys.refused(&provider, &last).await;
            let now = keys.get(&provider, &ProviderKeySource::Auto, &home).await;
            let now = now.map_err(|error| error.to_string())?;
            *last = now;
            Ok(last.secret().clone())
        })
    })
}

pub async fn save(here: &Here, provider: &str, from_pipe: bool, in_file: bool) -> Result<Exit, Failure> {
    here.config.policy().provider(provider)?;
    ProviderKeys::check_name(provider)?;
    let endpoint = other_provider(&here.config, provider).ok_or_else(|| nobody(&here.config, provider))?;
    let key = if from_pipe { Some(from_input()?) } else { typed(provider).await? };
    let Some(key) = key else {
        out::error("Canceled. Nothing changed.");
        return Ok(Exit::Failed);
    };
    if !from_pipe {
        out::note(&format!("Asking {} whether this key works …", endpoint.title()));
    }
    let models = match models_with(&endpoint, &key).await {
        Ok(models) => models,
        Err(problem) if problem.is_refused => {
            return Err(Failure::new(format!("{}\nNothing was saved.", problem.words), Exit::SignIn));
        }
        // It may well be right, and a network that is gone must not lose it.
        Err(problem) => {
            out::note(&format!("Couldn't check the key. {}", problem.words));
            Vec::new()
        }
    };
    let keys = keys(here);
    if in_file {
        keys.save_in_file(provider, &key)?;
        out::line(&format!("Saved your {provider} key in a file only you can read"));
    } else {
        match keys.save_in_keychain(provider, &key).await {
            Ok(()) => out::line(&format!("Saved your {provider} key in the system keychain")),
            Err(error @ (ProviderKeyError::Keychain(_) | ProviderKeyError::NotKept)) => {
                let words = format!(
                    "{error}\nTo keep it in a private file: blinkcode login {provider} --save-in-file"
                );
                return Err(Failure::new(words, Exit::Failed));
            }
            Err(error) => return Err(error.into()),
        }
    }
    let variable = usual_variable(provider);
    if here.environment.get(&variable).is_some() {
        out::note(&format!("{variable} overrides the saved key"));
    }
    if let Some(model) = to_begin(provider, &models) {
        begin_with(here, &format!("{provider}:{model}"))?;
    }
    Ok(Exit::Done)
}

/// Somebody has written the key, or the file it is in, behind the name of the provider. It isn't repeated: most often
/// it is the key.
pub fn misplaced(provider: &str, given: &OsStr, in_file: bool) -> Failure {
    let more = if in_file { " --save-in-file" } else { "" };
    let paste = format!("blinkcode login {provider}{more}");
    if !Path::new(given).is_file() {
        return in_a_command(&paste);
    }
    let file = in_a_shell(&given.to_string_lossy());
    let line = if cfg!(windows) {
        format!("type {file} | {paste} --with-key")
    } else {
        format!("{paste} --with-key < {file}")
    };
    Failure::new(format!("To read the key from this file: {line}"), Exit::Usage)
}

/// `paste` is the command that asks for it.
pub fn in_a_command(paste: &str) -> Failure {
    let words = format!(
        "Don't write a key into a command: your shell keeps it in its history. Paste it instead, which nobody \
         sees: {paste}"
    );
    Failure::new(words, Exit::Usage)
}

/// As one word of a command.
fn in_a_shell(text: &str) -> String {
    let is_plain = |c: char| c.is_alphanumeric() || "/\\.:_-~".contains(c);
    if text.chars().all(is_plain) {
        text.to_owned()
    } else if cfg!(windows) {
        format!("\"{text}\"")
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

/// Whoever has no other model yet begins with this one, as after a paste on the first page.
fn begin_with(here: &Here, model: &str) -> Result<(), Failure> {
    if here.config.settings().model.is_none() && here.is_signed_out() {
        here.config.write(Level::User, &[Edit::Set(vec!["model".into()], json!(model))])?;
        out::line(&format!("New sessions use {model}. /model changes it at any time."));
    } else {
        out::line(&format!("To use it: blinkcode --model {model}"));
    }
    Ok(())
}

fn nobody(config: &Config, provider: &str) -> Failure {
    let words = complaint(config, provider).unwrap_or_else(|| {
        let known: Vec<_> = first::providers().map(|one| one.id.as_str()).collect();
        format!("There is no provider \"{provider}\". Use one of these: {}.\n{ANOTHER}", known.join(", "))
    });
    Failure::new(words, Exit::Usage)
}

pub async fn forget(here: &Here, provider: &str) -> Result<Exit, Failure> {
    keys(here).forget(provider).await?;
    out::line(&format!(
        "Removed your saved {provider} key. It still works until you delete it at {provider}."
    ));
    let variable = usual_variable(provider);
    if here.environment.get(&variable).is_some() {
        out::note(&format!("Blink Code still uses the key in {variable}"));
    }
    Ok(Exit::Done)
}

fn from_input() -> Result<Secret, Failure> {
    let mut text = String::new();
    io::stdin().take(64 * 1024).read_to_string(&mut text)?;
    one_word(&text).ok_or_else(|| Failure::new(NOT_A_KEY, Exit::Failed))
}

async fn typed(provider: &str) -> Result<Option<Secret>, Failure> {
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        let words =
            format!("Give the key through a pipe: printenv KEY | blinkcode login {provider} --with-key");
        return Err(Failure::new(words, Exit::Usage));
    }
    let mut field = SecretField::open(&format!("Paste your {provider} key. It stays hidden."))?;
    loop {
        match field.next().await {
            Input::Cancel => return Ok(None),
            Input::Text(text) => match one_word(&text) {
                Some(key) => return Ok(Some(key)),
                None => field.say(NOT_A_KEY),
            },
        }
    }
}

pub fn one_word(text: &str) -> Option<Secret> {
    let text = text.trim();
    let plain = !text.is_empty() && !text.contains(|c: char| c.is_whitespace() || c.is_control());
    plain.then(|| Secret::new(text))
}
