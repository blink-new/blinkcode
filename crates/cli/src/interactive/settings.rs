//! `/config`: the switches of its page, and `key=value` for every setting there is.

use blinkcode_config::{Config, Edit, Level, Notify, Origin};
use blinkcode_protocol::{Command, PermissionMode};
use blinkcode_tui::settings::{Change, Configured, Kept, Switch};
use serde_json::Value;

use super::look;
use crate::out;

/// In place of a value: take it out of my file.
pub const UNSET: &str = "unset";

pub fn kept(config: &Config) -> Kept {
    let screen = &config.settings().screen;
    // In the order in which Enter goes through them.
    let (notify, next) = match screen.notify.unwrap_or_default() {
        Notify::Auto => ("auto: a notification, or a bell if your terminal can't show one", "bell"),
        Notify::Bell => ("bell", "desktop"),
        Notify::Desktop => ("desktop notification", "off"),
        Notify::Off => ("off", "auto"),
    };
    let has_mouse = screen.mouse != Some(false);
    let (mouse, other) = if has_mouse { ("on", "false") } else { ("off", "true") };
    let settings = config.settings();
    let row = |name, key, value: &str, change| Switch { name, key, value: value.to_owned(), change };
    let language = settings.language.as_deref().unwrap_or("yours, as you write");
    let style = settings.output_style.as_deref().unwrap_or("the usual");
    Kept {
        switches: vec![
            row("Notifications", "screen.notify", notify, Change::To(next)),
            row("Mouse", "screen.mouse", mouse, Change::To(other)),
            row("Language", "language", language, Change::Type("/config language=")),
            row("Answer style", "outputStyle", style, Change::Type("/output-style ")),
        ],
        file: my_file(config),
    }
}

fn my_file(config: &Config) -> String {
    out::short(&config.file_of(Level::User).unwrap_or_default().display().to_string())
}

/// Writes `key=value` to the person's own file. Without a value it is a page about that setting.
pub fn configure(config: &Config, change: &str) -> Result<Configured, String> {
    let (key, text) = change.split_once('=').map_or((change, ""), |(key, text)| (key, text));
    let (key, text) = (key.trim(), text.trim());
    if text.is_empty() {
        return about(config, key);
    }
    let new = config
        .set(key, if text == UNSET { "" } else { text }, Level::User)
        .map_err(|error| error.to_string())?;
    let key = key.trim_end_matches('+');
    let setting = new.look_up(key).map_err(|error| error.to_string())?;
    let stronger = setting.origin.as_ref().filter(|origin| origin.level > Level::User);
    if let (Some(origin), false) = (stronger, matches!(setting.value, Some(Value::Array(_)))) {
        let place = out::short(&format!("{}, {origin}", origin.level.name()));
        return Ok(said(format!("Saved, but {place} overrides this setting")));
    }
    if key == "permissions.defaultMode"
        && new.settings().permissions.default_mode == Some(PermissionMode::Bypass)
    {
        // Much follows from it, so the answer is about that and not about the name.
        return Ok(said(match new.may_use_mode(PermissionMode::Bypass) {
            Ok(()) => "Every new session starts with full access".to_owned(),
            Err(why) => out::short(&format!("Saved, but {why}")),
        }));
    }
    let now = setting.value.as_ref().map_or("is unset".to_owned(), |value| format!("is {}", plain(value)));
    Ok(Configured {
        page: None,
        said: format!("{key} {now} · {}", from_when(key)),
        look: key.starts_with("screen.").then(|| look::of(&new)),
        engine: match key {
            "model" => new.settings().model.clone().map(|model| Command::SetModel { model }),
            "effort" => new.settings().effort.map(|effort| Command::SetEffort { effort }),
            _ => None,
        },
    })
}

/// Writes what was chosen for this session to the person's own file, or takes it out. Gives who decides for new
/// sessions when that is somebody else.
pub fn keep(config: &Config, choices: &[(&'static str, Option<String>)]) -> Result<Option<String>, String> {
    let edit = |(key, value): &(&str, Option<String>)| {
        let path = key.split('.').map(str::to_owned).collect();
        match value {
            Some(value) => Edit::Set(path, value.as_str().into()),
            None => Edit::Remove(path),
        }
    };
    let edits: Vec<_> = choices.iter().map(edit).collect();
    let new = config.write(Level::User, &edits).map_err(|error| error.to_string())?;
    let mut others = Vec::new();
    for (key, value) in choices {
        let setting = new.look_up(key).map_err(|error| error.to_string())?;
        let stronger = setting.origin.filter(|origin| origin.level > Level::User);
        if let (Some(origin), Some(now)) = (stronger, setting.value)
            && now.as_str() != value.as_deref()
        {
            others.push(format!("New ones use {}: {} sets it", plain(&now), who(&origin)));
        }
    }
    Ok((!others.is_empty()).then(|| others.join(". ")))
}

/// Who wrote it, in a sentence.
fn who(origin: &Origin) -> String {
    let file = origin.file.display().to_string();
    match origin.level {
        Level::Company => "your company".to_owned(),
        Level::Environment => file.trim_matches(['<', '>', '$']).to_owned(),
        _ => out::short(&file),
    }
}

/// What it is, and every file that sets it.
fn about(config: &Config, key: &str) -> Result<Configured, String> {
    let setting = config.look_up(key).map_err(|error| error.to_string())?;
    let mut rows = vec![("What it is".to_owned(), setting.help.to_owned())];
    if !setting.choices.is_empty() {
        rows.push(("It can be".into(), setting.choices.join(", ")));
    }
    let found = config.explain(key);
    if found.is_empty() {
        rows.push(("Now".into(), "The usual. No file sets it".into()));
    }
    for candidate in found {
        let name = if candidate.counts { "Counts" } else { "Overridden" };
        rows.push((name.into(), format!("{}, from {}", plain(&candidate.value), place(&candidate.origin))));
    }
    rows.push(("Change it".into(), format!("/config {key}=value, or {key}={UNSET}")));
    Ok(Configured { page: Some((key.to_owned(), rows)), ..Configured::default() })
}

fn place(origin: &Origin) -> String {
    out::short(&origin.to_string())
}

fn said(words: String) -> Configured {
    Configured { said: words, ..Configured::default() }
}

/// What a session looks up while it runs. Everything else it was started with.
fn from_when(key: &str) -> &'static str {
    let at_the_start = ["screen.mouse", "screen.fullScreen", "screen.screenReader"].contains(&key);
    let live = [
        "screen.",
        "memory.",
        "language",
        "outputStyle",
        "permissions.allow",
        "permissions.ask",
        "permissions.deny",
    ];
    let is_live = ["model", "effort"].contains(&key) || live.iter().any(|start| key.starts_with(start));
    if is_live && !at_the_start { "applies now" } else { "restart Blink Code to apply" }
}

/// Texts without quotes, and lists with commas, as a person types them.
pub fn plain(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().map(plain).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}
