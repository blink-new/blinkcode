//! What a finished turn can prove. It is made from what really ran, never from the model's
//! words, and one claim without proof is asked about once.

use std::{
    collections::HashSet,
    hash::{DefaultHasher, Hash, Hasher},
    sync::Mutex,
    time::Duration,
};

use blinkcode_protocol::{
    Cost, PaidInCredits, Receipt, Usage,
    report::{Check, FileCount, Review},
};
use serde::{Deserialize, Serialize};

use crate::{
    checks::{
        Found, Kind, checks_in, claims, claims_after, ended_in, goes_on_after_checks, is_missing, is_script,
        runs_again, summary,
    },
    lock,
    meter::Reading,
};

/// More of them than this is no summary.
const MOST_CHECKS: usize = 8;

/// The commands and changes of a session, whichever agent made them.
#[derive(Default)]
pub(crate) struct Evidence(Mutex<State>);

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct State {
    /// Counts up with everything that is noted, so that "before" and "after" are clear also
    /// for calls that run side by side.
    now: u64,
    last_change: u64,
    checks: Vec<Checked>,
    /// How many ran in the whole session, whatever became of them.
    checks_so_far: u64,
    /// How files and checks stood whenever somebody looked, each as one number.
    stood: HashSet<u64>,
    /// At the last look they stood as never before.
    got_on: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Checked {
    command: String,
    exit_code: i32,
    found: Vec<Found>,
    /// `Some(None)` when it ran no test at all.
    summary: Option<Option<String>>,
    began: u64,
    took: Duration,
}

impl Checked {
    /// Whether its exit code says something, good or bad. A run without any test doesn't.
    fn is_proof(&self) -> bool {
        self.found.iter().any(|found| found.shown) && self.summary != Some(None)
    }
}

/// Commands that checked the work after its last change, by how they ended.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Standing {
    pub passed: Vec<String>,
    pub failed: Vec<String>,
    /// Files and checks stand as they never did before in this session.
    pub got_on: bool,
}

impl Standing {
    pub fn is_empty(&self) -> bool {
        self.passed.is_empty() && self.failed.is_empty()
    }
}

/// Where a turn began.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(crate) struct Mark {
    pub now: u64,
    pub event: u64,
    reading: Reading,
}

impl Mark {
    pub fn calls(&self) -> u64 {
        self.reading.spent.calls
    }
}

impl Evidence {
    /// As it was in the process that had the session before.
    pub fn from_state(state: State) -> Self {
        Self(Mutex::new(state))
    }

    pub fn state(&self) -> State {
        lock(&self.0).clone()
    }

    /// The moment something begins.
    pub fn now(&self) -> u64 {
        let mut state = lock(&self.0);
        state.now += 1;
        state.now
    }

    /// Whether files are other than they were at this moment.
    pub fn changed_after(&self, now: u64) -> bool {
        lock(&self.0).last_change > now
    }

    pub fn mark(&self, event: u64, reading: Reading) -> Mark {
        Mark { now: self.now(), event, reading }
    }

    /// Files are other than they were. What was checked before proves nothing any more.
    pub fn changed(&self) {
        let mut state = lock(&self.0);
        state.now += 1;
        state.last_change = state.now;
        let last = state.last_change;
        state.checks.retain(|check| check.began > last);
    }

    /// A command that began at `began` came to its end. With its exit code comes what the shell noted before each of
    /// its steps: a check in the middle of a line counts with an exit code of its own.
    pub fn ran(
        &self,
        command: &str,
        (exit_code, steps): (i32, &[Vec<i32>]),
        output: &str,
        began: u64,
        changed_files: bool,
        took: Duration,
    ) {
        let (found, alone) = (checks_in(command), ended_in(command, steps));
        if changed_files && (found.is_empty() && alone.is_empty() || goes_on_after_checks(command)) {
            return self.changed();
        }
        if alone.is_empty() && !found.is_empty() {
            return self.checked((command, found), exit_code, output, began, took);
        }
        // Of two runs in a line nobody knows which one printed the counts.
        let are_tests = |found: &[Found]| found.iter().any(|found| found.kind == Kind::Tests);
        let is_one = alone.iter().filter(|check| are_tests(&check.found)).count() == 1;
        for check in alone {
            let output = if is_one { output } else { "" };
            self.checked((&check.command, check.found), check.exit_code, output, began, took);
        }
    }

    fn checked(
        &self,
        (command, mut found): (&str, Vec<Found>),
        exit_code: i32,
        output: &str,
        began: u64,
        took: Duration,
    ) {
        // A check may leave files behind, such as reports. It still saw the work as it is.
        let mut state = lock(&self.0);
        state.checks_so_far += 1;
        if began <= state.last_change {
            return;
        }
        let summary = found.iter().any(|found| found.kind == Kind::Tests).then(|| summary(output)).flatten();
        let summary = if exit_code != 0 && is_missing(command, output) { Some(None) } else { summary };
        if is_script(command) {
            let counts = summary.iter().flatten().next();
            let is_told = counts.is_some_and(|counts| exit_code != 0 || !counts.contains("failed"));
            found.iter_mut().for_each(|found| found.shown &= is_told);
        }
        let check = Checked { command: command.into(), exit_code, found, summary, began, took };
        // One that came as far as its tests, however they ended, says more than one that did not.
        let has_passed = exit_code == 0 && check.is_proof();
        let has_run = matches!(check.summary, Some(Some(_))) && check.is_proof();
        state.checks.retain(|old| {
            let has_counts = matches!(old.summary, Some(Some(_)));
            old.command != command
                && !((has_passed || has_run && !has_counts)
                    && old.exit_code != 0
                    && old.began < began
                    && runs_again(command, &old.command, has_counts))
        });
        state.checks.push(check);
    }

    /// Whether a test or a build passed after the last change, and none failed.
    pub fn is_shown_good(&self) -> bool {
        let state = lock(&self.0);
        let shows = |check: &&Checked| {
            check.is_proof() && check.found.iter().any(|found| found.shown && found.kind != Kind::Lint)
        };
        state.checks.iter().any(|check| shows(&check))
            && state.checks.iter().filter(|check| check.is_proof()).all(|check| check.exit_code == 0)
    }

    pub fn checks_so_far(&self) -> u64 {
        lock(&self.0).checks_so_far
    }

    /// What the checks say about the work as it is now.
    pub fn standing(&self) -> Standing {
        self.standing_since(0)
    }

    /// The same, by checks that began after this moment.
    pub fn standing_since(&self, began: u64) -> Standing {
        let state = lock(&self.0);
        let of = |passed: bool| {
            let checks = state.checks.iter().filter(|check| check.began > began);
            let checks = checks.filter(|check| check.is_proof() && (check.exit_code == 0) == passed);
            checks.map(|check| short(&check.command)).collect()
        };
        Standing { passed: of(true), failed: of(false), got_on: state.got_on }
    }

    /// Remembers how the work stands. `files` is a number for what they hold; without it every change counts as a
    /// new one. A check that says the same again, or a change that is taken back, is nothing new.
    pub fn look(&self, files: Option<u64>) {
        let mut state = lock(&self.0);
        let checks = state.checks.iter();
        let mut checks: Vec<_> =
            checks.map(|check| (&check.command, check.exit_code, &check.summary)).collect();
        checks.sort();
        let mut hasher = DefaultHasher::new();
        (files.unwrap_or(state.last_change), checks).hash(&mut hasher);
        state.got_on = state.stood.insert(hasher.finish());
    }

    /// What to tell a model whose last words claim something that nothing showed.
    /// `is_form`: the answer has to stay in one piece.
    pub fn doubt(&self, answer: &str, can_run: bool, is_form: bool) -> Option<String> {
        let against = self.against(claims(answer));
        let (claim, why) = against.into_iter().find_map(|(_, claim, against)| match against {
            Against::Speaks(why) => Some((claim, why)),
            Against::Hidden => None,
        })?;
        let next = if can_run {
            "Run the check now, so that its exit code shows the result, or say plainly that it was not checked."
        } else {
            "Say plainly that it was not checked."
        };
        let then = if is_form {
            "Then give your whole final answer again."
        } else {
            "The person has your answer already, so don't repeat it: add only what the check showed, in a line or two, \
             and correct what was wrong."
        };
        Some(format!("You wrote \"{claim}\", but {why} {next} {then}"))
    }

    /// Claims nothing proves, each with the reason.
    fn against(&self, claims: Vec<(Kind, String)>) -> Vec<(Kind, String, Against)> {
        let state = lock(&self.0);
        let claims = claims.into_iter();
        claims.filter_map(|(kind, claim)| state.against(kind).map(|against| (kind, claim, against))).collect()
    }

    /// The receipt for what happened since `from`. The answer comes with what was added to it when it was asked for
    /// proof.
    pub fn receipt(
        &self,
        from: Mark,
        (answer, added): (&str, Option<&str>),
        files: FileCount,
        review: Option<Review>,
        reading: Reading,
    ) -> Receipt {
        let claims = added.map_or_else(|| claims(answer), |added| claims_after(answer, added));
        let (mut unproved, mut unknown) = (Vec::new(), Vec::new());
        for (kind, claim, against) in self.against(claims) {
            match against {
                Against::Speaks(_) => unproved.push(claim.trim_end_matches(['.', '!', '。']).to_owned()),
                Against::Hidden => {
                    unknown.push(format!("whether {}, because the command hides it", kind.passed()))
                }
            }
        }
        let state = lock(&self.0);
        let ours = state.checks.iter().filter(|check| check.began > from.now && check.is_proof());
        let mut checks: Vec<Check> = ours
            .map(|check| Check {
                command: check.command.clone(),
                exit_code: check.exit_code,
                summary: check.summary.clone().flatten(),
                duration_ms: Some(check.took.as_millis() as u64),
            })
            .collect();
        checks.drain(..checks.len().saturating_sub(MOST_CHECKS));
        let (usage, cost) = reading.since(&from.reading);
        Receipt { checks, unproved, unknown, review, not_reviewed: None, files, usage, cost }
    }
}

/// Why a claim isn't proved.
enum Against {
    /// What speaks against it, or that nothing speaks for it.
    Speaks(String),
    /// It was checked, and nobody can say how that ended. Asking again would only cost the person a second run.
    Hidden,
}

impl State {
    /// Why nothing shows that checks of this kind pass. `None` when something does.
    fn against(&self, kind: Kind) -> Option<Against> {
        let speaks_against = |why: String| Some(Against::Speaks(why));
        // Tests that ran were compiled first.
        let speaks = |found: &Found| found.kind == kind || (kind == Kind::Build && found.kind == Kind::Tests);
        let of_kind = || self.checks.iter().rev().filter(|check| check.found.iter().any(speaks));
        let shows = |check: &&Checked| check.found.iter().any(|found| speaks(found) && found.shown);
        if let Some(last) = of_kind().find(shows) {
            let command = short(&last.command);
            return match (last.exit_code, &last.summary) {
                (0, Some(None)) if kind == Kind::Tests => {
                    speaks_against(format!("`{command}` ran no test at all."))
                }
                (0, _) => None,
                (code, _) => speaks_against(format!("`{command}` ended with exit code {code}.")),
            };
        }
        if let Some(hidden) = of_kind().next() {
            // What the tests print is no proof that they passed, but enough that they didn't.
            let failed = hidden.summary.iter().flatten().find(|counts| counts.contains("failed"));
            let command = short(&hidden.command);
            return Some(failed.map_or(Against::Hidden, |counts| {
                Against::Speaks(format!("`{command}` printed \"{counts}\"."))
            }));
        }
        speaks_against(if self.last_change > 0 {
            "no command showed that after the last change to a file.".into()
        } else {
            "no command in this session showed that.".into()
        })
    }
}

pub(crate) fn short(command: &str) -> String {
    let line = command.trim().replace('\n', "; ");
    if line.chars().count() > 80 { line.chars().take(77).chain("...".chars()).collect() } else { line }
}

/// The bill between two readings of the meter.
impl Reading {
    fn since(&self, before: &Self) -> (Usage, Option<Cost>) {
        let (now, then) = (&self.spent, &before.spent);
        let usage = Usage {
            input: now.usage.input.saturating_sub(then.usage.input),
            cache_read: now.usage.cache_read.saturating_sub(then.usage.cache_read),
            cache_write: now.usage.cache_write.saturating_sub(then.usage.cache_write),
            output: now.usage.output.saturating_sub(then.usage.output),
            reasoning: now.usage.reasoning.saturating_sub(then.usage.reasoning),
        };
        // A sum that leaves calls out would look cheaper than the truth.
        let known = self.unpriced == before.unpriced;
        let cost = known.then(|| Cost {
            usd: (now.usd - then.usd).max(0.0),
            reported: self.estimated == before.estimated,
            paid: Some(now.credits - then.credits)
                .filter(|credits| *credits > 0.0)
                .map(|credits| PaidInCredits { credits, whole: self.in_dollars == before.in_dollars }),
        });
        (usage, cost)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOOK: Duration = Duration::from_millis(300);

    fn proof(evidence: &Evidence, answer: &str) -> Vec<String> {
        let words = |against| match against {
            Against::Speaks(why) => why,
            Against::Hidden => "nobody knows".to_owned(),
        };
        evidence.against(claims(answer)).into_iter().map(|(_, _, against)| words(against)).collect()
    }

    #[test]
    fn only_a_check_after_the_last_change_proves_something() {
        let evidence = Evidence::default();
        let says = "All tests pass.";
        assert_eq!(proof(&evidence, says), ["no command in this session showed that."]);
        let run = |command: &str, code, output: &str| {
            evidence.ran(command, (code, &[]), output, evidence.now(), false, TOOK)
        };
        run("cargo test", 0, "test result: ok. 3 passed; 0 failed");
        assert!(proof(&evidence, says).is_empty());
        assert!(proof(&evidence, "It compiles cleanly.").is_empty(), "tests had to be compiled");
        assert_eq!(proof(&evidence, "Clippy is clean.").len(), 1);
        evidence.changed();
        assert_eq!(proof(&evidence, says), ["no command showed that after the last change to a file."]);
        run("cargo test | tail -3", 0, "3 passed");
        assert_eq!(proof(&evidence, says), ["nobody knows"]);
        assert_eq!(evidence.doubt(says, true, false), None, "nobody pays for a second run");
        let steps = [vec![0], vec![0, 0], vec![0, 101, 0], vec![0, 101, 0]];
        evidence.ran("cargo test 2>&1 | tail -3", (0, &steps), "", evidence.now(), false, TOOK);
        assert_eq!(proof(&evidence, says), ["`cargo test` ended with exit code 101."]);
        run("cargo test", 101, "test result: FAILED. 2 passed; 1 failed");
        assert_eq!(proof(&evidence, says), ["`cargo test` ended with exit code 101."]);
        run("cargo test nothing", 0, "running 0 tests\ntest result: ok. 0 passed; 0 failed");
        assert_eq!(proof(&evidence, says), ["`cargo test nothing` ran no test at all."]);
        run("cargo test", 0, "test result: ok. 3 passed; 0 failed");
        assert!(proof(&evidence, says).is_empty());
    }

    #[test]
    fn a_check_that_ran_while_files_changed_proves_nothing() {
        let evidence = Evidence::default();
        let began = evidence.now();
        evidence.changed();
        evidence.ran("cargo test", (0, &[]), "", began, false, TOOK);
        assert_eq!(proof(&evidence, "Tests pass.").len(), 1);
        evidence.ran("cargo test", (0, &[]), "", evidence.now(), true, TOOK);
        assert!(proof(&evidence, "Tests pass.").is_empty(), "its own files don't count");
        evidence.ran("cargo test && sed -i s/a/b/ x", (0, &[]), "", evidence.now(), true, TOOK);
        assert_eq!(proof(&evidence, "Tests pass.").len(), 1, "the change came after them");
        evidence.ran("cargo test && echo ok", (0, &[]), "", evidence.now(), true, TOOK);
        assert!(proof(&evidence, "Tests pass.").is_empty());
        evidence.ran("sed -i s/a/b/ x", (0, &[]), "", evidence.now(), true, TOOK);
        assert_eq!(proof(&evidence, "Tests pass.").len(), 1);
    }

    /// What failed only because of how it was started says nothing once the same tests passed.
    #[test]
    fn a_failure_goes_when_the_same_tests_pass_in_another_way() {
        let evidence = Evidence::default();
        let start = evidence.mark(0, Reading::default());
        let run = |command: &str, code, output: &str| {
            evidence.ran(command, (code, &[]), output, evidence.now(), false, TOOK)
        };
        let shown = || {
            let receipt = evidence.receipt(start, ("", None), FileCount::default(), None, Reading::default());
            let words = |check: Check| format!("{} {:?}", check.exit_code, check.summary);
            receipt.checks.into_iter().map(words).collect::<Vec<_>>()
        };
        run("python3 -m doctest a/more.py", 1, "ImportError: attempted relative import\n[exit code 1]");
        assert_eq!(shown(), ["1 None"]);
        let script = "python3 -c \"import doctest, a.more as m; print(doctest.testmod(m))\"";
        run(script, 0, "TestResults(failed=1, attempted=585)");
        assert_eq!(shown(), ["1 None"], "its exit code hides what failed");
        run(script, 1, "TestResults(failed=1, attempted=585)");
        assert_eq!(shown(), ["1 Some(\"584 passed, 1 failed\")"], "one red row is enough");
        run(script, 0, "TestResults(failed=0, attempted=585)");
        assert_eq!(shown(), ["0 Some(\"585 passed\")"]);
        run("pytest tests/test_b.py", 1, "==== 1 failed, 2 passed in 0.1s ====");
        run("pytest tests/test_c.py", 0, "==== 2 passed in 0.1s ====");
        assert_eq!(shown().len(), 3, "other tests take nothing back");
        run("PYTHONPATH=. pytest tests/test_b.py", 0, "==== 3 passed in 0.1s ====");
        assert!(shown().iter().all(|check| check.starts_with('0')));
        run("pytest integration/test_x.py", 1, "==== 1 failed in 0.1s ====");
        run("pytest", 0, "==== 40 passed in 0.1s ====");
        assert_eq!(
            shown().iter().filter(|check| check.starts_with('1')).count(),
            1,
            "it may have left that out"
        );
        run("pytest integration", 0, "==== 2 passed in 0.1s ====");
        assert!(shown().iter().all(|check| check.starts_with('0')));
        run("python3 -m pytest", 1, "/usr/bin/python3: No module named pytest");
        assert_eq!(shown().len(), 5, "what isn't there checks nothing");
    }

    #[test]
    fn the_receipt_says_what_was_not_checked() {
        let evidence = Evidence::default();
        let start = evidence.mark(0, Reading::default());
        let receipt =
            |answer| evidence.receipt(start, (answer, None), FileCount::default(), None, Reading::default());
        assert_eq!(receipt("Hello."), Receipt { cost: Some(Cost::reported(0.0)), ..Receipt::default() });
        evidence.changed();
        assert_eq!(receipt("Done."), receipt("Hello."), "nobody claimed anything");
        assert_eq!(receipt("Done. All tests pass.").unproved, ["All tests pass"]);
        evidence.ran("pytest -k nothing", (0, &[]), "no tests ran in 0.01s", evidence.now(), false, TOOK);
        assert!(receipt("Done.").checks.is_empty());
        evidence.ran("npm test", (1, &[]), "Tests: 1 failed, 4 passed, 5 total", evidence.now(), false, TOOK);
        let made = receipt("One test still fails.");
        assert_eq!((made.checks.len(), made.unproved.len()), (1, 0));
        assert_eq!(made.checks[0].summary.as_deref(), Some("4 passed, 1 failed"));
        // Asked for proof, it says something else, or nothing about it.
        let after = |added| {
            let answer = ("Done. All tests pass.", Some(added));
            evidence.receipt(start, answer, FileCount::default(), None, Reading::default()).unproved
        };
        assert_eq!(after("One test fails."), Vec::<String>::new());
        assert_eq!(after("It is done."), ["All tests pass"]);
        let next = evidence.mark(9, Reading::default());
        let later =
            evidence.receipt(next, ("As I said.", None), FileCount::default(), None, Reading::default());
        assert!(later.checks.is_empty(), "a check belongs to the turn it ran in");
    }
}
