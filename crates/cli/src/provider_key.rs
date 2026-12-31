//! `blinkcode login openai`: the key of a provider other than Blink.

use std::{
    collections::BTreeMap,
    io::{self, IsTerminal, Read},
    sync::{Mutex, PoisonError},
};

use blinkcode_account::{Environment, ProviderKeyError, ProviderKeys, usual_variable};
use blinkcode_config::Paths;
use blinkcode_protocol::Secret;

use crate::{
    account::{Failure, Here},
    exit::Exit,
    out,
    secret_field::{Input, SecretField},
};

pub const NOT_A_KEY: &str = "A key is one word without spaces. Copy it again.";

/// The name of the file for people without a keychain.
pub const FILE: &str = "provider-keys.json";

/// The saved keys. Their file lies in the data folder, which no command of a model can see. It was
/// beside the settings before, and is moved from there. The words say why that did not work.
pub fn saved(environment: &Environment, paths: &Paths) -> (ProviderKeys, Option<String>) {
    let keys = ProviderKeys::new(environment.clone(), paths.data.join(FILE));
    let trouble = keys.take_over(&paths.config.join(FILE)).err();
    (keys, trouble.map(|error| format!("Saved keys could not be moved to {}: {error}", paths.data.display())))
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
    let (keys, trouble) = saved(&here.environment, here.config.paths());
    trouble.iter().for_each(|words| out::note(words));
    keys
}

pub async fn save(here: &Here, provider: &str, from_pipe: bool, in_file: bool) -> Result<Exit, Failure> {
    here.config.policy().provider(provider)?;
    ProviderKeys::check_name(provider)?;
    let key = if from_pipe { Some(from_input()?) } else { typed(provider).await? };
    let Some(key) = key else {
        out::error("Cancelled. Nothing was changed.");
        return Ok(Exit::Failed);
    };
    let keys = keys(here);
    if in_file {
        keys.save_in_file(provider, &key)?;
        out::line(&format!("Saved the key for {provider} in a file only you can read."));
    } else {
        match keys.save_in_keychain(provider, &key).await {
            Ok(()) => out::line(&format!("Saved the key for {provider} in the system keychain.")),
            Err(error @ (ProviderKeyError::Keychain(_) | ProviderKeyError::NotKept)) => {
                let words =
                    format!("{error}\nTo keep it in a private file: blinkcode login {provider} --in-file");
                return Err(Failure::new(words, Exit::Failed));
            }
            Err(error) => return Err(error.into()),
        }
    }
    let variable = usual_variable(provider);
    if here.environment.get(&variable).is_some() {
        out::note(&format!("{variable} is set and wins over the saved key."));
    }
    Ok(Exit::Done)
}

pub async fn forget(here: &Here, provider: &str) -> Result<Exit, Failure> {
    keys(here).forget(provider).await?;
    out::line(&format!("Forgot the key for {provider}. It still works until you delete it at {provider}."));
    let variable = usual_variable(provider);
    if here.environment.get(&variable).is_some() {
        out::note(&format!("{variable} is still set, and its key is used."));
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
    let mut field = SecretField::open(&format!("Paste your {provider} key. It is not shown."))?;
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
