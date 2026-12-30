//! Puts a session together from the command line, the settings and the crates of the program.
//! The screen and a run without it both start here.

mod careful;
mod extensions;
mod facts;
mod parts;
mod plain_files;

use std::{
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use blinkcode_account::{
    ActiveProfile, Environment, Hosts, KeyRequest, NoKey, Profiles, ProviderKeySource, ProviderKeys,
    choose_key,
};
use blinkcode_api::Tool;
use blinkcode_config::{Behavior, Config, Extensions, HeldBack, Instructions, Options, Paths, Severity};
use blinkcode_engine::{
    Compaction, Limits, Parts, Resume, RetryPolicy, Session, SessionLog, SessionOptions, Spent, SystemPrompt,
    Unrecorded,
};
use blinkcode_models::{Client, ClientOptions, Endpoint, Key};
use blinkcode_net::Net;
use blinkcode_protocol::{Masker, PermissionMode, Secret};
use blinkcode_store::{ForkPoint, NewSession, Replay, SessionId, SessionWriter, Store, StoreError};
use blinkcode_tools::ToolOptions;
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::{
    exit::Exit,
    headless::args::{RunArgs, split_rules},
    out,
};
use careful::{CarefulPermissions, NoCommands};
use parts::{Log, Models};
use plain_files::PlainFiles;

/// Good at calling tools, a million tokens of context, and cheap enough to try things.
const DEFAULT_MODEL: &str = "deepseek/deepseek-v4.1-flash-1214";
/// The model list is asked for again when it is older than this.
const MODELS_FRESH: Duration = Duration::from_secs(24 * 60 * 60);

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
    attended: bool,
    kept: Mutex<Vec<String>>,
}

impl Notes {
    fn add(&self, text: impl Into<String>) {
        let text = text.into();
        if self.attended {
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
    /// Whether a person is there to answer questions.
    pub attended: bool,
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
}

/// Reads the settings, signs in, opens the session file and starts the session. Nothing is
/// sent to a model.
pub async fn assemble(Request { args: cli, attended }: Request<'_>) -> Result<Assembled, Failure> {
    let notes = Notes { attended, kept: Mutex::default() };
    let cwd =
        std::env::current_dir().map_err(|error| usage(format!("This folder can't be read: {error}")))?;
    let paths = Paths::from_env().map_err(usage)?;
    let Loaded { config, found, instructions } =
        load(load_config(cli, paths, cwd.clone(), &notes)?, cli.trust, attended, &notes)?;
    let settings = config.settings();
    let mode = permission_mode(cli, &config)?;

    let named = cli.model.clone().or_else(|| settings.model.clone()).unwrap_or_else(|| DEFAULT_MODEL.into());
    let provider = connect(cli, &config, &named, &notes).await?;
    let model = provider.model.clone();
    config.policy().model(&provider.name, &model).map_err(usage)?;
    let client = provider.client;
    let budget = settings.budget.session_usd;
    if budget.is_some() && client.model(&model).prices.is_none() {
        // A limit in dollars needs the price. Without it the engine says so and stops.
        client.refresh_models().await.ok();
    } else {
        client.keep_models_fresh(MODELS_FRESH);
    }

    let store = Store::open(&config.paths().data).map_err(failed)?;
    let saved = open_session(cli, &store, cwd.clone())?;
    let session_id = saved.id.clone();
    let mut tools = blinkcode_tools::builtin(ToolOptions::new(&saved.outputs));
    choose_tools(cli, &config, &mut tools, &notes);
    let mut roots = vec![config.project().root.clone(), cwd.clone()];
    for folder in &settings.permissions.additional_directories {
        roots.push(config.paths().resolve(&cwd, folder));
    }

    let mut opening = facts::opening(&cwd, attended).await;
    opening.added_folders = roots[2..].iter().map(|root| root.display().to_string()).collect();
    // The model reads there what was too long for the conversation.
    roots.push(saved.outputs.clone());
    let facts = opening.text();
    opening.more = vec![instructions.prompt(), config.memory_prompt()];
    for problem in found.problems().iter().filter(|problem| problem.severity != Severity::Hint) {
        notes.add(format!("{}: {}", problem.origin, problem.message));
    }
    let net = Net::new(blinkcode_net::Settings::from_env());
    let mut hooks = extensions::hooks(&config, &found, net, &notes);
    hooks.transcript = saved.path.clone();
    hooks.scratch = saved.outputs.clone();
    let mut agents = extensions::agents(&config, &found, cli.agents.as_deref()).map_err(usage)?;
    agents.facts = Some(facts);
    let effort = settings
        .models
        .get(&model)
        .and_then(|own| own.effort)
        .filter(|_| cli.effort.is_none())
        .or(settings.effort)
        .or(client.profile(&model).effort.default);
    let prompt = system_prompt(cli, client.profile(&model).prompt)?;
    let start = json!({
        "type": "init",
        "session_id": session_id,
        "cwd": cwd,
        "model": model,
        "provider": provider.name,
        "key_source": provider.key_source,
        "effort": effort,
        "permission_mode": mode,
        "tools": tools.iter().map(|tool| tool.spec().name.clone()).collect::<Vec<_>>(),
        "version": env!("CARGO_PKG_VERSION"),
        "budget_usd": budget,
        "price": client.model(&model).prices.as_ref().map(|prices| json!({
            "input": prices.base.input, "cached_input": prices.base.cache_read, "output": prices.base.output,
        })),
    });

    let permissions =
        CarefulPermissions { roots, cautious: config.cautious() || rules_are_ignored(&config, &notes) };
    let parts = Parts {
        model: Arc::new(client.clone()),
        catalog: Arc::new(Models { client, settings: settings.models.clone() }),
        tools,
        commands: Arc::new(NoCommands),
        files: Arc::new(PlainFiles::default()),
        permissions: Arc::new(permissions),
        log: saved.log,
    };
    let compaction = Compaction {
        auto: settings.compaction.auto.unwrap_or(true),
        at_percent: settings.compaction.at_percent,
        instructions: settings.compaction.instructions.clone(),
    };
    let limits = Limits {
        turns: settings.budget.turn_steps.map(|steps| u32::try_from(steps).unwrap_or(u32::MAX)),
        usd: budget,
        tokens: cli.max_tokens,
    };
    let session = Session::start(
        parts,
        SessionOptions {
            session_id: session_id.clone(),
            conversation: Some(session_id.clone()),
            cwd,
            model,
            effort,
            permission_mode: mode,
            system_prompt: prompt.text(),
            opening: Some(opening.text()),
            limits,
            compaction,
            attended,
            retry: RetryPolicy::default(),
            masker: Masker::new(provider.key),
            version: env!("CARGO_PKG_VERSION").into(),
            resume: saved.resume,
            hooks,
            agents,
        },
    );
    Ok(Assembled { session, session_id, start, notes: notes.into_kept(), scratch: saved.scratch })
}

fn failed(error: StoreError) -> Failure {
    match error {
        StoreError::Io { .. } => Failure { exit: Exit::Failed, message: error.to_string() },
        error => usage(error),
    }
}

/// The command line counts as the strongest settings, so that one place decides what holds.
fn load_config(cli: &RunArgs, paths: Paths, cwd: PathBuf, notes: &Notes) -> Result<Config, Failure> {
    let mut options = Options::new(paths, cwd);
    for given in &cli.settings {
        let (name, text) = if given.trim_start().starts_with('{') {
            ("<--settings>".into(), given.clone())
        } else {
            let text = std::fs::read_to_string(given)
                .map_err(|error| usage(format!("The settings file {given} can't be read: {error}")))?;
            (given.clone(), text)
        };
        options.command_line.push((name, text));
    }
    for folder in &cli.add_dir {
        if !folder.is_dir() {
            return Err(usage(format!("--add-dir: there is no folder {}.", folder.display())));
        }
    }
    let mut own = json!({"permissions": {
        "allow": split_rules(&cli.allowed_tools),
        "deny": split_rules(&cli.disallowed_tools),
        "additionalDirectories": cli.add_dir,
    }});
    if let Some(effort) = cli.effort {
        own["effort"] = json!(effort);
    }
    let mut budget = serde_json::Map::new();
    if let Some(usd) = cli.max_budget_usd {
        budget.insert("sessionUsd".into(), json!(usd));
    }
    if let Some(turns) = cli.max_turns {
        budget.insert("turnSteps".into(), json!(turns));
    }
    own["budget"] = Value::Object(budget);
    options.command_line.push(("<command line>".into(), own.to_string()));
    let config = Config::load(options).map_err(usage)?;
    for problem in config.problems().iter().filter(|problem| problem.severity != Severity::Hint) {
        notes.add(format!("{}: {}", problem.origin, problem.message));
    }
    Ok(config)
}

/// The settings and everything they and the folder bring.
struct Loaded {
    config: Config,
    found: Extensions,
    instructions: Instructions,
}

fn load(config: Config, trust: bool, attended: bool, notes: &Notes) -> Result<Loaded, Failure> {
    let read = |config: Config| {
        let found = config.find_extensions(&[]);
        // Until rules can be asked, no file is refused here; imports of keys and logins are
        // refused by the reader itself.
        let instructions = Instructions::load(&config, &|_| false);
        Loaded { config, found, instructions }
    };
    let loaded = read(config);
    let more = [loaded.found.held_back(), loaded.instructions.held_back()].concat();
    if trust {
        return Ok(read(loaded.config.trust_project_with(&more, false).map_err(usage)?));
    }
    // With a person there, the screen asks.
    let waiting: Vec<&HeldBack> = loaded.config.held_back().iter().chain(&more).collect();
    if !attended && !waiting.is_empty() {
        let mut names: Vec<String> =
            waiting.iter().map(|held| format!("{} {}", held.kind, held.name)).collect();
        names.truncate(5);
        let more = if waiting.len() > 5 { format!(" and {} more", waiting.len() - 5) } else { String::new() };
        notes.add(format!(
            "This folder isn't trusted, so what it brings is left out: {}{more}. With --trust it counts for this run.",
            names.join(", ")
        ));
    }
    Ok(loaded)
}

fn permission_mode(cli: &RunArgs, config: &Config) -> Result<PermissionMode, Failure> {
    let Some(mode) = cli.mode() else { return Ok(config.start_mode()) };
    config.may_use_mode(mode).map_err(usage)?;
    Ok(mode)
}

struct Provider {
    name: String,
    /// The name of the model at this provider.
    model: String,
    client: Client,
    key: Option<Secret>,
    key_source: String,
}

/// `provider:model` names a provider of the settings or a built-in one. Everything else is a
/// model of the Blink gateway, whose names have a slash before any colon.
async fn connect(cli: &RunArgs, config: &Config, named: &str, notes: &Notes) -> Result<Provider, Failure> {
    let net = Net::new(blinkcode_net::Settings::from_env());
    let environment = Environment::of_this_process();
    let options =
        ClientOptions { cache_folder: Some(config.paths().data.join("cache")), ..ClientOptions::default() };
    if let Some((name, model)) = named.split_once(':')
        && let Some(mut endpoint) = other_provider(config, name)
    {
        config.policy().provider(name).map_err(usage)?;
        let (key, key_source) = provider_key(config, &environment, &endpoint, notes).await?;
        if let Some(key) = &key {
            endpoint = endpoint.with_key(key.clone());
        }
        let client = Client::new(endpoint, net, options);
        return Ok(Provider { name: name.into(), model: model.into(), client, key, key_source });
    }
    let hosts = Hosts::from_environment(&environment).map_err(usage)?;
    let profiles = Profiles::of_this_person().map_err(usage)?;
    let active = ActiveProfile::at(config.paths().data.join("profile")).get().map_err(usage)?;
    let request = KeyRequest { key: None, profile: cli.profile.clone(), active };
    let chosen = choose_key(&request, &environment, &profiles).map_err(|error| {
        let exit = if matches!(error, NoKey::File(_)) { Exit::Usage } else { Exit::SignIn };
        Failure { exit, message: error.to_string() }
    })?;
    if !chosen.passed_over.is_empty() {
        notes.add(chosen.explain());
    }
    config.policy().workspace(chosen.workspace_id.as_deref().unwrap_or("of this key")).map_err(usage)?;
    let mut endpoint = Endpoint::blink().with_key(chosen.key.clone());
    endpoint.base_url = hosts.ai("").to_string().trim_end_matches('/').to_owned();
    endpoint.account = chosen.workspace_id;
    Ok(Provider {
        name: "blink".into(),
        model: named.into(),
        client: Client::new(endpoint, net, options),
        key: Some(chosen.key),
        key_source: chosen.source.to_string(),
    })
}

/// The key of another provider and where it came from: a variable, else what was saved.
async fn provider_key(
    config: &Config,
    environment: &Environment,
    endpoint: &Endpoint,
    notes: &Notes,
) -> Result<(Option<Secret>, String), Failure> {
    let Key::Env(variables) = &endpoint.key else { return Ok((None, "none needed".into())) };
    for name in variables {
        if let Some(key) = environment.get(name) {
            return Ok((Some(Secret::new(key)), name.clone()));
        }
    }
    let home = endpoint
        .base_url
        .parse()
        .map_err(|error| usage(format!("The address of {} can't be used: {error}", endpoint.title())))?;
    let saved = ProviderKeys::new(environment.clone(), config.paths().config.join("provider-keys.json"));
    let key = saved
        .get(&endpoint.id, &ProviderKeySource::Auto, &home)
        .await
        .map_err(|error| Failure { exit: Exit::SignIn, message: error.to_string() })?;
    if let Some(text) = &key.note {
        notes.add(text.clone());
    }
    Ok((Some(key.secret().clone()), key.source))
}

fn other_provider(config: &Config, name: &str) -> Option<Endpoint> {
    use blinkcode_config::Protocol;
    use blinkcode_models::Format;
    let own = config.settings().providers.get(name);
    let mut endpoint = match (Endpoint::preset(name), own.and_then(|own| own.base_url.as_ref())) {
        (Some(preset), None) => preset,
        (Some(mut preset), Some(url)) => {
            preset.base_url.clone_from(url);
            preset
        }
        (None, Some(url)) if own.is_some_and(|own| own.protocol == Some(Protocol::Messages)) => {
            Endpoint::anthropic_compatible(name, url)
        }
        (None, Some(url)) => Endpoint::openai_compatible(name, url),
        (None, None) => return None,
    };
    if let Some(own) = own {
        if let Some(protocol) = own.protocol {
            endpoint.formats = vec![match protocol {
                Protocol::Chat => Format::Chat,
                Protocol::Responses => Format::Responses,
                Protocol::Messages => Format::Messages,
            }];
        }
        if let Some(variable) = &own.api_key_env {
            endpoint.key = Key::Env(vec![variable.clone()]);
        }
        endpoint.headers.extend(own.headers.clone());
    }
    Some(endpoint)
}

struct Saved {
    id: String,
    /// The session file, unless the person wants none.
    path: Option<PathBuf>,
    /// For long outputs of tools.
    outputs: PathBuf,
    /// The same folder when it goes away with the session.
    scratch: Option<TempDir>,
    log: Arc<dyn SessionLog>,
    resume: Option<Resume>,
}

fn open_session(cli: &RunArgs, store: &Store, cwd: PathBuf) -> Result<Saved, Failure> {
    let id = cli.session_id.as_deref().map(str::parse::<SessionId>).transpose().map_err(failed)?;
    let new = NewSession { cwd: cwd.clone(), id, title: cli.name.clone() };
    if cli.no_session_persistence {
        let id = new.id.map_or_else(random_id, String::from);
        let scratch = tempfile::tempdir()
            .map_err(|error| usage(format!("There is no place for temporary files: {error}")))?;
        return Ok(Saved {
            id,
            path: None,
            outputs: scratch.path().to_path_buf(),
            scratch: Some(scratch),
            log: Arc::new(Unrecorded::default()),
            resume: None,
        });
    }
    let project = store.project(&cwd).map_err(failed)?;
    let earlier = if let Some(text) = &cli.resume {
        // A whole id needs no search.
        let exact = text.parse::<SessionId>().ok().filter(|id| store.read(id).is_ok());
        Some(exact.map_or_else(|| store.find(text, Some(&project.id)), Ok).map_err(failed)?)
    } else if cli.continue_last {
        let last = store.latest(&project.id).map_err(failed)?;
        Some(last.ok_or_else(|| usage("There is no session in this folder to continue."))?.id)
    } else {
        None
    };
    let writer = match &earlier {
        None => store.create(new),
        Some(earlier) if cli.fork_session => store.fork(earlier, ForkPoint::End, new),
        Some(earlier) => store.resume(earlier),
    }
    .map_err(failed)?;
    let resume = earlier.map(|_| replay(&writer)).transpose()?;
    let (path, outputs) = (Some(writer.path()), writer.output_folder());
    Ok(Saved {
        id: writer.id().to_string(),
        path,
        outputs,
        scratch: None,
        log: Arc::new(Log(writer)),
        resume,
    })
}

/// For a session that leaves no file. It names the conversation to the provider and nothing else.
fn random_id() -> String {
    use std::hash::{BuildHasher, RandomState};
    format!("{:016x}{:016x}", RandomState::new().hash_one(1u8), RandomState::new().hash_one(2u8))
}

fn replay(writer: &SessionWriter) -> Result<Resume, Failure> {
    let replay: Replay = writer.reader().and_then(|reader| reader.replay(None)).map_err(failed)?;
    let mut messages = replay.messages;
    if let Some(start) = replay.summary {
        messages.insert(0, blinkcode_protocol::Message::user(start));
    }
    let mut spent = Spent::default();
    for of_model in replay.spent.values() {
        spent.usage += of_model.usage;
        spent.usd += of_model.usd;
    }
    Ok(Resume { messages, todos: replay.todos, turn: replay.turn, spent, agents: replay.agents })
}

/// A bare name in a deny rule takes the tool away; `--tools` names the only ones to offer.
fn choose_tools(cli: &RunArgs, config: &Config, tools: &mut Vec<Arc<dyn Tool>>, notes: &Notes) {
    let denied = &config.settings().permissions.deny;
    tools.retain(|tool| !denied.iter().any(|rule| rule == &tool.spec().name));
    if let Some(wanted) = cli.tools.as_deref().filter(|wanted| *wanted != "default") {
        let wanted: Vec<&str> = wanted.split([',', ' ']).filter(|name| !name.is_empty()).collect();
        for name in &wanted {
            if !tools.iter().any(|tool| tool.spec().name.eq_ignore_ascii_case(name)) {
                notes.add(format!("--tools: there is no tool {name}."));
            }
        }
        tools.retain(|tool| wanted.iter().any(|name| tool.spec().name.eq_ignore_ascii_case(name)));
    }
}

fn system_prompt(cli: &RunArgs, for_model: Option<String>) -> Result<SystemPrompt, Failure> {
    let read = |path: &PathBuf| {
        std::fs::read_to_string(path)
            .map_err(|error| usage(format!("The file {} can't be read: {error}", path.display())))
    };
    let replace = match &cli.system_prompt_file {
        Some(path) => Some(read(path)?),
        None => cli.system_prompt.clone(),
    };
    let mut append = Vec::new();
    if let Some(path) = &cli.append_system_prompt_file {
        append.push(read(path)?);
    }
    append.extend(cli.append_system_prompt.clone());
    Ok(SystemPrompt { replace, for_model, append })
}

/// Rules that forbid or ask need the permission engine, which is not part of this version yet.
/// Until it is, one such rule makes every call a question, and none is passed over in silence.
fn rules_are_ignored(config: &Config, notes: &Notes) -> bool {
    let tool_only = |rule: &str| !rule.contains('(');
    let ignored: Vec<String> = config
        .permission_rules()
        .into_iter()
        .filter(|rule| match rule.behavior {
            Behavior::Allow => false,
            Behavior::Deny => !tool_only(&rule.rule),
            Behavior::Ask => true,
        })
        .map(|rule| rule.rule)
        .collect();
    if !ignored.is_empty() {
        notes.add(format!(
            "This version can't apply these rules yet, so it asks about every call: {}",
            ignored.join(", ")
        ));
    }
    !ignored.is_empty()
}
