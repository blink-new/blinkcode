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

use crate::{
    checks::{Found, Kind, checks_in, claims, is_missing, is_script, runs_again, summary},
    lock,
    meter::Reading,
};

/// More of them than this is no summary.
const MOST_CHECKS: usize = 8;
/// What a judge reads of the output of a check, in bytes. The result stands at its end.
const END_OF_OUTPUT: usize = 2_000;

/// The commands and changes of a session, whichever agent made them.
#[derive(Default)]
pub(crate) struct Evidence(Mutex<State>);

#[derive(Default)]
struct State {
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

struct Checked {
    command: String,
    exit_code: i32,
    found: Vec<Found>,
    /// `Some(None)` when it ran no test at all.
    summary: Option<Option<String>>,
    /// The end of what it printed.
    said: String,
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
#[derive(Debug, Clone, Copy)]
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

    /// A command that began at `began` came to its end.
    pub fn ran(
        &self,
        command: &str,
        exit_code: i32,
        output: &str,
        began: u64,
        changed_files: bool,
        took: Duration,
    ) {
        let mut found = checks_in(command);
        if found.is_empty() {
            if changed_files {
                self.changed();
            }
            return;
        }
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
        let check =
            Checked { command: command.into(), exit_code, found, summary, said: end_of(output), began, took };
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

    /// What ran after the last change and what it said, for somebody who judges the work.
    pub fn in_words(&self) -> String {
        let state = lock(&self.0);
        let checks = state.checks.iter().filter(|check| check.is_proof());
        let words =
            checks.map(|check| format!("$ {}\n{}\nexit code {}", check.command, check.said, check.exit_code));
        words.collect::<Vec<_>>().join("\n\n")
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
    pub fn doubt(&self, answer: &str, can_run: bool) -> Option<String> {
        let (claim, why) = self.unproved(answer).into_iter().next()?;
        let next = if can_run {
            "Run the check now, so that its exit code shows the result, or say plainly that it was not checked."
        } else {
            "Say plainly that it was not checked."
        };
        Some(format!("You wrote \"{claim}\", but {why} {next} Then give your whole final answer again."))
    }

    /// Claims nothing proves, each with the reason.
    fn unproved(&self, answer: &str) -> Vec<(String, String)> {
        let state = lock(&self.0);
        claims(answer)
            .into_iter()
            .filter_map(|(kind, claim)| state.against(kind).map(|why| (claim, why)))
            .collect()
    }

    /// The receipt for what happened since `from`.
    pub fn receipt(
        &self,
        from: Mark,
        answer: &str,
        files: FileCount,
        review: Option<Review>,
        reading: Reading,
    ) -> Receipt {
        let claims = self.unproved(answer).into_iter();
        let unproved = claims.map(|(claim, _)| claim.trim_end_matches(['.', '!', '。']).to_owned()).collect();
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
        Receipt { checks, unproved, review, not_reviewed: None, files, usage, cost }
    }
}

impl State {
    /// Why nothing shows that checks of this kind pass. `None` when something does.
    fn against(&self, kind: Kind) -> Option<String> {
        // Tests that ran were compiled first.
        let speaks = |found: &Found| found.kind == kind || (kind == Kind::Build && found.kind == Kind::Tests);
        let of_kind = || self.checks.iter().rev().filter(|check| check.found.iter().any(speaks));
        let shows = |check: &&Checked| check.found.iter().any(|found| speaks(found) && found.shown);
        if let Some(last) = of_kind().find(shows) {
            let command = short(&last.command);
            return match (last.exit_code, &last.summary) {
                (0, Some(None)) if kind == Kind::Tests => Some(format!("`{command}` ran no test at all.")),
                (0, _) => None,
                (code, _) => Some(format!("`{command}` ended with exit code {code}.")),
            };
        }
        if let Some(hidden) = of_kind().next() {
            let command = short(&hidden.command);
            return Some(format!(
                "the exit code of `{command}` is that of another part of the line, such as `tail` or `echo`."
            ));
        }
        Some(if self.last_change > 0 {
            "no command showed that after the last change to a file.".into()
        } else {
            "no command in this session showed that.".into()
        })
    }
}

fn end_of(output: &str) -> String {
    let output = output.trim();
    let from = output.len().saturating_sub(END_OF_OUTPUT);
    let from = (from..=output.len()).find(|at| output.is_char_boundary(*at)).unwrap_or(0);
    output[from..].to_owned()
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
        evidence.unproved(answer).into_iter().map(|(_, why)| why).collect()
    }

    #[test]
    fn only_a_check_after_the_last_change_proves_something() {
        let evidence = Evidence::default();
        let says = "All tests pass.";
        assert_eq!(proof(&evidence, says), ["no command in this session showed that."]);
        let run = |command: &str, code, output: &str| {
            evidence.ran(command, code, output, evidence.now(), false, TOOK)
        };
        run("cargo test", 0, "test result: ok. 3 passed; 0 failed");
        assert!(proof(&evidence, says).is_empty());
        assert!(proof(&evidence, "It compiles cleanly.").is_empty(), "tests had to be compiled");
        assert_eq!(proof(&evidence, "Clippy is clean.").len(), 1);
        evidence.changed();
        assert_eq!(proof(&evidence, says), ["no command showed that after the last change to a file."]);
        run("cargo test | tail -3", 0, "3 passed");
        assert!(proof(&evidence, says)[0].contains("`tail`"));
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
        evidence.ran("cargo test", 0, "", began, false, TOOK);
        assert_eq!(proof(&evidence, "Tests pass.").len(), 1);
        evidence.ran("cargo test", 0, "", evidence.now(), true, TOOK);
        assert!(proof(&evidence, "Tests pass.").is_empty(), "its own files don't count");
        evidence.ran("sed -i s/a/b/ x", 0, "", evidence.now(), true, TOOK);
        assert_eq!(proof(&evidence, "Tests pass.").len(), 1);
    }

    /// What failed only because of how it was started says nothing once the same tests passed.
    #[test]
    fn a_failure_goes_when_the_same_tests_pass_in_another_way() {
        let evidence = Evidence::default();
        let start = evidence.mark(0, Reading::default());
        let run = |command: &str, code, output: &str| {
            evidence.ran(command, code, output, evidence.now(), false, TOOK)
        };
        let shown = || {
            let receipt = evidence.receipt(start, "", FileCount::default(), None, Reading::default());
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
        run("python3 -m pytest", 1, "/usr/bin/python3: No module named pytest");
        assert_eq!(shown().len(), 3, "what isn't there checks nothing");
    }

    #[test]
    fn the_receipt_says_what_was_not_checked() {
        let evidence = Evidence::default();
        let start = evidence.mark(0, Reading::default());
        let receipt =
            |answer| evidence.receipt(start, answer, FileCount::default(), None, Reading::default());
        assert_eq!(receipt("Hello."), Receipt { cost: Some(Cost::reported(0.0)), ..Receipt::default() });
        evidence.changed();
        assert_eq!(receipt("Done."), receipt("Hello."), "nobody claimed anything");
        assert_eq!(receipt("Done. All tests pass.").unproved, ["All tests pass"]);
        evidence.ran("pytest -k nothing", 0, "no tests ran in 0.01s", evidence.now(), false, TOOK);
        assert!(receipt("Done.").checks.is_empty());
        evidence.ran("npm test", 1, "Tests: 1 failed, 4 passed, 5 total", evidence.now(), false, TOOK);
        let made = receipt("One test still fails.");
        assert_eq!((made.checks.len(), made.unproved.len()), (1, 0));
        assert_eq!(made.checks[0].summary.as_deref(), Some("4 passed, 1 failed"));
        let next = evidence.mark(9, Reading::default());
        let later = evidence.receipt(next, "As I said.", FileCount::default(), None, Reading::default());
        assert!(later.checks.is_empty(), "a check belongs to the turn it ran in");
    }
}
