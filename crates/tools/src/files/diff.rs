//! What a change did: short for the model, whole for the screen.

use serde_json::{Value, json};
use similar::{DiffOp, group_diff_ops};

use crate::compare;

const CONTEXT: usize = 3;
/// The screen gets no more than this, and the session file holds no more.
const LARGEST: usize = 400_000;
const LINE: usize = 1_000;

pub struct Diff {
    path: String,
    text: String,
    lines: usize,
    pub added: usize,
    pub removed: usize,
}

impl Diff {
    pub fn of(path: &str, old: &str, new: &str) -> Self {
        let (before, after): (Vec<&str>, Vec<&str>) =
            (old.split_inclusive('\n').collect(), new.split_inclusive('\n').collect());
        // Only the part that differs is compared, so a small edit in a large file is quick.
        let same = before.iter().zip(&after).take_while(|(a, b)| a == b).count();
        let rest = before.len().min(after.len()) - same;
        let same_end =
            before.iter().rev().zip(after.iter().rev()).take(rest).take_while(|(a, b)| a == b).count();
        let from = same.saturating_sub(CONTEXT);
        let until = |lines: &[&str]| (lines.len() - same_end + CONTEXT).min(lines.len());
        let (old_part, new_part) = (&before[from..until(&before)], &after[from..until(&after)]);

        let mut diff = Self { path: path.to_owned(), text: String::new(), lines: 0, added: 0, removed: 0 };
        for group in group_diff_ops(compare::lines(old_part, new_part), CONTEXT) {
            let (Some(first), Some(last)) = (group.first(), group.last()) else { continue };
            let (old_at, new_at) = (first.old_range().start, first.new_range().start);
            let (old_count, new_count) = (last.old_range().end - old_at, last.new_range().end - new_at);
            let place = |at: usize, count: usize| format!("{},{count}", from + at + usize::from(count > 0));
            diff.push(&format!("@@ -{} +{} @@", place(old_at, old_count), place(new_at, new_count)));
            for op in &group {
                if let DiffOp::Equal { .. } = op {
                    diff.push_all(' ', &old_part[op.old_range()]);
                } else {
                    diff.removed += op.old_range().len();
                    diff.added += op.new_range().len();
                    diff.push_all('-', &old_part[op.old_range()]);
                    diff.push_all('+', &new_part[op.new_range()]);
                }
            }
        }
        diff
    }

    fn push_all(&mut self, sign: char, lines: &[&str]) {
        for whole in lines {
            let line = whole.trim_end_matches(['\n', '\r']);
            let cut = crate::tool::floor(line, LINE);
            self.push(&format!("{sign}{}{}", &line[..cut], if cut < line.len() { "…" } else { "" }));
            if !whole.ends_with('\n') {
                self.push("\\ No newline at end of file");
            }
        }
    }

    fn push(&mut self, line: &str) {
        self.lines += 1;
        if self.text.len() < LARGEST {
            self.text.push_str(line);
            self.text.push('\n');
        }
    }

    pub fn counts(&self) -> String {
        format!("+{} -{}", self.added, self.removed)
    }

    /// Enough to see that the right thing changed, without reading the file again.
    pub fn short(&self, limit: usize) -> String {
        if self.text.len() <= limit && self.text.len() < LARGEST {
            return self.text.clone();
        }
        let cut = crate::tool::floor(&self.text, limit);
        let cut = self.text[..cut].rfind('\n').map_or(cut, |at| at + 1);
        let shown = self.text[..cut].lines().count();
        format!("{}[… {} more lines of this diff]\n", &self.text[..cut], self.lines - shown)
    }

    pub fn display(&self) -> Value {
        json!({
            "kind": "diff",
            "path": self.path,
            "added": self.added,
            "removed": self.removed,
            "diff": self.short(LARGEST),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_far_down_has_the_right_line_numbers() {
        let old: String = (1..=5000).map(|n| format!("line {n}\n")).collect();
        let new = old.replace("line 4000\n", "changed\nand more\n");
        let diff = Diff::of("a", &old, &new);
        assert_eq!(diff.counts(), "+2 -1");
        let expected = "@@ -3997,7 +3997,8 @@\n line 3997\n line 3998\n line 3999\n-line 4000\n+changed\n+and more\n line 4001\n line 4002\n line 4003\n";
        assert_eq!(diff.short(4_000), expected);
        assert!(diff.short(60).ends_with("more lines of this diff]\n"));
    }

    #[test]
    fn ends_and_empty_files_are_right() {
        assert_eq!(Diff::of("a", "", "x\n").short(999), "@@ -0,0 +1,1 @@\n+x\n");
        assert_eq!(Diff::of("a", "x\n", "").short(999), "@@ -1,1 +0,0 @@\n-x\n");
        assert_eq!(Diff::of("a", "a\na\n", "a\na\na\n").counts(), "+1 -0");
        assert!(Diff::of("a", "x", "y").short(999).contains("No newline"));
    }

    /// STATE-107
    #[test]
    fn a_huge_change_stays_small() {
        let diff = Diff::of("a", &"a".repeat(10_000_000), &"b".repeat(10_000_000));
        assert!(diff.display().to_string().len() < 5_000);
        let many: String = (0..300_000).map(|n| format!("{n}\n")).collect();
        assert!(Diff::of("a", "", &many).display().to_string().len() < 2 * LARGEST);
    }
}
