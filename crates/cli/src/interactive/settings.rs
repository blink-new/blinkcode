//! `/config`: the switches of its page, and `key=value` for every setting there is.

use blinkcode_config::{Config, Level, Notify};
use blinkcode_protocol::Command;
use blinkcode_tui::settings::{Configured, Kept, Switch};
use serde_json::Value;

use super::look;
use crate::out;

/// In place of a value: take it out of my file.
const UNSET: &str = "unset";

pub fn kept(config: &Config) -> Kept {
    let screen = &config.settings().screen;
    // In the order in which Enter goes through them.
    let (notify, next) = match screen.notify.unwrap_or_default() {
        Notify::Auto => ("auto, as well as this terminal can", "bell"),
        Notify::Bell => ("the bell", "desktop"),
        Notify::Desktop => ("a notice of the desktop", "off"),
        Notify::Off => ("off", "auto"),
    };
    let has_mouse = screen.mouse != Some(false);
    let (mouse, other) = if has_mouse { ("on", "false") } else { ("off", "true") };
    Kept {
        switches: vec![
            Switch { name: "Notifications", key: "screen.notify", value: notify.into(), next },
            Switch { name: "Mouse", key: "screen.mouse", value: mouse.into(), next: other },
        ],
        file: my_file(config),
    }
}

fn my_file(config: &Config) -> String {
    out::short(&config.file_of(Level::User).unwrap_or_default().display().to_string())
}

/// Writes `key=value` to the person's own file. Without a value it says what holds now.
pub fn configure(config: &Config, change: &str) -> Result<Configured, String> {
    let (key, text) = change.split_once('=').map_or((change, ""), |(key, text)| (key, text));
    let (key, text) = (key.trim(), text.trim());
    if text.is_empty() {
        let setting = config.look_up(key).map_err(|error| error.to_string())?;
        let now = setting.value.as_ref().map_or("not set".to_owned(), plain);
        let choices = match setting.choices.as_slice() {
            [] => String::new(),
            all => format!(". It can be {}", all.join(", ")),
        };
        return Ok(said(format!("{key} is {now}{choices}")));
    }
    let new = config
        .set(key, if text == UNSET { "" } else { text }, Level::User)
        .map_err(|error| error.to_string())?;
    let key = key.trim_end_matches('+');
    let setting = new.look_up(key).map_err(|error| error.to_string())?;
    let stronger = setting.origin.as_ref().filter(|origin| origin.level > Level::User);
    if let (Some(origin), false) = (stronger, matches!(setting.value, Some(Value::Array(_)))) {
        let place = out::short(&format!("{}, {origin}", origin.level.name()));
        return Ok(said(format!("Written, but another file counts more here: {place}")));
    }
    let now =
        setting.value.as_ref().map_or("not set any more".to_owned(), |value| format!("is {}", plain(value)));
    Ok(Configured {
        said: format!("{key} {now}, {}", from_when(key)),
        look: key.starts_with("screen.").then(|| look::of(&new)),
        engine: match key {
            "model" => new.settings().model.clone().map(|model| Command::SetModel { model }),
            "effort" => new.settings().effort.map(|effort| Command::SetEffort { effort }),
            _ => None,
        },
    })
}

fn said(words: String) -> Configured {
    Configured { said: words, ..Configured::default() }
}

/// What a session looks up while it runs. Everything else it was started with.
fn from_when(key: &str) -> &'static str {
    let at_the_start = ["screen.mouse", "screen.fullScreen", "screen.screenReader"].contains(&key);
    let live = ["screen.", "permissions.allow", "permissions.ask", "permissions.deny"];
    let is_live = ["model", "effort"].contains(&key) || live.iter().any(|start| key.starts_with(start));
    if is_live && !at_the_start { "from now on" } else { "from the next start of blinkcode" }
}

/// Texts without quotes, and lists with commas, as a person types them.
fn plain(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().map(plain).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}
