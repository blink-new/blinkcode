//! The servers of other tools as a person is offered them: each once, with what to know before the
//! yes.

use std::{cmp::Reverse, collections::BTreeMap, fs, path::PathBuf};

use serde_json::Value;
use url::{Host, Url};

use crate::{
    Found, Places, Scope, ServerConfig, ServerEntry, Transport, find_foreign,
    find_keys::{has_keys, replace_keys},
    import::same,
    keys::change_texts,
    variables::{Piece, Variables, pieces},
};

/// A server that others on this computer have, and that isn't here yet.
#[derive(Debug, Clone)]
pub struct Elsewhere {
    /// Under the name it gets here. For [`import`](crate::import).
    pub server: Found,
    /// Every tool that has it, the one the person uses most first.
    pub tools: Vec<&'static str>,
    /// It runs on this computer.
    pub is_program: bool,
    /// Taking it needs no thought: it runs nothing here, the person set it up themselves, and its
    /// address can't be listened to.
    pub is_plain: bool,
    /// Why it isn't, in a few words. Empty when it is.
    pub why_not: &'static str,
    /// Somebody wrote a key into its entry, which is copied.
    pub has_key: bool,
    /// What else to know, in sentences without an end.
    pub about: Vec<String>,
}

/// What other tools have, without what is `here`. A name in `taken` belongs to somebody else already.
/// `environment` is what a server could read.
pub fn find_elsewhere(
    places: &Places,
    here: &[ServerEntry],
    taken: &[String],
    environment: &BTreeMap<String, String>,
) -> Vec<Elsewhere> {
    let variables = Variables {
        environment: environment.clone(),
        project: places.project.clone(),
        keys: BTreeMap::new(),
    };
    let mut all = find_foreign(places);
    all.sort_by_key(|found| Reverse(prompts_in(places, found.tool)));
    let mut tools: Vec<&str> = all.iter().map(|found| found.tool).collect();
    tools.dedup();
    let (good, bad): (Vec<_>, Vec<_>) = all.into_iter().partition(|found| found.problem.is_none());
    let here: Vec<(&str, Option<String>)> =
        here.iter().map(|entry| (&*entry.name, target(&entry.definition))).collect();
    let mut rows: Vec<(String, Elsewhere)> = Vec::new();
    for found in good {
        let leads_to = target(&found.definition);
        let own_name = format!("{}-{}", found.name, found.tool.to_lowercase().replace(' ', "-"));
        let is_here = here.iter().any(|(name, target)| {
            *target == leads_to && (is_name(name, &found.name) || is_name(name, &own_name))
        });
        if is_here {
            continue;
        }
        let twin = rows.iter_mut().find(|(name, row)| {
            target(&row.server.definition) == leads_to
                && (is_name(name, &found.name) || same(&row.server.definition, &found.definition, ""))
        });
        if let Some((_, twin)) = twin {
            if !twin.tools.contains(&found.tool) {
                twin.tools.push(found.tool);
            }
            // Not every tool was given the key, and without it the server is of no use.
            if gives(&found.definition) > gives(&twin.server.definition) {
                let tools = std::mem::take(&mut twin.tools);
                let name = twin.server.name.clone();
                let tool = twin.server.tool;
                *twin = Elsewhere { tools, ..offer(found, name, places, &variables) };
                twin.server.tool = tool;
            }
            continue;
        }
        let is_taken = |name: &str| {
            here.iter().any(|(other, _)| is_name(other, name))
                || taken.iter().any(|other| is_name(other, name))
                || rows.iter().any(|(_, row)| is_name(&row.server.name, name))
        };
        let name = found.name.clone();
        let new_name = if is_taken(&name) { own_name } else { name.clone() };
        // The same tool can have it for the person and for the project.
        if is_taken(&new_name) {
            continue;
        }
        rows.push((name, offer(found, new_name, places, &variables)));
    }
    for found in bad {
        let is_known = rows.iter().any(|(name, _)| is_name(name, &found.name))
            || here.iter().any(|(name, _)| is_name(name, &found.name));
        if !is_known {
            rows.push((found.name.clone(), without_use(found)));
        }
    }
    let place = |row: &Elsewhere| tools.iter().position(|tool| *tool == row.server.tool);
    rows.sort_by_cached_key(|(_, row)| (place(row), row.server.name.to_lowercase()));
    rows.into_iter().map(|(_, row)| row).collect()
}

/// How much an entry gives its server to work with: a key counts more than other headers and variables.
fn gives(definition: &Value) -> (bool, usize) {
    let count = |field: &str| definition[field].as_object().map_or(0, serde_json::Map::len);
    (has_keys(definition), count("headers") + count("env"))
}

/// How much the person has asked this tool, by the file of their prompts. The others come after
/// these, in the order in which we look.
fn prompts_in(places: &Places, tool: &str) -> u64 {
    let folder = match tool {
        "Claude Code" => ".claude",
        "Codex" => ".codex",
        _ => return 0,
    };
    fs::metadata(places.home.join(folder).join("history.jsonl")).map_or(0, |file| file.len())
}

fn is_name(one: &str, other: &str) -> bool {
    one.eq_ignore_ascii_case(other)
}

/// Where an entry leads, the same with a key written out, with another key, and with a kept one.
fn target(definition: &Value) -> Option<String> {
    let bare = replace_keys(definition, &mut |_, _| "…".into());
    let bare = change_texts(&bare, &mut |text| {
        let whole = |piece: &Piece<'_>| matches!(piece, Piece::Key(_));
        if !pieces(text).iter().any(whole) {
            return text.to_owned();
        }
        let shown = pieces(text).into_iter().map(|piece| match piece {
            Piece::Text(text) => text.to_owned(),
            Piece::Key(_) => "…".to_owned(),
            Piece::Variable { name, .. } => format!("${{{name}}}"),
        });
        shown.collect()
    });
    let config = ServerConfig::parse("", &bare).ok()?;
    Some(config.target().trim_end_matches('/').to_owned())
}

fn offer(found: Found, name: String, places: &Places, variables: &Variables) -> Elsewhere {
    let config = ServerConfig::parse(&name, &found.definition).ok();
    let mut about = Vec::new();
    // What it would do here says more than the rest, so the first of these stays.
    let mut why_not = "";
    let is_program = match config.as_ref().map(|config| &config.transport) {
        Some(Transport::Http(remote) | Transport::Sse(remote)) => {
            if !is_safe(&remote.url) {
                let is_open = remote.url.starts_with("http://");
                why_not = if is_open { "not encrypted" } else { "check its address" };
                about.extend(is_open.then(|| "Not encrypted (HTTP)".to_owned()));
            }
            if let Some(command) = &remote.headers_helper {
                why_not = "runs a command here";
                let command = blinkcode_config::hide_secrets(command);
                about.push(format!("Runs a local command to get request headers: {command}"));
            }
            false
        }
        Some(Transport::Stdio(launch)) => {
            if !launch.env.is_empty() {
                let names: Vec<&str> = launch.env.keys().map(String::as_str).collect();
                about.push(format!("This server receives these environment variables: {}", names.join(", ")));
            }
            why_not = "runs on this computer";
            true
        }
        None => {
            why_not = "can't be read";
            false
        }
    };
    let mut missing = Vec::new();
    change_texts(&found.definition, &mut |text| {
        missing.extend(variables.fill_for_show(text).err().filter(|why| !missing.contains(why)));
        String::new()
    });
    if let Some(why) = missing.first() {
        or(&mut why_not, "can't start yet");
        about.push(format!("Can't start yet: {why}"));
    }
    if found.scope == Scope::Local {
        // In the home folder the person's own files lie in the project, too.
        let is_of_project = found.file != places.home.join(".claude.json");
        if is_of_project {
            or(&mut why_not, "from this project's files");
            about.push("Defined in this project's files".to_owned());
        } else {
            about.push("Only for this project".to_owned());
        }
    }
    if !is_name(&name, &found.name) {
        or(&mut why_not, "renamed");
        about.push(format!("Renamed because another server is named {}", found.name));
    }
    Elsewhere {
        tools: vec![found.tool],
        is_program,
        is_plain: why_not.is_empty(),
        why_not,
        has_key: has_keys(&found.definition),
        about,
        server: Found { name, ..found },
    }
}

fn or(why_not: &mut &'static str, other: &'static str) {
    if why_not.is_empty() {
        *why_not = other;
    }
}

/// One that can't be taken over, which is told and not hidden.
fn without_use(mut found: Found) -> Elsewhere {
    if found.name.is_empty() {
        let name = found.file.file_name().map(PathBuf::from).unwrap_or_default();
        found.name = name.display().to_string();
        found.target = found.file.display().to_string();
    }
    Elsewhere {
        tools: vec![found.tool],
        is_program: false,
        is_plain: false,
        why_not: "",
        has_key: false,
        about: Vec::new(),
        server: found,
    }
}

/// Nobody between here and there can read along.
fn is_safe(address: &str) -> bool {
    let Ok(address) = Url::parse(address) else { return false };
    let is_here = match address.host() {
        Some(Host::Domain(name)) => name == "localhost",
        Some(Host::Ipv4(address)) => address.is_loopback(),
        Some(Host::Ipv6(address)) => address.is_loopback(),
        None => false,
    };
    address.scheme() == "https" || is_here
}
