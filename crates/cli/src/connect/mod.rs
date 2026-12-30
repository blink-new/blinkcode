//! `blinkcode connect`: use any provider of models, from what somebody has at hand.

pub mod attempt;
pub mod found;
mod key;
mod list;
pub mod look;
pub mod plan;
pub mod read;

use std::{
    io::{self, IsTerminal, Read},
    sync::Arc,
};

use blinkcode_account::usual_variable;
use blinkcode_config::{Edit, Level, Protocol};
use blinkcode_models::{
    Endpoint,
    look::{Kind, Trouble},
};
use serde_json::{Value, json};

use crate::{
    account::{self, Failure, Here},
    exit::Exit,
    logout::Said,
    out,
};
use attempt::{Attempt, endpoint};
use key::{Holder, Source};
use plan::Plan;

const EXAMPLES: &str = "Examples:
  blinkcode connect                          what is on this computer already
  blinkcode connect openrouter               a provider we know
  blinkcode connect https://llm.example.com  any address
  blinkcode connect curl https://…           a curl example, with these two words before it
  blinkcode connect - < lines.txt            a curl example, or settings of another tool";

/// A provider's name, an address or an example is enough. What is missing is asked for.
#[derive(clap::Args)]
#[command(after_help = EXAMPLES)]
pub struct Arguments {
    /// A provider's name, an address, or - to read an example from a pipe
    #[arg(value_name = "NAME OR ADDRESS")]
    what: Option<String>,
    /// Give it a name of your own, for --model
    #[arg(long, value_name = "NAME")]
    name: Option<String>,
    /// The variable that holds the key
    #[arg(long, value_name = "VARIABLE", conflicts_with = "with_key")]
    key_env: Option<String>,
    /// Read the key from a pipe: `printenv KEY | blinkcode connect acme --with-key`
    #[arg(long)]
    with_key: bool,
    /// Keep the key in a private file, for a computer without a keychain
    #[arg(long)]
    in_file: bool,
    /// The form of requests, if it is known: chat, responses or messages
    #[arg(long, value_name = "FORM", value_parser = form)]
    protocol: Option<Protocol>,
    /// Use this model of it from now on
    #[arg(long, value_name = "MODEL")]
    model: Option<String>,
    /// Show what would be saved, ask nobody and change nothing
    #[arg(long)]
    dry_run: bool,
    /// List the providers that are connected
    #[arg(long, conflicts_with_all = ["what", "test", "remove"])]
    list: bool,
    /// Ask a connected provider for its models. It costs nothing
    #[arg(long, value_name = "NAME", conflicts_with_all = ["what", "remove"])]
    test: Option<String>,
    /// Take a provider out of your settings, and forget its key
    #[arg(long, value_name = "NAME", conflicts_with = "what")]
    remove: Option<String>,
    /// For scripts: one JSON object
    #[arg(long)]
    json: bool,
    #[command(subcommand)]
    example: Option<Example>,
}

#[derive(clap::Subcommand)]
enum Example {
    /// A curl example from the provider's documentation, as it stands there
    #[command(disable_help_flag = true)]
    Curl {
        #[arg(value_name = "THE REST OF IT", trailing_var_arg = true, allow_hyphen_values = true)]
        words: Vec<String>,
    },
}

fn form(text: &str) -> Result<Protocol, String> {
    match text {
        "chat" | "chat-completions" => Ok(Protocol::Chat),
        "responses" => Ok(Protocol::Responses),
        "messages" => Ok(Protocol::Messages),
        _ => Err("it is chat, responses or messages".into()),
    }
}

pub fn run(arguments: Arguments) -> Exit {
    account::run(|here| async move {
        let here = Arc::new(here);
        if arguments.list {
            return list::all(&here, arguments.json).await;
        }
        if let Some(name) = &arguments.test {
            return test(&here, name, arguments.json).await;
        }
        if let Some(name) = &arguments.remove {
            return Ok(take_out(&here, name).await?.print());
        }
        let plan = match &arguments.example {
            Some(Example::Curl { words }) => {
                let wish = read::from_words(words).map_err(wrong)?;
                // `blinkcode connect acme curl …` reads as it is meant.
                let name = arguments.name.as_deref().or(arguments.what.as_deref());
                vec![Plan::from_wish(wish, name, &here.config).map_err(wrong)?]
            }
            None => match &arguments.what {
                Some(what) => plans(&here, &arguments, what)?,
                None => return list::found(&here, arguments.json).await,
            },
        };
        let mut worst = Exit::Done;
        for plan in plan {
            let exit = connect(&here, &arguments, plan).await?;
            if exit != Exit::Done {
                worst = exit;
            }
        }
        Ok(worst)
    })
}

fn wrong(words: String) -> Failure {
    Failure::new(words, Exit::Usage)
}

/// What was meant: a name first, then everything that can be read.
fn plans(here: &Here, arguments: &Arguments, what: &str) -> Result<Vec<Plan>, Failure> {
    let wanted = arguments.name.as_deref();
    if what == "-" {
        let mut text = String::new();
        io::stdin().take(1024 * 1024).read_to_string(&mut text)?;
        let wishes = read::read(&text).map_err(wrong)?;
        if wishes.len() > 1 && wanted.is_some() {
            return Err(wrong(
                "There is more than one provider in this text, so --name can't be used.".into(),
            ));
        }
        let plans = wishes.into_iter().map(|wish| Plan::from_wish(wish, wanted, &here.config));
        return plans.collect::<Result<_, _>>().map_err(wrong);
    }
    if what.eq_ignore_ascii_case("blink") {
        return Err(wrong("To use Blink, sign in: blinkcode login".into()));
    }
    if wanted.is_none()
        && let Some(plan) = Plan::own(what, &here.config).or_else(|| Plan::known(what))
    {
        return Ok(vec![plan]);
    }
    let elsewhere = found::in_other_tools(&here.environment, &here.config);
    if let Some((_, plan)) = elsewhere.into_iter().find(|(found, _)| found.id == what) {
        return Ok(vec![plan]);
    }
    if is_a_name(what) {
        let known: Vec<&str> =
            Endpoint::presets().iter().map(|preset| preset.id.as_str()).filter(|id| *id != "blink").collect();
        return Err(wrong(format!(
            "There is no provider named {what} here. These need no address: {}. For any other, give its address or \
             a curl example from its documentation.",
            known.join(", ")
        )));
    }
    let wishes = read::read(what).map_err(wrong)?;
    let plans = wishes.into_iter().map(|wish| Plan::from_wish(wish, wanted, &here.config));
    plans.collect::<Result<_, _>>().map_err(wrong)
}

/// One plain word is a name that is wrong, not an address.
fn is_a_name(what: &str) -> bool {
    let is_plain = what.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    what.len() < 24 && what != "localhost" && is_plain && !read::looks_like_a_key(what)
}

async fn connect(here: &Arc<Here>, arguments: &Arguments, mut plan: Plan) -> Result<Exit, Failure> {
    if let Some(protocol) = arguments.protocol {
        plan.entry.insert("protocol".into(), json!(plan::word_for(protocol)));
    }
    if let Some(variable) = &arguments.key_env {
        plan.entry.insert("apiKeyEnv".into(), json!(variable));
        plan.key = read::Key::Variable(variable.clone());
    }
    let mut attempt = Attempt::new(here, plan)?;
    if arguments.dry_run {
        report(arguments, &attempt, false);
        return Ok(Exit::Done);
    }
    if arguments.with_key {
        attempt.take_key(crate::provider_key::from_input()?)?;
    } else if attempt.wants_key().await? {
        ask_for_key(&mut attempt).await?;
    }
    while let Err(trouble) = attempt.look().await {
        // Only now is it known that a server of somebody's own wants one.
        if trouble.kind != Kind::NeedsKey || attempt.key.is_some() {
            return Err(not_connected(&attempt.plan, &attempt.endpoint, &trouble));
        }
        ask_for_key(&mut attempt).await?;
    }
    if let Some(model) = &arguments.model {
        attempt.choose(model)?;
    }
    attempt.save(arguments.model.as_deref(), arguments.in_file).await?;
    report(arguments, &attempt, true);
    Ok(Exit::Done)
}

async fn ask_for_key(attempt: &mut Attempt) -> Result<(), Failure> {
    let plan = &attempt.plan;
    if !(io::stdin().is_terminal() && io::stderr().is_terminal()) {
        let variable = match &plan.key {
            read::Key::Variable(name) => name.clone(),
            _ => usual_variable(&plan.id),
        };
        let words = format!(
            "{} wants a key. Set {variable}, or give it through a pipe: printenv KEY | blinkcode connect {} \
             --with-key",
            plan.title, plan.id
        );
        return Err(Failure::new(words, Exit::SignIn));
    }
    match crate::provider_key::typed(&plan.title).await? {
        Some(key) => attempt.take_key(key),
        None => Err(Failure::new("Cancelled. Nothing was changed.", Exit::Failed)),
    }
}

fn not_connected(plan: &Plan, endpoint: &Endpoint, trouble: &Trouble) -> Failure {
    let mut words = format!("{} was not connected, and nothing was changed. {trouble}", plan.title);
    if let Some(way_on) = look::way_on(&trouble.kind, &plan.id, endpoint.is_local()) {
        words.push('\n');
        words.push_str(&way_on);
    }
    Failure::new(words, look::exit_for(&trouble.kind))
}

fn report(arguments: &Arguments, attempt: &Attempt, is_saved: bool) {
    let (plan, endpoint) = (&attempt.plan, &attempt.endpoint);
    let key = is_saved.then(|| attempt.key.as_ref().map(|key| &key.source));
    let settings = plan.lines();
    if arguments.json {
        let address = endpoint.resolve(&endpoint.base_url, "", |_| None);
        let needs = match &plan.key {
            read::Key::Variable(name) => Some(name.as_str()),
            read::Key::Needed => Some("needed"),
            read::Key::Given(_) => Some("given"),
            read::Key::NotSaid => None,
        };
        let whole = json!({
            "provider": plan.id, "name": plan.title, "connected": key.is_some(),
            "address": address.unwrap_or_else(|_| endpoint.base_url.clone()),
            "protocol": plan.entry.get("protocol"),
            "key": key.map_or(needs.map(str::to_owned), |key| key.map(Source::words)),
            "key_header": plan.entry.get("keyHeader"),
            "models": plan.models,
            "settings": settings.and_then(|text| serde_json::from_str::<Value>(&text).ok()),
            "notes": plan.notes,
        });
        return out::line(&whole.to_string());
    }
    match key {
        None if plan.title == plan.id => out::line(&format!("{} would be connected.", plan.id)),
        None => out::line(&format!("{} would be connected as {}.", plan.title, plan.id)),
        Some(source) => {
            let key =
                source.map(|source| format!(", with the key in {}", source.words())).unwrap_or_default();
            let models = match plan.models.len() {
                0 => String::new(),
                1 => " 1 model.".into(),
                count => format!(" {count} models."),
            };
            out::line(&format!("Connected {}{key}.{models}", plan.title));
        }
    }
    plan.notes.iter().for_each(|note| out::note(note));
    if let Some(settings) = settings {
        let head = if key.is_some() { "In your settings:" } else { "Your settings would get:" };
        out::note(&format!("{head}\n{settings}"));
    }
    if key.is_some() {
        match (&arguments.model, plan.models.first()) {
            (Some(model), _) => out::note(&format!("New sessions start with {}:{model}.", plan.id)),
            (None, Some(first)) => {
                out::note(&format!("Start with one: blinkcode --model {}:{first}", plan.id));
                out::note("See all: blinkcode models");
            }
            (None, None) => out::note(&format!(
                "It gives no list of its models. Name one: blinkcode --model {}:NAME",
                plan.id
            )),
        }
    }
}

async fn test(here: &Here, name: &str, json: bool) -> Result<Exit, Failure> {
    let plan = Plan::own(name, &here.config).or_else(|| Plan::known(name));
    let plan = plan
        .ok_or_else(|| wrong(format!("There is no provider named {name}. See: blinkcode connect --list")))?;
    here.config.policy().provider(&plan.id)?;
    let endpoint = endpoint(&here.config, &plan)?;
    let key = Holder { here, plan: &plan, endpoint: &endpoint }.find().await?;
    let started = std::time::Instant::now();
    let answer = look::ask(here, &endpoint, key.as_ref().map(|key| &key.secret)).await;
    let took = started.elapsed().as_millis();
    let problem = answer.as_ref().err().map(ToString::to_string);
    let count = answer.map(|seen| seen.models.len()).unwrap_or_default();
    if json {
        let key = key.map(|key| key.source.words());
        let works = problem.is_none();
        out::line(
            &json!({"provider": plan.id, "works": works, "models": count, "milliseconds": took as u64, "key": key,
                "problem": problem})
            .to_string(),
        );
    } else if let Some(problem) = &problem {
        out::error(&format!("{} doesn't answer as it should. {problem}", plan.title));
    } else {
        let key = key.map(|key| format!(", with the key in {}", key.source.words())).unwrap_or_default();
        out::line(&format!("{} answers{key}. Models: {count}. It took {took} ms.", plan.title));
    }
    Ok(if problem.is_some() { Exit::Unavailable } else { Exit::Done })
}

/// Takes a provider out of the settings, with its key and with a usual model of it.
pub async fn take_out(here: &Here, name: &str) -> Result<Said, Failure> {
    let mut said = Said::default();
    let was_there = here.config.settings().providers.contains_key(name);
    let plan = Plan::own(name, &here.config).or_else(|| Plan::known(name));
    let plan = plan
        .ok_or_else(|| wrong(format!("There is no provider named {name}. See: blinkcode connect --list")))?;
    // One without an address must be possible to take out, too.
    let endpoint = endpoint(&here.config, &plan).ok();
    if was_there {
        let config =
            here.config.write(Level::User, &[Edit::Remove(vec!["providers".into(), name.into()])])?;
        if config.settings().providers.contains_key(name) {
            // Set by the company, or in a file for this run.
            let words = format!("{name} is also set in a file that can't be changed from here.");
            return Err(Failure::new(words, Exit::Failed));
        }
        said.done.push(format!("Took {name} out of your settings."));
    }
    // A session that starts with a model of it could not begin any more.
    let is_of_it = |model: &str| model.split_once(':').is_some_and(|(provider, _)| provider == name);
    if here.config.settings().model.as_deref().is_some_and(is_of_it) {
        let config = here.config.write(Level::User, &[Edit::Remove(vec!["model".into()])])?;
        let words = match config.settings().model.as_deref().filter(|model| is_of_it(model)) {
            None => "Your usual model was one of it. New sessions start with our choice again.",
            Some(_) => "Your usual model is one of it, set outside your own settings. Change it there.",
        };
        said.notes.push(words.into());
    }
    if let Some(endpoint) = &endpoint {
        let holder = Holder { here, plan: &plan, endpoint };
        if holder.is_saved().await {
            let forgot = crate::provider_key::forget(here, name).await?;
            said.done.extend(forgot.done);
            said.notes.extend(forgot.notes);
            return Ok(said);
        }
    }
    if !was_there {
        said.done.push(format!("Nothing of {name} is saved here."));
    }
    Ok(said)
}
