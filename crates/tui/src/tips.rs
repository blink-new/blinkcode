//! Tips while it works. A tip has a moment: it comes when what just happened makes it useful, and never again once the
//! person has used what it speaks of. Nothing about prices, and nothing of ours to sell.

use std::collections::BTreeMap;

/// What has to happen before a tip is worth reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Moment {
    /// A message waits for a command that has run for a while.
    WaitsLong,
    /// The work was stopped while a message waited to be read.
    StoppedToBeHeard,
    /// A message was sent into the work.
    SentWhileItWorks,
    /// A command runs and runs, and nothing waits for it.
    LongCommand,
    /// It asked about the same command again and again.
    SameQuestion,
    ManyQuestions,
    /// The person wants something back as it was.
    TakesBack,
    /// They looked at the difference with Git.
    LooksWithGit,
    NearlyFull,
    /// The same check fails again and again.
    FailsAgain,
    /// They wrote where a file lies.
    WritesPath,
    WritesPicture,
    WritesTheSame,
    ChangesModels,
    /// A page or a question about the program itself.
    AsksAboutUs,
    LongTurn,
    /// The last turn changed files, and a check of them passed.
    WentWell,
    /// Some sessions in this project, and no instructions yet.
    NoInstructions,
    OthersOpen,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Tip {
    /// Stands in the file of whoever has seen it, so it never changes.
    pub id: &'static str,
    pub moment: Moment,
    /// `{send-now}` is the key that does this here.
    pub words: &'static str,
    /// The key or command it speaks of. Whoever has used that knows it.
    pub about: &'static str,
}

const fn tip(id: &'static str, moment: Moment, words: &'static str, about: &'static str) -> Tip {
    Tip { id, moment, words, about }
}

/// The nearest moment first: when two fit, the first one comes.
pub const TIPS: &[Tip] = &[
    tip("send-now", Moment::WaitsLong, "{send-now} sends it now, and the command goes on", "send-now"),
    tip("no-stop", Moment::StoppedToBeHeard, "{send-now} sends a message without stopping", "send-now"),
    tip(
        "send-later",
        Moment::SentWhileItWorks,
        "{send-later} keeps a message for after this turn",
        "send-later",
    ),
    tip(
        "background",
        Moment::LongCommand,
        "{background} lets the command go on in the background",
        "background",
    ),
    tip("rules", Moment::SameQuestion, "/permissions shows what runs without a question", "/permissions"),
    tip("mode", Moment::ManyQuestions, "{mode} changes how much it asks", "mode"),
    tip("rewind", Moment::TakesBack, "esc twice in an empty prompt goes back, files too", "rewind"),
    tip("diff", Moment::LooksWithGit, "/diff shows what this session has changed", "/diff"),
    tip("compact", Moment::NearlyFull, "/compact makes room and keeps what matters", "/compact"),
    tip("goal", Moment::FailsAgain, "/goal goes on until the checks pass", "/goal"),
    tip("files", Moment::WritesPath, "@ finds files while you type", "@"),
    tip("picture", Moment::WritesPicture, "ctrl+v takes a picture from the clipboard", "ctrl+v"),
    tip(
        "command",
        Moment::WritesTheSame,
        "a file in .blinkcode/commands makes this a command",
        "a command of one's own",
    ),
    tip("models", Moment::ChangesModels, "ctrl+f in /model keeps a favorite on top", "favorite"),
    tip("help", Moment::AsksAboutUs, "/help has all keys and how things work here", "/help"),
    tip("beside", Moment::LongTurn, "/btw asks something while the work goes on", "/btw"),
    tip("init", Moment::NoInstructions, "/init writes down how this project works", "/init"),
    tip("sessions", Moment::OthersOpen, "blinkcode agents lists all sessions that are open", "agents"),
];

/// The one thing we ask for. It comes once in the life of the program on this computer.
const STAR: Tip = tip("star", Moment::WentWell, "Like it? Star us: github.com/blink-new/blinkcode", "star");
/// Where the last words of it lead. No other tip is a link, whatever stands in it.
const STAR_PAGE: &str = "https://github.com/blink-new/blinkcode";
/// Whoever is asked has opened it so often, this session included, and has been in this one for a minute.
const KNOWS_US: u64 = 3;
const SETTLED_MS: u64 = 60_000;

/// So much of it stands in a window of 80 columns, behind the word `Tip`.
#[cfg(test)]
const MOST: usize = 54;
/// After it was shown it rests for so many sessions.
const RESTS: u64 = 10;
/// So often in a life.
const IN_A_LIFE: u32 = 3;
const IN_A_SESSION: u32 = 3;
/// Whoever reads the answer to come has no eyes for it before.
const AFTER_MS: u64 = 4_000;
/// What was shorter on the screen was seen by nobody.
const SEEN_MS: u64 = 2_000;
/// A moment is over after this many turns.
const TURNS: u8 = 2;

/// What is known about a tip from earlier sessions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Past {
    pub shown: u32,
    /// The number of the session in which that was last.
    pub last: u64,
    pub used: bool,
}

/// One that the person or their team has written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OwnTip {
    pub id: String,
    pub text: String,
    /// Sessions it rests after it was shown.
    pub rests: u64,
    pub priority: i64,
    /// Stands before it.
    pub label: String,
}

/// What a session begins with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Known {
    /// How many there have been, this one included.
    pub sessions: u64,
    pub tips: BTreeMap<String, Past>,
    pub own: Vec<OwnTip>,
    /// None of ours.
    pub only_own: bool,
    /// What is so from the start.
    pub moments: Vec<Moment>,
}

/// What to keep for the next session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum News {
    /// It would ask for a star. Say with [`Tips::may_ask`] whether that was never done before.
    Asks,
    Shown(String),
    Used(String),
}

#[derive(Debug)]
struct Now {
    id: String,
    label: String,
    words: String,
    /// On the screen without a break.
    since: Option<u64>,
    is_counted: bool,
}

/// All rules for when a tip comes, in one place.
#[derive(Debug, Default)]
pub struct Tips {
    known: Known,
    /// What has happened, and for how many turns that still counts.
    happened: BTreeMap<Moment, u8>,
    now: Option<Now>,
    /// The turn has had its tip.
    had_one: bool,
    in_session: u32,
    /// Since when this session is on the screen.
    began: u64,
    /// Waits to hear whether it may ask for a star.
    asks: bool,
    news: Vec<News>,
}

impl Tips {
    /// Nothing is shown before this. `at` is the time now.
    pub fn begin(&mut self, known: Known, at: u64) {
        let always = known.moments.iter().map(|moment| (*moment, u8::MAX)).collect();
        *self = Self { known, happened: always, began: at, ..Self::default() };
    }

    pub fn happened(&mut self, moment: Moment) {
        self.happened.entry(moment).or_insert(TURNS);
    }

    /// The person has done what some tips speak of: a key, a command.
    pub fn used(&mut self, about: &str) {
        for tip in TIPS.iter().filter(|tip| tip.about == about) {
            let past = self.known.tips.entry(tip.id.to_owned()).or_default();
            if !std::mem::replace(&mut past.used, true) && self.known.sessions > 0 {
                self.news.push(News::Used(tip.id.to_owned()));
            }
        }
    }

    /// The turn that has just ended changed files, and a check passed after that. It counts for the next turn only.
    pub fn went_well(&mut self) {
        self.happened.insert(Moment::WentWell, 1);
    }

    pub fn turn_ends(&mut self) {
        (self.now, self.had_one, self.asks) = (None, false, false);
        self.happened.retain(|_, turns| {
            *turns = if *turns == u8::MAX { u8::MAX } else { *turns - 1 };
            *turns > 0
        });
    }

    /// Chooses one when a turn has run for `ran` and has none yet. `key` names the key of an action here, if there is
    /// one. `answers` is how many this session has had.
    pub fn choose(&mut self, at: u64, ran: u64, answers: usize, key: &dyn Fn(&str) -> Option<String>) {
        let is_new_here = self.known.sessions <= 1 && answers == 0;
        if self.had_one
            || ran < AFTER_MS
            || self.known.sessions == 0
            || is_new_here
            || self.in_session >= IN_A_SESSION
        {
            return;
        }
        let ours = TIPS.iter().filter(|tip| !self.known.only_own && self.happened.contains_key(&tip.moment));
        let ours = ours.filter(|tip| self.may_come(tip.id, RESTS, IN_A_LIFE));
        let now = ours
            .filter_map(|tip| Some((tip.id.to_owned(), "Tip".to_owned(), filled(tip.words, key)?)))
            .next();
        let asks = self.happened.contains_key(&Moment::WentWell)
            && self.known.sessions >= KNOWS_US
            && at.saturating_sub(self.began) >= SETTLED_MS
            && !self.known.only_own
            && !self.known.tips.contains_key(STAR.id);
        if now.is_none() && asks {
            // Another window may be about to ask as well, so only one of them gets a yes.
            (self.asks, self.had_one) = (true, true);
            return self.news.push(News::Asks);
        }
        self.now = now.or_else(|| self.own()).map(|(id, label, words)| Now {
            id,
            label,
            words,
            since: None,
            is_counted: false,
        });
        self.had_one = self.now.is_some();
    }

    /// Whether this is the window that asks for a star. Either way nobody is asked again.
    pub fn may_ask(&mut self, may: bool) {
        self.known.tips.entry(STAR.id.to_owned()).or_default().used = true;
        if std::mem::take(&mut self.asks) && may {
            self.now = Some(Now {
                id: STAR.id.to_owned(),
                label: "Tip".to_owned(),
                words: STAR.words.to_owned(),
                since: None,
                is_counted: false,
            });
        }
    }

    /// Of one's own tips that have rested the most urgent one, and of those the one that wasn't shown for longest.
    fn own(&self) -> Option<(String, String, String)> {
        let rested = self.known.own.iter().filter(|tip| self.may_come(&tip.id, tip.rests, u32::MAX));
        let last = |tip: &OwnTip| self.known.tips.get(&tip.id).map_or(0, |past| past.last);
        let next = rested.min_by_key(|tip| (std::cmp::Reverse(tip.priority), last(tip)))?;
        Some((next.id.clone(), next.label.clone(), next.text.clone()))
    }

    fn may_come(&self, id: &str, rests: u64, most: u32) -> bool {
        self.known.tips.get(id).is_none_or(|past| {
            let has_rested = past.shown == 0 || self.known.sessions > past.last.saturating_add(rests);
            !past.used && past.shown < most && has_rested
        })
    }

    /// The one of this turn: what stands before it, and its words.
    pub fn now(&self) -> Option<(&str, &str)> {
        self.now.as_ref().map(|now| (now.label.as_str(), now.words.as_str()))
    }

    /// The page that the last words of this one lead to: the words, and the whole address.
    pub fn link(&self) -> Option<(&'static str, &'static str)> {
        let is_ours = self.now.as_ref().is_some_and(|now| now.id == STAR.id);
        is_ours.then(|| (STAR_PAGE.trim_start_matches("https://"), STAR_PAGE))
    }

    /// Whether it stands on the screen at this moment. Only what could be read counts as shown.
    pub fn on_screen(&mut self, is_there: bool, at: u64) {
        let Some(now) = &mut self.now else { return };
        if !is_there {
            return now.since = None;
        }
        let since = *now.since.get_or_insert(at);
        if at.saturating_sub(since) >= SEEN_MS && !std::mem::replace(&mut now.is_counted, true) {
            let past = self.known.tips.entry(now.id.clone()).or_default();
            (past.shown, past.last) = (past.shown + 1, self.known.sessions);
            self.in_session += 1;
            self.news.push(News::Shown(now.id.clone()));
        }
    }

    pub fn take_news(&mut self) -> Vec<News> {
        std::mem::take(&mut self.news)
    }
}

/// With the keys of this person. `None` when one of them has none.
fn filled(words: &str, key: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let Some((before, rest)) = words.split_once('{') else { return Some(words.to_owned()) };
    let (action, after) = rest.split_once('}')?;
    Some(format!("{before}{}{}", key(action)?, filled(after, key)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{commands, shortcuts::ACTIONS, text};

    fn first_keys(action: &str) -> Option<String> {
        ACTIONS.iter().find(|(name, _)| *name == action).map(|(_, key)| (*key).to_owned())
    }

    fn begun(sessions: u64) -> Tips {
        let mut tips = Tips::default();
        tips.begin(Known { sessions, ..Known::default() }, 0);
        tips
    }

    fn chosen(tips: &mut Tips) -> Option<String> {
        tips.choose(SETTLED_MS, AFTER_MS, 1, &first_keys);
        tips.now().map(|(_, words)| words.to_owned())
    }

    /// Each fits into a small window, names only what there is, and says nothing about money or us.
    #[test]
    fn every_tip_keeps_the_rules() {
        let mut ids: Vec<_> = TIPS.iter().map(|tip| tip.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), TIPS.len(), "two have one name");
        for tip in TIPS {
            let longest = |action: &str| {
                let key = first_keys(action)?;
                Some(if action == "send-now" { "ctrl+x ctrl+s".to_owned() } else { key })
            };
            let words = filled(tip.words, &longest).unwrap_or_else(|| panic!("{} names no key", tip.id));
            assert!(text::width(&words) <= MOST, "{} is too long: {words}", tip.id);
            assert!(!words.ends_with('.') && !words.contains(['$', '\n']), "{words}");
            for word in ["credit", "plan ", "upgrade", "price", "https:", "blink.new"] {
                assert!(!words.to_lowercase().contains(word), "{words}");
            }
            for command in words.split_whitespace().filter_map(|word| word.strip_prefix('/')) {
                assert!(command == commands::INIT || commands::find(command).is_some(), "/{command}");
            }
        }
    }

    #[test]
    fn each_moment_brings_its_tip_and_nothing_else_does() {
        for tip in TIPS {
            let mut tips = begun(5);
            assert_eq!(chosen(&mut tips), None, "nothing has happened");
            tips.happened(tip.moment);
            assert_eq!(chosen(&mut tips), filled(tip.words, &first_keys), "{}", tip.id);
            // A key that somebody has taken away.
            let mut tips = begun(5);
            tips.happened(tip.moment);
            tips.choose(SETTLED_MS, AFTER_MS, 1, &|_| None);
            assert_eq!(tips.now().is_some(), !tip.words.contains('{'), "{}", tip.id);
        }
    }

    #[test]
    fn whoever_knows_it_hears_nothing() {
        for tip in TIPS {
            let mut tips = begun(5);
            tips.used(tip.about);
            tips.happened(tip.moment);
            assert_eq!(chosen(&mut tips), None, "{}", tip.id);
            assert!(tips.take_news().contains(&News::Used(tip.id.to_owned())));
            tips.used(tip.about);
            assert!(tips.take_news().is_empty(), "once is enough");
        }
    }

    #[test]
    fn it_comes_late_in_a_turn_and_never_to_somebody_who_is_new() {
        let mut tips = begun(1);
        tips.happened(Moment::NearlyFull);
        tips.choose(SETTLED_MS, AFTER_MS, 0, &first_keys);
        assert!(tips.now().is_none(), "the very first answer");
        tips.choose(SETTLED_MS, AFTER_MS - 1, 1, &first_keys);
        assert!(tips.now().is_none(), "too early");
        assert!(chosen(&mut tips).is_some());
        // Nobody has said yet what is known.
        let mut tips = Tips::default();
        tips.happened(Moment::NearlyFull);
        assert!(chosen(&mut tips).is_none());
    }

    /// One in a turn, three in a session, three in a life, and ten sessions of rest between them.
    #[test]
    fn they_are_rare() {
        let mut tips = begun(5);
        let all = [Moment::NearlyFull, Moment::WritesPath, Moment::LongTurn, Moment::FailsAgain];
        let mut shown = 0;
        for moment in all {
            tips.happened(moment);
            shown += usize::from(chosen(&mut tips).is_some());
            tips.happened(Moment::WaitsLong);
            let before = tips.now().map(|(_, words)| words.to_owned());
            assert_eq!(chosen(&mut tips), before, "it stays until the turn ends");
            tips.on_screen(true, 0);
            tips.on_screen(true, SEEN_MS);
            tips.turn_ends();
            assert!(tips.now().is_none());
        }
        assert_eq!(shown, 3);

        let (mut past, mut seen) = (BTreeMap::new(), Vec::new());
        for session in 2..100 {
            let mut tips = Tips::default();
            tips.begin(Known { sessions: session, tips: past, ..Known::default() }, 0);
            tips.happened(Moment::NearlyFull);
            if chosen(&mut tips).is_some() {
                seen.push(session);
                tips.on_screen(true, 0);
                tips.on_screen(true, SEEN_MS);
            }
            past = tips.known.tips;
        }
        assert_eq!(seen, [2, 13, 24]);
    }

    /// Two seconds in one piece. A page over it begins them anew.
    #[test]
    fn only_what_could_be_read_counts() {
        let mut tips = begun(5);
        tips.happened(Moment::NearlyFull);
        chosen(&mut tips);
        for (is_there, at, counts) in [
            (true, 0, 0),
            (true, 1_900, 0),
            (false, 1_950, 0),
            (true, 2_100, 0),
            (true, 4_100, 1),
            (true, 9_000, 0),
        ] {
            tips.on_screen(is_there, at);
            assert_eq!(tips.take_news().len(), counts, "{at}");
        }
    }

    /// What happened long ago is no reason any more, but for what is so all the time.
    #[test]
    fn a_moment_passes() {
        let mut tips = begun(5);
        tips.happened(Moment::NearlyFull);
        (0..TURNS).for_each(|_| tips.turn_ends());
        assert_eq!(chosen(&mut tips), None);
        tips.begin(Known { sessions: 5, moments: vec![Moment::NoInstructions], ..Known::default() }, 0);
        (0..9).for_each(|_| tips.turn_ends());
        assert!(chosen(&mut tips).is_some());
    }

    /// The team's or the person's own ones take turns, and ours have a moment, so they come first.
    #[test]
    fn own_tips_take_turns() {
        let own = |id: &str, priority, rests| OwnTip {
            id: id.into(),
            text: format!("do {id}"),
            rests,
            priority,
            label: "Team".into(),
        };
        let known = Known {
            sessions: 5,
            own: vec![own("a", 0, 0), own("b", 0, 0), own("c", 2, 3)],
            ..Known::default()
        };
        let mut tips = Tips::default();
        let (mut past, mut seen) = (BTreeMap::new(), Vec::new());
        for session in 5..10 {
            tips.begin(Known { sessions: session, tips: past, ..known.clone() }, 0);
            seen.extend(chosen(&mut tips));
            assert_eq!(tips.now().unwrap().0, "Team");
            tips.on_screen(true, 0);
            tips.on_screen(true, SEEN_MS);
            past = tips.known.tips.clone();
        }
        assert_eq!(seen, ["do c", "do a", "do b", "do a", "do c"]);
        tips.begin(Known { only_own: true, ..known }, 0);
        tips.happened(Moment::NearlyFull);
        assert_eq!(chosen(&mut tips).as_deref(), Some("do c"));
    }

    /// Once in a life, for somebody who knows us, when things just went well.
    #[test]
    fn a_star_is_asked_for_once() {
        let asks = |sessions, at, went_well: bool, past: &BTreeMap<String, Past>, only_own| {
            let mut tips = Tips::default();
            tips.begin(Known { sessions, tips: past.clone(), only_own, ..Known::default() }, 0);
            if went_well {
                tips.went_well();
            }
            tips.choose(at, AFTER_MS, 1, &first_keys);
            (tips.take_news().contains(&News::Asks), tips)
        };
        let none = BTreeMap::new();
        for (sessions, at, went_well, only_own) in [
            (2, SETTLED_MS, true, false),
            (3, SETTLED_MS - 1, true, false),
            (3, SETTLED_MS, false, false),
            (3, SETTLED_MS, true, true),
        ] {
            assert!(
                !asks(sessions, at, went_well, &none, only_own).0,
                "{sessions} {at} {went_well} {only_own}"
            );
        }
        for may in [true, false] {
            let (has_asked, mut tips) = asks(3, SETTLED_MS, true, &none, false);
            assert!(has_asked && tips.now().is_none(), "first it hears whether it may");
            tips.may_ask(may);
            assert_eq!(tips.now().is_some_and(|(_, words)| words == STAR.words), may);
            tips.turn_ends();
            // Neither in this session nor in any later one.
            tips.went_well();
            tips.choose(SETTLED_MS * 9, AFTER_MS, 2, &first_keys);
            assert!(tips.take_news().is_empty() && tips.now().is_none());
            assert!(!asks(99, SETTLED_MS, true, &tips.known.tips, false).0);
        }
        assert!(text::width(STAR.words) <= MOST);
        assert!(STAR.words.ends_with(STAR_PAGE.trim_start_matches("https://")));
        // The yes came after the turn. Then nobody sees it.
        let (_, mut tips) = asks(3, SETTLED_MS, true, &none, false);
        tips.turn_ends();
        tips.may_ask(true);
        assert!(tips.now().is_none());
        // One turn later it is no news any more, and a tip that helps goes first.
        let mut tips = begun(3);
        tips.went_well();
        tips.turn_ends();
        tips.choose(SETTLED_MS, AFTER_MS, 1, &first_keys);
        assert!(tips.take_news().is_empty());
        let mut tips = begun(3);
        tips.went_well();
        tips.happened(Moment::NearlyFull);
        tips.choose(SETTLED_MS, AFTER_MS, 1, &first_keys);
        assert!(tips.now().is_some_and(|(_, words)| words.starts_with("/compact")));
    }
}
