//! One look at a change by an agent that hasn't seen the work. Whoever wrote the code reads
//! what they meant; somebody else reads what is there.

use std::sync::Arc;

use blinkcode_api::AgentRequest;
use blinkcode_protocol::{PermissionMode, report::Review};

use crate::{
    crew::{AgentDefinition, defang},
    host::AgentHost,
};

const PROMPT: &str = include_str!("review.md");
/// The words the last line of a review ends with.
const GOOD: &str = "VERDICT: ok";
const BAD: &str = "VERDICT: problems";
/// More steps than this is work of its own.
const STEPS: u32 = 25;
/// What a receipt has room for.
const LONGEST_SUMMARY: usize = 300;

/// Whether and how changes are reviewed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReviewOptions {
    /// The model that reviews. Absent, it is the one that did the work.
    pub model: Option<String>,
}

/// What came of a review.
pub(crate) struct Reviewed {
    pub review: Review,
    /// For the one who did the work, when there is something to look at.
    pub note: Option<String>,
}

impl AgentHost {
    /// Lets a fresh agent compare a change with the task. `Err` says why there is no review.
    pub async fn review(
        self: &Arc<Self>,
        task: &str,
        change: &str,
        options: &ReviewOptions,
    ) -> Result<Reviewed, String> {
        let kind = AgentDefinition {
            name: "review".into(),
            prompt: PROMPT.into(),
            tools: Some(["Read", "Glob", "Grep", "Bash"].map(str::to_owned).to_vec()),
            model: options.model.clone(),
            permission_mode: Some(PermissionMode::Plan),
            max_turns: Some(STEPS),
            ..AgentDefinition::default()
        };
        let prompt = format!(
            "<task>\n{}\n</task>\n\n<change>\n{}\n</change>\n\nCheck the change against the task.",
            defang(task),
            defang(change)
        );
        let request = AgentRequest { description: "review".into(), prompt, ..AgentRequest::default() };
        let words = self.run_kind(kind, request).await?;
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
}

/// The first sentence is the summary, and the last line the verdict. Without one there is
/// something to look at, because nobody said that it is good.
fn read(words: &str) -> (Review, bool) {
    let last = words.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or_default();
    let last = last.trim().trim_matches(['*', '`', '.']);
    let is_good = last.eq_ignore_ascii_case(GOOD);
    let is_verdict = |line: &&str| {
        let line = line.trim().trim_matches(['*', '`', '.']);
        line.eq_ignore_ascii_case(GOOD) || line.eq_ignore_ascii_case(BAD)
    };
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
