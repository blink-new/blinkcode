//! A goal: work that goes on round after round until it is reached.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Goal {
    /// In the person's words.
    pub text: String,
    pub rounds: u32,
    pub spent_usd: f64,
    /// All rounds together cost no more than this.
    pub budget_usd: f64,
    /// The person wrote it. Else it is ours, and named only when it is reached.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own_budget: bool,
    /// It pauses then in any case, in milliseconds since 1970.
    pub until: u64,
}

impl Goal {
    /// As somebody types it, with the limit in money when they had set one.
    pub fn as_command(&self) -> String {
        let limit = if self.own_budget { format!("max ${} ", self.budget_usd) } else { String::new() };
        format!("/goal {limit}{}", self.text)
    }
}

/// Why the work on a goal doesn't go on by itself. All but the first two can go on when the
/// person says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoalEnd {
    Reached,
    Impossible,
    /// The person stopped it, or closed the program.
    Stopped,
    /// Its budget or its time is used up.
    Limit,
    /// Rounds went by and nothing came of them.
    Stuck,
    /// A round failed, such as when the provider was down.
    Failed,
}

/// What an agent says about its goal, in a last line such as `GOAL: reached`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoalMark {
    Open,
    Reached,
    Impossible,
}

impl GoalMark {
    const ALL: [(&'static str, Self); 3] =
        [("open", Self::Open), ("reached", Self::Reached), ("impossible", Self::Impossible)];

    /// The mark, and the words above it. Without one the words are the whole answer.
    pub fn split(answer: &str) -> (Option<Self>, &str) {
        let answer = answer.trim_end();
        let (above, last) = answer.rsplit_once('\n').unwrap_or(("", answer));
        let word = last.trim().trim_matches(['*', '`', '.']).to_lowercase();
        let said = word.strip_prefix("goal:").map(str::trim);
        let mark = Self::ALL.into_iter().find(|(word, _)| said == Some(word));
        mark.map_or((None, answer), |(_, mark)| (Some(mark), above.trim()))
    }

    /// The last line of an answer that still comes can turn out to be one.
    pub fn may_become(line: &str) -> bool {
        let line = line.trim().trim_matches(['*', '`', '.']).to_lowercase();
        Self::ALL.iter().any(|(word, _)| format!("goal: {word}").starts_with(&line))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_line_is_taken_apart_from_the_words_above_it() {
        for (answer, mark, words) in [
            ("All pass.\n\n**GOAL: reached**\n", Some(GoalMark::Reached), "All pass."),
            ("Goal: open.", Some(GoalMark::Open), ""),
            ("`GOAL: impossible`", Some(GoalMark::Impossible), ""),
            ("GOAL: reached\nAll pass.\n", None, "GOAL: reached\nAll pass."),
            ("GOAL: nearly", None, "GOAL: nearly"),
        ] {
            assert_eq!(GoalMark::split(answer), (mark, words), "{answer}");
        }
        assert!(
            ["", "**", "**GO", "GOAL:", "GOAL: imp", "GOAL: reached**"].into_iter().all(GoalMark::may_become)
        );
        assert!(["Go on", "GOAL: x", "All pass."].into_iter().all(|line| !GoalMark::may_become(line)));
    }
}
