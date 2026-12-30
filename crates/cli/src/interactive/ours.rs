//! `/config` and `/memory`: commands of the screen that this program carries out. Both read the
//! files again each time, because they may have been changed in an editor.

use std::path::Path;

use blinkcode_config::{Config, InstructionState, Instructions, Level, MemoryScope, Origin, Setting};
use blinkcode_protocol::Command;
use blinkcode_tui::{Answer, Choice};
use serde_json::Value;

use super::look;

/// In place of a value: take it out of my file.
const UNSET: &str = "unset";
/// The style that is none.
const USUAL: &str = "default";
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

pub fn carry_out(folder: &Path, command: &str, argument: &str) -> Answer {
    let done = look::load(folder).and_then(|config| match command {
        "config" => configure(&config, argument),
        "output-style" => write_as(&config, argument),
        _ => remember(&config, argument),
    });
    done.unwrap_or_else(|why| said(why))
}

fn said(text: impl Into<String>) -> Answer {
    Answer { said: Some(text.into()), ..Answer::default() }
}

/// Settings with these words in their name or description. Behind a `=` come the values.
fn settings(config: &Config, query: &str) -> Vec<Choice> {
    if let Some((key, value)) = query.split_once('=') {
        let Ok(setting) = config.look_up(key) else { return Vec::new() };
        let fits = |choice: &&&str| choice.starts_with(value.trim());
        let choice = |choice: &&str| Choice {
            value: format!("{key}={choice}"),
            label: Some((*choice).to_owned()),
            detail: String::new(),
        };
        let mine = config.explain(key).iter().any(|found| found.origin.level == Level::User);
        let unset = mine.then(|| Choice {
            value: format!("{key}={UNSET}"),
            label: Some(UNSET.to_owned()),
            detail: "Take it out of your file".to_owned(),
        });
        let unset = unset.filter(|_| UNSET.starts_with(value.trim()));
        // Enter right away changes nothing.
        let now = value.is_empty().then(|| Choice {
            value: key.to_owned(),
            label: Some(setting.value.as_ref().map_or("the usual".into(), plain)),
            detail: "Now. Enter shows which files set it".to_owned(),
        });
        return now.into_iter().chain(setting.choices.iter().filter(fits).map(choice)).chain(unset).collect();
    }
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let in_text = |text: &str| words.iter().all(|word| text.to_lowercase().contains(word.as_str()));
    let (by_name, others): (Vec<Setting>, Vec<Setting>) =
        config.list().into_iter().partition(|setting| in_text(&setting.key));
    let others = others.into_iter().filter(|setting| in_text(&format!("{} {}", setting.key, setting.help)));
    let choice = |setting: Setting| Choice {
        value: format!("{}=", setting.key),
        detail: match &setting.value {
            Some(value) => format!("{}   {}", plain(value), setting.help),
            None => setting.help.to_owned(),
        },
        label: Some(setting.key),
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
        label: None,
        detail: if name == in_use { format!("{about}   in use") } else { about.to_owned() },
    };
    let all = std::iter::once((USUAL, "As Blink Code writes by itself")).chain(all);
    all.filter(|(name, _)| name.contains(query)).map(choice).collect()
}

fn write_as(config: &Config, name: &str) -> Result<Answer, String> {
    let known = styles(config, "");
    if !known.iter().any(|style| style.value == name) {
        let names: Vec<_> = known.into_iter().map(|style| style.value).collect();
        return Err(format!("Which style? {}", names.join(", ")));
    }
    let answer = configure(config, &format!("outputStyle={}", if name == USUAL { UNSET } else { name }))?;
    // When a stronger file has the last word, that is what the person has to know.
    let is_mine = answer.said.as_ref().is_none_or(|said| !said.starts_with("Written, but"));
    Ok(if is_mine { said(format!("It writes as {name} from your next message")) } else { answer })
}

/// Texts without quotes, and lists with commas, as a person types them.
fn plain(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().map(plain).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}

fn place(origin: &Origin) -> String {
    format!("{}, {origin}", origin.level.name())
}

fn configure(config: &Config, argument: &str) -> Result<Answer, String> {
    if argument.is_empty() {
        return Ok(said("Which setting? /config and a space lists them"));
    }
    let Some((key, text)) = argument.split_once('=') else { return about(config, argument.trim()) };
    let (key, text) = (key.trim(), text.trim());
    if text.is_empty() {
        return about(config, key);
    }
    let new = config
        .set(key, if text == UNSET { "" } else { text }, Level::User)
        .map_err(|error| error.to_string())?;
    let key = key.trim_end_matches('+');
    let setting = new.look_up(key).map_err(|error| error.to_string())?;
    let mut answer = Answer::default();
    let file = new.file_of(Level::User).unwrap_or_default();
    let stronger = setting.origin.as_ref().filter(|origin| origin.level > Level::User);
    answer.said = Some(match (&setting.value, stronger) {
        // Lists of all files add up, so a stronger one takes nothing away.
        (Some(Value::Array(_)), _) | (_, None) => {
            let value = setting.value.as_ref().map_or("the usual".into(), plain);
            format!("{key} is {value}, {}. In {}", from_when(key), file.display())
        }
        (_, Some(origin)) => format!("Written, but {} counts more", place(origin)),
    });
    if stronger.is_none() {
        answer.look = key.starts_with("screen.").then(|| look::of(&new));
        answer.engine = match key {
            "model" => new.settings().model.clone().map(|model| Command::SetModel { model }),
            "effort" => new.settings().effort.map(|effort| Command::SetEffort { effort }),
            _ => None,
        };
    }
    Ok(answer)
}

/// What a session asks the settings about while it runs. Everything else it was started with.
fn from_when(key: &str) -> &'static str {
    let live = [
        "screen.",
        "memory.",
        "outputStyle",
        "language",
        "permissions.allow",
        "permissions.ask",
        "permissions.deny",
    ];
    let is_live = ["model", "effort"].contains(&key) || live.iter().any(|start| key.starts_with(start));
    if is_live { "from now on" } else { "from the next start of blinkcode" }
}

/// A page about one setting: what it is, and every file that sets it.
fn about(config: &Config, key: &str) -> Result<Answer, String> {
    let setting = config.look_up(key).map_err(|error| error.to_string())?;
    let mut rows = vec![("What it is".to_owned(), setting.help.to_owned())];
    rows.push(("Change it".into(), format!("/config {key}=value, or {key}={UNSET}")));
    if !setting.choices.is_empty() {
        rows.push(("It can be".into(), setting.choices.join(", ")));
    }
    let found = config.explain(key);
    if found.is_empty() {
        rows.push(("Now".into(), "The usual. No file sets it".into()));
    }
    for candidate in found {
        let name = if candidate.counts { "Counts" } else { "Overridden" };
        rows.push((name.into(), format!("{}   {}", plain(&candidate.value), place(&candidate.origin))));
    }
    Ok(Answer { page: Some((key.to_owned(), rows)), ..Answer::default() })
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
    for file in Instructions::load(config, &|_| false).files() {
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
        .map(|file| Choice { value: file.path, label: Some(file.name), detail: file.about })
        .collect()
}

fn remember(config: &Config, argument: &str) -> Result<Answer, String> {
    match argument {
        "" => {
            let mut rows: Vec<_> =
                all_files(config).into_iter().map(|file| (file.name, file.about)).collect();
            let is_on = config.settings().memory.enabled != Some(false);
            let notes = if is_on { "on. /memory off keeps and reads none" } else { "off. /memory on" };
            rows.push(("Notes".into(), notes.into()));
            Ok(Answer { page: Some(("What it reads".into(), rows)), ..Answer::default() })
        }
        "on" | "off" => {
            configure(config, &format!("memory.enabled={argument}"))?;
            let words =
                if argument == "on" { "on, from now on" } else { "off, from now on. None was deleted" };
            Ok(said(format!("Notes are {words}")))
        }
        path => match all_files(config).into_iter().find(|file| file.path == path || file.name == path) {
            Some(file) => Ok(Answer { edit: Some(file.path.into()), ..Answer::default() }),
            None => Err(format!("It reads no file {path}. /memory lists them")),
        },
    }
}
