//! One look at a change by an agent that hasn't seen the work. Whoever wrote the code reads
//! what they meant; somebody else reads what is there.

use std::sync::Arc;

use blinkcode_protocol::{PermissionMode, TurnOutcome, report::Review};

use crate::{
    crew::{AgentDefinition, Order, defang},
    host::AgentHost,
    lock,
};

const PROMPT: &str = include_str!("review.md");
/// The name of the kind of agent that reviews.
pub(crate) const REVIEW: &str = "review";
/// The words the last line of a review ends with.
const GOOD: &str = "VERDICT: ok";
const BAD: &str = "VERDICT: problems";
/// After a turn. A review that finds something finds it by then; those that go on longer looked at
/// right work.
const STEPS: u32 = 10;
/// For somebody who asked for a review, which can be of a whole branch.
pub(crate) const STEPS_ON_REQUEST: u32 = 25;
/// What a receipt has room for.
const LONGEST_SUMMARY: usize = 300;

/// Which changes are reviewed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ReviewWhen {
    /// Small ones too: a mistake in three lines passes the tests as well as one in three hundred.
    #[default]
    Always,
    /// Not a small one whose tests or build passed after the last edit.
    Large,
}

/// Whether and how changes are reviewed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReviewOptions {
    pub when: ReviewWhen,
    /// The model that reviews. Absent, it is the one that did the work.
    pub model: Option<String>,
    /// No fresh agent: the one that did the work looks at it once more. For measuring.
    pub by_itself: bool,
}

/// What came of a review.
pub(crate) struct Reviewed {
    pub review: Review,
    /// For the one who did the work, when there is something to look at.
    pub note: Option<String>,
}

/// Why there is no review.
pub(crate) enum NoReview {
    /// It took all its steps and said nothing.
    OutOfSteps,
    Failed(String),
}

impl AgentHost {
    /// Lets a fresh agent compare a change with the task.
    pub async fn review(
        self: &Arc<Self>,
        task: &str,
        change: &str,
        options: &ReviewOptions,
    ) -> Result<Reviewed, NoReview> {
        let kind = kind(options.model.clone(), STEPS);
        let prompt = format!(
            "<task>\n{}\n</task>\n\n<change>\n{}\n</change>\n\nCheck the change against the task.",
            defang(task),
            defang(change)
        );
        let started = self.start_order(Order {
            kind,
            prompt,
            title: REVIEW.into(),
            model: None,
            place: None,
            opening: None,
            tools: Vec::new(),
            heard: None,
            shows: Vec::new(),
            last_word: None,
            counted: true,
            stop: lock(&self.turn).clone(),
        });
        let (_, work) = started.map_err(NoReview::Failed)?;
        let done = work.await;
        match done.outcome {
            TurnOutcome::Done => {}
            TurnOutcome::TurnLimit => return Err(NoReview::OutOfSteps),
            _ => {
                let why = done.error.unwrap_or_else(|| "it was stopped before it was done".into());
                return Err(NoReview::Failed(why));
            }
        }
        let (review, is_good) = read(&done.words);
        let note = (!is_good).then(|| {
            format!(
                "A reviewer who has not seen how you worked compared the change with the task and says:\n\
                 <agent-report>\n{}\n</agent-report>\nCheck each point yourself. Repair what is right, and check \
                 again that it works. For what is wrong, say why in one sentence. Then give your whole final \
                 answer again.",
                defang(done.words.trim())
            )
        });
        Ok(Reviewed { review, note })
    }
}

/// What a receipt says when a reviewer came to no end.
pub(crate) fn nothing_found() -> String {
    format!("Nothing found in {STEPS} steps")
}

/// For the one who did the work, in place of a reviewer: all of the change at once, and what the
/// checks said.
pub(crate) fn look_again(change: &str, checks: &str) -> String {
    let checks = if checks.is_empty() { "Nothing was run after the last change." } else { checks };
    format!(
        "Before your work counts, look at it once more, like somebody who hasn't seen how you worked. This is all \
         that you changed, and what the checks said after it:\n<change>\n{}\n</change>\n<checks>\n{}\n</checks>\n\
         Compare it with the task. Find what is really wrong: a part of the task that isn't done, an input or a state \
         with which it fails, something that worked before and doesn't now. The checks passed without such a case, so \
         they don't show it. Look at the code around it and try the cases you doubt. Repair what is wrong and check \
         again. Then give your whole final answer again; when nothing was wrong, the same as before.",
        defang(change),
        defang(checks)
    )
}

/// The agent that reviews: it reads and checks, and changes nothing.
pub(crate) fn kind(model: Option<String>, steps: u32) -> AgentDefinition {
    AgentDefinition {
        name: REVIEW.into(),
        prompt: PROMPT.into(),
        tools: Some(["Read", "Glob", "Grep", "Bash"].map(str::to_owned).to_vec()),
        model,
        permission_mode: Some(PermissionMode::Plan),
        max_turns: Some(steps),
        ..AgentDefinition::default()
    }
}

/// The report as a person reads it. The verdict is for us.
pub(crate) fn without_verdict(words: &str) -> String {
    let kept: Vec<&str> = words.lines().filter(|line| !is_verdict(line)).collect();
    kept.join("\n").trim().to_owned()
}

fn is_verdict(line: &str) -> bool {
    let line = line.trim().trim_matches(['*', '`', '.']);
    line.eq_ignore_ascii_case(GOOD) || line.eq_ignore_ascii_case(BAD)
}

/// The first sentence is the summary, and the last line the verdict. Without one there is
/// something to look at, because nobody said that it is good.
pub(crate) fn read(words: &str) -> (Review, bool) {
    let last = words.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or_default();
    let last = last.trim().trim_matches(['*', '`', '.']);
    let is_good = last.eq_ignore_ascii_case(GOOD);
    let first = words.lines().find(|line| !line.trim().is_empty() && !is_verdict(line)).unwrap_or_default();
    let first = first.trim().trim_start_matches(['#', '-', '*', ' ']);
    let summary: String = first.chars().take(LONGEST_SUMMARY).collect();
    let summary = if summary.is_empty() { "Nothing was found.".into() } else { summary };
    (Review { passed: is_good, summary }, is_good)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_review_is_good_only_when_it_says_so() {
        let ok = "The change does what was asked.\n\nVERDICT: ok\n";
        assert_eq!(
            read(ok),
            (Review { passed: true, summary: "The change does what was asked.".into() }, true)
        );
        let bad =
            "## One case is missing.\n\n1. `a.rs:7`: a date in the past panics.\n\n**VERDICT: problems**";
        assert_eq!(read(bad), (Review { passed: false, summary: "One case is missing.".into() }, false));
        assert!(!read("I looked at it.").1, "no verdict is no yes");
        assert_eq!(read("VERDICT: ok").0.summary, "Nothing was found.");
    }
}
