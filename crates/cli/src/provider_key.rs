//! `blinkcode login openai`: the key of a provider other than Blink.

use std::io::{self, IsTerminal, Read};

use blinkcode_account::{Environment, ProviderKeyError, ProviderKeys, usual_variable};
use blinkcode_config::Paths;
use blinkcode_protocol::Secret;
use url::Url;

use crate::{
    account::{Failure, Here},
    exit::Exit,
    logout::Said,
    out,
    secret_field::{Input, SecretField},
    session::other_provider,
};

const NOT_A_KEY: &str = "A key is one word without spaces. Copy it again.";

/// The name of the file for people without a keychain.
pub const FILE: &str = "provider-keys.json";

/// The saved keys. Their file lies in the data folder, which no command of a model can see. It was
/// beside the settings before, and is moved from there. The words say why that did not work.
pub fn saved(environment: &Environment, paths: &Paths) -> (ProviderKeys, Option<String>) {
    let keys = ProviderKeys::new(environment.clone(), paths.data.join(FILE));
    let trouble = keys.take_over(&paths.config.join(FILE)).err();
    (keys, trouble.map(|error| format!("Saved keys could not be moved to {}: {error}", paths.data.display())))
}

pub async fn save(here: &Here, provider: &str, from_pipe: bool, in_file: bool) -> Result<Exit, Failure> {
    here.config.policy().provider(provider)?;
    ProviderKeys::check_name(provider)?;
    let key = if from_pipe { Some(from_input()?) } else { typed(provider).await? };
    let Some(key) = key else {
        out::error("Cancelled. Nothing was changed.");
        return Ok(Exit::Failed);
    };
    let home = other_provider(&here.config, provider).and_then(|endpoint| endpoint.base_url.parse().ok());
    let otherwise = format!("To keep it in a private file: blinkcode login {provider} --in-file");
    keep(here, provider, &key, in_file, home.as_ref(), &otherwise).await?;
    out::line(&if in_file {
        format!("Saved the key for {provider} in a file only you can read.")
    } else {
        format!("Saved the key for {provider} in the system keychain.")
    });
    let variable = usual_variable(provider);
    if here.environment.get(&variable).is_some() {
        out::note(&format!("{variable} is set and wins over the saved key."));
    }
    Ok(Exit::Done)
}

/// Saves a key for an address and says nothing when it worked. `otherwise` is the advice for a
/// computer without a keychain.
pub async fn keep(
    here: &Here,
    provider: &str,
    key: &Secret,
    in_file: bool,
    home: Option<&Url>,
    otherwise: &str,
) -> Result<(), Failure> {
    let (keys, _) = saved(&here.environment, here.config.paths());
    if in_file {
        return Ok(keys.save_in_file(provider, key, home)?);
    }
    keys.save_in_keychain(provider, key, home).await.map_err(|error| match error {
        ProviderKeyError::Keychain(_) | ProviderKeyError::NotKept => {
            Failure::new(format!("{error}\n{otherwise}"), Exit::Failed)
        }
        error => error.into(),
    })
}

pub async fn forget(here: &Here, provider: &str) -> Result<Said, Failure> {
    let (keys, trouble) = saved(&here.environment, here.config.paths());
    let mut said = Said { notes: trouble.into_iter().collect(), ..Said::default() };
    keys.forget(provider).await?;
    said.done
        .push(format!("Forgot the key for {provider}. It still works until you delete it at {provider}."));
    let variable = usual_variable(provider);
    if here.environment.get(&variable).is_some() {
        said.notes.push(format!("{variable} is still set, and its key is used."));
    }
    Ok(said)
}

pub fn from_input() -> Result<Secret, Failure> {
    let mut text = String::new();
    io::stdin().take(64 * 1024).read_to_string(&mut text)?;
    one_word(&text).ok_or_else(|| Failure::new(NOT_A_KEY, Exit::Failed))
}

pub async fn typed(provider: &str) -> Result<Option<Secret>, Failure> {
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        let words =
            format!("Give the key through a pipe: printenv KEY | blinkcode login {provider} --with-key");
        return Err(Failure::new(words, Exit::Usage));
    }
    out::note(&format!("Paste your {provider} key. It is not shown."));
    let mut field = SecretField::open()?;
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

fn one_word(text: &str) -> Option<Secret> {
    let text = text.trim();
    let plain = !text.is_empty() && !text.contains(|c: char| c.is_whitespace() || c.is_control());
    plain.then(|| Secret::new(text))
}
