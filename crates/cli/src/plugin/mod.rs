//! `blinkcode plugin`: what a plugin would run is shown before anything of it is installed, and
//! installing runs nothing.

mod download;
mod show;

use std::io::IsTerminal;

use blinkcode_config::{Config, Fetched, Kind, Level, Options, Paths, Plugin, PluginError, Plugins, Switch};
use clap::ValueEnum;
use serde_json::{Value, json};

use crate::{account::Failure, exit::Exit, out};

#[derive(clap::Args)]
pub struct Arguments {
    /// Print one JSON object per line. The last object reports the result.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(clap::Subcommand)]
enum Command {
    /// Install a plugin: `name@marketplace`, a Git address, `owner/repo`, or a folder
    #[command(alias = "add")]
    Install {
        plugin: String,
        #[command(flatten)]
        place: Place,
        #[command(flatten)]
        yes: Yes,
    },
    /// List installed plugins and any errors
    List,
    /// Show a plugin's contents, commands and costs
    #[command(alias = "details")]
    Show { plugin: String },
    /// Enable a plugin
    #[command(alias = "enable")]
    On {
        plugin: String,
        #[command(flatten)]
        place: Place,
    },
    /// Disable a plugin and keep its files
    #[command(alias = "disable")]
    Off {
        plugin: String,
        #[command(flatten)]
        place: Place,
    },
    /// Update one or all plugins
    #[command(alias = "upgrade")]
    Update {
        plugin: Option<String>,
        #[command(flatten)]
        yes: Yes,
    },
    /// Remove a plugin
    #[command(alias = "uninstall")]
    Remove {
        plugin: String,
        #[command(flatten)]
        place: Place,
        /// Delete what it saved too
        #[arg(long)]
        data: bool,
    },
    /// Check a plugin or a marketplace you are making
    Validate {
        #[arg(default_value = ".")]
        folder: std::path::PathBuf,
    },
    /// Manage plugin marketplaces
    #[command(subcommand)]
    Marketplace(Marketplace),
}

#[derive(clap::Subcommand)]
enum Marketplace {
    /// Add one: `owner/repo`, `owner/repo#tag`, a Git address, the web address of its JSON, or a folder
    Add {
        source: String,
        #[command(flatten)]
        place: Place,
    },
    /// List marketplaces and available plugins
    List,
    /// Refresh one or all marketplaces without updating installed plugins
    Update { name: Option<String> },
    /// Remove a marketplace and keep its installed plugins
    Remove {
        name: String,
        #[command(flatten)]
        place: Place,
    },
}

#[derive(clap::Args)]
struct Place {
    /// For whom: you everywhere (user), everybody in this project, or you in this project (local)
    #[arg(short, long, value_enum, default_value_t = Where::User)]
    scope: Where,
}

#[derive(clap::Args)]
struct Yes {
    /// Skip confirmation and still show what the plugin runs
    #[arg(short, long)]
    yes: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum Where {
    User,
    Project,
    Local,
}

impl Place {
    fn level(&self) -> Level {
        match self.scope {
            Where::User => Level::User,
            Where::Project => Level::Project,
            Where::Local => Level::ProjectLocal,
        }
    }

    fn words(&self) -> &'static str {
        match self.scope {
            Where::User => "for you, in every project",
            Where::Project => "for everybody who works on this project",
            Where::Local => "for you, in this project",
        }
    }
}

/// How a command ended when nothing went wrong: a sentence, and the same for scripts.
struct Done {
    words: String,
    data: Value,
    exit: Exit,
}

impl Done {
    fn new(words: impl Into<String>, data: Value) -> Result<Self, Failure> {
        Ok(Self { words: words.into(), data, exit: Exit::Done })
    }
}

/// What a person asked for and can't have ends like any other wrong use of the program.
fn refused(error: PluginError) -> Failure {
    let exit = match error {
        PluginError::Refused(_) | PluginError::Policy(_) => Exit::Usage,
        _ => Exit::Failed,
    };
    Failure::new(error.to_string(), exit)
}

pub fn run(arguments: Arguments) -> Exit {
    let as_json = arguments.json;
    let ended = load().and_then(|config| work(&config, arguments.command, as_json));
    let (exit, words, data) = match ended {
        Ok(done) => (done.exit, done.words, done.data),
        Err(failure) => (failure.exit, failure.words, Value::Null),
    };
    if as_json {
        let ok = exit == Exit::Done;
        out::line(&json!({"type": "result", "ok": ok, "message": words, "data": data}).to_string());
    } else if exit != Exit::Done {
        out::error(&words);
    } else if !words.is_empty() {
        out::line(&words);
    }
    exit
}

fn load() -> Result<Config, Failure> {
    Ok(Config::load(Options::new(Paths::from_env()?, std::env::current_dir()?))?)
}

/// For `/doctor`: plugins that some settings switch on, also those of Claude Code, and that aren't here.
pub fn missing(config: &Config) -> Option<String> {
    let what = match config.plugins().missing().ok()?.len() {
        0 => return None,
        1 => "1 plugin in your settings isn't".to_owned(),
        count => format!("{count} plugins in your settings aren't"),
    };
    Some(format!("{what} installed here. `blinkcode plugin list` says how to get what is missing."))
}

/// The store of plugins, with our own way to the network.
fn from(config: &Config) -> Plugins<'_> {
    config.plugins().with_web(&download::get)
}

fn work(config: &Config, command: Command, as_json: bool) -> Result<Done, Failure> {
    let plugins = from(config);
    match command {
        Command::Install { plugin, place, yes } => {
            // For everybody in the project it is the newest, and that becomes the version of the project.
            let fetched = match place.level() {
                Level::Project => plugins.fetch(&plugin),
                _ => plugins.fetch_for_here(&plugin),
            };
            let fetched = fetched.map_err(refused)?;
            let (id, version) = (fetched.id.clone(), fetched.version.clone());
            agree(&fetched, None, place.words(), yes.yes, as_json)?;
            let config = plugins.install(fetched, place.level()).map_err(refused)?;
            let file = config.file_of(place.level()).unwrap_or_default();
            Done::new(
                format!("Installed {id} {version} {}. Written to {}.", place.words(), file.display()),
                json!({"id": id, "version": version, "file": file}),
            )
        }
        Command::List => {
            let found = config.find_extensions(&[]);
            show::list(found.plugins(), as_json);
            let missing = plugins.missing().map_err(refused)?;
            show::missing(&missing, as_json);
            let count = found.plugins().len();
            let words = if count == 0 && missing.is_empty() {
                "No plugin is installed. `blinkcode plugin install --help` shows how to add one."
            } else {
                ""
            };
            Done::new(words, json!({"count": count, "missing": missing.len()}))
        }
        Command::Show { plugin } => {
            let found = config.find_extensions(&[]);
            let plugin = named(found.plugins(), &plugin)?;
            show::one(config, &found, plugin, as_json);
            Done::new("", json!({"id": plugin.id}))
        }
        Command::On { plugin, place } => switch(config, &plugin, Switch::On, &place),
        Command::Off { plugin, place } => switch(config, &plugin, Switch::Off, &place),
        Command::Update { plugin, yes } => update(config, plugin.as_deref(), yes.yes, as_json),
        Command::Remove { plugin, place, data } => {
            let id = named(config.find_extensions(&[]).plugins(), &plugin)?.id.clone();
            let config = plugins.remove(&id, place.level(), data).map_err(refused)?;
            let still = config.find_extensions(&[]).plugins().iter().find(|there| there.id == id).cloned();
            match still.filter(|there| there.state.is_on()) {
                Some(there) => Err(Failure::new(
                    format!("{id} is still used: {} asks for it. Remove it there too.", there.origin),
                    Exit::Failed,
                )),
                None => Done::new(format!("Removed {id}."), json!({"id": id})),
            }
        }
        Command::Validate { folder } => {
            let problems = plugins.validate(&folder);
            show::problems(&problems, as_json);
            if problems.is_empty() {
                Done::new("All is well.", json!({"problems": 0}))
            } else {
                let count = problems.len();
                let words = format!("{count} mistake{}.", if count == 1 { "" } else { "s" });
                Ok(Done { words, data: json!({"problems": count}), exit: Exit::Failed })
            }
        }
        Command::Marketplace(command) => marketplace(config, command, as_json),
    }
}

fn marketplace(config: &Config, command: Marketplace, as_json: bool) -> Result<Done, Failure> {
    let plugins = from(config);
    match command {
        Marketplace::Add { source, place } => {
            let (name, config) = plugins.add_marketplace(&source, place.level()).map_err(refused)?;
            let known = from(&config).marketplaces().map_err(refused)?;
            let count = known.iter().find(|known| known.name == name).map_or(0, |known| known.plugins.len());
            Done::new(
                format!(
                    "Added {name} {}. It offers {count} plugins. Nothing of them is installed.",
                    place.words()
                ),
                json!({"name": name, "plugins": count}),
            )
        }
        Marketplace::List => {
            let known = plugins.marketplaces().map_err(refused)?;
            show::marketplaces(&known, as_json);
            let more = plugins.marketplaces_to_fetch().map_err(refused)?;
            show::marketplaces_to_fetch(&more, as_json);
            let words = if known.is_empty() && more.is_empty() {
                "There is none yet. `blinkcode plugin marketplace add owner/repo` adds one."
            } else {
                ""
            };
            Done::new(words, json!({"count": known.len(), "not_fetched": more.len()}))
        }
        Marketplace::Update { name } => {
            let names: Vec<String> = match name {
                Some(name) => vec![name],
                None => {
                    plugins.marketplaces().map_err(refused)?.into_iter().map(|known| known.name).collect()
                }
            };
            for name in &names {
                plugins.update_marketplace(name).map_err(refused)?;
            }
            Done::new(format!("Newest list of: {}.", names.join(", ")), json!({"names": names}))
        }
        Marketplace::Remove { name, place } => {
            if !plugins.marketplaces().map_err(refused)?.iter().any(|known| known.name == name) {
                return Err(Failure::new(format!("There is no marketplace {name}."), Exit::Usage));
            }
            plugins.remove_marketplace(&name, place.level()).map_err(refused)?;
            Done::new(format!("Forgot {name}. Plugins from it stay."), json!({"name": name}))
        }
    }
}

fn switch(config: &Config, plugin: &str, to: Switch, place: &Place) -> Result<Done, Failure> {
    let id = named(config.find_extensions(&[]).plugins(), plugin)?.id.clone();
    let config = config.set_switch(Kind::Plugin, &id, to, place.level())?;
    let found = config.find_extensions(&[]);
    let now = named(found.plugins(), &id)?;
    let (wanted, word) = (to == Switch::On, if to == Switch::On { "on" } else { "off" });
    if now.state.is_on() != wanted {
        // A stronger file, or the company, says something else.
        let words = format!("Written, but {id} stays {}.", show::state(&now.state));
        return Err(Failure::new(words, Exit::Failed));
    }
    Done::new(format!("{id} is {word} {}.", place.words()), json!({"id": id, "on": wanted}))
}

fn update(config: &Config, plugin: Option<&str>, yes: bool, as_json: bool) -> Result<Done, Failure> {
    let found = config.find_extensions(&[]);
    let all: Vec<&Plugin> = match plugin {
        Some(plugin) => vec![named(found.plugins(), plugin)?],
        None => found.plugins().iter().collect(),
    };
    let mut done = Vec::new();
    for plugin in all {
        let Some(fetched) = from(config).update(&plugin.id).map_err(refused)? else { continue };
        agree(&fetched, Some(&plugin.version), "in place of the one you have", yes, as_json)?;
        done.push(json!({"id": fetched.id, "from": plugin.version, "to": fetched.version}));
        // It stays at the level that switched it on.
        from(&load()?).install(fetched, plugin.origin.level).map_err(refused)?;
    }
    let words = match done.len() {
        0 => "Everything is up to date.".to_owned(),
        1 => "Updated 1 plugin. Running sessions keep the version they have.".to_owned(),
        count => format!("Updated {count} plugins. Running sessions keep the versions they have."),
    };
    Done::new(words, json!({"updated": done}))
}

/// Shows what a plugin would run, and asks.
fn agree(
    fetched: &Fetched,
    before: Option<&str>,
    place: &str,
    yes: bool,
    as_json: bool,
) -> Result<(), Failure> {
    show::before_install(fetched, before, as_json);
    if yes {
        return Ok(());
    }
    let is_there = std::io::stdin().is_terminal() && std::io::stderr().is_terminal() && !as_json;
    if !is_there {
        let words = "Nothing was installed. Review the commands and use `--yes` to approve them.";
        return Err(Failure::new(words, Exit::Usage));
    }
    if out::ask(&format!("Install it {place}? [y/N] "))? {
        Ok(())
    } else {
        Err(Failure::new("Nothing was installed.", Exit::Failed))
    }
}

/// `name@marketplace`, or `name` alone when only one has it.
fn named<'a>(all: &'a [Plugin], name: &str) -> Result<&'a Plugin, Failure> {
    let short = |plugin: &Plugin| plugin.id.split('@').next() == Some(name);
    let found: Vec<&Plugin> = match all.iter().find(|plugin| plugin.id == name) {
        Some(plugin) => vec![plugin],
        None => all.iter().filter(|plugin| short(plugin)).collect(),
    };
    match found[..] {
        [plugin] => Ok(plugin),
        [] => Err(Failure::new(format!("Plugin {name} isn't installed"), Exit::Usage)),
        _ => {
            let names: Vec<&str> = found.iter().map(|plugin| plugin.id.as_str()).collect();
            Err(Failure::new(format!("Which one? {}", names.join(", ")), Exit::Usage))
        }
    }
}
