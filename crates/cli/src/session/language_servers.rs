//! The language servers of a session: those we know, and what the person says about them.

use blinkcode_config::{Config, LanguageServer};
use blinkcode_tools::lsp::{Asked, Server, common};

use super::Notes;

/// Those the person names come first, so that theirs is used where one of ours fits too.
pub fn known(config: &Config, notes: &Notes) -> Vec<Server> {
    let mut ours = common();
    let mut theirs = Vec::new();
    for (name, said) in &config.settings().language_servers {
        let known = ours.iter().position(|server| server.name == *name).map(|at| ours.remove(at));
        if said.disabled {
            continue;
        }
        match changed(known, name, said, config) {
            Ok(server) => theirs.push(server),
            Err(problem) => notes.add(format!("languageServers.{name} is left out: {problem}")),
        }
    }
    theirs.append(&mut ours);
    theirs
}

/// What the entry says, and for the rest what we know of this server.
fn changed(
    known: Option<Server>,
    name: &str,
    said: &LanguageServer,
    config: &Config,
) -> Result<Server, &'static str> {
    let mut server = known.unwrap_or_else(|| Server {
        name: name.to_owned(),
        command: Vec::new(),
        endings: Vec::new(),
        markers: Vec::new(),
        outermost: false,
        asked: Asked::default(),
        settings: serde_json::Value::Null,
        env: Vec::new(),
    });
    if let Some((program, arguments)) = said.command.split_first() {
        // A path in the person's own file starts at their home folder or at the top of the disk. Below
        // the project, anybody who can write there would choose what runs.
        let is_path = program.contains(['/', '\\']);
        let path = config.paths().resolve(std::path::Path::new(""), program);
        if is_path && !path.is_absolute() {
            return Err("`command` begins with a name, or with a path from `/` or `~/`.");
        }
        let program = if is_path { path.display().to_string() } else { program.clone() };
        server.command = std::iter::once(program).chain(arguments.iter().cloned()).collect();
        // Another program may tell its errors in another way.
        server.asked = Asked::default();
    }
    if !said.extensions.is_empty() {
        let ending = |text: &String| text.trim_start_matches('.').to_lowercase();
        server.endings = said.extensions.iter().map(|text| (ending(text), language(&ending(text)))).collect();
    }
    if !said.root_files.is_empty() {
        server.markers.clone_from(&said.root_files);
    }
    if let Some(settings) = &said.initialization {
        server.settings = settings.clone();
    }
    server.env = said.env.iter().map(|(name, value)| (name.clone(), value.clone())).collect();
    if server.command.is_empty() {
        return Err("it has no `command`, and it is none of those we know.");
    }
    if server.endings.is_empty() {
        return Err("it has no `extensions`, so it is for no file.");
    }
    Ok(server)
}

/// The name the protocol has for the language of an ending. Most new languages use the ending.
fn language(ending: &str) -> String {
    let known = common().into_iter().flat_map(|server| server.endings).find(|(known, _)| known == ending);
    known.map_or_else(|| ending.to_owned(), |(_, language)| language)
}
