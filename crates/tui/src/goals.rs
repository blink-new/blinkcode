//! `/goal`, `/loop` and `/schedule`: work that goes on by itself, and prompts that come by themselves. The
//! engine tells of both with events. Here they become words, the same on the screen and in plain lines.

use blinkcode_protocol::{Event, EventBody, Goal, GoalEnd, Schedule, When};
use jiff::{Timestamp, ZonedDateTime, tz::TimeZone};

use crate::{
    format::{self, dollars, elapsed},
    look::frame::{fact, label},
    page::Sheet,
    style::{GOOD, SOFT, Style, TEXT, WARN},
    text::{self, Line, wrap},
};

pub const NO_GOAL: &str = "There is no goal. Set one: /goal for 2h max $3 all tests pass";
pub const NOTHING_PLANNED: &str =
    "Nothing is planned. /schedule 17:30 write the summary, or /loop 5m check the build";
pub const NO_LOOP: &str = "No loop runs. Begin one: /loop 5m check the build";
/// The engine's reason when a prompt has simply come.
const ON_TIME: &str = "its time has come";
/// So much of the goal stays in its row, whatever else has to go.
const LEAST: usize = 16;
/// So much of a goal is told where the whole of it isn't asked for.
const IN_SHORT: usize = 200;
/// So much of a planned prompt is its name.
const NAME: usize = 60;

/// The goal, and the prompts that will come.
#[derive(Debug, Default)]
pub struct Goals {
    goal: Option<Current>,
    planned: Vec<Schedule>,
    set: Vec<Set>,
    /// What the last step back took away, for a return: the number of its event, the goal, and `set`.
    undone: Option<(u64, Option<Current>, Vec<Set>)>,
}

/// Where a goal was set.
#[derive(Debug, Clone)]
struct Set {
    event: u64,
    words: String,
    before: Option<Current>,
}

#[derive(Debug, Clone)]
struct Current {
    goal: Goal,
    /// When the work on it began, or was taken up again.
    since: u64,
    /// Why nothing goes on until the person says so.
    rests: Option<String>,
    /// The turn that runs is a round of it, and has cost so much. The engine counts it when it is over.
    is_round: bool,
    spent: f64,
}

/// What a person reads about it in the conversation.
#[derive(Debug, PartialEq)]
pub struct Said {
    pub text: String,
    pub style: Style,
}

impl Goals {
    /// Takes in what happened, and gives the line for it if it has one.
    pub fn hear(&mut self, event: &Event) -> Option<Said> {
        match &event.body {
            EventBody::Goal { goal, begins } => {
                if *begins {
                    let (words, before) = (goal.as_command(), self.goal.clone());
                    self.set.push(Set { event: event.seq, words, before });
                }
                self.goes_on(goal, event.at)
            }
            EventBody::GoalEnded { goal, end, reason, proved } => {
                let is_over = matches!(end, GoalEnd::Reached | GoalEnd::Impossible);
                self.goal = (!is_over).then(|| Current::new(goal, event.at, Some(reason.clone())));
                Some(ended(*end, reason, *proved))
            }
            EventBody::TurnStarted { .. } if event.agent_id.is_none() => {
                self.goal.iter_mut().for_each(|current| current.is_round = current.rests.is_none());
                None
            }
            EventBody::UsageUpdated { cost: Some(cost), .. } => {
                let current = self.goal.iter_mut().filter(|current| current.is_round);
                current.for_each(|current| current.spent += cost.usd);
                None
            }
            EventBody::Scheduled { schedule } => self.is_planned(schedule, event.at),
            EventBody::Unscheduled { id, reason, .. } => {
                let at = self.planned.iter().position(|known| known.id == *id);
                let name = at.map(|at| named(&self.planned.remove(at).prompt));
                let name = name.unwrap_or_else(|| "A planned prompt".to_owned());
                Some(soft(match reason.as_str() {
                    ON_TIME => format!("{name} comes now"),
                    _ => format!("{name} comes no more: {}", text::prose(reason)),
                }))
            }
            _ => None,
        }
    }

    /// The conversation went back to an event, or returned. Gives the words that had set the goal there.
    pub fn rewound(&mut self, seq: u64, to_event: u64) -> Option<String> {
        if let Some((_, goal, set)) = self.undone.take().filter(|(step, ..)| *step == to_event) {
            (self.goal, self.set) = (goal, set);
            return None;
        }
        let at = self.set.iter().position(|set| set.event >= to_event)?;
        self.undone = Some((seq, self.goal.clone(), self.set.clone()));
        let first = self.set.split_off(at).swap_remove(0);
        self.goal = first.before;
        (first.event == to_event).then_some(first.words)
    }

    fn goes_on(&mut self, goal: &Goal, at: u64) -> Option<Said> {
        let before = self.goal.take();
        let was_at_work = before.as_ref().is_some_and(|before| before.rests.is_none());
        let since = before.filter(|_| was_at_work && goal.rounds > 0).map_or(at, |before| before.since);
        self.goal = Some(Current::new(goal, since, None));
        let limits = limits(Some(lasts(goal.until, at)), goal.own_budget.then_some(goal.budget_usd));
        let text = in_short(&goal.text);
        match (goal.rounds, was_at_work) {
            (0, _) => Some(soft(join(&format!("The goal gets {limits}: {text}"), "/goal stop stops it"))),
            (_, false) => Some(soft(format!("The work on the goal goes on, for {limits} at most"))),
            // Another round: its row says so.
            (_, true) => None,
        }
    }

    fn is_planned(&mut self, schedule: &Schedule, at: u64) -> Option<Said> {
        let Schedule { id, prompt, when, rounds, .. } = schedule;
        let name = named(prompt);
        if let Some(known) = self.planned.iter_mut().find(|known| known.id == *id) {
            let has_come = *rounds > known.rounds;
            known.clone_from(schedule);
            // The first round of a loop follows at once on the line that it was planned.
            let is_news = has_come && !(when.is_loop() && *rounds == 1);
            return is_news.then(|| soft(format!("{name} comes now, round {rounds}")));
        }
        self.planned.push(schedule.clone());
        let time = schedule.until.map(|until| lasts(until, at));
        let limits = limits(time, schedule.own_budget.then_some(schedule.budget_usd));
        let limits = if limits.is_empty() { limits } else { format!(", for {limits} at most") };
        let how = if when.is_loop() { "/loop stop ends it" } else { "/schedule shows it" };
        // A daily one is still there after the next start, and a loop isn't.
        let until = if when.is_loop() { ", or until you leave" } else { "" };
        let what = format!("{name} comes {}{limits}{until}", when_it_comes(schedule, at));
        (*rounds == 0).then(|| soft(join(&what, how)))
    }

    /// The turn that runs is a round of the goal, so when it ends it isn't the person's turn yet.
    pub fn is_round(&self) -> bool {
        self.goal.as_ref().is_some_and(|current| current.is_round)
    }

    pub fn is_set(&self) -> bool {
        self.goal.is_some()
    }

    /// All of it on a page of its own.
    pub fn page(&self, now: u64, width: usize) -> Sheet {
        let mut out = Vec::new();
        let mut prose = |words: &str, style| {
            for words in text::prose(words.trim()).lines() {
                wrap(&Line::new(words, style), width, &Line::default(), &Line::default(), &mut out);
            }
            out.push(Line::default());
        };
        let Some(current) = &self.goal else {
            prose(NO_GOAL, SOFT);
            return Sheet { rows: out, ..Sheet::default() };
        };
        prose(&current.goal.text, TEXT);
        let Goal { rounds, until, .. } = &current.goal;
        let mut say = |name: &str, words: String| fact(name, SOFT, &Line::new(&words, TEXT), width, &mut out);
        if let Some(money) = current.money() {
            say("Budget", money);
        }
        let (aside, key) = match &current.rests {
            Some(why) => {
                say("Rests", text::prose(why).replace('\n', " "));
                (format::plural(*rounds as usize, "round", "rounds"), ('g', "go on"))
            }
            None => {
                let limit = lasts(*until, current.since);
                say("Time", format!("{} of {limit}", elapsed(now.saturating_sub(current.since))));
                (current.round(), ('s', "stop"))
            }
        };
        Sheet { rows: out, aside, keys: vec![key], moves: current.rests.is_none(), ..Sheet::default() }
    }

    /// The prompts that will come, the next one first.
    pub fn plans(&self, only_loops: bool) -> Vec<&Schedule> {
        let wanted = |schedule: &&Schedule| !only_loops || schedule.when.is_loop();
        let mut list: Vec<_> = self.planned.iter().filter(wanted).collect();
        list.sort_by_key(|schedule| schedule.next);
        list
    }

    /// Something comes again and again, and ends with the program.
    pub fn has_loop(&self) -> bool {
        self.planned.iter().any(|schedule| schedule.when.is_loop())
    }

    /// One that goes on, or rests.
    pub fn has_goal(&self) -> bool {
        self.goal.is_some()
    }

    /// The row above the prompt: the goal, or the loop that comes next. Parts that don't fit are left out, the last
    /// ones first.
    pub fn row(&self, now: u64, width: usize) -> Option<Line> {
        const GAP: &str = "   ";
        let (name, what, mut facts) = match &self.goal {
            Some(current) => ("Goal", &current.goal.text, current.facts(now)),
            None => self.next_loop(now)?,
        };
        let mut row = label(name, SOFT);
        let what = one_line(what);
        let room = width.saturating_sub(row.width());
        let least = text::width(&what).min(LEAST);
        let wide = |facts: &[String]| facts.iter().map(|fact| GAP.len() + text::width(fact)).sum::<usize>();
        while !facts.is_empty() && least + wide(&facts) > room {
            facts.pop();
        }
        row.push(&text::shorten(&what, room.saturating_sub(wide(&facts))), TEXT);
        for fact in &facts {
            row.push(GAP, TEXT);
            row.push(fact, SOFT);
        }
        Some(row)
    }

    fn next_loop(&self, now: u64) -> Option<(&'static str, &String, Vec<String>)> {
        let loops = self.plans(true);
        // One without a time is at work, or waits for the agent to name it.
        let first = loops.iter().find(|schedule| schedule.next.is_some()).or(loops.first())?;
        let when = match first.next {
            Some(next) if next > now => format!("next at {}", clock(next, now)),
            _ => format!("round {}", first.rounds.max(1)),
        };
        let more = loops.len() - 1;
        let more = (more > 0).then(|| format!("{more} more"));
        let facts = [when].into_iter().chain(more).chain(["/loop stop".to_owned()]);
        Some(("Loop", &first.prompt, facts.collect()))
    }

    /// The same as the row, for lines that are read aloud.
    pub fn progress(&self, now: u64) -> Option<String> {
        self.goal.as_ref().map(|current| format!("Goal: {}", current.facts(now).join(", ")))
    }

    /// All of it, for somebody who asks with `/goal`.
    pub fn in_words(&self, now: u64) -> String {
        let Some(current) = &self.goal else { return NO_GOAL.to_owned() };
        let words = text::prose(current.goal.text.trim()).into_owned();
        let words = format!("Goal: {words} ({})", current.facts(now).join(", "));
        if current.rests.is_some() { words } else { join(&words, "/goal stop stops it") }
    }
}

impl Current {
    fn new(goal: &Goal, since: u64, rests: Option<String>) -> Self {
        Self { goal: goal.clone(), since, rests, is_round: false, spent: 0.0 }
    }

    /// How far it is, what matters most first.
    fn facts(&self, now: u64) -> Vec<String> {
        let first = if self.rests.is_some() {
            ["rests".to_owned(), "/goal go on continues it".to_owned()]
        } else {
            let limit = lasts(self.goal.until, self.since);
            [self.round(), format!("{} of {limit}", elapsed(now.saturating_sub(self.since)))]
        };
        first.into_iter().chain(self.money()).collect()
    }

    /// What it has cost, for somebody who set a budget. Ours is named when it is reached.
    fn money(&self) -> Option<String> {
        let Goal { spent_usd, budget_usd, own_budget, .. } = self.goal;
        own_budget.then(|| format!("{} of {}", dollars(spent_usd + self.spent), dollars(budget_usd)))
    }

    /// Set while another turn runs, it waits for the end of that.
    fn round(&self) -> String {
        match (self.goal.rounds, self.is_round) {
            (0, false) => "comes after this turn".to_owned(),
            (rounds, _) => format!("round {}", rounds + 1),
        }
    }
}

fn ended(end: GoalEnd, reason: &str, proved: bool) -> Said {
    let reason = text::prose(reason.trim());
    let (text, style) = match end {
        GoalEnd::Reached if proved => (format!("The goal is reached: {reason}"), GOOD),
        // Nobody but the agent says so, which the person has to see.
        GoalEnd::Reached => (format!("The goal is reached: {reason}"), WARN),
        GoalEnd::Impossible if reason.is_empty() => {
            ("The goal is not reached: the agent says that nobody can reach it".to_owned(), WARN)
        }
        GoalEnd::Impossible => (format!("The goal is not reached: {reason}"), WARN),
        GoalEnd::Stopped | GoalEnd::Limit | GoalEnd::Stuck | GoalEnd::Failed => {
            let text = format!("The goal rests: {reason}");
            let says_how = reason.contains("/goal go on");
            (if says_how { text } else { join(&text, "/goal go on continues it") }, WARN)
        }
    };
    Said { text, style }
}

/// When a planned prompt comes, and what it cost if somebody set a budget for it.
fn facts(schedule: &Schedule, now: u64) -> Vec<String> {
    let when = when_it_comes(schedule, now);
    let next = schedule.next.filter(|_| schedule.when.is_loop());
    let next = next.map(|next| format!(", next at {}", clock(next, now))).unwrap_or_default();
    let Schedule { spent_usd, budget_usd, own_budget, .. } = *schedule;
    let money = own_budget.then(|| format!("{} of {}", dollars(spent_usd), dollars(budget_usd)));
    [format!("{when}{next}")].into_iter().chain(money).collect()
}

/// A plan in rows of a page: its prompt in one, or whole when it is open. True when one is too little.
pub fn plan_rows(schedule: &Schedule, now: u64, width: usize, is_open: bool, out: &mut Vec<Line>) -> bool {
    let mut say = |words: &str, style| {
        wrap(&Line::new(words, style), width, &Line::default(), &Line::default(), out);
    };
    let short = one_line(&schedule.prompt);
    let is_cut = text::width(&short) > width;
    if is_open {
        text::prose(schedule.prompt.trim()).lines().for_each(|line| say(line, TEXT));
    } else {
        say(&text::shorten(&short, width), TEXT);
    }
    say(&facts(schedule, now).join("   "), SOFT);
    is_cut
}

/// The same in a line that is read aloud, with the number that `/schedule stop` takes.
pub fn plan_in_words(schedule: &Schedule, now: u64) -> String {
    let number = schedule.id.trim_start_matches('s');
    format!("{number}: {}, {}", one_line(&schedule.prompt), facts(schedule, now).join(", "))
}

fn when_it_comes(schedule: &Schedule, now: u64) -> String {
    match &schedule.when {
        When::Every { seconds } => format!("every {}", span(*seconds)),
        When::OwnPace => "when the agent says".to_owned(),
        When::Once => {
            schedule.next.map_or_else(|| "once".to_owned(), |next| format!("at {}", clock(next, now)))
        }
        When::Daily { hour, minute, zone } => {
            let is_ours = TimeZone::system().iana_name() == Some(zone.as_str());
            let zone = if is_ours { String::new() } else { format!(" ({})", text::exact(zone)) };
            format!("every day at {hour}:{minute:02}{zone}")
        }
    }
}

/// `2h and $3.00`. Dollars stand there only when the person wrote them.
fn limits(time: Option<String>, usd: Option<f64>) -> String {
    time.into_iter().chain(usd.map(dollars)).collect::<Vec<_>>().join(" and ")
}

/// How long a limit is, as a person would write it. It is worked out a moment after it was set.
fn lasts(until: u64, from: u64) -> String {
    let seconds = (until.saturating_sub(from) + 500) / 1_000;
    span(if seconds < 60 { seconds } else { (seconds + 30) / 60 * 60 })
}

/// `90` is `1m 30s`, and what is nothing is left out: `2h`, `30d`.
fn span(seconds: u64) -> String {
    let days = if seconds >= 2 * 86_400 { seconds / 86_400 } else { 0 };
    let rest = seconds - days * 86_400;
    let parts = [(days, "d"), (rest / 3_600, "h"), (rest / 60 % 60, "m"), (rest % 60, "s")];
    let parts: Vec<_> =
        parts.iter().filter(|(count, _)| *count > 0).map(|(count, unit)| format!("{count}{unit}")).collect();
    if parts.is_empty() { "0s".to_owned() } else { parts.join(" ") }
}

/// A time on the clock of this computer, with the day when it is another one. A computer on UTC is seldom where the
/// person is, so there the time has its zone.
fn clock(at: u64, now: u64) -> String {
    let here = |millis: u64| -> Option<ZonedDateTime> {
        let stamp = Timestamp::from_millisecond(i64::try_from(millis).ok()?).ok()?;
        Some(stamp.to_zoned_datetime(TimeZone::system()))
    };
    let (Some(at), Some(now)) = (here(at), here(now)) else { return String::new() };
    let is_today = at.date() == now.date();
    let zone = if at.strftime("%Z").to_string() == "UTC" { " UTC" } else { "" };
    at.strftime(&format!("%H:%M{zone}{}", if is_today { "" } else { " on %b %-d" })).to_string()
}

fn soft(text: String) -> Said {
    Said { text, style: SOFT }
}

/// Two sentences. Some end with a sign of their own, and the last one never needs one.
fn join(first: &str, second: &str) -> String {
    let end = if first.ends_with(['.', '!', '?', '…']) { "" } else { "." };
    format!("{first}{end} {second}")
}

fn one_line(words: &str) -> String {
    text::prose(words).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A prompt is called by its own words.
fn named(prompt: &str) -> String {
    format!("“{}”", text::shorten(&one_line(prompt), NAME))
}

fn in_short(words: &str) -> String {
    text::shorten(&one_line(words), IN_SHORT).into_owned()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    const HOUR: u64 = 3_600_000;

    fn event(at: u64, body: Value) -> Event {
        let mut body = body;
        (body["seq"], body["at"]) = (1.into(), at.into());
        serde_json::from_value(body).unwrap()
    }

    fn goal(rounds: u32, spent: f64, until: u64) -> Value {
        json!({"type": "goal", "goal": {"text": "all tests\npass", "rounds": rounds, "spent_usd": spent, "budget_usd": 2.0, "own_budget": true, "until": until}})
    }

    fn ends(end: &str, reason: &str, proved: bool) -> Value {
        json!({"type": "goal_ended", "goal": goal(2, 0.5, HOUR)["goal"], "end": end, "reason": reason, "proved": proved})
    }

    fn hear(goals: &mut Goals, at: u64, body: Value) -> String {
        goals.hear(&event(at, body)).map(|said| said.text).unwrap_or_default()
    }

    fn row(goals: &Goals, now: u64, width: usize) -> String {
        let row = goals.row(now, width).unwrap();
        assert!(row.width() <= width, "{}", row.text);
        row.text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// F-0269: the row says how far it is, against each of its limits, and what matters least goes first
    /// when there is no room.
    #[test]
    fn the_row_of_a_goal() {
        let mut goals = Goals::default();
        assert!(goals.row(0, 100).is_none());
        let said = hear(&mut goals, 1_000, goal(0, 0.0, 1_000 + 2 * HOUR));
        assert_eq!(said, "The goal gets 2h and $2.00: all tests pass. /goal stop stops it");
        assert_eq!(
            row(&goals, 1_000, 100),
            "Goal all tests pass comes after this turn 0s of 2h $0.00 of $2.00"
        );
        hear(&mut goals, 1_100, json!({"type": "turn_started", "turn": 1}));
        let usage = json!({"type": "usage_updated", "model": "m", "usage": {"input": 1, "cache_read": 0, "cache_write": 0, "output": 1, "reasoning": 0}, "cost": {"usd": 0.25, "reported": true}, "context_window": 9});
        hear(&mut goals, 1_200, usage.clone());
        assert_eq!(row(&goals, 61_000, 100), "Goal all tests pass round 1 1m 00s of 2h $0.25 of $2.00");
        assert_eq!(hear(&mut goals, 2_000, goal(1, 0.26, 1_000 + 2 * HOUR)), "", "a round has no line");
        assert_eq!(row(&goals, 61_000, 100), "Goal all tests pass round 2 1m 00s of 2h $0.26 of $2.00");
        assert_eq!(row(&goals, 61_000, 52), "Goal all tests pass round 2 1m 00s of 2h");
        assert_eq!(row(&goals, 61_000, 40), "Goal all tests pass round 2");
        assert_eq!(row(&goals, 61_000, 26), "Goal all tests pass");
        assert!(row(&goals, 61_000, 20).starts_with("Goal all"));

        // A budget that nobody wrote is ours, and named when it is reached.
        let mut ours = goal(0, 0.0, 2 * HOUR);
        ours["goal"]["own_budget"] = false.into();
        let mut goals = Goals::default();
        assert_eq!(hear(&mut goals, 0, ours), "The goal gets 2h: all tests pass. /goal stop stops it");
        let page = goals.page(0, 100);
        assert!(!row(&goals, 0, 100).contains('$') && !page.rows.iter().any(|row| row.text.contains('$')));
    }

    /// F-0269: after an end that is none the goal rests, and the line says how it goes on.
    #[test]
    fn why_a_goal_ended_and_whether_it_goes_on() {
        let mut goals = Goals::default();
        hear(&mut goals, 0, goal(0, 0.0, HOUR));
        let said = hear(&mut goals, 9, ends("stopped", "you stopped it", false));
        assert_eq!(said, "The goal rests: you stopped it. /goal go on continues it");
        assert_eq!(row(&goals, 9, 100), "Goal all tests pass rests /goal go on continues it $0.50 of $2.00");
        assert_eq!(row(&goals, 9, 56), "Goal all tests pass rests", "it never looks as if it were at work");
        let stuck = "Nothing new. `/goal go on` continues it.";
        assert_eq!(hear(&mut goals, 9, ends("stuck", stuck, false)), format!("The goal rests: {stuck}"));

        let said = hear(&mut goals, HOUR, goal(2, 0.5, 9 * HOUR));
        assert_eq!(said, "The work on the goal goes on, for 8h and $2.00 at most");
        hear(&mut goals, HOUR, json!({"type": "turn_started", "turn": 3}));
        assert!(goals.is_round());
        assert_eq!(row(&goals, HOUR + 5_000, 100), "Goal all tests pass round 3 5s of 8h $0.50 of $2.00");

        let proved = goals.hear(&event(9, ends("reached", "`make test` passed", true))).unwrap();
        assert_eq!((proved.text.as_str(), proved.style), ("The goal is reached: `make test` passed", GOOD));
        assert!(goals.row(0, 100).is_none() && !goals.is_round());
        let only_said = goals.hear(&event(9, ends("reached", "the agent says so", false))).unwrap();
        assert_eq!(only_said.style, WARN, "no command showed it");
        assert_eq!(goals.in_words(9), NO_GOAL);
        assert!(hear(&mut goals, 9, ends("impossible", "", false)).ends_with("nobody can reach it"));
    }

    fn schedule(id: &str, rounds: u32, when: Value) -> Value {
        json!({"type": "scheduled", "schedule": {"id": id, "prompt": "check the build", "when": when, "next": 60_000,
            "rounds": rounds, "spent_usd": 0.1, "budget_usd": 5.0, "until": 24 * HOUR}})
    }

    /// F-0270, F-0271: a line when one is planned, when it comes, and when it is gone.
    #[test]
    fn prompts_that_come_by_themselves() {
        let mut goals = Goals::default();
        let every = json!({"kind": "every", "seconds": 90});
        let said = hear(&mut goals, 0, schedule("s1", 0, every.clone()));
        assert_eq!(
            said,
            "“check the build” comes every 1m 30s, for 24h at most, or until you leave. /loop stop ends it"
        );
        assert!(goals.has_loop());
        assert_eq!(hear(&mut goals, 0, schedule("s1", 1, every.clone())), "", "it follows at once");
        assert_eq!(
            hear(&mut goals, 0, schedule("s1", 2, every.clone())),
            "“check the build” comes now, round 2"
        );
        assert_eq!(hear(&mut goals, 0, schedule("s1", 2, every)), "", "only its time has changed");
        let gone = |reason: &str| json!({"type": "unscheduled", "id": "s1", "reason": reason});
        assert_eq!(
            hear(&mut goals, 0, gone("you ended it")),
            "“check the build” comes no more: you ended it"
        );
        assert!(!goals.has_loop());
        assert_eq!(hear(&mut goals, 0, gone(ON_TIME)), "A planned prompt comes now");
    }

    /// Whoever comes back to the screen sees that something goes on, and how it ends. A goal comes first.
    #[test]
    fn a_loop_has_a_row_while_it_runs() {
        let mut goals = Goals::default();
        let row = |goals: &Goals, now, width| goals.row(now, width).map(|row| row.text.trim_end().to_owned());
        let every = json!({"kind": "every", "seconds": 90});
        hear(&mut goals, 0, schedule("s1", 1, every.clone()));
        let next = clock(60_000, 0);
        let whole = format!("check the build   next at {next}   /loop stop");
        assert!(row(&goals, 0, 100).unwrap().ends_with(&whole), "{:?}", row(&goals, 0, 100));
        assert!(row(&goals, 0, 50).unwrap().ends_with(&next), "{:?}", row(&goals, 0, 50));
        assert!(row(&goals, 90_000, 100).unwrap().contains("   round 1   "), "it is at work");
        hear(&mut goals, 0, schedule("s2", 0, every.clone()));
        assert!(row(&goals, 0, 100).unwrap().ends_with("   1 more   /loop stop"));
        hear(
            &mut goals,
            0,
            json!({"type": "goal", "goal": {"text": "all pass", "rounds": 0, "spent_usd": 0.0,
            "budget_usd": 2.0, "until": HOUR}, "begins": true}),
        );
        assert!(row(&goals, 0, 100).unwrap().contains("all pass"));
        let mut goals = Goals::default();
        hear(
            &mut goals,
            0,
            schedule("s1", 0, json!({"kind": "daily", "hour": 9, "minute": 5, "zone": "UTC"})),
        );
        assert!(row(&goals, 0, 100).is_none(), "nothing goes on until tomorrow");
    }

    /// One row for its prompt, and all of it when it is open.
    #[test]
    fn a_plan_in_rows() {
        let daily = json!({"kind": "daily", "hour": 9, "minute": 5, "zone": "Moon/Base"});
        let mut plan: Schedule =
            serde_json::from_value(schedule("s1", 0, daily)["schedule"].clone()).unwrap();
        plan.prompt = "check the build\nand tell me why it is red".to_owned();
        for (width, is_open, is_cut, wanted) in [
            (100, false, false, "checkthebuildandtellmewhyitisredeverydayat9:05(Moon/Base)"),
            (20, false, true, "checkthebuildand…everydayat9:05(Moon/Base)"),
            (20, true, true, "checkthebuildandtellmewhyitisredeverydayat9:05(Moon/Base)"),
        ] {
            let mut rows = Vec::new();
            assert_eq!(plan_rows(&plan, 0, width, is_open, &mut rows), is_cut, "{width}");
            assert!(rows.iter().all(|row| row.width() <= width), "{width}");
            let all: String = rows.iter().flat_map(|row| row.text.split_whitespace()).collect();
            assert_eq!(all, wanted, "{width}");
        }
        plan.own_budget = true;
        let words = plan_in_words(&plan, 0);
        assert_eq!(
            words,
            "1: check the build and tell me why it is red, every day at 9:05 (Moon/Base), $0.10 of $5.00"
        );
    }

    #[test]
    fn times_as_a_person_writes_them() {
        let spans =
            [(0, "0s"), (45, "45s"), (300, "5m"), (5_400, "1h 30m"), (86_400, "24h"), (2_592_000, "30d")];
        for (seconds, words) in spans {
            assert_eq!(span(seconds), words);
        }
        assert_eq!(lasts(2 * HOUR - 3, 0), "2h", "a few milliseconds are nobody's limit");
    }
}
