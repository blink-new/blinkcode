//! `/config` and `/memory`: commands of the screen that this program carries out. Both read the
//! files again each time, because they may have been changed in an editor.

use std::path::Path;

use blinkcode_config::{Config, InstructionState, Instructions, Level, MemoryScope, Setting};
use blinkcode_tui::{CarriedOut, Choice};

use super::{
    look,
    settings::{UNSET, configure, plain},
};
use crate::session::refuses;

/// The style that is none.
const USUAL: &str = "default";
/// What people change most stands first while nothing is typed, in this order.
const OFTEN: [&str; 11] = [
    "model",
    "effort",
    "permissions.defaultMode",
    "screen.theme",
    "screen.view",
    "screen.notify",
    "screen.mouse",
    "screen.reducedMotion",
    "language",
    "outputStyle",
    "memory.enabled",
];
/// No list is longer. More words find the rest.
const MOST: usize = 60;

pub fn arguments(folder: &Path, command: &str, query: &str) -> Vec<Choice> {
    let Ok(config) = look::load(folder) else { return Vec::new() };
    match command {
        "config" => settings(&config, query),
        "output-style" => styles(&config, query),
        _ => files(&config, query),
    }
}

pub fn carry_out(folder: &Path, command: &str, argument: &str) -> CarriedOut {
    let done = look::load(folder).and_then(|config| match command {
        "output-style" => write_as(&config, argument),
        _ => remember(&config, argument),
    });
    done.unwrap_or_else(said)
}

fn said(text: impl Into<String>) -> CarriedOut {
    CarriedOut { said: Some(text.into()), ..CarriedOut::default() }
}

/// Settings with these words in their name or description. Behind a `=` come the values.
fn settings(config: &Config, query: &str) -> Vec<Choice> {
    if let Some((key, value)) = query.split_once('=') {
        let Ok(setting) = config.look_up(key) else { return Vec::new() };
        let fits = |choice: &&&str| choice.starts_with(value.trim());
        let choice = |choice: &&str| Choice {
            value: format!("{key}={choice}"),
            label: Some((*choice).to_owned()),
            ..Choice::default()
        };
        let mine = config.explain(key).iter().any(|found| found.origin.level == Level::User);
        let unset = mine.then(|| Choice {
            value: format!("{key}={UNSET}"),
            label: Some(UNSET.to_owned()),
            detail: "Take it out of your file".to_owned(),
            ..Choice::default()
        });
        let unset = unset.filter(|_| UNSET.starts_with(value.trim()));
        // Enter right away changes nothing.
        let now = value.is_empty().then(|| Choice {
            value: key.to_owned(),
            label: Some(setting.value.as_ref().map_or("the usual".into(), plain)),
            detail: "Now. Enter says which file sets it".to_owned(),
            ..Choice::default()
        });
        return now.into_iter().chain(setting.choices.iter().filter(fits).map(choice)).chain(unset).collect();
    }
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let in_text = |text: &str| words.iter().all(|word| text.to_lowercase().contains(word.as_str()));
    let (mut by_name, others): (Vec<Setting>, Vec<Setting>) =
        config.list().into_iter().partition(|setting| in_text(&setting.key));
    if words.is_empty() {
        // The sort keeps the order of the rest.
        by_name
            .sort_by_key(|setting| OFTEN.iter().position(|key| *key == setting.key).unwrap_or(OFTEN.len()));
    }
    let others = others.into_iter().filter(|setting| in_text(&format!("{} {}", setting.key, setting.help)));
    let choice = |setting: Setting| Choice {
        value: format!("{}=", setting.key),
        detail: match &setting.value {
            Some(value) => format!("{}   {}", plain(value), setting.help),
            None => setting.help.to_owned(),
        },
        label: Some(setting.key),
        ..Choice::default()
    };
    by_name.into_iter().chain(others).take(MOST).map(choice).collect()
}

/// The usual way, then every style there is.
fn styles(config: &Config, query: &str) -> Vec<Choice> {
    let in_use = config.settings().output_style.clone().unwrap_or_else(|| USUAL.into());
    let found = config.find_extensions(&[]);
    let all = found.output_styles().iter().filter(|style| style.entry.state.is_on());
    let all = all.map(|style| (style.entry.name.as_str(), style.entry.description.as_str()));
    let choice = |(name, about): (&str, &str)| Choice {
        value: name.to_owned(),
        detail: if name == in_use { format!("{about}   in use") } else { about.to_owned() },
        ..Choice::default()
    };
    let all = std::iter::once((USUAL, "As Blink Code writes by itself")).chain(all);
    all.filter(|(name, _)| name.contains(query)).map(choice).collect()
}

fn write_as(config: &Config, name: &str) -> Result<CarriedOut, String> {
    let known = styles(config, "");
    if !known.iter().any(|style| style.value == name) {
        let names: Vec<_> = known.into_iter().map(|style| style.value).collect();
        return Err(format!("Which style? {}", names.join(", ")));
    }
    let done = configure(config, &format!("outputStyle={}", if name == USUAL { UNSET } else { name }))?;
    // When a stronger file has the last word, that is what the person has to know.
    let is_mine = !done.said.starts_with("Saved, but");
    Ok(said(if is_mine { format!("It writes as {name} from your next message") } else { done.said }))
}

/// One file the agent reads, or would.
struct Read {
    path: String,
    /// The same as a person says it.
    name: String,
    about: String,
}

impl Read {
    fn new(config: &Config, path: &Path, about: String) -> Self {
        Self { path: path.display().to_string(), name: short(config, path), about }
    }
}

/// From the project, or from the person's home.
fn short(config: &Config, path: &Path) -> String {
    if let Ok(inside) = path.strip_prefix(&config.project().root) {
        return inside.display().to_string();
    }
    let home = config.paths().home.as_ref();
    let homes = home.into_iter().cloned().chain(home.and_then(|home| home.canonicalize().ok()));
    let inside = homes.filter_map(|home| Some(path.strip_prefix(home).ok()?.to_owned())).next();
    inside.map_or_else(
        || path.display().to_string(),
        |inside| Path::new("~").join(inside).display().to_string(),
    )
}

/// Every instruction file, then the lists of notes and the notes.
fn all_files(config: &Config) -> Vec<Read> {
    let mut out = Vec::new();
    for file in Instructions::load(config, &refuses(config)).files() {
        let mut about = match &file.state {
            InstructionState::Loaded => format!("about {} tokens", file.tokens),
            InstructionState::Waiting => format!("only for {}", file.paths.join(", ")),
            InstructionState::LeftOut(why) => format!("not read. {why}"),
            InstructionState::Held => "not read. It is outside the project and waits in /trust".into(),
        };
        if let Some(by) = &file.imported_by {
            about.push_str(&format!(", for {}", short(config, by)));
        }
        file.notes.iter().for_each(|note| about.push_str(&format!(". {note}")));
        out.push(Read::new(config, &file.origin.file, about));
    }
    for (scope, whose) in [(MemoryScope::User, "about you"), (MemoryScope::Project, "about this project")] {
        let memory = config.memory(scope);
        if !memory.is_enabled() || !memory.index_file().is_file() {
            continue;
        }
        out.push(Read::new(config, &memory.index_file(), format!("list of notes {whose}")));
        for note in memory.notes().0 {
            let path = memory.folder().join(format!("{}.md", note.name));
            out.push(Read::new(config, &path, format!("note: {}", note.summary)));
        }
    }
    out
}

fn files(config: &Config, query: &str) -> Vec<Choice> {
    let is_on = config.settings().memory.enabled != Some(false);
    let (word, about) = if is_on {
        ("off", "Keep and read no notes")
    } else {
        ("on", "Keep notes for later sessions, and read them")
    };
    let switch = Read { path: word.into(), name: word.into(), about: about.into() };
    let query = query.to_lowercase();
    let fits = |file: &Read| format!("{} {}", file.name, file.about).to_lowercase().contains(&query);
    let all = all_files(config).into_iter().chain([switch]).filter(fits);
    all.take(MOST)
        .map(|file| Choice {
            value: file.path,
            label: Some(file.name),
            detail: file.about,
            ..Choice::default()
        })
        .collect()
}

fn remember(config: &Config, argument: &str) -> Result<CarriedOut, String> {
    match argument {
        "" => {
            let mut rows: Vec<_> =
                all_files(config).into_iter().map(|file| (file.name, file.about)).collect();
            let is_on = config.settings().memory.enabled != Some(false);
            let notes = if is_on { "on. /memory off keeps and reads none" } else { "off. /memory on" };
            rows.push(("Notes".into(), notes.into()));
            Ok(CarriedOut { page: Some(("What it reads".into(), rows)), ..CarriedOut::default() })
        }
        "on" | "off" => {
            configure(config, &format!("memory.enabled={argument}"))?;
            let words =
                if argument == "on" { "on, from now on" } else { "off, from now on. None was deleted" };
            Ok(said(format!("Notes are {words}")))
        }
        path => match all_files(config).into_iter().find(|file| file.path == path || file.name == path) {
            Some(file) => Ok(CarriedOut { edit: Some(file.path.into()), ..CarriedOut::default() }),
            None => Err(format!("It reads no file {path}. /memory lists them")),
        },
    }
}
