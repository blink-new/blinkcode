//! Prompts that come by themselves in a session: `/loop` and `/schedule`.
//!
//! They go by the clock on the wall, so one that was due while the computer slept comes once
//! when it wakes, however many were missed. None comes while another turn runs.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use blinkcode_protocol::{Schedule, TurnOutcome, When};
use jiff::{Timestamp, ZonedDateTime, civil, tz::TimeZone};

/// A loop ends after this long, because nobody may be watching what it costs.
const LONGEST_LOOP: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const MOST_ROUNDS: u32 = 1_000;
/// How long a look at the clock may be away: it can jump, and the computer can sleep.
const LOOK: Duration = Duration::from_secs(20);

#[derive(Debug, Default)]
pub(crate) struct Schedules {
    list: Vec<Planned>,
    last: u64,
    /// The one whose prompt runs now.
    running: Option<String>,
}

#[derive(Debug)]
struct Planned {
    schedule: Schedule,
    made: u64,
}

/// What changed, for the session file and the screen.
#[derive(Debug, PartialEq)]
pub(crate) enum Change {
    Set(Schedule),
    Gone { id: String, reason: String },
}

/// A prompt whose time has come, and what the model has to know about it.
#[derive(Debug, PartialEq)]
pub(crate) struct Due {
    pub prompt: String,
    pub note: String,
}

impl Schedules {
    /// Those of an earlier run. Its loops ended with it.
    pub fn resume(earlier: Vec<Schedule>) -> Self {
        let number = |schedule: &Schedule| schedule.id.trim_start_matches('s').parse().unwrap_or(0);
        let last = earlier.iter().map(number).max().unwrap_or(0);
        let list = earlier.into_iter().filter(|schedule| !schedule.when.is_loop());
        Self { list: list.map(|schedule| Planned { schedule, made: now() }).collect(), last, running: None }
    }

    pub fn list(&self) -> Vec<Schedule> {
        self.list.iter().map(|planned| planned.schedule.clone()).collect()
    }

    /// `/loop`: `5m check the build`, `check the build`, or `stop`.
    pub fn read_loop(&mut self, words: &str) -> Result<Vec<Change>, String> {
        let words = words.trim();
        if words == "stop" {
            return Ok(self.end_loops("you ended it"));
        }
        let (first, rest) = words.split_once(char::is_whitespace).unwrap_or((words, ""));
        let (when, prompt, first_at) = match interval(first) {
            Some(Ok(seconds)) => (When::Every { seconds }, rest.trim(), now()),
            Some(Err(problem)) => return Err(problem),
            None => (When::OwnPace, words, now()),
        };
        if prompt.is_empty() {
            return Err("What should come again and again? Such as: /loop 5m check the build".into());
        }
        Ok(vec![self.add(when, prompt, first_at)])
    }

    /// `/schedule`: when, and what.
    pub fn read(&mut self, words: &str) -> Result<Vec<Change>, String> {
        self.read_at(words, &ZonedDateTime::now())
    }

    fn read_at(&mut self, words: &str, now: &ZonedDateTime) -> Result<Vec<Change>, String> {
        const HOW: &str = "Write when and what: /schedule 17:30 write the summary, /schedule in 2h …, \
                           /schedule daily 9:00 …";
        let (first, rest) = words.trim().split_once(char::is_whitespace).ok_or(HOW)?;
        if first == "stop" {
            let id = rest.trim();
            let known = self.list.iter().any(|planned| planned.schedule.id == id);
            return if known {
                Ok(self.end(id, "you ended it"))
            } else {
                Err(format!("There is no {id} here."))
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
        let prompt = prompt.trim();
        if prompt.is_empty() {
            return Err(HOW.into());
        }
        Ok(vec![self.add(when, prompt, at)])
    }

    fn add(&mut self, when: When, prompt: &str, at: u64) -> Change {
        self.last += 1;
        let id = format!("s{}", self.last);
        let schedule = Schedule { id, prompt: prompt.to_owned(), when, next: Some(at), rounds: 0 };
        self.list.push(Planned { schedule: schedule.clone(), made: now() });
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
        let is_over = now.saturating_sub(planned.made) > LONGEST_LOOP.as_millis() as u64;
        let schedule = &mut planned.schedule;
        let id = schedule.id.clone();
        if schedule.when.is_loop() && (is_over || schedule.rounds >= MOST_ROUNDS) {
            let limit = if is_over { "it ran for 7 days" } else { "it came 1,000 times" };
            return (
                None,
                self.end(&id, &format!("{limit}, which is the limit. Start it again if you need it")),
            );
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
        let due = Due { prompt: schedule.prompt.clone(), note };
        let change = if schedule.when == When::Once {
            self.end(&id, "its time has come")
        } else {
            vec![Change::Set(schedule.clone())]
        };
        self.running = Some(id);
        (Some(due), change)
    }

    /// A turn has ended. `answer` says when a loop that sets its own pace comes again.
    pub fn turn_ended(&mut self, outcome: TurnOutcome, answer: &str) -> Vec<Change> {
        let Some(id) = self.running.take() else { return Vec::new() };
        let Some(planned) = self.list.iter_mut().find(|planned| planned.schedule.id == id) else {
            return Vec::new();
        };
        let schedule = &mut planned.schedule;
        if !schedule.when.is_loop() {
            return Vec::new();
        }
        if outcome != TurnOutcome::Done {
            return self.end(&id, "its last round didn't come to an end");
        }
        if let When::Every { seconds } = schedule.when {
            // A round that took longer than the pause is followed by a whole pause.
            let next = now() + seconds * 1_000;
            if schedule.next.is_some_and(|planned| planned <= now()) {
                schedule.next = Some(next);
                return vec![Change::Set(schedule.clone())];
            }
            return Vec::new();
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
        vec![Change::Gone { id: id.to_owned(), reason: reason.to_owned() }]
    }
}

fn now() -> u64 {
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
        assert_eq!(read("stop s1").unwrap().len(), 1);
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

    /// AGENT-223, AGENT-225, AGENT-234
    #[test]
    fn what_was_missed_comes_once() {
        let late = |when: When| Schedule {
            id: "s4".into(),
            prompt: "x".into(),
            when,
            next: Some(now() - 3 * 86_400_000),
            rounds: 1,
        };
        let zone = "UTC".to_owned();
        let mut schedules = Schedules::resume(vec![late(When::Daily { hour: 9, minute: 0, zone })]);
        let (due, _) = schedules.take_due();
        assert!(due.unwrap().note.contains("It was due at"), "it says so");
        assert!(schedules.next().unwrap() > now() && schedules.take_due().0.is_none());
        let mut schedules = Schedules::resume(vec![late(When::Once), late(When::OwnPace)]);
        let (due, changes) = schedules.take_due();
        assert!(due.is_some() && matches!(changes[0], Change::Gone { .. }));
        assert_eq!(schedules.next(), None, "a loop ends with its session");
        assert_eq!(one(schedules.read("in 1h more").unwrap()).id, "s5", "names are never used again");
    }

    /// AGENT-227, AGENT-233
    #[test]
    fn a_loop_goes_on_until_something_ends_it() {
        let mut schedules = Schedules::default();
        schedules.read_loop("5m check").unwrap();
        let (due, _) = schedules.take_due();
        assert_eq!(due.unwrap().note, "This prompt comes by itself every 5 minutes, for the 1. time now.");
        assert!(schedules.take_due().0.is_none(), "not before its time");
        assert!(schedules.turn_ended(TurnOutcome::Done, "ok").is_empty());
        schedules.list[0].schedule.next = Some(1);
        schedules.list[0].schedule.rounds = MOST_ROUNDS;
        assert!(matches!(&schedules.take_due(), (None, gone) if gone.len() == 1));

        let mut own = Schedules::default();
        own.read_loop("wait for the build").unwrap();
        own.take_due();
        assert_eq!(own.next(), None);
        let next = one(own.turn_ended(TurnOutcome::Done, "Not yet.\n\nNEXT: 20m"));
        assert!(next.next.unwrap() > now() + 19 * 60_000);
        own.list[0].schedule.next = Some(1);
        own.take_due();
        let gone = own.turn_ended(TurnOutcome::Done, "It passed.\n**NEXT: never**");
        assert!(matches!(&gone[0], Change::Gone { reason, .. } if reason.contains("nothing is left")));

        let mut failing = Schedules::default();
        failing.read_loop("1s x").unwrap();
        failing.take_due();
        assert_eq!(failing.turn_ended(TurnOutcome::Failed, "").len(), 1, "it does not fail again and again");
    }
}
