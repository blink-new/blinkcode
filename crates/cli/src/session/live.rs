//! The settings as they are now, and what there is to say about them. A file that is saved in an
//! editor counts at the next call.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use blinkcode_config::{Behavior, Change, Config, Level, Origin, Severity};
use blinkcode_permissions::RuleSet;
use blinkcode_protocol::PermissionMode;

use super::{Note, extensions::HOOK_GONE};
use crate::{out, servers::Offer};

/// What a running session looks up each time it needs it. Everything else it was started with.
const LOOKED_UP: &[&str] =
    &["providers.", "permissions.allow", "permissions.ask", "permissions.deny", "hooks.", "budget."];
/// What the screen is made with.
const OF_THE_START: [&str; 3] = ["screen.mouse", "screen.fullScreen", "screen.screenReader"];

/// Whether a change of this setting counts in the session that runs.
pub fn counts_now(key: &str) -> bool {
    is_of_the_screen(key) || LOOKED_UP.iter().any(|start| key.starts_with(start))
}

fn is_of_the_screen(key: &str) -> bool {
    (key.starts_with("screen.") || key.starts_with("statusLine.")) && !OF_THE_START.contains(&key)
}

/// Shared by all that ask what holds in a session.
pub struct Live {
    /// Somebody looks at a screen, where notes about their set-up wait until they ask.
    has_screen: bool,
    state: Mutex<State>,
}

/// What the very first start names in the place of a number: what other programs have for us.
#[derive(Debug, PartialEq, Eq)]
pub struct Headline {
    pub what: String,
    /// Where to go.
    pub place: &'static str,
}

impl Headline {
    /// Programs whose settings can be imported, and the servers of all.
    pub fn new(settings: &[&'static str], servers: Option<&Offer>) -> Option<Self> {
        let mut tools = servers.map(|offer| offer.tools.clone()).unwrap_or_default();
        tools.extend(settings.iter().filter(|tool| !servers.is_some_and(|offer| offer.tools.contains(tool))));
        let what = match (settings, servers) {
            ([], None) => return None,
            ([], Some(offer)) => offer.counted(),
            (_, None) => "settings".to_owned(),
            (_, Some(offer)) => format!("settings and {}", offer.counted()),
        };
        // It is one row, also in a narrow window. `/doctor` names them all.
        let is_long = !settings.is_empty() && servers.is_some();
        let from = match &tools[..] {
            [_, _, ..] if is_long => format!("{} apps", tools.len()),
            [one, _, _, ..] => format!("{one} and {} more", tools.len() - 1),
            few => few.join(" and "),
        };
        let place = match settings {
            [] => "/mcp",
            // It brings all that these have.
            _ if tools.len() == settings.len() => "/import",
            _ => "/doctor",
        };
        Some(Self { what: format!("Found {what} from {from}"), place })
    }
}

struct State {
    config: Arc<Config>,
    /// What the person should hear about, and has not yet.
    news: Vec<String>,
    headline: Option<Headline>,
    /// Notes about the person's own files and settings, each once.
    set_up: Vec<String>,
    /// Without a screen nobody can ask for them, so they are news, too.
    tells_all: bool,
    /// What waits for a yes and was told, with the sum of its content. A hook would say it at each call.
    asked: HashMap<String, String>,
    /// The company's rules can't be read any more. Nothing goes through unasked until they can.
    broken: Option<String>,
    /// What the agent changed in the settings in this session, the last one at the end.
    changes: Vec<Change>,
    /// One of them was about the screen, which hasn't heard of it.
    is_new_look: bool,
}

impl State {
    fn go_on_with(&mut self, new: Config) {
        let old = std::mem::replace(&mut self.config, Arc::new(new));
        if old.settings().sandbox != self.config.settings().sandbox {
            self.news.push("The new settings of `sandbox` count from the next session.".into());
        }
        let (before, now) = (said(&old), said(&self.config));
        let is_mended = |text: &str| {
            let is_it = |note: &Note| out::short(&note.text) == text;
            before.iter().any(is_it) && !now.iter().any(is_it)
        };
        self.set_up.retain(|note| !is_mended(note));
        now.into_iter().filter(|note| !before.contains(note)).for_each(|note| self.take(note));
    }

    /// It failed because it isn't there, and that was said before.
    fn is_about_a_missing_hook(&self, text: &str) -> bool {
        let is_gone = |hook: &str| {
            self.set_up.iter().any(|note| note.strip_prefix(hook).is_some_and(|rest| rest == HOOK_GONE))
        };
        text.split_once(" failed: ").is_some_and(|(hook, _)| is_gone(hook))
    }

    fn take(&mut self, note: Note) {
        let text = out::short(&note.text);
        if note.speaks_up {
            self.news.push(text);
        } else if !self.set_up.contains(&text) && !self.is_about_a_missing_hook(&text) {
            self.news.extend(self.tells_all.then(|| text.clone()));
            self.set_up.push(text);
        }
    }
}

impl Live {
    pub fn new(config: Config, has_screen: bool) -> Arc<Self> {
        let state = State {
            config: Arc::new(config),
            news: Vec::new(),
            headline: None,
            set_up: Vec::new(),
            tells_all: !has_screen,
            asked: HashMap::new(),
            broken: None,
            changes: Vec::new(),
            is_new_look: false,
        };
        Arc::new(Self { has_screen, state: Mutex::new(state) })
    }

    /// Whether a person sees the notes on pages of their own.
    pub fn has_screen(&self) -> bool {
        self.has_screen
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Looks at the dates of the files, and reads them only when one is new.
    pub fn now(&self) -> Arc<Config> {
        let mut state = self.state();
        match state.config.reload() {
            Ok(None) => state.broken = None,
            Ok(Some(new)) => {
                state.broken = None;
                state.go_on_with(new);
            }
            Err(error) => {
                let text = error.to_string();
                if state.broken.as_ref() != Some(&text) {
                    let told = format!(
                        "{}. Until that is mended, every call is asked about.",
                        text.trim_end_matches('.')
                    );
                    state.news.push(out::short(&told));
                    state.broken = Some(text);
                }
            }
        }
        Arc::clone(&state.config)
    }

    /// The person said yes to something of the project. It counts from the next call on, also when the
    /// yes is for this session only and stands in no file.
    pub fn go_on_with(&self, config: Config) {
        self.state().go_on_with(config);
    }

    /// The agent changed the settings, and the person may want them back as they were.
    pub fn changed(&self, change: Change) {
        let mut state = self.state();
        state.is_new_look |= change.keys().any(is_of_the_screen);
        state.changes.push(change);
    }

    /// Whether the screen looks other than the settings say by now. Says so once.
    pub fn takes_new_look(&self) -> bool {
        std::mem::take(&mut self.state().is_new_look)
    }

    /// Takes back the last of these changes. Gives the settings as they are then, and what it was about.
    pub fn take_back(&self) -> Result<(Config, String), String> {
        let config = self.now();
        let Some(change) = self.state().changes.pop() else {
            return Err("The agent changed no settings in this session".into());
        };
        match config.take_back(&change) {
            Ok(new) => Ok((new, change.names())),
            Err(error) => {
                self.state().changes.push(change);
                Err(error.to_string())
            }
        }
    }

    /// Whether the company lets a session change to this mode now. While its rules can't be read, only
    /// to one that asks.
    pub fn may_use_mode(&self, mode: PermissionMode) -> Result<(), String> {
        let config = self.now();
        if self.is_broken() && !matches!(mode, PermissionMode::Default | PermissionMode::Plan) {
            return Err("The rules of your company can't be read right now.".into());
        }
        config.may_use_mode(mode).map_err(|refused| format!("{refused}."))
    }

    /// The company's file can't be read right now.
    pub fn is_broken(&self) -> bool {
        self.state().broken.is_some()
    }

    /// Something that protects the person can't be honoured right now, so every call is asked about.
    pub fn is_careful(&self) -> bool {
        let config = self.now();
        self.is_broken() || careful(&config)
    }

    /// Something that changes what is allowed, as soon as there is something else to show.
    pub fn tell(&self, text: String) {
        self.take(Note { text, speaks_up: true });
    }

    /// Something of the project changed, so it is off until the person says yes. Told once for each
    /// change: `sum` is another one then.
    pub fn waits_for_a_yes(&self, thing: String, sum: String, what: &str) {
        let how =
            if self.has_screen { "Review it with /trust" } else { "Review it and restart with --trust" };
        let mut state = self.state();
        if state.asked.insert(thing, sum.clone()) != Some(sum) {
            state.news.push(out::short(&format!("{what} is new or changed, so it's off. {how}.")));
        }
    }

    /// It has its yes. When it changes again, that is told again.
    pub fn waits_no_more(&self, thing: &str) {
        self.state().asked.remove(thing);
    }

    pub fn take(&self, note: Note) {
        self.state().take(note);
    }

    /// Keeps a note about the person's set-up until they ask. False without a screen, where nobody
    /// can ask.
    pub fn keeps(&self, text: &str) -> bool {
        if self.has_screen {
            self.take(Note { text: text.to_owned(), speaks_up: false });
        }
        self.has_screen
    }

    /// What came in since the last time. On a screen the notes about the set-up aren't among it: the
    /// start page says how many there are.
    pub fn news(&self) -> Vec<String> {
        std::mem::take(&mut self.state().news)
    }

    /// Every note about the set-up, for somebody who asks.
    pub fn set_up(&self) -> Vec<String> {
        self.state().set_up.clone()
    }

    /// The very first start names this in the place of their number.
    pub fn begin_with(&self, headline: Headline) {
        self.state().headline = Some(headline);
    }

    pub fn take_headline(&self) -> Option<Headline> {
        self.state().headline.take()
    }

    /// How many of them there are.
    pub fn count_of_notes(&self) -> usize {
        self.state().set_up.len()
    }
}

/// What is wrong in the settings and the rules. Hints are only for `doctor`.
pub fn said(config: &Config) -> Vec<Note> {
    let problems = config.problems().iter().filter(|problem| problem.severity != Severity::Hint);
    let mut notes: Vec<Note> =
        problems.map(|problem| note_on(problem.severity, &problem.origin, &problem.message)).collect();
    let rules = RuleSet::from_config(config);
    for problem in rules.problems().iter().filter(|problem| problem.severity != Severity::Hint) {
        let mut note = note_on(problem.severity, &problem.origin, &problem.message);
        // It counts as the one that was meant, or it protects from nothing.
        note.speaks_up |= problem.behavior != Behavior::Allow && problem.suggestion.is_none();
        notes.push(note);
    }
    notes
}

/// A mistake in a file. One that takes away a protection speaks up, and so does the company's.
pub fn note_on(severity: Severity, origin: &Origin, message: &str) -> Note {
    let speaks_up = severity >= Severity::Gap || origin.level == Level::Company;
    Note { text: format!("{origin}: {message}"), speaks_up }
}

/// Whether one of the settings or rules that protect the person can't be read.
pub fn careful(config: &Config) -> bool {
    RuleSet::from_config(config).careful()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "only tests use this")]
mod tests {
    use blinkcode_config::{Options, Paths};

    use super::*;

    #[test]
    fn the_first_start_names_what_others_have_in_one_row() {
        let offer = |tools: &[&'static str]| Offer { count: 15, tools: tools.to_vec() };
        let line = |settings: &[&'static str], servers: Option<Offer>| {
            Headline::new(settings, servers.as_ref()).map(|line| format!("{} · {}", line.what, line.place))
        };
        assert_eq!(line(&[], None), None);
        let servers = line(&[], Some(offer(&["Claude Code"]))).unwrap();
        assert_eq!(servers, "Found 15 MCP servers from Claude Code · /mcp");
        assert_eq!(line(&["Codex"], None).unwrap(), "Found settings from Codex · /import");
        let both = line(&["Codex"], Some(offer(&["Codex"]))).unwrap();
        assert_eq!(both, "Found settings and 15 MCP servers from Codex · /import");
        let all =
            line(&["OpenCode", "Codex"], Some(offer(&["Claude Code", "Codex", "Cursor", "Gemini CLI"])));
        assert_eq!(all.unwrap(), "Found settings and 15 MCP servers from 5 apps · /doctor");
        // Whatever somebody has, it fits into 60 columns.
        let tools = &["Claude Code", "Antigravity", "Gemini CLI", "OpenCode", "Windsurf", "VS Code"];
        let some: Vec<&[&'static str]> =
            (0..tools.len()).flat_map(|at| (at..=tools.len()).map(move |end| &tools[at..end])).collect();
        for (settings, servers) in some.iter().flat_map(|one| some.iter().map(move |other| (one, other))) {
            let row = line(settings, (!servers.is_empty()).then(|| offer(servers))).unwrap_or_default();
            assert!(row.chars().count() <= 60, "{row}");
        }
    }

    #[test]
    fn notes_about_the_set_up_wait_until_somebody_asks() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name);
        for name in ["config", "data", "home", "project"] {
            std::fs::create_dir_all(at(name)).unwrap();
        }
        let paths = Paths {
            config: at("config"),
            data: at("data"),
            company: vec![at("company")],
            home: Some(at("home")),
            managed: Vec::new(),
        };
        let config = Config::load(Options::new(paths, at("project"))).unwrap();
        let to_nobody = Live::new(config.clone(), false);
        ["a", "a"].iter().for_each(|text| to_nobody.take(Note { text: (*text).into(), speaks_up: false }));
        assert!(to_nobody.news() == ["a"] && to_nobody.news().is_empty(), "each once");
        let live = Live::new(config, true);
        let one = |text: &str| assert!(live.keeps(text));
        one("a");
        one("a");
        one("b");
        live.tell("This is off.".into());
        assert_eq!(live.news(), ["This is off."]);
        assert_eq!((live.count_of_notes(), live.set_up()), (2, vec!["a".to_owned(), "b".to_owned()]));

        let ask = |sum: &str| live.waits_for_a_yes("hook a".into(), sum.into(), "a.sh");
        ask("1");
        ask("1");
        assert_eq!(live.news(), ["a.sh is new or changed, so it's off. Review it with /trust."]);
        ask("2");
        assert_eq!(live.news().len(), 1, "it changed again before the yes");
        live.waits_no_more("hook a");
        ask("2");
        assert_eq!(live.news().len(), 1, "it had its yes meanwhile");

        let file = at("config/settings.json");
        std::fs::write(&file, r#"{"modle": "x"}"#).unwrap();
        live.now();
        assert!(live.news().is_empty() && live.set_up()[2].contains("Did you mean `model`?"));
        std::fs::write(&file, "{ }").unwrap();
        live.now();
        assert_eq!((live.news().len(), live.set_up().len()), (0, 2), "it is mended");
        std::fs::write(&file, r#"{"permissions": {"dny": 1}, "sandbox": {"what": 1}}"#).unwrap();
        live.now();
        assert!(live.news().iter().any(|text| text.contains("`what` isn't a setting")), "it speaks up");
    }
}
