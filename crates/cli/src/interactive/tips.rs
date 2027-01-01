//! What is known about tips from one session to the next, and those that somebody has written. It holds for all folders.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use blinkcode_config::{Config, OwnTip as Written, Paths};
use blinkcode_store::{ListQuery, Store};
use blinkcode_tui::tips::{Known, Moment, News, OwnTip, Past};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::look;

/// More than that nobody reads in a life.
const MOST: usize = 200;
const LONGEST: usize = 500;
/// So many sessions in a project that has no instructions, and a word about them is worth it.
const KNOWS_IT: usize = 3;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct File {
    sessions: u64,
    tips: BTreeMap<String, Of>,
}

/// Of one tip.
#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Of {
    shown: u32,
    last_session: u64,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    used: bool,
}

fn place() -> Option<PathBuf> {
    Paths::from_env().ok().map(|paths| paths.data.join("tips.json"))
}

/// Without the file, and with one that nobody can read, nothing is known.
fn read() -> File {
    let text = place().and_then(|file| std::fs::read_to_string(file).ok());
    text.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

/// When it can't be written, a tip comes once more than it should. That is not worth a word.
fn write(file: &File) {
    if let (Some(place), Ok(text)) = (place(), serde_json::to_string(file)) {
        look::replace(&place, &text).ok();
    }
}

/// One more session has begun.
pub fn begin(config: &Config) -> Known {
    let mut file = read();
    file.sessions += 1;
    write(&file);
    let past = |of: Of| Past { shown: of.shown, last: of.last_session, used: of.used };
    Known {
        sessions: file.sessions,
        tips: file.tips.into_iter().map(|(id, of)| (id, past(of))).collect(),
        own: own(config),
        only_own: config.settings().tips.only_own == Some(true) && !own(config).is_empty(),
        moments: moments(config),
    }
}

/// Another window may have written meanwhile, so the file is read again.
pub fn keep(news: &News) {
    let mut file = read();
    let sessions = file.sessions;
    match news {
        News::Asks => {}
        News::Shown(id) => {
            let of = file.tips.entry(id.clone()).or_default();
            (of.shown, of.last_session) = (of.shown + 1, sessions);
        }
        News::Used(id) => file.tips.entry(id.clone()).or_default().used = true,
    }
    write(&file);
}

/// Whether somebody may be asked for a star: once in the life of the program, and never where nobody looks.
pub fn may_ask_for_star() -> bool {
    let place = Paths::from_env().ok().map(|paths| paths.data.join("asked-for-a-star"));
    let may = std::env::var_os("CI").is_none() && place.is_some_and(|place| is_first(&place));
    let mut file = read();
    file.tips.entry("star".to_owned()).or_default().used = true;
    write(&file);
    may
}

/// Only whoever makes this file gets a yes, so of all windows one. Where it can't be made nobody does.
fn is_first(place: &Path) -> bool {
    std::fs::File::create_new(place).is_ok()
}

/// What is so in this folder from the start.
fn moments(config: &Config) -> Vec<Moment> {
    let root = &config.project().root;
    let has_instructions =
        ["AGENTS.md", "CLAUDE.md", ".claude/CLAUDE.md"].iter().any(|name| root.join(name).exists());
    let Ok(store) = Store::open(&config.paths().data) else { return Vec::new() };
    let sessions = || {
        let project = Some(store.project(root).ok()?.id);
        Some(store.list(&ListQuery { project, ..ListQuery::default() }).ok()?.sessions.len())
    };
    let is_project = root.join(".git").exists();
    let has_been_here = || sessions().is_some_and(|count| count >= KNOWS_IT);
    let others = store.live(None).look(0).map_or(0, |live| live.len());
    let without = (is_project && !has_instructions && has_been_here()).then_some(Moment::NoInstructions);
    without.into_iter().chain((others > 1).then_some(Moment::OthersOpen)).collect()
}

/// Those of the person, of their file and of the project, in this order, each once.
fn own(config: &Config) -> Vec<OwnTip> {
    let settings = &config.settings().tips;
    let usual = settings.label.clone();
    let mut all: Vec<OwnTip> = settings.own.iter().filter_map(|tip| made(tip, usual.as_deref())).collect();
    if let Some(name) = &settings.file {
        all.extend(of_file(config, name, usual.as_deref()));
    }
    for text in &settings.of_project {
        let tip = Written { text: text.clone(), ..Written::default() };
        // Who is speaking has to be clear: anybody can write into a project.
        let tip = made(&tip, Some("Project tip"));
        all.extend(tip.filter(|tip| !all.iter().any(|known| known.text == tip.text)));
    }
    all.truncate(MOST);
    all
}

/// A list, or an object that has one. What is wrong with one of them says nothing about the others.
fn of_file(config: &Config, name: &str, label: Option<&str>) -> Vec<OwnTip> {
    let home = config.paths().home.clone().unwrap_or_default();
    let place = name.strip_prefix("~/").map_or_else(|| PathBuf::from(name), |rest| home.join(rest));
    let text = std::fs::read_to_string(place).unwrap_or_default();
    let whole: Value = serde_json::from_str(&text).unwrap_or_default();
    let label = whole.get("label").and_then(Value::as_str).or(label);
    let list = whole.as_array().or_else(|| whole.get("tips")?.as_array());
    let each = list.into_iter().flatten().filter_map(|tip| match tip {
        Value::String(text) => Some(Written { text: text.clone(), ..Written::default() }),
        other => serde_json::from_value(other.clone()).ok(),
    });
    each.filter_map(|tip| made(&tip, label)).collect()
}

fn made(tip: &Written, label: Option<&str>) -> Option<OwnTip> {
    let clean = |text: &str| {
        let text: String = text.chars().filter(|sign| !sign.is_control()).take(LONGEST).collect();
        Some(text.trim().to_owned()).filter(|text| !text.is_empty())
    };
    let text = clean(&tip.text)?;
    // The file with what was shown holds no words of anybody.
    let named = || {
        // FNV-1a: the same in every version of the program.
        let sum = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |sum, byte| {
            (sum ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
        format!("{sum:x}")
    };
    Some(OwnTip {
        id: format!("own:{}", tip.id.as_deref().and_then(clean).unwrap_or_else(named)),
        rests: tip.cooldown_sessions.unwrap_or(0),
        priority: tip.priority.as_ref().and_then(Value::as_f64).unwrap_or(0.0) as i64,
        label: label.and_then(clean).unwrap_or_else(|| "Tip".to_owned()),
        text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eight windows at the same moment, and then one more.
    #[test]
    fn one_window_asks_for_a_star() {
        let folder = tempfile::tempdir().unwrap();
        let place = folder.path().join("asked");
        let windows = std::thread::scope(|scope| {
            let all: Vec<_> = (0..8).map(|_| scope.spawn(|| is_first(&place))).collect();
            all.into_iter().map(|one| one.join().unwrap()).filter(|may| *may).count()
        });
        assert_eq!((windows, is_first(&place)), (1, false));
        assert!(!is_first(&folder.path().join("nowhere/asked")), "without a folder nobody is asked");
    }

    #[test]
    fn what_somebody_wrote_is_made_harmless() {
        let of = |text: &str, id: Option<&str>| {
            made(&Written { text: text.into(), id: id.map(str::to_owned), ..Written::default() }, None)
        };
        let tip = of(" use\u{1b}[31m make\n", Some("make")).unwrap();
        assert_eq!(
            (tip.id.as_str(), tip.text.as_str(), tip.label.as_str()),
            ("own:make", "use[31m make", "Tip")
        );
        assert_eq!(of(&"x".repeat(900), None).unwrap().text.len(), LONGEST);
        assert_eq!(of(" \n ", None), None);
        let (one, two) = (of("use make", None).unwrap(), of("use just", None).unwrap());
        assert!(one.id != two.id && !one.id.contains("make"), "{}", one.id);
        assert_eq!(one.id, of("use make", None).unwrap().id);
    }
}
