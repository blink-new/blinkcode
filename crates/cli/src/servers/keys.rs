//! Keys in the entries of servers, which belong in the keychain and not in the settings.

use std::path::PathBuf;

use blinkcode_account::SecretPlace;
use blinkcode_config::{Config, Edit, Level};
use blinkcode_mcp::{Kept, Keys, has_keys};
use serde_json::Value;

pub fn keys(config: &Config) -> Keys {
    Keys::new(SecretPlace::of_this_computer(&config.paths().data))
}

/// For a person whose keychain can't be used, such as on a Mac they came to over SSH.
pub fn in_files(config: &Config) -> Keys {
    Keys::new(SecretPlace::in_files(&config.paths().data))
}

/// One line about where a key went.
pub fn place(kept: &Kept) -> String {
    match kept {
        Kept::Keychain => {
            "The key is in the system keychain. Settings contain only a reference to it.".into()
        }
        Kept::File(file) => format!(
            "This computer has no keychain, so the key is in {}, which only you can read. Settings contain only a \
             reference to it.",
            file.display()
        ),
    }
}

/// A key somebody wrote out, by the name of the server and the file.
pub struct Open {
    pub server: String,
    pub file: PathBuf,
    level: Level,
    definition: Value,
}

/// Every key written out in the settings, also in files that others wrote.
pub fn open(config: &Config) -> Vec<Open> {
    let files = config.explain_at(&["mcpServers"]).into_iter().filter_map(|place| match place.value {
        Value::Object(servers) => Some((place.origin, servers)),
        _ => None,
    });
    let servers = files.flat_map(|(origin, servers)| {
        servers.into_iter().map(move |(server, definition)| Open {
            server,
            definition,
            file: origin.file.clone(),
            level: origin.level,
        })
    });
    // One that waits for a yes lies as open as the others, but `config` gives only the question.
    let waiting = config.held_back().iter().filter(|held| held.kind == "mcpServers").filter_map(|held| {
        let text = std::fs::read_to_string(&held.origin.file).ok()?;
        let mut all: Value = serde_json::from_str(&text).ok()?;
        Some(Open {
            server: held.name.clone(),
            definition: all["mcpServers"][&held.name].take(),
            file: held.origin.file.clone(),
            level: held.origin.level,
        })
    });
    let mut found: Vec<Open> = servers.chain(waiting).filter(|open| has_keys(&open.definition)).collect();
    found.dedup_by(|one, other| (&one.server, &one.file) == (&other.server, &other.file));
    found
}

/// Earlier versions wrote keys into the settings. This moves them out of the two files that are
/// the person's own, and says so. The rest of the files stays as it is, comments too.
pub async fn put_away(mut config: Config, say: impl Fn(String)) -> Config {
    let ours = |open: &Open| {
        let is_own = matches!(open.level, Level::User | Level::ProjectLocal);
        // A folder can bring a file that says it is the person's own.
        let waits =
            config.held_back().iter().any(|held| held.kind == "mcpServers" && held.name == open.server);
        is_own && !waits && config.file_of(open.level).as_deref() == Some(&*open.file)
    };
    let found: Vec<Open> = open(&config).into_iter().filter(ours).collect();
    if found.is_empty() {
        return config;
    }
    let keys = keys(&config);
    for Open { server, file, level, definition } in found {
        let file = file.display();
        let (entry, kept) = match keys.keep(&server, &definition).await {
            Ok(Some(done)) => done,
            Ok(None) => continue,
            Err(error) => {
                say(format!("The key for MCP server {server} is still in plain text in {file}: {error}"));
                continue;
            }
        };
        let mut edits = Vec::new();
        changes(&mut vec!["mcpServers".into(), server.clone()], &definition, &entry, &mut edits);
        match config.write(level, &edits) {
            Ok(changed) => {
                config = changed;
                say(format!("Moved the key for MCP server {server} out of {file}. {}", place(&kept)));
            }
            Err(error) => {
                keys.forget(super::scope(level), &entry).await.ok();
                say(format!(
                    "The key for MCP server {server} is still in plain text in {file}. Couldn't update the file: {error}."
                ));
            }
        }
    }
    config
}

/// The smallest changes from one value to the other.
fn changes(path: &mut Vec<String>, old: &Value, new: &Value, edits: &mut Vec<Edit>) {
    match (old, new) {
        (old, new) if old == new => {}
        (Value::Object(old), Value::Object(new)) => {
            for (name, new) in new {
                path.push(name.clone());
                changes(path, &old[name], new, edits);
                path.pop();
            }
        }
        _ => edits.push(Edit::Set(path.clone(), new.clone())),
    }
}
