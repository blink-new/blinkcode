//! What is on this computer already: keys in variables, model servers that run, and the settings
//! of other tools. Only names and places come out of here, never a key.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use blinkcode_account::Environment;
use blinkcode_config::{Config, Paths};
use blinkcode_models::{Client, ClientOptions, Endpoint, Key};
use blinkcode_net::Net;
use serde::Serialize;

use super::{
    plan::Plan,
    read::{self, Wish},
};

/// Settings are small. What is larger is something else.
const LARGEST_FILE: u64 = 4 * 1024 * 1024;

/// The variable for an address, whose key stands beside it, and all that is read with it.
const GATEWAYS: [(&str, &str, &[&str]); 2] = [
    (
        "ANTHROPIC_BASE_URL",
        "anthropic",
        &["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_CUSTOM_HEADERS", "ANTHROPIC_MODEL"],
    ),
    ("OPENAI_BASE_URL", "openai", &["OPENAI_API_KEY", "OPENAI_MODEL"]),
];

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Found {
    /// What `blinkcode connect` takes.
    pub id: String,
    pub title: String,
    pub place: Place,
    /// It can be used right now, without another step.
    pub is_ready: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// A variable with a key.
    Variable(String),
    /// A server on this computer, with the number of its models.
    Running { address: String, models: usize },
    /// An address in a variable, such as `ANTHROPIC_BASE_URL` for a company's gateway.
    Address(&'static str),
    /// The settings of another tool.
    Settings { tool: &'static str, file: PathBuf },
}

impl Place {
    pub fn words(&self, home: Option<&Path>) -> String {
        match self {
            Self::Variable(name) => format!("key in {name}"),
            Self::Address(name) => format!("address in {name}"),
            Self::Running { address, models: 1 } => format!("runs at {address} with 1 model"),
            Self::Running { address, models } => format!("runs at {address} with {models} models"),
            Self::Settings { tool, file } => {
                let short = home.and_then(|home| file.strip_prefix(home).ok());
                let file =
                    short.map_or_else(|| file.display().to_string(), |file| format!("~/{}", file.display()));
                format!("in the settings of {tool}, {file}")
            }
        }
    }
}

/// Looks at everything at once. Asks nobody outside this computer.
pub async fn find(environment: &Environment, config: &Config, net: &Net) -> Vec<Found> {
    let mut all = in_variables(environment);
    let running = Client::find_local(net, &ClientOptions::default()).await;
    all.extend(running.iter().map(|client| {
        let endpoint = client.endpoint();
        let address =
            endpoint.resolve(&endpoint.base_url, "", |name| environment.get(name).map(str::to_owned));
        Found {
            id: endpoint.id.clone(),
            title: endpoint.title().into(),
            place: Place::Running {
                address: address.unwrap_or_else(|_| endpoint.base_url.clone()),
                models: client.catalog().list().len(),
            },
            is_ready: true,
        }
    }));
    all.extend(in_other_tools(environment, config).into_iter().map(|(found, _)| found));
    let policy = config.policy();
    all.retain(|found| policy.provider(&found.id).is_ok());
    all
}

fn in_variables(environment: &Environment) -> Vec<Found> {
    let others = Endpoint::presets().iter().filter(|preset| preset.id != "blink");
    others
        .filter_map(|preset| {
            let Key::Env(names) = &preset.key else { return None };
            // With an address of its own beside it, the key belongs to that one.
            let gateway = GATEWAYS.iter().find(|(_, id, _)| *id == preset.id);
            if gateway.is_some_and(|(address, ..)| environment.get(address).is_some()) {
                return None;
            }
            let name =
                names.iter().find(|name| environment.get(name).is_some_and(|key| !key.trim().is_empty()))?;
            Some(Found {
                id: preset.id.clone(),
                title: preset.title().into(),
                place: Place::Variable(name.clone()),
                is_ready: true,
            })
        })
        .collect()
}

/// Providers with an address of their own in the settings of other tools, each with its plan.
/// Only the person's own files count: those of a project come from somebody else.
pub fn in_other_tools(environment: &Environment, config: &Config) -> Vec<(Found, Plan)> {
    let mut there: BTreeSet<(String, String)> = BTreeSet::new();
    let mut all = Vec::new();
    let mut offer = |wish: Wish, place: Place| {
        let address = wish.address.clone();
        let Ok(plan) = Plan::from_wish(wish, None, config) else { return };
        let is_connected = config.settings().providers.contains_key(&plan.id);
        if plan.id != "blink" && !is_connected && there.insert((plan.id.clone(), address)) {
            all.push((
                Found { id: plan.id.clone(), title: plan.title.clone(), place, is_ready: false },
                plan,
            ));
        }
    };
    for (address, _, beside) in GATEWAYS {
        if let Some(wish) = in_gateway(environment, address, beside) {
            offer(wish, Place::Address(address));
        }
    }
    for (tool, file) in files(environment, config.paths()) {
        let Some(text) = text_of(&file) else { continue };
        let wishes = if file.extension().is_some_and(|end| end == "toml") {
            read::settings::from_toml(&text)
        } else {
            blinkcode_config::read_json(&text).map_or(Ok(Vec::new()), |root| read::settings::in_json(&root))
        };
        // A file that can't be read is the business of the tool it belongs to.
        for wish in wishes.unwrap_or_default() {
            offer(wish, Place::Settings { tool, file: file.clone() });
        }
    }
    all
}

/// The key stays in its variable: only the name goes on.
fn in_gateway(environment: &Environment, address: &str, beside: &[&str]) -> Option<Wish> {
    let mut set = BTreeMap::from([(address.to_owned(), environment.get(address)?.to_owned())]);
    for name in beside {
        if let Some(value) = environment.get(name).filter(|value| !value.trim().is_empty()) {
            let is_key = name.ends_with("_KEY") || name.ends_with("_TOKEN");
            set.insert((*name).into(), if is_key { format!("${{{name}}}") } else { value.into() });
        }
    }
    read::from_variables(&set)?.ok()
}

fn files(environment: &Environment, paths: &Paths) -> Vec<(&'static str, PathBuf)> {
    let Some(home) = paths.home.as_ref() else { return Vec::new() };
    let folder =
        |name: &str, usual: &str| environment.get(name).map_or_else(|| home.join(usual), PathBuf::from);
    let opencode = folder("XDG_CONFIG_HOME", ".config").join("opencode");
    vec![
        ("OpenCode", opencode.join("opencode.jsonc")),
        ("OpenCode", opencode.join("opencode.json")),
        ("Codex", folder("CODEX_HOME", ".codex").join("config.toml")),
        ("Claude Code", folder("CLAUDE_CONFIG_DIR", ".claude").join("settings.json")),
    ]
}

fn text_of(file: &Path) -> Option<String> {
    let about = fs::metadata(file).ok()?;
    (about.is_file() && about.len() <= LARGEST_FILE).then(|| fs::read_to_string(file).ok())?
}
