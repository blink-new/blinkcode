//! Prompts that come by themselves in a session: `/loop` and `/schedule`.
//!
//! They go by the clock on the wall, so one that was due while the computer slept comes once
//! when it wakes, however many were missed. None comes while another turn runs, and none after
//! the program has ended.

use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use blinkcode_protocol::{Schedule, TurnOutcome, When};
use jiff::{Timestamp, ZonedDateTime, civil, tz::TimeZone};
use serde::{Deserialize, Serialize};

use crate::{
    Limits, Spent,
    meter::{Meter, dollars},
};

/// Nobody may be watching what it costs, so everything that comes by itself has an end and a
/// budget. The person sees both before the first round, and can choose others.
const BUDGET_USD: f64 = 5.0;
const LOOP_LASTS: u64 = 24 * 60 * 60;
const DAILY_LASTS: u64 = 30 * 24 * 60 * 60;
/// How long a look at the clock may be away: it can jump, and the computer can sleep.
const LOOK: Duration = Duration::from_secs(20);

/// What a person did about one.
const STOPPED: &str = "you ended it";
pub(crate) const INTERRUPTED: &str = "you stopped it";

#[derive(Default)]
pub(crate) struct Schedules {
    list: Vec<Planned>,
    last: u64,
    /// The one whose prompt runs now.
    running: Option<String>,
}

/// What another process needs to go on with all of them.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct Handed {
    list: Vec<Schedule>,
    /// Whose round is at work.
    running: Option<String>,
    last: u64,
}

impl Handed {
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }
}

struct Planned {
    schedule: Schedule,
    purse: Arc<Meter>,
}

impl Planned {
    fn new(schedule: Schedule) -> Self {
        let limits = Limits { usd: Some(schedule.budget_usd), ..Limits::default() };
        let spent = Spent { usd: schedule.spent_usd, ..Spent::default() };
        Self { schedule, purse: Meter::new(limits, spent) }
    }
}

/// What changed, for the session file and the screen.
#[derive(Debug, PartialEq)]
pub(crate) enum Change {
    Set(Schedule),
    /// `by_person` when somebody stopped it, and not its end or its limit.
    Gone {
        id: String,
        reason: String,
        by_person: bool,
    },
}

/// A prompt whose time has come, what the model has to know about it, and what pays for it.
pub(crate) struct Due {
    pub prompt: String,
    pub note: String,
    pub purse: Arc<Meter>,
}

/// Such words behind a command start nothing: the person wants to know how it is used.
pub(crate) fn asks_how(words: &str) -> bool {
    matches!(words.trim().to_lowercase().as_str(), "--help" | "-h" | "help")
}

impl Schedules {
    /// Those of an earlier run. Its loops ended with it, and what was due while the program was
    /// closed doesn't come now: the person asked for another time.
    pub fn resume(earlier: Vec<Schedule>) -> (Self, Vec<Change>) {
        let number = |schedule: &Schedule| schedule.id.trim_start_matches('s').parse().unwrap_or(0);
        let mut schedules = Self { last: earlier.iter().map(number).max().unwrap_or(0), ..Self::default() };
        let mut changes = Vec::new();
        for mut schedule in earlier.into_iter().filter(|schedule| !schedule.when.is_loop()) {
            if let Some(missed) = schedule.next.filter(|next| *next <= now()) {
                schedule.next = next_day(&schedule.when, &at(now()));
                if schedule.next.is_none() {
                    let reason = format!("it was due at {}, while the program was closed", shown(missed));
                    changes.push(Change::Gone { id: schedule.id, reason, by_person: false });
                    continue;
                }
                changes.push(Change::Set(schedule.clone()));
            }
            schedules.list.push(Planned::new(schedule));
        }
        (schedules, changes)
    }

    /// Those of a session that this process has from now on. Loops go on, and what is due by now
    /// comes, because the person asked for exactly that.
    pub fn taken_over(handed: Handed) -> Self {
        let last = handed.last;
        Self { last, list: handed.list.into_iter().map(Planned::new).collect(), running: handed.running }
    }

    pub fn hand_over(&self) -> Handed {
        let as_it_is =
            |planned: &Planned| Schedule { spent_usd: planned.purse.spent().usd, ..planned.schedule.clone() };
        Handed {
            list: self.list.iter().map(as_it_is).collect(),
            running: self.running.clone(),
            last: self.last,
        }
    }

    /// What pays for the round that is at work.
    pub fn purse_of_round(&self) -> Option<Arc<Meter>> {
        let running = self.running.as_ref()?;
        self.list.iter().find(|one| one.schedule.id == *running).map(|one| Arc::clone(&one.purse))
    }

    pub fn list(&self) -> Vec<Schedule> {
        self.list.iter().map(|planned| planned.schedule.clone()).collect()
    }

    /// `/loop`: `5m check the build`, `check the build`, or `stop`.
    pub fn read_loop(&mut self, words: &str) -> Result<Vec<Change>, String> {
        let words = words.trim();
        if words == "stop" {
            return Ok(self.end_loops(STOPPED));
        }
        if asks_how(words) {
            return Err(format!(
                "/loop 5m for 2h max $3 check the build. The prompt comes again every 5 minutes, or without 5m when \
                 the agent says. Without limits it ends after {}h or ${BUDGET_USD}. /loop stop ends it.",
                LOOP_LASTS / 3600
            ));
        }
        let (first, rest) = words.split_once(char::is_whitespace).unwrap_or((words, ""));
        let (when, rest) = match interval(first) {
            Some(Ok(seconds)) => (When::Every { seconds }, rest),
            Some(Err(problem)) => return Err(problem),
            None => (When::OwnPace, words),
        };
        let (ends, prompt) = Ends::read(rest)?;
        if prompt.is_empty() {
            return Err(
                "What should come again and again? Such as: /loop 5m for 2h max $3 check the build".into()
            );
        }
        Ok(vec![self.add(when, prompt, now(), ends)])
    }

    /// `/schedule`: when, and what.
    pub fn read(&mut self, words: &str) -> Result<Vec<Change>, String> {
        self.read_at(words, &ZonedDateTime::now())
    }

    fn read_at(&mut self, words: &str, now: &ZonedDateTime) -> Result<Vec<Change>, String> {
        const HOW: &str = "Write when and what: /schedule 17:30 write the summary, /schedule in 2h …, \
                           /schedule daily 9:00 …";
        if asks_how(words) {
            return Err(format!(
                "{HOW}. It comes by itself at that time. Each may spend ${BUDGET_USD}, or what you write before the \
                 prompt, such as max $3, and a daily one ends after {} days. /schedule stop 1 takes the first away.",
                DAILY_LASTS / (24 * 60 * 60)
            ));
        }
        let (first, rest) = words.trim().split_once(char::is_whitespace).ok_or(HOW)?;
        if first == "stop" {
            // The number alone is enough.
            let id = format!("s{}", rest.trim().trim_start_matches('s'));
            let known = self.list.iter().any(|planned| planned.schedule.id == id);
            return if known {
                Ok(self.end(&id, STOPPED))
            } else {
                Err(format!("There is no {} here.", rest.trim()))
            };
        }
        let (second, prompt) = rest.trim().split_once(char::is_whitespace).unwrap_or((rest.trim(), ""));
        let (when, at, prompt) = match first {
            "in" => match interval(second) {
                Some(Ok(seconds)) => (When::Once, millis(now) + seconds * 1_000, prompt),
                Some(Err(problem)) => return Err(problem),
                None => return Err(HOW.into()),
            },
            "daily" => {
                let time = clock(second).ok_or(HOW)?;
                let zone = now.time_zone().iana_name().unwrap_or("UTC").to_owned();
                let when = When::Daily { hour: time.hour(), minute: time.minute(), zone };
                let at = next_day(&when, now).ok_or(HOW)?;
                (when, at, prompt)
            }
            time => {
                let time = clock(time).ok_or(HOW)?;
                let today = now.date().to_datetime(time).to_zoned_datetime(now.time_zone().clone());
                let at = today.ok().filter(|at| at > now).or_else(|| {
                    now.date()
                        .tomorrow()
                        .ok()?
                        .to_datetime(time)
                        .to_zoned_datetime(now.time_zone().clone())
                        .ok()
                });
                (When::Once, millis(&at.ok_or(HOW)?), rest)
            }
        };
        let (ends, prompt) = Ends::read(prompt)?;
        if prompt.is_empty() {
            return Err(HOW.into());
        }
        Ok(vec![self.add(when, prompt, at, ends)])
    }

    fn add(&mut self, when: When, prompt: &str, at: u64, ends: Ends) -> Change {
        self.last += 1;
        let lasts = match when {
            When::Once => None,
            When::Daily { .. } => Some(ends.after.unwrap_or(DAILY_LASTS)),
            When::Every { .. } | When::OwnPace => Some(ends.after.unwrap_or(LOOP_LASTS)),
        };
        let schedule = Schedule {
            id: format!("s{}", self.last),
            prompt: prompt.to_owned(),
            when,
            next: Some(at),
            rounds: 0,
            spent_usd: 0.0,
            budget_usd: ends.usd.unwrap_or(BUDGET_USD),
            own_budget: ends.usd.is_some(),
            until: lasts.map(|seconds| now() + seconds * 1_000),
        };
        self.list.push(Planned::new(schedule.clone()));
        Change::Set(schedule)
    }

    /// Returns when the next one is due. Never, when there is none.
    pub async fn wait(next: Option<u64>) {
        let Some(next) = next else { return std::future::pending().await };
        loop {
            let left = Duration::from_millis(next.saturating_sub(now()));
            if left.is_zero() {
                return;
            }
            tokio::time::sleep(left.min(LOOK)).await;
        }
    }

    pub fn next(&self) -> Option<u64> {
        self.list.iter().filter_map(|planned| planned.schedule.next).min()
    }

    /// Takes the one that is due longest.
    pub fn take_due(&mut self) -> (Option<Due>, Vec<Change>) {
        let now = now();
        let due =
            self.list.iter_mut().filter(|planned| planned.schedule.next.is_some_and(|next| next <= now));
        let Some(planned) = due.min_by_key(|planned| planned.schedule.next) else {
            return (None, Vec::new());
        };
        let purse = Arc::clone(&planned.purse);
        let schedule = &mut planned.schedule;
        let id = schedule.id.clone();
        if schedule.until.is_some_and(|until| until < now) {
            return (None, self.end(&id, "its time is over"));
        }
        let was_due = schedule.next.unwrap_or(now);
        schedule.rounds += 1;
        schedule.next = match &schedule.when {
            When::Every { seconds } => Some(now + seconds * 1_000),
            When::OwnPace | When::Once => None,
            daily @ When::Daily { .. } => next_day(daily, &at(now)),
        };
        let mut note = match &schedule.when {
            When::Every { seconds } => {
                format!(
                    "This prompt comes by itself every {}, for the {}. time now.",
                    spoken(*seconds),
                    schedule.rounds
                )
            }
            When::OwnPace => format!(
                "This prompt comes by itself, for the {}. time now, and you say when it comes next. Write as the last line \
                 of your answer `NEXT: 20m` (or 30s, 2h), or `NEXT: never` when nothing is left to do.",
                schedule.rounds
            ),
            When::Once => "The person planned this prompt for now.".to_owned(),
            When::Daily { hour, minute, zone } => {
                format!("The person planned this prompt for every day at {hour}:{minute:02} ({zone}).")
            }
        };
        if now - was_due > 60_000 {
            note.push_str(&format!(" It was due at {}, and it is {} now.", shown(was_due), shown(now)));
        }
        note.push_str(" Nobody may be looking, so what would need a question is refused.");
        let due = Due { prompt: schedule.prompt.clone(), note, purse };
        let change = if schedule.when == When::Once {
            self.end(&id, "its time has come")
        } else {
            vec![Change::Set(schedule.clone())]
        };
        self.running = Some(id);
        (Some(due), change)
    }

    /// A turn has ended. `answer` says when a loop that sets its own pace comes again, and `why` what ended a
    /// turn that failed or met a limit.
    pub fn turn_ended(&mut self, outcome: TurnOutcome, answer: &str, why: &str) -> Vec<Change> {
        let Some(id) = self.running.take() else { return Vec::new() };
        let Some(planned) = self.list.iter_mut().find(|planned| planned.schedule.id == id) else {
            return Vec::new();
        };
        planned.schedule.spent_usd = planned.purse.spent().usd;
        let schedule = &mut planned.schedule;
        if outcome == TurnOutcome::BudgetLimit {
            let (limit, why) = (dollars(schedule.budget_usd), why.trim_end_matches('.'));
            let limit = format!("its limit of {limit} doesn't allow the next call. {why}");
            return self.end(&id, &limit);
        }
        if !schedule.when.is_loop() {
            return vec![Change::Set(schedule.clone())];
        }
        if outcome != TurnOutcome::Done {
            return self.end(&id, "its last round didn't come to an end");
        }
        if let When::Every { seconds } = schedule.when {
            // A round that took longer than the pause is followed by a whole pause.
            if schedule.next.is_some_and(|planned| planned <= now()) {
                schedule.next = Some(now() + seconds * 1_000);
            }
            return vec![Change::Set(schedule.clone())];
        }
        let named =
            answer.lines().rev().find_map(|line| line.trim().trim_matches(['*', '`']).strip_prefix("NEXT:"));
        match named.map(|word| (word.trim(), interval(word.trim()))) {
            Some((_, Some(Ok(seconds)))) => {
                schedule.next = Some(now() + seconds * 1_000);
                vec![Change::Set(schedule.clone())]
            }
            Some(("never", _)) => self.end(&id, "the agent says that nothing is left to do"),
            _ => self.end(&id, "the agent named no time for the next round"),
        }
    }

    pub fn end_loops(&mut self, reason: &str) -> Vec<Change> {
        let loops: Vec<String> = self
            .list
            .iter()
            .filter(|planned| planned.schedule.when.is_loop())
            .map(|planned| planned.schedule.id.clone())
            .collect();
        loops.iter().flat_map(|id| self.end(id, reason)).collect()
    }

    fn end(&mut self, id: &str, reason: &str) -> Vec<Change> {
        self.list.retain(|planned| planned.schedule.id != id);
        let by_person = [STOPPED, INTERRUPTED].contains(&reason);
        vec![Change::Gone { id: id.to_owned(), reason: reason.to_owned(), by_person }]
    }
}

/// When a loop ends, as the person wants it: `for 2h`, `max $3`.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Ends {
    pub after: Option<u64>,
    pub usd: Option<f64>,
}

impl Ends {
    /// Reads what stands before the prompt.
    pub fn read(mut words: &str) -> Result<(Self, &str), String> {
        let mut ends = Self::default();
        loop {
            words = words.trim();
            let mut parts = words.splitn(3, char::is_whitespace);
            let (first, second) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
            let rest = parts.next().unwrap_or_default();
            let dollars = |word: &str| word.strip_prefix('$').and_then(|number| number.parse::<f64>().ok());
            match (first, interval(second), dollars(second)) {
                ("for", Some(time), _) => ends.after = Some(time?),
                ("max", _, Some(usd)) if usd > 0.0 && usd.is_finite() => ends.usd = Some(usd),
                ("max", _, Some(_)) => {
                    return Err("Nothing runs for nothing. Write an amount such as $3.".into());
                }
                _ => return Ok((ends, words)),
            }
            words = rest;
        }
    }
}

pub(crate) fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64)
}

fn at(millis: u64) -> ZonedDateTime {
    let stamp = i64::try_from(millis).ok().and_then(|millis| Timestamp::from_millisecond(millis).ok());
    stamp.unwrap_or_default().to_zoned_datetime(TimeZone::system())
}

fn millis(time: &ZonedDateTime) -> u64 {
    time.timestamp().as_millisecond().try_into().unwrap_or(0)
}

fn shown(millis: u64) -> String {
    at(millis).strftime("%H:%M").to_string()
}

/// The next time a daily one comes after `now`, by the clock of its own zone. An hour that a
/// change of clocks takes away moves it, and one that comes twice counts once.
fn next_day(when: &When, now: &ZonedDateTime) -> Option<u64> {
    let When::Daily { hour, minute, zone } = when else { return None };
    let zone = TimeZone::get(zone).ok()?;
    let there = now.with_time_zone(zone.clone());
    let time = civil::Time::new(*hour, *minute, 0, 0).ok()?;
    let mut day = there.date();
    for _ in 0..3 {
        let next = day.to_datetime(time).to_zoned_datetime(zone.clone()).ok()?;
        if next.timestamp() > now.timestamp() {
            return Some(millis(&next));
        }
        day = day.tomorrow().ok()?;
    }
    None
}

/// `30s`, `5m`, `2h` or `1d` in seconds. `None` when the word is none of these.
fn interval(word: &str) -> Option<Result<u64, String>> {
    let digits = word.find(|letter: char| !letter.is_ascii_digit())?;
    let (number, unit) = word.split_at(digits);
    let unit = match unit {
        "s" => 1,
        "m" | "min" => 60,
        "h" => 3_600,
        "d" => 86_400,
        _ => return None,
    };
    let seconds = number.parse::<u64>().ok()?.checked_mul(unit).filter(|seconds| *seconds <= 30 * 86_400);
    Some(match seconds {
        Some(0) => Err("A pause of nothing would never end. Write a time such as 5m.".into()),
        Some(seconds) => Ok(seconds),
        None => Err("That is too long. A month is the most.".into()),
    })
}

fn clock(word: &str) -> Option<civil::Time> {
    let (hour, minute) = word.split_once(':')?;
    let is_short = (1..=2).contains(&hour.len()) && minute.len() == 2;
    is_short.then(|| civil::Time::new(hour.parse().ok()?, minute.parse().ok()?, 0, 0).ok()).flatten()
}

fn spoken(seconds: u64) -> String {
    let (count, unit) = match seconds {
        s if s.is_multiple_of(86_400) => (s / 86_400, "day"),
        s if s.is_multiple_of(3_600) => (s / 3_600, "hour"),
        s if s.is_multiple_of(60) => (s / 60, "minute"),
        s => (s, "second"),
    };
    if count == 1 { unit.to_owned() } else { format!("{count} {unit}s") }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn time(text: &str) -> ZonedDateTime {
        text.parse().unwrap()
    }

    fn one(changes: Vec<Change>) -> Schedule {
        match changes.into_iter().next() {
            Some(Change::Set(schedule)) => schedule,
            other => panic!("{other:?}"),
        }
    }

    fn at_of(schedule: &Schedule, zone: &str) -> String {
        at(schedule.next.unwrap()).with_time_zone(TimeZone::get(zone).unwrap()).to_string()
    }

    /// AGENT-228, AGENT-231
    #[test]
    fn times_are_read_or_refused() {
        let mut schedules = Schedules::default();
        let now = time("2026-12-30T16:00:00+01:00[Europe/Berlin]");
        let mut read = |words: &str| schedules.read_at(words, &now);
        let today = one(read("17:30 write the summary").unwrap());
        assert_eq!(at_of(&today, "Europe/Berlin"), "2026-12-30T17:30:00+01:00[Europe/Berlin]");
        assert_eq!((today.prompt.as_str(), today.when), ("write the summary", When::Once));
        let tomorrow = one(read("9:00 look again").unwrap());
        assert_eq!(at_of(&tomorrow, "Europe/Berlin"), "2026-12-31T09:00:00+01:00[Europe/Berlin]");
        let soon = one(read("in 2h call them").unwrap());
        assert_eq!(at_of(&soon, "Europe/Berlin"), "2026-12-30T18:00:00+01:00[Europe/Berlin]");
        let daily = one(read("daily 9:00 read the log").unwrap());
        assert_eq!(daily.when, When::Daily { hour: 9, minute: 0, zone: "Europe/Berlin".into() });
        for wrong in
            ["", "25:00 x", "9:60 x", "in 0s x", "in 90d x", "in x y", "17:30", "daily 9 x", "stop s9"]
        {
            assert!(read(wrong).is_err(), "{wrong}");
        }
        assert_eq!((read("stop s1").unwrap().len(), read("stop 2").unwrap().len()), (1, 1));
        assert!(read("stop 2").is_err(), "it is gone");
        assert!(
            Schedules::default().read_loop("0m x").is_err() && Schedules::default().read_loop("5m").is_err()
        );
    }

    /// AGENT-229: one run on each day, also when the clocks change.
    #[test]
    fn a_daily_one_comes_once_when_the_clocks_change() {
        let daily = |hour, minute| When::Daily { hour, minute, zone: "America/New_York".into() };
        let next = |when: &When, from: &str| {
            let next = at(next_day(when, &time(from)).unwrap());
            next.with_time_zone(TimeZone::get("America/New_York").unwrap()).to_string()
        };
        let lost = daily(2, 30);
        let first = next(&lost, "2027-03-14T00:00:00-05:00[America/New_York]");
        assert_eq!(first, "2027-03-14T03:30:00-04:00[America/New_York]");
        assert_eq!(next(&lost, &first), "2027-03-15T02:30:00-04:00[America/New_York]");
        let twice = daily(1, 30);
        let first = next(&twice, "2027-11-07T00:00:00-04:00[America/New_York]");
        assert_eq!(first, "2027-11-07T01:30:00-04:00[America/New_York]");
        assert_eq!(next(&twice, &first), "2027-11-08T01:30:00-05:00[America/New_York]");
    }

    fn late(when: When) -> Schedule {
        Schedule {
            id: "s4".into(),
            prompt: "x".into(),
            when,
            next: Some(now() - 3 * 86_400_000),
            rounds: 1,
            spent_usd: 0.0,
            budget_usd: 1.0,
            own_budget: false,
            until: None,
        }
    }

    /// AGENT-223, AGENT-225, AGENT-234: asleep, it comes once and says so. Closed, it doesn't come
    /// at a time nobody asked for.
    #[test]
    fn what_was_missed_comes_once_or_is_named() {
        let daily = || When::Daily { hour: 9, minute: 0, zone: "UTC".into() };
        let mut asleep = Schedules { list: vec![Planned::new(late(daily()))], ..Schedules::default() };
        assert!(asleep.take_due().0.unwrap().note.contains("It was due at"));
        assert!(asleep.next().unwrap() > now() && asleep.take_due().0.is_none());

        let earlier =
            vec![late(daily()), Schedule { id: "s7".into(), ..late(When::Once) }, late(When::OwnPace)];
        let (mut closed, changes) = Schedules::resume(earlier);
        assert!(closed.take_due().0.is_none(), "nothing starts by itself with the program");
        assert!(matches!(&changes[..], [Change::Set(_), Change::Gone { id, reason, by_person: false }]
            if id == "s7" && reason.contains("while the program was closed")));
        assert_eq!(one(closed.read("in 1h more").unwrap()).id, "s8", "names are never used again");
    }

    /// AGENT-227, AGENT-233
    #[test]
    fn a_loop_goes_on_until_something_ends_it() {
        let mut schedules = Schedules::default();
        let made = one(schedules.read_loop("5m for 2h max $3 check for errors").unwrap());
        assert_eq!((made.prompt.as_str(), made.budget_usd), ("check for errors", 3.0));
        assert!(made.own_budget && !one(Schedules::default().read_loop("5m look").unwrap()).own_budget);
        assert!((7_199_000..=7_200_000).contains(&(made.until.unwrap() - now())));
        let (due, _) = schedules.take_due();
        assert!(
            due.unwrap()
                .note
                .starts_with("This prompt comes by itself every 5 minutes, for the 1. time now.")
        );
        assert!(schedules.take_due().0.is_none(), "not before its time");
        assert_eq!(one(schedules.turn_ended(TurnOutcome::Done, "ok", "")).rounds, 1);
        (schedules.list[0].schedule.next, schedules.list[0].schedule.until) = (Some(1), Some(2));
        let (none, gone) = schedules.take_due();
        assert!(
            none.is_none() && matches!(&gone[0], Change::Gone { reason, .. } if reason == "its time is over")
        );

        let mut own = Schedules::default();
        let made = one(own.read_loop("wait for the build").unwrap());
        assert_eq!((made.budget_usd, made.prompt.as_str()), (BUDGET_USD, "wait for the build"));
        own.take_due();
        assert_eq!(own.next(), None);
        let next = one(own.turn_ended(TurnOutcome::Done, "Not yet.\n\nNEXT: 20m", ""));
        assert!(next.next.unwrap() > now() + 19 * 60_000);
        own.list[0].schedule.next = Some(1);
        own.take_due();
        let gone = own.turn_ended(TurnOutcome::Done, "It passed.\n**NEXT: never**", "");
        assert!(matches!(&gone[0], Change::Gone { reason, .. } if reason.contains("nothing is left")));

        let mut failing = Schedules::default();
        failing.read_loop("1s x").unwrap();
        failing.take_due();
        assert_eq!(
            failing.turn_ended(TurnOutcome::Failed, "", "").len(),
            1,
            "it does not fail again and again"
        );
        assert!(failing.read_loop("5m max $0 x").is_err());
    }
}
