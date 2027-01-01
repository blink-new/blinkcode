//! `blinkcode connect`: models of a server of one's own. At a terminal it asks on pages, and with a name or a
//! model in the command it asks nobody.

pub mod address;
pub mod curl;
pub mod own;
pub mod proxy;
mod shell;

use std::io::{IsTerminal, Read, stderr, stdin, stdout};

use blinkcode_account::{ProviderKeyError, ProviderKeys};
use blinkcode_config::{Edit, Level};
use blinkcode_models::{
    Endpoint,
    look::{Kind, look_at},
};
use blinkcode_net::Net;
use serde_json::json;
use url::Url;

use crate::{
    account::{self, Failure, Here},
    exit::Exit,
    first::{self, Went},
    interactive, out, provider_key,
};
use address::Wrong;
use curl::{Example, Key, Shown};
use own::{Chosen, Own, name_for, read_tokens};

/// More than any example, and less than a file that was given by mistake.
const MOST_OF_AN_EXAMPLE: u64 = 1024 * 1024;

const EXAMPLES: &str = "Examples:
  blinkcode connect                               Asks where your server is
  blinkcode connect localhost:8000                Any server that speaks like OpenAI or Anthropic
  printenv KEY | blinkcode connect https://llm.example.com --name llm --model qwen3 --with-key
  blinkcode connect curl https://llm.example.com/v1/chat/completions -H \"Authorization: Bearer $KEY\" …
  blinkcode connect - < example.txt               A curl example from the documentation of your server
  blinkcode connect --remove llm                  Forgets it, and its key";

#[derive(clap::Args)]
#[command(after_help = EXAMPLES)]
pub struct Arguments {
    /// The address of your server, such as `https://llm.example.com/v1`, the name of one you have connected, or `-` to
    /// read a curl example from standard input
    #[arg(value_name = "ADDRESS")]
    address: Option<String>,
    /// What to call it, for `--model NAME:MODEL`
    #[arg(long, value_name = "NAME")]
    name: Option<String>,
    /// Use this model of it. Write it again for each further one
    #[arg(long, value_name = "MODEL")]
    model: Vec<String>,
    /// How much these models can read at once, such as `32k`, where the server doesn't say it
    #[arg(long, value_name = "TOKENS", requires = "model", value_parser = tokens)]
    context: Option<u64>,
    /// Read the key from standard input
    #[arg(long)]
    with_key: bool,
    /// The variable that holds the key, when it isn't to be saved
    #[arg(long, value_name = "VARIABLE", conflicts_with = "with_key")]
    key_env: Option<String>,
    /// Save the key in a file only you can read, for a computer without a keychain
    #[arg(long)]
    save_in_file: bool,
    /// Take a server out of your settings, and forget its key
    #[arg(long, value_name = "NAME", conflicts_with = "address")]
    remove: Option<String>,
    #[command(subcommand)]
    example: Option<Words>,
}

#[derive(clap::Subcommand)]
enum Words {
    /// A curl example from the documentation of your server, as it stands there
    #[command(disable_help_flag = true)]
    Curl {
        #[arg(value_name = "THE REST OF IT", trailing_var_arg = true, allow_hyphen_values = true)]
        words: Vec<String>,
    },
}

fn tokens(text: &str) -> Result<u64, String> {
    read_tokens(text).ok_or_else(|| "write it like 32k, 1M or 32768".into())
}

pub fn run(arguments: Arguments) -> Exit {
    let can_ask = stdin().is_terminal() && stdout().is_terminal() && stderr().is_terminal();
    let is_said = arguments.name.is_some()
        || !arguments.model.is_empty()
        || arguments.key_env.is_some()
        || arguments.with_key
        || arguments.save_in_file;
    account::run(|here| async move {
        if let Some(name) = &arguments.remove {
            return remove(&here, name).await;
        }
        let asks_nobody = is_said || !can_ask;
        let folder = std::env::current_dir()?;
        let pages = || interactive::entrance(&folder);
        let wrong = |words: String| Failure::new(format!("{words}\nNothing was changed."), Exit::Usage);
        match (&arguments.example, &arguments.address) {
            (Some(Words::Curl { words }), _) => {
                let example = Example::of_words(words, &here.environment);
                if asks_nobody {
                    return without_questions(&here, example.map_err(wrong)?, &arguments).await;
                }
                went(&here, first::connect_example(&here, &pages(), example).await?)
            }
            (None, Some(from)) if from == "-" => {
                if arguments.with_key {
                    return Err(wrong(
                        "Standard input has the example, so the key can't come from there.".into(),
                    ));
                }
                let mut text = String::new();
                stdin().take(MOST_OF_AN_EXAMPLE).read_to_string(&mut text)?;
                let example = Example::read(&text, &here.environment).map_err(wrong)?;
                without_questions(&here, example, &arguments).await
            }
            (None, Some(address)) if asks_nobody => {
                let example = Example::at(plain_address(address)?);
                without_questions(&here, example, &arguments).await
            }
            (None, None) if asks_nobody => {
                let words = "Name the address of your server: blinkcode connect https://llm.example.com/v1";
                Err(Failure::new(words, Exit::Usage))
            }
            (None, address) => {
                let address = address.clone();
                went(&here, first::connect_server(&here, &pages(), address).await?)
            }
        }
    })
}

fn went(here: &Here, went: Went) -> Result<Exit, Failure> {
    match went {
        Went::To(model) => begin_with(here, &model)?,
        Went::Said(words) => out::line(&words),
        Went::Nowhere => {
            out::note("Nothing was changed.");
            return Ok(Exit::Failed);
        }
    }
    Ok(Exit::Done)
}

fn plain_address(address: &str) -> Result<Url, Failure> {
    address::read(address).map_err(|wrong| {
        let words = match wrong {
            Wrong::NoAddress(words) => words,
            Wrong::HasKey { rest, place } => format!(
                "This address has a key in {place}, and your settings are plain text. Leave it out, and give the key \
                 through a pipe: printenv KEY | blinkcode connect '{rest}' --with-key"
            ),
        };
        Failure::new(format!("{words}\nNothing was changed."), Exit::Usage)
    })
}

/// New sessions start with it only where nobody has chosen another one.
fn begin_with(here: &Here, model: &str) -> Result<(), Failure> {
    if here.config.settings().model.is_none() && here.is_signed_out() {
        here.config.write(Level::User, &[Edit::Set(vec!["model".into()], json!(model))])?;
        out::line(&format!("New sessions use {}. /model changes it at any time.", shown(model)));
    } else {
        out::line(&format!("To use it: blinkcode --model {}", shown(model)));
    }
    Ok(())
}

/// Names of models come from a server that nobody knows.
pub fn shown(text: &str) -> String {
    blinkcode_tui::exact(text).into_owned()
}

async fn without_questions(here: &Here, example: Example, arguments: &Arguments) -> Result<Exit, Failure> {
    let address = example.address.as_str();
    if arguments.name.is_none()
        && let Some(known) = known(&example.address)
    {
        let id = if known.id == "blink" { "" } else { known.id.as_str() };
        let words = format!("{} needs no address. Save its key: blinkcode login {id}", known.title());
        return Err(Failure::new(words.trim_end(), Exit::Usage));
    }
    let name = arguments.name.clone().unwrap_or_else(|| name_for(&example.address, &here.config));
    may_be_called(here, &name).map_err(|words| Failure::new(words, Exit::Usage))?;
    // Before anything is sent.
    here.config.policy().provider(&name)?;
    let of_example = match &example.key {
        Key::Variable(name) => Some(name.clone()),
        _ => None,
    };
    let variable = arguments.key_env.clone().or(of_example).filter(|_| !arguments.with_key);
    let key = match (&variable, &example.key) {
        _ if arguments.with_key => Some(provider_key::from_input()?),
        (Some(name), _) => {
            let key = here.environment.get(name).and_then(provider_key::one_word);
            Some(key.ok_or_else(|| Failure::new(format!("{name} isn't set."), Exit::SignIn))?)
        }
        (None, Key::Given(key)) => Some(
            provider_key::one_word(key.expose())
                .ok_or_else(|| Failure::new(provider_key::NOT_A_KEY, Exit::Usage))?,
        ),
        (None, _) => None,
    };
    if key.as_ref().is_some_and(|key| key.expose().starts_with("blnk_")) {
        return Err(ProviderKeyError::BlinkKey(name).into());
    }
    let asked = example.asked(key.clone(), &here.environment);
    if example.key != Key::Unknown || !example.headers.is_empty() {
        let Shown { address, about, warnings } = example.shown(&here.environment);
        out::note(&format!("Asking {}, {}", shown(&address), shown(&about)));
        warnings.iter().for_each(|warning| out::note(&shown(warning)));
    }
    let seen = look_at(&asked, &Net::new(blinkcode_net::Settings::from_env())).await;
    let seen = seen.map_err(|trouble| {
        let more = match trouble.kind {
            Kind::NeedsKey => {
                format!("\nprintenv KEY | blinkcode connect {address} --name {name} --with-key")
            }
            _ => String::new(),
        };
        let exit = match trouble.kind {
            Kind::NeedsKey | Kind::WrongKey => Exit::SignIn,
            Kind::NoAddress => Exit::Usage,
            _ => Exit::Unavailable,
        };
        Failure::new(format!("{}{more}\nNothing was changed.", shown(&trouble.message)), exit)
    })?;
    let listed: Vec<&str> = seen.models.iter().map(|model| model.id.as_str()).collect();
    let mut models = arguments.model.clone();
    if models.is_empty() {
        models.extend(example.model.clone());
    }
    if models.is_empty() {
        let words = match &listed[..] {
            [] => "It doesn't say which models it has. Name one with --model".to_owned(),
            all => format!("Choose with --model: {}", shown(&all.join(", "))),
        };
        return Err(Failure::new(format!("{words}\nNothing was changed."), Exit::Usage));
    }
    let models = models.into_iter().map(|id| Chosen::named(id, arguments.context)).collect();
    let (headers, variable_of_it) = (example.headers.clone(), variable.clone());
    let mut own = Own { name: name.clone(), key_env: variable_of_it, models, headers, ..Own::default() };
    own.learn(&seen, key.is_some(), example.format);
    let wish = if arguments.save_in_file { Keep::InFile } else { Keep::OrFail };
    let place = save(here, &own, key.filter(|_| variable.is_none()), wish).await?;
    out::line(&connected(&own, place));
    example.notes.iter().for_each(|note| out::note(note));
    for model in own.models.iter().filter(|model| !listed.is_empty() && !listed.contains(&model.id.as_str()))
    {
        out::note(&format!("{} isn't in its list of models.", shown(&model.id)));
    }
    begin_with(here, &format!("{name}:{}", own.models[0].id))?;
    Ok(Exit::Done)
}

/// Where the key of a server is now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kept {
    NoKey,
    Keychain,
    File,
    /// This computer has no keychain. It counts until the program ends.
    Nowhere,
}

/// Where a key is to be kept.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Keep {
    InFile,
    /// In the keychain. Without one nothing is saved: a script that goes on without its key would only hear refusals.
    OrFail,
    /// In the keychain. Without one it counts until the program ends, and the person is told.
    OrTell,
}

/// The key first: an address in the settings whose key is lost would only bring refusals.
pub async fn save(
    here: &Here,
    own: &Own,
    key: Option<blinkcode_protocol::Secret>,
    wish: Keep,
) -> Result<Kept, Failure> {
    // One that was left by an older server of this name would go to this one.
    provider_key::drop_kept(here, &own.name).await?;
    let kept = match &key {
        None => Kept::NoKey,
        Some(key) => provider_key::keep_for(here, &own.name, key, wish == Keep::InFile).await?,
    };
    if kept == Kept::Nowhere && wish == Keep::OrFail {
        let words = "This computer has no keychain. To keep the key in a private file, add --save-in-file.\n\
             Nothing was changed.";
        return Err(Failure::new(words, Exit::Failed));
    }
    if let Err(error) = here.config.write(Level::User, &own.edits()) {
        if matches!(kept, Kept::Keychain | Kept::File) {
            // What can't be taken back was never kept.
            let _ = provider_key::drop_kept(here, &own.name).await;
        }
        return Err(error.into());
    }
    Ok(kept)
}

/// What is said once it is saved.
pub fn connected(own: &Own, kept: Kept) -> String {
    format!("{} is connected. It is saved in your settings{}", own.name, place_of(kept, &own.name))
}

/// The end of a sentence that says where its key is now.
pub fn place_of(kept: Kept, name: &str) -> String {
    match kept {
        Kept::NoKey => ".".into(),
        Kept::Keychain => ", its key in your keychain.".into(),
        Kept::File => ", its key in a file only you can read.".into(),
        Kept::Nowhere => format!(
            ". This computer has no keychain, so its key isn't saved. To save it: blinkcode login {name} --save-in-file"
        ),
    }
}

/// A provider that needs no address, because we know its own.
pub fn known(address: &Url) -> Option<&'static Endpoint> {
    Endpoint::presets().iter().find(|one| {
        let own = Url::parse(&one.base_url).ok();
        !one.is_local() && own.is_some_and(|own| own.host_str() == address.host_str())
    })
}

pub fn may_be_called(here: &Here, name: &str) -> Result<(), String> {
    ProviderKeys::check_name(name)
        .map_err(|_| "Use letters, digits, - and _ for the name, without spaces.".to_owned())?;
    if name == "blink" || Endpoint::preset(name).is_some() {
        return Err(format!("{name} is the name of a provider. Choose another one."));
    }
    if here.config.settings().providers.contains_key(name) {
        return Err(format!("You have a server called {name} already. Choose another name."));
    }
    here.config.policy().provider(name).map_err(|refused| refused.to_string())
}

async fn remove(here: &Here, name: &str) -> Result<Exit, Failure> {
    for line in take_out(here, name).await? {
        out::line(&line);
    }
    Ok(Exit::Done)
}

/// Out of the settings, and its key out of this computer. Gives what to say.
pub async fn take_out(here: &Here, name: &str) -> Result<Vec<String>, Failure> {
    let Some(own) = here.config.settings().providers.get(name) else {
        let names: Vec<&str> = here.config.settings().providers.keys().map(String::as_str).collect();
        let words = match &names[..] {
            [] => format!("There is no server called {name}. You have connected none."),
            all => format!("There is no server called {name}. You have: {}.", all.join(", ")),
        };
        return Err(Failure::new(words, Exit::Usage));
    };
    let has_variable = own.api_key_env.is_some() || own.api_key_helper.is_some();
    // A session that starts with a model of it could not begin any more.
    let is_of_it = |model: &str| model.split_once(':').is_some_and(|(provider, _)| provider == name);
    let was_usual = here.config.settings().model.as_deref().is_some_and(is_of_it);
    let mut edits = vec![Edit::Remove(vec!["providers".into(), name.into()])];
    if was_usual {
        edits.push(Edit::Remove(vec!["model".into()]));
    }
    let after = here.config.write(Level::User, &edits)?;
    if after.settings().providers.contains_key(name) {
        let words = format!("{name} is also set in a file that can't be changed from here.");
        return Err(Failure::new(words, Exit::Failed));
    }
    let key = if has_variable { "" } else { ", and its key from this computer" };
    let mut said = match provider_key::drop_kept(here, name).await {
        Ok(()) => vec![format!("Removed {name} from your settings{key}.")],
        Err(failure) => vec![format!("Removed {name} from your settings."), failure.words],
    };
    if was_usual {
        said.push("New sessions started with a model of it. They start with our choice again.".into());
    }
    Ok(said)
}
