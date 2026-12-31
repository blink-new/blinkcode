//! The settings as they are now, and what there is to say about them. A file that is saved in an
//! editor counts at the next call.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use blinkcode_config::{Behavior, Config, Level, Origin, Severity};
use blinkcode_permissions::RuleSet;
use blinkcode_protocol::PermissionMode;

use super::Note;
use crate::{
    out,
    servers::{Offer, names},
};

/// Shared by all that ask what holds in a session.
pub struct Live {
    /// Somebody looks at a screen, where notes about their set-up wait until they ask.
    has_screen: bool,
    state: Mutex<State>,
}

/// What the very first start names in the place of a number: what other programs have for us.
#[derive(Debug)]
pub struct Headline {
    what: String,
    /// So many notes say the same at length.
    stands_for: usize,
    /// Where to go when there is nothing else to say.
    place: &'static str,
}

impl Headline {
    /// Programs whose settings can come over, and the servers of all.
    pub fn new(settings: &[&'static str], servers: Option<&Offer>) -> Option<Self> {
        let mut tools = servers.map(|offer| offer.tools.clone()).unwrap_or_default();
        tools.extend(settings.iter().filter(|tool| !servers.is_some_and(|offer| offer.tools.contains(tool))));
        let what = match (settings, servers) {
            ([], None) => return None,
            ([], Some(offer)) => offer.counted(),
            (_, None) => "settings".to_owned(),
            (_, Some(offer)) => format!("settings and {}", offer.counted()),
        };
        Some(Self {
            what: format!("Found {what} from {}", names(&tools)),
            stands_for: usize::from(!settings.is_empty()) + usize::from(servers.is_some()),
            place: if settings.is_empty() { "/mcp" } else { "/doctor" },
        })
    }
}

fn notes_in_words(count: usize) -> String {
    format!("{count} {} about your set-up", if count == 1 { "note" } else { "notes" })
}

struct State {
    config: Arc<Config>,
    /// What the person should hear about, and has not yet.
    news: Vec<String>,
    headline: Option<Headline>,
    /// Notes about the person's own files and settings.
    set_up: Vec<Waiting>,
    /// The line that counts them was shown.
    was_counted: bool,
    /// The person has just saved a file, so they want to hear about it.
    was_saved: bool,
    /// What waits for a yes and was told, with the sum of its content. A hook would say it at each call.
    asked: HashMap<String, String>,
    /// The company's rules can't be read any more. Nothing goes through unasked until they can.
    broken: Option<String>,
}

struct Waiting {
    text: String,
    is_counted: bool,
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
        self.set_up.retain(|note| !is_mended(&note.text));
        now.into_iter().filter(|note| !before.contains(note)).for_each(|note| self.take(note));
        self.was_saved = true;
    }

    fn take(&mut self, note: Note) {
        let text = out::short(&note.text);
        if note.speaks_up {
            self.news.push(text);
        } else {
            self.keep(text, false);
        }
    }

    fn keep(&mut self, text: String, is_counted: bool) {
        if !self.set_up.iter().any(|known| known.text == text) {
            self.set_up.push(Waiting { text, is_counted });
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
            was_counted: false,
            was_saved: false,
            asked: HashMap::new(),
            broken: None,
        };
        Arc::new(Self { has_screen, state: Mutex::new(state) })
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
        let how = if self.has_screen {
            "/trust shows it and asks you"
        } else {
            "Look at it, and start again with --trust"
        };
        let mut state = self.state();
        if state.asked.insert(thing, sum.clone()) != Some(sum) {
            state.news.push(out::short(&format!("{what} is new or changed, so it is off. {how}.")));
        }
    }

    /// It has its yes. When it changes again, that is told again.
    pub fn waits_no_more(&self, thing: &str) {
        self.state().asked.remove(thing);
    }

    pub fn take(&self, note: Note) {
        self.state().take(note);
    }

    /// The first line about the set-up names this.
    pub fn begin_with(&self, headline: Headline) {
        self.state().headline = Some(headline);
    }

    /// Keeps a note about the person's set-up until they ask. False without a screen, where nobody
    /// can ask. One that a line on the screen has named isn't counted there again.
    pub fn keeps(&self, text: &str, is_named: bool) -> bool {
        if self.has_screen {
            self.state().keep(out::short(text), is_named);
        }
        self.has_screen
    }

    /// What came in since the last time. On a screen the notes about the set-up are one line, once
    /// in a session and again when the person has saved a file that brings new ones.
    pub fn news(&self) -> Vec<String> {
        let mut state = self.state();
        let mut news = std::mem::take(&mut state.news);
        let was_saved = std::mem::take(&mut state.was_saved);
        if self.has_screen && state.was_counted && !was_saved {
            return news;
        }
        let new: Vec<_> = state.set_up.iter_mut().filter(|note| !note.is_counted).collect();
        let count = new.len();
        let texts = new.into_iter().map(|note| {
            note.is_counted = true;
            note.text.clone()
        });
        let texts: Vec<String> = texts.collect();
        if !self.has_screen {
            news.extend(texts);
        } else if count > 0 {
            state.was_counted = true;
            news.push(match state.headline.take() {
                None => format!("{} · /doctor", notes_in_words(count)),
                Some(Headline { what, stands_for, place }) => match count.saturating_sub(stands_for) {
                    0 => format!("{what} · {place}"),
                    more => format!("{what}, plus {} · /doctor", notes_in_words(more)),
                },
            });
        }
        news
    }

    /// Every note about the set-up, for somebody who asks.
    pub fn set_up(&self) -> Vec<String> {
        self.state().set_up.iter().map(|note| note.text.clone()).collect()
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
    fn notes_about_the_set_up_are_one_line_and_come_again_only_after_a_change() {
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
        let live = Live::new(Config::load(Options::new(paths, at("project"))).unwrap(), true);
        let one = |text: &str| assert!(live.keeps(text, false));
        assert!(live.keeps("named", true) && live.news().is_empty(), "a line speaks of it already");
        one("a");
        one("a");
        one("b");
        live.tell("This is off.".into());
        assert_eq!(live.news(), ["This is off.", "2 notes about your set-up · /doctor"]);
        one("c");
        assert!(live.news().is_empty(), "once is enough");
        assert_eq!(live.set_up(), ["named", "a", "b", "c"]);

        let offer = |tools: &[&'static str]| Offer { count: 15, tools: tools.to_vec() };
        let first = |settings: &[&'static str], servers: Option<Offer>, others: usize| {
            let paths = Paths {
                config: at("a"),
                data: at("b"),
                company: Vec::new(),
                home: None,
                managed: Vec::new(),
            };
            let live = Live::new(Config::load(Options::new(paths, at("project"))).unwrap(), true);
            let headline = Headline::new(settings, servers.as_ref());
            let count = headline.as_ref().map_or(0, |headline| headline.stands_for) + others;
            headline.into_iter().for_each(|headline| live.begin_with(headline));
            (0..count).for_each(|number| assert!(live.keeps(&number.to_string(), false)));
            live.news().concat()
        };
        assert_eq!(first(&[], None, 1), "1 note about your set-up · /doctor");
        let servers = first(&[], Some(offer(&["Claude Code"])), 0);
        assert_eq!(servers, "Found 15 MCP servers from Claude Code · /mcp");
        assert_eq!(first(&["Codex"], None, 0), "Found settings from Codex · /doctor");
        let all = first(&["OpenCode", "Codex"], Some(offer(&["Claude Code", "Codex", "Cursor"])), 2);
        let words = "Found settings and 15 MCP servers from Claude Code, Codex and 2 more";
        assert_eq!(all, format!("{words}, plus 2 notes about your set-up · /doctor"));

        let ask = |sum: &str| live.waits_for_a_yes("hook a".into(), sum.into(), "a.sh");
        ask("1");
        ask("1");
        assert_eq!(live.news(), ["a.sh is new or changed, so it is off. /trust shows it and asks you."]);
        ask("2");
        assert_eq!(live.news().len(), 1, "it changed again before the yes");
        live.waits_no_more("hook a");
        ask("2");
        assert_eq!(live.news().len(), 1, "it had its yes meanwhile");

        let file = at("config/settings.json");
        std::fs::write(&file, r#"{"modle": "x"}"#).unwrap();
        live.now();
        assert_eq!(live.news(), ["2 notes about your set-up · /doctor"], "c was never counted");
        assert!(live.set_up()[4].contains("Did you mean `model`?"));
        std::fs::write(&file, "{ }").unwrap();
        live.now();
        assert_eq!((live.news().len(), live.set_up().len()), (0, 4), "it is mended");
        std::fs::write(&file, r#"{"permissions": {"dny": 1}, "sandbox": {"what": 1}}"#).unwrap();
        live.now();
        assert!(live.news().iter().any(|text| text.contains("`what` isn't a setting")), "it speaks up");
    }
}
