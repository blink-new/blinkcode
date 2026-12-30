//! Puts a session together from the command line, the settings and the crates of the program.
//! The screen and a run without it both start here.

mod around;
mod careful;
mod changes;
mod extensions;
mod facts;
mod files;
pub mod offered;
mod parts;
mod servers;
mod setup;
mod stand_ins;
mod start;
mod trial;
mod walls;

use std::{
    path::{Path, PathBuf},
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
    Compaction, Limits, Parts, Resume, RetryPolicy, ReviewOptions, Session, SessionOptions, Spent,
    SwarmSetup, SystemPrompt,
};
use blinkcode_models::{Client, ClientOptions, Endpoint, Fallback, Key};
use blinkcode_net::Net;
use blinkcode_protocol::{Masker, Secret, Swarm};
use blinkcode_store::{
    ChangeLimits, ForkPoint, NewSession, Replay, SessionId, SessionWriter, Store, StoreError,
};
use blinkcode_tools::{BlinkSearch, EditForm, SearchProvider, ToolOptions, searches_of_this_person};
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::{
    exit::Exit,
    headless::args::{Extra, RunArgs, split_rules},
    out,
};
use around::Around;
use careful::CarefulPermissions;
use files::ProjectFiles;
use parts::{Log, Models};
use servers::SessionServers;
use stand_ins::StandIns;
use trial::Trial;
use walls::Walls;

/// Good at calling tools, a million tokens of context, and cheap enough to try things.
pub const DEFAULT_MODEL: &str = "deepseek/deepseek-v4.1-flash-1214";
/// Seldom wanted, so their descriptions are sent only once the model asks for them.
const LATER: [&str; 6] = ["NotebookEdit", "BashOutput", "KillShell", "WebFetch", "WebSearch", "ExitPlanMode"];
/// Finds the tools that are only named.
const SEARCH: &str = "ToolSearch";
/// More agents at once than this need a yes, when the settings say nothing.
const MANY_AGENTS: usize = 8;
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
    has_screen: bool,
    kept: Mutex<Vec<String>>,
}

impl Notes {
    fn add(&self, text: impl Into<String>) {
        let text = text.into();
        if self.has_screen {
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
    /// Whether somebody is there to answer questions.
    pub attended: bool,
    /// Without a screen, notes go to standard error at once.
    pub has_screen: bool,
    /// Models besides that of the session whose price has to be known before anything is paid.
    pub priced: &'a [String],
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
    pub config: Config,
    /// What the project brings and the person has not said yes to. It is off.
    pub held: Vec<HeldBack>,
    /// The MCP servers of this session, to look at and to change. `None` when there are none.
    #[allow(dead_code, reason = "the view of the screen is its first user")]
    pub servers: Option<crate::servers::Servers>,
    /// The last swarm of the session, as it was before now.
    pub swarm: Option<Swarm>,
}

/// Reads the settings, signs in, opens the session file and starts the session. Nothing is
/// sent to a model.
pub async fn assemble(
    Request { args: cli, attended, has_screen, priced }: Request<'_>,
) -> Result<Assembled, Failure> {
    let notes = Notes { has_screen, kept: Mutex::default() };
    let cwd =
        std::env::current_dir().map_err(|error| usage(format!("This folder can't be read: {error}")))?;
    let paths = Paths::from_env().map_err(usage)?;
    let trial = Trial::start(&paths.data, !cli.no_session_persistence);
    let Loaded { config, found, instructions } =
        load(load_config(cli, paths, cwd.clone(), &notes)?, cli, &notes)?;
    let settings = config.settings();
    if let Some(mode) = cli.mode() {
        config.may_use_mode(mode).map_err(usage)?;
    }

    let named = cli.model.clone().or_else(|| settings.model.clone()).unwrap_or_else(|| DEFAULT_MODEL.into());
    let provider = connect(cli, &config, &named, &notes).await?;
    let model = provider.model.clone();
    config.policy().model(&provider.name, &model).map_err(usage)?;
    let client = provider.client;
    let stand_ins = StandIns::find(cli, &config, &notes, (&provider.name, &client)).await;
    let budget = settings.budget.session_usd;
    let has_price = |name: &str| client.model(name).prices.is_some();
    let needs_price = budget.is_some() || !priced.is_empty();
    let own = format!("{}:", provider.name);
    let mut others = priced.iter().map(|name| name.strip_prefix(&own).unwrap_or(name));
    if needs_price && !(has_price(&model) && others.all(has_price)) {
        // A limit in dollars needs the price. Without it the engine says so and stops.
        client.refresh_models().await.ok();
    } else {
        client.keep_models_fresh(MODELS_FRESH);
    }

    let saved = open_session(cli, &config.paths().data, cwd.clone())?;
    let session_id = saved.writer.id().to_string();
    let outputs = saved.writer.output_folder();
    let servers = if cli.bare { None } else { SessionServers::start(&config, outputs.join("servers")) };
    let live = servers.as_ref().map(|servers| servers.0.clone());
    let has_skills = !found.skill_list(0).0.is_empty();
    let mut search = provider.search;
    // Another service answers when the first one is at its limit, or without a Blink account.
    if config.policy().provider("tavily").is_ok() && config.policy().provider("brave").is_ok() {
        search.extend(searches_of_this_person(&provider.net, |name| std::env::var(name).ok()));
    }
    let cautious = config.cautious() || rules_are_ignored(&config, &notes);
    let idle = walls::without_effect(&config);
    if !idle.is_empty() {
        notes.add(format!("These settings have no effect in this version: {}", idle.join(", ")));
    }
    let waits = [config.held_back(), found.held_back(), instructions.held_back()].concat();
    let walls = Walls::new(&config, &trial, &cwd, &outputs, cautious).trusting(&config, waits.is_empty());
    let (mode, second_look) = cli.mode().map_or_else(|| walls.start_mode(&config), |mode| (mode, None));
    let tools = blinkcode_tools::builtin(ToolOptions {
        edit_form: match client.profile(&model).edit {
            blinkcode_models::EditForm::Replace => EditForm::Replace,
            blinkcode_models::EditForm::Patch => EditForm::Patch,
        },
        net: provider.net,
        search,
        language_servers: walls.language_servers(),
        helpers: walls.helpers(),
        formatters: walls.formatters(&config),
        ..ToolOptions::new(walls.outputs())
    });
    let (tools, later_tools) =
        choose_tools(cli, &config, tools, attended, has_skills, servers.is_some(), &notes);
    let mut roots = vec![config.project().root.clone(), cwd.clone()];
    for folder in &settings.permissions.additional_directories {
        roots.push(config.paths().resolve(&cwd, folder));
    }

    let mut opening = facts::opening(&cwd, attended);
    opening.added_folders = roots[2..].iter().map(|root| root.display().to_string()).collect();
    let journal =
        saved.store.journal(&saved.writer, roots.clone(), ChangeLimits::default()).map_err(failed)?;
    // The model reads there what was too long for the conversation.
    roots.push(outputs.clone());
    let facts = opening.text();
    // Two of a hundred tokens for the list, however many skills there are.
    let room = client.model(&model).window().0 / 50 * 4;
    let (skills, _) = found.skill_list(usize::try_from(room).unwrap_or(usize::MAX));
    let beginning = facts::Beginning { opening, skills };
    let opening = beginning.text(&instructions, &config);
    for problem in found.problems().iter().filter(|problem| problem.severity != Severity::Hint) {
        notes.add(format!("{}: {}", problem.origin, problem.message));
    }
    let net = Net::new(blinkcode_net::Settings::from_env());
    let mut hooks = extensions::hooks(&config, &found, &cwd, net, cli.bare, &notes);
    hooks.transcript = Some(saved.writer.path());
    hooks.scratch = outputs;
    let mut agents = extensions::agents(&config, &found, cli.agents.as_deref()).map_err(usage)?;
    agents.facts = Some(facts);
    if attended {
        // A run without a person would lose its agents to a question nobody answers.
        agents.limits.ask_above.get_or_insert(MANY_AGENTS);
    }
    agents.instructions = Some(instructions.prompt()).filter(|text| !text.trim().is_empty());
    let effort = settings
        .models
        .get(&model)
        .and_then(|own| own.effort)
        .filter(|_| cli.effort.is_none())
        .or(settings.effort)
        .or(client.profile(&model).effort.default);
    let review_by_profile = client.profile(&model).review;
    let prompt = system_prompt(cli, client.profile(&model).prompt)?;
    let mut start = json!({
        "type": "init",
        "session_id": session_id,
        "cwd": cwd,
        "model": model,
        "provider": provider.name,
        "key_source": provider.key_source,
        "effort": effort,
        "permission_mode": mode,
        "tools": tools.iter().chain(&later_tools).map(|tool| tool.spec().name.clone()).collect::<Vec<_>>(),
        "mcp_servers": servers::shown(servers.as_deref()),
        "version": env!("CARGO_PKG_VERSION"),
        "budget_usd": budget,
        "price": client.model(&model).prices.as_ref().map(|prices| json!({
            "input": prices.base.input, "cached_input": prices.base.cache_read, "output": prices.base.output,
        })),
    });

    start::add_what_it_has(&mut start, &config, &found, &agents);

    let commands_run_unasked = settings.sandbox.auto_allow != Some(false);
    let permissions = CarefulPermissions { roots, cautious, walls, commands_run_unasked };
    let parts = Parts {
        model: Arc::new(Fallback::new(client.clone(), stand_ins.clients)),
        catalog: Arc::new(Models {
            client,
            settings: settings.models.clone(),
            config: Arc::new(config.clone()),
            provider: provider.name.clone(),
        }),
        tools,
        later_tools,
        commands: Arc::new(trial.runner()),
        files: Arc::new(ProjectFiles { journal, session: saved.writer.clone() }),
        permissions: Arc::new(permissions),
        servers: servers.map(|servers| servers as Arc<dyn blinkcode_engine::Servers>),
        surroundings: if cli.bare {
            Arc::new(blinkcode_engine::Nothing)
        } else {
            Arc::new(Around::new(
                config.clone(),
                found,
                instructions,
                session_id.clone(),
                cwd.clone(),
                beginning,
            ))
        },
        log: Arc::new(Log(saved.writer)),
    };
    let compaction = Compaction {
        auto: settings.compaction.auto.unwrap_or(true),
        at_percent: settings.compaction.at_percent,
        instructions: settings.compaction.instructions.clone(),
    };
    let review = settings.review.auto.unwrap_or(review_by_profile);
    let review = review.then(|| ReviewOptions { model: settings.review.model.clone() });
    let limits = Limits {
        turns: settings.budget.turn_steps.map(|steps| u32::try_from(steps).unwrap_or(u32::MAX)),
        usd: budget,
        tokens: cli.max_tokens,
    };
    let (folder, attribution) = (cwd.clone(), settings.attribution.clone());
    let earlier_swarm = saved.resume.as_ref().and_then(|resume| resume.swarm.clone());
    let homes = swarm_homes(&config.paths().data, saved.scratch.as_ref());
    let worker =
        agents.model.clone().or_else(|| (provider.name == "blink").then(|| DEFAULT_MODEL.to_owned()));
    let swarm = SwarmSetup { homes, worker };
    let session = Session::start(
        parts,
        SessionOptions {
            session_id: session_id.clone(),
            conversation: Some(session_id.clone()),
            cwd,
            model,
            effort,
            permission_mode: mode,
            second_look,
            system_prompt: prompt.text(),
            opening: Some(opening),
            opening_rest: Some(Box::pin(async move { facts::repository(&folder, &attribution).await })),
            limits,
            compaction,
            attended,
            retry: RetryPolicy::default(),
            masker: Masker::new(provider.key.into_iter().chain(stand_ins.keys)),
            version: env!("CARGO_PKG_VERSION").into(),
            resume: saved.resume,
            hooks,
            agents,
            swarm: Some(swarm),
            review,
            reviewer: settings.review.model.clone(),
        },
    );
    Ok(Assembled {
        session,
        session_id,
        start,
        notes: notes.into_kept(),
        scratch: saved.scratch,
        config,
        held: waits,
        servers: live,
        swarm: earlier_swarm,
    })
}

/// Beside our data and not in it: the sandbox hides our data from every command, and the checks of
/// a swarm run in its copies.
pub fn swarm_homes(data: &Path, scratch: Option<&TempDir>) -> PathBuf {
    let name = data.file_name().unwrap_or_default().to_string_lossy();
    scratch.map_or_else(
        || data.with_file_name(format!("{name}-swarms")),
        |scratch| scratch.path().join("swarms"),
    )
}

fn failed(error: StoreError) -> Failure {
    match error {
        StoreError::Io { .. } => Failure { exit: Exit::Failed, message: error.to_string() },
        error => usage(error),
    }
}

/// The text of an option that takes JSON or the name of a file with it.
fn file_or_json(option: &str, given: &str) -> Result<(String, String), Failure> {
    if given.trim_start().starts_with('{') {
        return Ok((format!("<{option}>"), given.to_owned()));
    }
    let text = std::fs::read_to_string(given)
        .map_err(|error| usage(format!("{option}: the file {given} can't be read: {error}")))?;
    Ok((given.to_owned(), text))
}

/// The command line counts as the strongest settings, so that one place decides what holds.
fn load_config(cli: &RunArgs, paths: Paths, cwd: PathBuf, notes: &Notes) -> Result<Config, Failure> {
    let mut options = Options::new(paths, cwd);
    options.levels = cli.setting_sources.unwrap_or_default();
    for given in &cli.settings {
        let (name, text) = file_or_json("--settings", given)?;
        options.command_line.push((name, text));
    }
    for folder in &cli.add_dir {
        if !folder.is_dir() {
            return Err(usage(format!("--add-dir: there is no folder {}.", folder.display())));
        }
    }
    for given in &cli.mcp_config {
        let (name, text) = file_or_json("--mcp-config", given)?;
        let given: Value = serde_json::from_str(&text).map_err(|error| usage(format!("{name}: {error}")))?;
        // Both `{"mcpServers": {...}}` and the servers alone.
        let servers = given.get("mcpServers").cloned().unwrap_or(given);
        options.command_line.push((name, json!({ "mcpServers": servers }).to_string()));
    }
    let mut denied = split_rules(&cli.disallowed_tools);
    denied.extend(cli.without.iter().filter_map(|extra| match extra {
        Extra::WebSearch => Some("WebSearch".to_owned()),
        Extra::Agents => Some("Task".to_owned()),
        Extra::Notes => None,
    }));
    let mut own = json!({"permissions": {
        "allow": split_rules(&cli.allowed_tools),
        "deny": denied,
        "additionalDirectories": cli.add_dir,
    }});
    if cli.bare || cli.without.contains(&Extra::Notes) {
        own["memory"] = json!({"enabled": false});
    }
    if !cli.fallback_model.is_empty() {
        own["fallbackModels"] = json!(cli.fallback_model);
    }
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

fn load(config: Config, cli: &RunArgs, notes: &Notes) -> Result<Loaded, Failure> {
    if cli.bare {
        // Every file is refused, so none is read.
        let instructions = Instructions::load(&config, &|_| true);
        return Ok(Loaded { config, found: Extensions::default(), instructions });
    }
    let read = |config: Config| {
        let found = config.find_extensions(&[]);
        // Until rules can be asked, no file is refused here; imports of keys and logins are
        // refused by the reader itself.
        let instructions = Instructions::load(&config, &|_| false);
        Loaded { config, found, instructions }
    };
    let loaded = read(config);
    let more = [loaded.found.held_back(), loaded.instructions.held_back()].concat();
    if cli.trust {
        return Ok(read(loaded.config.trust_project_with(&more, false).map_err(usage)?));
    }
    // With a person there, the screen asks.
    let waiting: Vec<&HeldBack> = loaded.config.held_back().iter().chain(&more).collect();
    if !notes.has_screen && !waiting.is_empty() {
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

struct Provider {
    name: String,
    /// The name of the model at this provider.
    model: String,
    client: Client,
    key: Option<Secret>,
    key_source: String,
    net: Net,
    /// The search that belongs to the account.
    search: Vec<Arc<dyn SearchProvider>>,
}

/// `provider:model` names a provider of the settings or a built-in one. Everything else is a
/// model of the Blink gateway, whose names have a slash before any colon.
async fn connect(cli: &RunArgs, config: &Config, named: &str, notes: &Notes) -> Result<Provider, Failure> {
    let net = Net::new(blinkcode_net::Settings::from_env());
    let environment = Environment::of_this_process();
    // A session that leaves nothing behind keeps no list of models either.
    let cache_folder = (!cli.no_session_persistence).then(|| config.paths().data.join("cache"));
    let options = ClientOptions { cache_folder, ..ClientOptions::default() };
    if let Some((name, model)) = named.split_once(':')
        && let Some(mut endpoint) = other_provider(config, name)
    {
        config.policy().provider(name).map_err(usage)?;
        let (key, key_source) = provider_key(config, &environment, &endpoint, notes).await?;
        if let Some(key) = &key {
            endpoint = endpoint.with_key(key.clone());
        }
        let client = Client::new(endpoint, net.clone(), options);
        let (name, model) = (name.into(), model.into());
        return Ok(Provider { name, model, client, key, key_source, net, search: Vec::new() });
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
    let (origin, key) = (hosts.ai("").origin().ascii_serialization(), chosen.key.clone());
    let search = BlinkSearch::new(net.clone(), &origin, move || Some(key.clone()));
    Ok(Provider {
        name: "blink".into(),
        model: named.into(),
        client: Client::new(endpoint, net.clone(), options),
        key: Some(chosen.key),
        key_source: chosen.source.to_string(),
        net,
        search: vec![Arc::new(search)],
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
        (Some(preset), Some(url)) => preset.moved_to(url),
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
    store: Store,
    writer: SessionWriter,
    /// Holds the whole store when the person wants no session file.
    scratch: Option<TempDir>,
    resume: Option<Resume>,
}

fn open_session(cli: &RunArgs, data: &Path, cwd: PathBuf) -> Result<Saved, Failure> {
    let id = cli.session_id.as_deref().map(str::parse::<SessionId>).transpose().map_err(failed)?;
    let new = NewSession { cwd: cwd.clone(), id, title: cli.name.clone() };
    if cli.no_session_persistence {
        let scratch = tempfile::tempdir()
            .map_err(|error| usage(format!("There is no place for temporary files: {error}")))?;
        let store = Store::open(scratch.path()).map_err(failed)?;
        let writer = store.create(new).map_err(failed)?;
        return Ok(Saved { store, writer, scratch: Some(scratch), resume: None });
    }
    let store = Store::open(data).map_err(failed)?;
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
    let resume = earlier.map(|_| replay(&writer)).transpose().map_err(failed)?;
    Ok(Saved { store, writer, scratch: None, resume })
}

fn replay(writer: &SessionWriter) -> Result<Resume, StoreError> {
    let replay: Replay = writer.reader()?.replay(None)?;
    let mut messages = replay.messages;
    if let Some(start) = replay.summary {
        messages.insert(0, blinkcode_protocol::Message::user(start));
    }
    let mut spent = Spent::default();
    for of_model in replay.spent.values() {
        spent.usage += of_model.usage;
        spent.usd += of_model.usd;
    }
    Ok(Resume {
        messages,
        todos: replay.todos,
        plan: replay.plan,
        usage: replay.usage,
        turn: replay.turn,
        spent,
        agents: replay.agents,
        schedules: replay.schedules,
        goal: replay.goal,
        swarm: replay.swarm,
    })
}

type Tools = Vec<Arc<dyn Tool>>;

/// What a session offers its model: tools sent with every request, and tools that are only
/// named. A bare name in a deny rule takes a tool away; `--tools` names the only ones to offer,
/// and those are all sent.
fn choose_tools(
    cli: &RunArgs,
    config: &Config,
    mut tools: Tools,
    attended: bool,
    has_skills: bool,
    has_servers: bool,
    notes: &Notes,
) -> (Tools, Tools) {
    let denied = &config.settings().permissions.deny;
    tools.retain(|tool| {
        let name = tool.spec().name.as_str();
        (attended || name != "AskUserQuestion")
            // The screen can't show a plan yet, and the session would wait for an answer that never
            // comes. This line goes when the screen has that view.
            && (!attended || name != "ExitPlanMode")
            && (has_skills || name != "Skill")
            && !denied.iter().any(|rule| rule == name)
    });
    let Some(wanted) = cli.tools.as_deref().filter(|wanted| *wanted != "default") else {
        let (later, now): (Vec<_>, Vec<_>) =
            tools.into_iter().partition(|tool| LATER.contains(&tool.spec().name.as_str()));
        // Without anything to find, the tool that finds is only a cost.
        let now =
            now.into_iter().filter(|tool| has_servers || !later.is_empty() || tool.spec().name != SEARCH);
        return (now.collect(), later);
    };
    let wanted: Vec<&str> = wanted.split([',', ' ']).filter(|name| !name.is_empty()).collect();
    for name in &wanted {
        if !tools.iter().any(|tool| tool.spec().name.eq_ignore_ascii_case(name)) {
            notes.add(format!("--tools: there is no tool {name}."));
        }
    }
    tools.retain(|tool| wanted.iter().any(|name| tool.spec().name.eq_ignore_ascii_case(name)));
    (tools, Vec::new())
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
    let mut ignored: Vec<String> = config
        .permission_rules()
        .into_iter()
        .filter(|rule| match rule.behavior {
            Behavior::Allow => false,
            Behavior::Deny => !tool_only(&rule.rule),
            Behavior::Ask => true,
        })
        .map(|rule| rule.rule)
        .collect();
    ignored
        .extend(config.settings().sandbox.read_only.iter().map(|place| format!("sandbox.readOnly {place}")));
    if !ignored.is_empty() {
        notes.add(format!(
            "This version can't apply these rules yet, so it asks about every call: {}",
            ignored.join(", ")
        ));
    }
    !ignored.is_empty()
}
