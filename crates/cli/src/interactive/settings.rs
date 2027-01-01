//! `/config`: the switches of its page, and `key=value` for every setting there is.

use blinkcode_config::{Config, Edit, EnterDoes, Level, Notify, Origin};
use blinkcode_protocol::{Command, PermissionMode};
use blinkcode_tui::settings::{Configured, Kept, Switch};
use serde_json::Value;

use super::look;
use crate::out;

/// What Enter does while the agent works.
const ENTER: &str = "whileWorking.enter";
const TIPS: &str = "tips.enabled";
/// The next prompt in gray.
const SUGGESTS: &str = "promptSuggestions";
/// In place of a value: take it out of my file.
const UNSET: &str = "unset";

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
    let (enter, turned) = match config.settings().while_working.enter.unwrap_or_default() {
        EnterDoes::Steer => ("enter: next step, tab: after this turn", "queue"),
        EnterDoes::Queue => ("enter: after this turn, tab: next step", "steer"),
    };
    let (suggests, switched) = match &config.settings().small_model {
        _ if config.settings().prompt_suggestions == Some(false) => ("off".to_owned(), "true"),
        Some(model) => (format!("on, read by {}", model.rsplit('/').next().unwrap_or(model)), "false"),
        None => ("on, read by a small model of the same maker".to_owned(), "false"),
    };
    let has_tips = config.settings().tips.enabled != Some(false);
    let (tips, without) = if has_tips { ("on", "false") } else { ("off", "true") };
    Kept {
        switches: vec![
            Switch { name: "While it works", key: ENTER, value: enter.into(), next: turned },
            Switch { name: "Suggestions", key: SUGGESTS, value: suggests, next: switched },
            Switch { name: "Tips", key: TIPS, value: tips.into(), next: without },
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
            all => format!(". Choose from {}.", all.join(", ")),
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
        said: format!("{key} {now} · {}", from_when(key)),
        look: (key.starts_with("screen.") || [ENTER, SUGGESTS, TIPS].contains(&key)).then(|| look::of(&new)),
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

fn said(words: String) -> Configured {
    Configured { said: words, ..Configured::default() }
}

/// What a session looks up while it runs. Everything else it was started with.
fn from_when(key: &str) -> &'static str {
    let at_the_start = ["screen.mouse", "screen.fullScreen", "screen.screenReader"].contains(&key);
    let live = ["screen.", "permissions.allow", "permissions.ask", "permissions.deny"];
    let is_live =
        ["model", "effort", SUGGESTS, TIPS].contains(&key) || live.iter().any(|start| key.starts_with(start));
    if is_live && !at_the_start { "applies now" } else { "restart Blink Code to apply" }
}

/// Texts without quotes, and lists with commas, as a person types them.
fn plain(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().map(plain).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}
