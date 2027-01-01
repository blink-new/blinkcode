//! The settings of a session: the files, with what the command line says on top, and everything
//! they and the folder bring.

use std::{
    path::{Path, PathBuf},
    sync::PoisonError,
};

use blinkcode_config::{Config, Extensions, HeldBack, Instructions, Options, Paths, PullRequest};
use serde_json::{Value, json};

use super::{Failure, Headline, Notes, company, live, own_models, rules, told, usage};
use crate::{
    headless::args::{Extra, RunArgs, split_rules},
    import, servers,
};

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
pub fn load_config(cli: &RunArgs, paths: Paths, cwd: PathBuf, notes: &Notes) -> Result<Config, Failure> {
    let mut options = Options::new(paths, cwd);
    options.levels = cli.setting_sources.unwrap_or_default();
    // In the build of a pull request its author wrote what lies here, and nobody looks at it first.
    options.pull_request = PullRequest::detect().filter(|_| !notes.has_screen);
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
    if let Some(model) = &cli.model {
        own["model"] = json!(model);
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
    let read_from = config.project_files().to_string();
    if !read_from.is_empty() {
        // It changes what counts.
        notes.speak_up(read_from);
    }
    let remembers = !cli.no_session_persistence;
    let is_news =
        |file: &Path, all: &str| !remembers || told::is_news(&config.paths().data, told::SETTINGS, file, all);
    live::said_once(&config, is_news).into_iter().for_each(|note| notes.take(note));
    if let Some(text) =
        asks_nothing(&config).filter(|text| notes.has_screen && is_news(Path::new(NO_QUESTIONS), text))
    {
        notes.speak_up(text);
    }
    live::said(&config).into_iter().for_each(|note| notes.take(note));
    company::may_start(&config).map_err(usage)?;
    company::not_applied(&config).into_iter().for_each(|text| notes.speak_up(text));
    own_models::check(cli, &config, notes);
    if !cli.bare {
        from_others(&config, remembers, notes);
    }
    Ok(config)
}

const NO_QUESTIONS: &str = "permissions.denyInsteadOfPrompting";

/// For somebody who would wonder why the agent never asks.
fn asks_nothing(config: &Config) -> Option<String> {
    let origin =
        config.origin(NO_QUESTIONS).filter(|_| config.settings().permissions.deny_instead_of_prompting)?;
    Some(format!(
        "`{NO_QUESTIONS}` is on ({origin}). What would need your yes is refused, and the agent can't ask you anything."
    ))
}

/// What other programs have for us. The first start names it, and `/doctor` says what to do.
fn from_others(config: &Config, may_write: bool, notes: &Notes) {
    let settings = import::found_new(config, may_write);
    let is_first = notes.has_screen && may_write && import::is_first_start(config);
    if is_first {
        let tools = settings.as_ref().map(|_| import::tools(config)).unwrap_or_default();
        let servers = servers::elsewhere(config);
        if let Some(offer) = &servers {
            notes.set_up(offer.in_words());
        }
        *notes.headline.lock().unwrap_or_else(PoisonError::into_inner) =
            Headline::new(&tools, servers.as_ref());
    }
    if let Some(text) = settings {
        notes.set_up(text);
    }
}

/// The settings and everything they and the folder bring.
pub struct Loaded {
    pub config: Config,
    pub found: Extensions,
    pub instructions: Instructions,
}

pub fn load(config: Config, cli: &RunArgs, notes: &Notes) -> Result<Loaded, Failure> {
    if cli.bare {
        // Every file is refused, so none is read.
        let instructions = Instructions::load(&config, &|_| true);
        return Ok(Loaded { config, found: Extensions::default(), instructions });
    }
    let read = |config: Config| {
        let found = config.find_extensions(&[]);
        let instructions = Instructions::load(&config, &rules::refuses(&config));
        Loaded { config, found, instructions }
    };
    let loaded = read(config);
    let more = [loaded.found.held_back(), loaded.instructions.held_back()].concat();
    if cli.trust {
        let trusted = loaded.config.trust_project_with(&more, false).map_err(usage)?;
        // What counts only now can have mistakes too.
        let known = live::said(&loaded.config);
        let new = live::said(&trusted).into_iter().filter(|note| !known.contains(note));
        new.for_each(|note| notes.take(note));
        return Ok(read(trusted));
    }
    // With a person there, the screen asks.
    let waiting: Vec<&HeldBack> = loaded.config.held_back().iter().chain(&more).collect();
    if !notes.has_screen && !waiting.is_empty() {
        let mut names: Vec<String> =
            waiting.iter().map(|held| format!("{} {}", held.kind, held.name)).collect();
        names.truncate(5);
        let more = if waiting.len() > 5 { format!(" and {} more", waiting.len() - 5) } else { String::new() };
        notes.speak_up(format!(
            "This folder isn't trusted, so these are off: {}{more}. Use --trust to allow them for this run.",
            names.join(", ")
        ));
    }
    Ok(loaded)
}
