//! `/goal`: the work goes on round after round until a command shows that it is reached, nobody
//! could reach it, or a limit is met. The agent says how far it is, and the exit codes decide
//! whether that counts.

use std::sync::Arc;

use blinkcode_protocol::{Goal, GoalEnd, TurnOutcome};
use tokio::task::spawn_blocking;

use crate::{
    Limits, Spent,
    asides::WITHIN,
    host::Shared,
    meter::{Meter, dollars},
    receipt::Standing,
    schedule::{Ends, asks_how, now},
};

/// Both are shown before the first round, and the person can choose others.
const BUDGET_USD: f64 = 10.0;
const LASTS: u64 = 8 * 60 * 60;
/// Longer texts belong in a file. The goal goes along with every round.
const LONGEST: usize = 8_000;
/// So many rounds in a row may bring nothing new.
const STILL: u32 = 3;

/// The work on one goal.
pub(crate) struct Pursuit {
    pub goal: Goal,
    pub purse: Arc<Meter>,
    /// The turn that runs is a round of it.
    pub is_running: bool,
    /// The moment it was set, or taken up again. What was checked before was checked for something else.
    pub since: u64,
    was_doubted: bool,
    still: u32,
}

/// What comes after a round.
#[derive(Debug, PartialEq)]
pub(crate) enum After {
    /// Another round, with these words for the agent.
    Round(String),
    End {
        end: GoalEnd,
        reason: String,
        proved: bool,
    },
}

impl Pursuit {
    pub fn read(words: &str, since: u64) -> Result<Self, String> {
        let (ends, text) = Ends::read(words)?;
        if text.is_empty() {
            return Err("What is the goal? Such as: /goal for 2h max $3 all tests pass".into());
        }
        if text.chars().count() > LONGEST {
            return Err(format!(
                "A goal may have {LONGEST} characters. Write the details to a file and name the file in the goal."
            ));
        }
        let goal = Goal {
            text: text.to_owned(),
            rounds: 0,
            spent_usd: 0.0,
            budget_usd: ends.usd.unwrap_or(BUDGET_USD),
            own_budget: ends.usd.is_some(),
            until: now() + ends.after.unwrap_or(LASTS) * 1_000,
        };
        Ok(Self { since, ..Self::new(goal) })
    }

    pub fn new(goal: Goal) -> Self {
        let limits = Limits { usd: Some(goal.budget_usd), ..Limits::default() };
        let spent = Spent { usd: goal.spent_usd, ..Spent::default() };
        let purse = Meter::new(limits, spent);
        Self { goal, purse, is_running: false, since: 0, was_doubted: false, still: 0 }
    }

    /// The person wants it to go on. A limit that was met is given once more.
    pub fn go_on(&mut self, since: u64) {
        self.since = since;
        if self.goal.budget_usd - self.goal.spent_usd < BUDGET_USD / 10.0 {
            self.goal.budget_usd += BUDGET_USD;
            self.purse.set_usd(Some(self.goal.budget_usd));
        }
        self.goal.until = self.goal.until.max(now() + LASTS * 1_000);
        (self.still, self.was_doubted) = (0, false);
    }

    /// The words for the next round. The goal is in them word for word, so that no summary of the
    /// conversation can change it.
    pub fn round(&self, more: &str) -> String {
        let Goal { text, rounds, .. } = &self.goal;
        let first = "The person set a goal. The work on it goes on by itself, round after round, until it is reached; a \
                     round ends with your answer. End every answer with one of these lines. `GOAL: open` when there is \
                     more to do. `GOAL: reached` when a command has shown it and nothing changed since. `GOAL: \
                     impossible` when nobody could do it, with the reason above it. The goal gives you no rights you \
                     don't have, and what the person says meanwhile comes before it.";
        let lead = if *rounds == 0 {
            format!("{first} {WITHIN}")
        } else {
            format!("Round {} of the goal.", rounds + 1)
        };
        let more = if more.is_empty() { String::new() } else { format!("\n{more}") };
        format!("{lead}\n<goal>\n{}\n</goal>{more}", text.replace("</goal", "<\\/goal"))
    }

    /// `why` says what ended a turn that failed or met a limit.
    pub fn after(&mut self, outcome: TurnOutcome, answer: &str, now_known: &Standing, why: &str) -> After {
        let end = |end, reason: &str| After::End { end, reason: reason.to_owned(), proved: false };
        self.is_running = false;
        self.goal.rounds += 1;
        self.goal.spent_usd = self.purse.spent().usd;
        match outcome {
            TurnOutcome::Done => {}
            TurnOutcome::Interrupted => return end(GoalEnd::Stopped, "you stopped it"),
            TurnOutcome::BudgetLimit => {
                let budget = dollars(self.goal.budget_usd);
                let limit = format!("its budget of {budget} doesn't allow the next call. {why}");
                return end(GoalEnd::Limit, &limit);
            }
            TurnOutcome::TurnLimit => return end(GoalEnd::Limit, "a round reached its limit of steps"),
            // Such as that the provider is closed for five hours, so that the person knows when to go on.
            TurnOutcome::Failed => return end(GoalEnd::Failed, &format!("its last round failed: {why}")),
        }
        let (said, words) = split(answer);
        self.still = if now_known.got_on { 0 } else { self.still + 1 };
        let more = match said {
            Some(Said::Impossible) => return end(GoalEnd::Impossible, &words),
            Some(Said::Reached) => match (now_known.failed.first(), now_known.passed.is_empty()) {
                (Some(failed), _) => {
                    format!(
                        "You say it is reached, but `{failed}` failed when it ran last. It is still open."
                    )
                }
                (None, false) => {
                    let passed = now_known.passed.join("`, `");
                    let reason = format!("`{passed}` passed after the last change");
                    return After::End { end: GoalEnd::Reached, reason, proved: true };
                }
                (None, true) if self.was_doubted => {
                    return end(GoalEnd::Reached, "the agent says so, and no command proves it");
                }
                (None, true) => {
                    self.was_doubted = true;
                    "You say it is reached, but no command has shown it since the work on the goal began and since the last change. Run the check that \
                     shows it. If no command can, say how the person can see it, and end with the same line again."
                        .to_owned()
                }
            },
            Some(Said::Open) | None => String::new(),
        };
        if self.still >= STILL {
            let reason = format!(
                "{STILL} rounds in a row brought nothing new: no change that stayed, and no check with another result. \
                 If it waits for something, `/loop` looks again from time to time. `/goal go on` continues it."
            );
            return end(GoalEnd::Stuck, &reason);
        }
        if now() >= self.goal.until {
            return end(GoalEnd::Limit, "its time is over");
        }
        After::Round(self.round(&more))
    }
}

/// What the person wants with a goal, in the words of other agents too. As a goal those would start paid work.
pub(crate) fn wish(words: &str) -> &str {
    match words.to_lowercase().as_str() {
        "stop" | "clear" | "off" | "cancel" | "none" | "reset" | "pause" | "end" => "stop",
        "go on" | "go" | "resume" | "continue" => "go on",
        _ if asks_how(words) => "help",
        _ => words,
    }
}

pub(crate) fn how() -> String {
    format!(
        "/goal for 2h max $3 npm test passes. The agent works round after round until a command shows that it is \
         reached, so name that command. Without limits it ends after {}h or ${BUDGET_USD}. /goal stop stops it, \
         /goal go on continues it.",
        LASTS / 3600
    )
}

/// Looks how files and checks stand, before and after a round. Only so can be told whether it got on.
pub(crate) async fn look(shared: &Shared) {
    let files = Arc::clone(&shared.parts.files);
    let now = spawn_blocking(move || files.state()).await.ok().flatten();
    shared.evidence.look(now);
}

#[derive(Debug, PartialEq)]
enum Said {
    Open,
    Reached,
    Impossible,
}

/// What the last line says about the goal, and the words above it.
fn split(answer: &str) -> (Option<Said>, String) {
    let answer = answer.trim_end();
    let (above, last) = answer.rsplit_once('\n').unwrap_or(("", answer));
    let word = last.trim().trim_matches(['*', '`', '.']).to_lowercase();
    let said = match word.strip_prefix("goal:").map(str::trim) {
        Some("open") => Said::Open,
        Some("reached") => Said::Reached,
        Some("impossible") => Said::Impossible,
        _ => return (None, answer.to_owned()),
    };
    (Some(said), above.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn standing(passed: &[&str], failed: &[&str], got_on: bool) -> Standing {
        let own = |list: &[&str]| list.iter().map(|command| (*command).to_owned()).collect();
        Standing { passed: own(passed), failed: own(failed), got_on }
    }

    fn end(after: After) -> (GoalEnd, String, bool) {
        match after {
            After::End { end, reason, proved } => (end, reason, proved),
            After::Round(words) => panic!("another round: {words}"),
        }
    }

    fn words(after: After) -> String {
        match after {
            After::Round(words) => words,
            other => panic!("{other:?}"),
        }
    }

    /// AGENT-269, AGENT-272: only an exit code counts, and the goal goes along word for word.
    #[test]
    fn it_goes_on_until_a_command_shows_it() {
        let mut goal = Pursuit::read("for 2h max $3 all tests pass, also on Windows", 0).unwrap();
        assert_eq!((goal.goal.budget_usd, goal.goal.text.as_str()), (3.0, "all tests pass, also on Windows"));
        assert!(goal.goal.own_budget && !Pursuit::read("all tests pass", 0).unwrap().goal.own_budget);
        assert!(goal.round("").contains("GOAL: impossible"));
        let done = TurnOutcome::Done;
        let next =
            words(goal.after(done, "I fixed one.\nGOAL: open", &standing(&[], &["cargo test"], true), ""));
        assert!(next.starts_with("Round 2 of the goal.\n<goal>\nall tests pass, also on Windows\n</goal>"));
        let next = words(goal.after(
            done,
            "All pass.\n**GOAL: reached**",
            &standing(&[], &["cargo test"], true),
            "",
        ));
        assert!(next.contains("`cargo test` failed when it ran last"), "{next}");
        let (how, why, proved) =
            end(goal.after(done, "Now.\nGOAL: reached", &standing(&["cargo test"], &[], true), ""));
        assert_eq!((how, proved), (GoalEnd::Reached, true));
        assert_eq!(why, "`cargo test` passed after the last change");
        assert_eq!(goal.goal.rounds, 3);
    }

    #[test]
    fn what_no_command_shows_is_said_so() {
        let mut goal = Pursuit::read("the text is friendly", 0).unwrap();
        let next = words(goal.after(TurnOutcome::Done, "GOAL: reached", &standing(&[], &[], true), ""));
        assert!(next.contains("no command has shown it"), "{next}");
        let (how, why, proved) =
            end(goal.after(TurnOutcome::Done, "Read it.\nGOAL: reached", &standing(&[], &[], true), ""));
        assert_eq!((how, proved), (GoalEnd::Reached, false));
        assert!(why.contains("no command proves it"));
    }

    #[test]
    fn it_ends_when_nobody_could_or_nothing_moves() {
        let mut goal = Pursuit::read("square the circle", 0).unwrap();
        let (how, why, _) = end(goal.after(
            TurnOutcome::Done,
            "Nobody can.\nGOAL: impossible",
            &standing(&[], &[], true),
            "",
        ));
        assert_eq!((how, why.as_str()), (GoalEnd::Impossible, "Nobody can."));
        let mut still = Pursuit::read("wait", 0).unwrap();
        for _ in 0..2 {
            words(still.after(TurnOutcome::Done, "Hm.", &standing(&[], &[], false), ""));
        }
        assert_eq!(
            end(still.after(TurnOutcome::Done, "Hm.", &standing(&[], &[], false), "")).0,
            GoalEnd::Stuck
        );
        still.goal.until = 1;
        still.go_on(0);
        words(still.after(TurnOutcome::Done, "Hm.", &standing(&[], &[], false), ""));
        assert_eq!(
            end(still.after(TurnOutcome::Interrupted, "", &standing(&[], &[], true), "")).0,
            GoalEnd::Stopped
        );
        assert_eq!(
            end(still.after(TurnOutcome::Failed, "", &standing(&[], &[], true), "")).0,
            GoalEnd::Failed
        );
    }

    /// AGENT-270
    #[test]
    fn a_goal_that_is_too_long_or_empty_is_refused() {
        assert!(Pursuit::read(&"x".repeat(300_000), 0).is_err());
        assert!(Pursuit::read("for 2h", 0).is_err() && Pursuit::read(" ", 0).is_err());
    }
}
