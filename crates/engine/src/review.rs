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
const LOOK: &str = "VERDICT: look";
/// More steps than this is work of its own.
const STEPS: u32 = 25;
/// What a receipt has room for.
const LONGEST_SUMMARY: usize = 300;

/// Which changes are reviewed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ReviewWhen {
    Always,
    /// Not a small one whose tests or build passed after the last edit.
    #[default]
    Large,
}

/// Whether and how changes are reviewed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReviewOptions {
    pub when: ReviewWhen,
    /// The model that reviews. Absent, it is the one that did the work.
    pub model: Option<String>,
}

/// What came of a review.
pub(crate) struct Reviewed {
    pub review: Review,
    /// For the one who did the work, when there is something to look at.
    pub note: Option<String>,
}

/// What a reviewer gets to read.
pub(crate) struct Material<'a> {
    pub task: &'a str,
    pub change: &'a str,
    /// What ran after the last change, and what it said.
    pub checks: &'a str,
}

const AT_ONCE: &str = "You see the whole change with the lines around it, and what the checks said. Answer now, in \
                       one message. Only when you can't judge it without more of the code, name the files you \
                       need and end with `VERDICT: look` in place of the other two.";

impl AgentHost {
    /// Lets a fresh agent compare a change with the task: in one answer, and with tools only when
    /// it says that it has to look further. `Err` says why there is no review.
    pub async fn review(
        self: &Arc<Self>,
        material: Material<'_>,
        options: &ReviewOptions,
    ) -> Result<Reviewed, String> {
        let Material { task, change, checks } = material;
        let checks = if checks.is_empty() { "Nothing was run after the last change." } else { checks };
        let about = format!(
            "<task>\n{}\n</task>\n\n<change>\n{}\n</change>\n\n<checks>\n{}\n</checks>",
            defang(task),
            defang(change),
            defang(checks)
        );
        let at_once =
            AgentDefinition { tools: Some(Vec::new()), max_turns: Some(1), ..kind(options.model.clone()) };
        let first = self.ask_reviewer(at_once, format!("{about}\n\n{AT_ONCE}")).await?;
        // One that calls a tool it doesn't have wants to look further too.
        let wants_more = match &first {
            Ok(words) if verdict(words) == Some(Verdict::Look) => Some(defang(words.trim())),
            Ok(_) => None,
            Err(TurnOutcome::TurnLimit) => Some(String::new()),
            Err(_) => return Err("it was stopped before it was done".into()),
        };
        let words = match wants_more {
            None => first.unwrap_or_default(),
            Some(wish) => {
                let prompt = format!(
                    "{about}\n\nYou had this change before you already and wanted to look further:\n{wish}\n\n\
                     Now you have tools. Look at what you need, and give your answer."
                );
                let done = self.ask_reviewer(kind(options.model.clone()), prompt).await?;
                done.map_err(|_| "it was stopped before it was done".to_owned())?
            }
        };
        let (review, is_good) = read(&words);
        let note = (!is_good).then(|| {
            format!(
                "A reviewer who has not seen how you worked compared the change with the task and says:\n\
                 <agent-report>\n{}\n</agent-report>\nCheck each point yourself. Repair what is right, and check \
                 again that it works. For what is wrong, say why in one sentence. Then give your whole final \
                 answer again.",
                defang(words.trim())
            )
        });
        Ok(Reviewed { review, note })
    }

    /// The words of a reviewer, or how it ended without any.
    async fn ask_reviewer(
        self: &Arc<Self>,
        kind: AgentDefinition,
        prompt: String,
    ) -> Result<Result<String, TurnOutcome>, String> {
        let (_, work) = self.start_order(Order {
            kind,
            prompt,
            title: REVIEW.into(),
            model: None,
            place: None,
            opening: None,
            tools: Vec::new(),
            heard: None,
            counted: true,
            stop: lock(&self.turn).clone(),
        })?;
        let done = work.await;
        match (done.outcome, done.error) {
            (TurnOutcome::Done, _) => Ok(Ok(done.words)),
            (TurnOutcome::TurnLimit, _) | (_, None) => Ok(Err(done.outcome)),
            (_, Some(error)) => Err(error),
        }
    }
}

/// The agent that reviews: it reads and checks, and changes nothing.
pub(crate) fn kind(model: Option<String>) -> AgentDefinition {
    AgentDefinition {
        name: REVIEW.into(),
        prompt: PROMPT.into(),
        tools: Some(["Read", "Glob", "Grep", "Bash"].map(str::to_owned).to_vec()),
        model,
        permission_mode: Some(PermissionMode::Plan),
        max_turns: Some(STEPS),
        ..AgentDefinition::default()
    }
}

/// The report as a person reads it. The verdict is for us.
pub(crate) fn without_verdict(words: &str) -> String {
    let kept: Vec<&str> = words.lines().filter(|line| !is_verdict(line)).collect();
    kept.join("\n").trim().to_owned()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Good,
    Bad,
    /// It has to see more before it can judge.
    Look,
}

fn verdict_in(line: &str) -> Option<Verdict> {
    let line = line.trim().trim_matches(['*', '`', '.']);
    let all = [(GOOD, Verdict::Good), (BAD, Verdict::Bad), (LOOK, Verdict::Look)];
    all.into_iter().find(|(words, _)| line.eq_ignore_ascii_case(words)).map(|(_, verdict)| verdict)
}

fn is_verdict(line: &str) -> bool {
    verdict_in(line).is_some()
}

/// It stands in the last line.
fn verdict(words: &str) -> Option<Verdict> {
    words.lines().rev().find(|line| !line.trim().is_empty()).and_then(verdict_in)
}

/// The first sentence is the summary, and the last line the verdict. Without one there is
/// something to look at, because nobody said that it is good.
pub(crate) fn read(words: &str) -> (Review, bool) {
    let is_good = verdict(words) == Some(Verdict::Good);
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
