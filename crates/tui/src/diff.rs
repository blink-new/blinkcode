//! A change to a file: read from a unified diff, drawn with the words that changed.

use crate::{
    code::{self, Language, Open},
    look::rows::{DIFF_PREVIEW, more_lines, more_of_a_change},
    style::{BAD, GOOD, Paper, SOFT, TEXT},
    text::{self, Line, wrap},
};

/// Longer lines are compared by their common start and end only.
const MAX_WORDS: usize = 160;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Diff {
    pub path: String,
    pub added: usize,
    pub removed: usize,
    pub hunks: Vec<Hunk>,
    /// What is said about the ends of its lines, where they are part of the change.
    pub ends: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Hunk {
    /// 0 when it isn't known where in the file this is. Then no line numbers are shown.
    pub old_start: usize,
    pub new_start: usize,
    pub lines: Vec<(Change, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Same,
    Added,
    Removed,
}

/// How the lines of one side end.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Ends {
    lf: bool,
    crlf: bool,
}

impl Ends {
    fn see(&mut self, line: &str) {
        let is_crlf = line.ends_with("\r\n");
        self.crlf |= is_crlf;
        // The last line of a file can have no end.
        self.lf |= !is_crlf && line.ends_with('\n');
    }

    fn are_mixed(self) -> bool {
        self.lf && self.crlf
    }

    fn name(self) -> &'static str {
        match (self.lf, self.crlf) {
            (true, true) => "CRLF and LF",
            (_, true) => "CRLF",
            _ => "LF",
        }
    }
}

impl Diff {
    /// Read one file's unified diff. Header lines are optional.
    pub fn parse(path: &str, unified: &str) -> Self {
        let mut diff = Self { path: path.to_owned(), ..Self::default() };
        for line in unified.split_inclusive('\n') {
            if let Some((old_start, new_start)) = hunk_header(line) {
                diff.hunks.push(Hunk { old_start, new_start, lines: Vec::new() });
                continue;
            }
            let Some(hunk) = diff.hunks.last_mut() else { continue };
            let (change, text) = match line.as_bytes().first() {
                Some(b'+') => (Change::Added, &line[1..]),
                Some(b'-') => (Change::Removed, &line[1..]),
                Some(b' ') => (Change::Same, &line[1..]),
                _ if matches!(line, "\n" | "\r\n") => (Change::Same, line),
                // `\ No newline at end of file` is about the line before it.
                Some(b'\\') => {
                    if let Some((_, last)) = hunk.lines.last_mut()
                        && last.ends_with('\n')
                    {
                        last.pop();
                    }
                    continue;
                }
                _ => continue,
            };
            diff.added += usize::from(change == Change::Added);
            diff.removed += usize::from(change == Change::Removed);
            hunk.lines.push((change, text.to_owned()));
        }
        diff.with_ends_settled()
    }

    /// The lines still have their ends. A file of Windows has a carriage return in each of them, and nobody wants to see
    /// those. Where a side has both kinds they stay and are shown, and where the two sides differ that is said: else the
    /// same words stand there twice, for no reason that anybody can see.
    pub fn with_ends_settled(mut self) -> Self {
        let lines = || self.hunks.iter().flat_map(|hunk| &hunk.lines);
        let ends = |wanted: Change| {
            let mut ends = Ends::default();
            lines().filter(|(change, _)| *change == wanted).for_each(|(_, line)| ends.see(line));
            ends
        };
        let (old, new) = (ends(Change::Removed), ends(Change::Added));
        // Where nothing was taken away, the lines around say how the file has it.
        let old = if old == Ends::default() { ends(Change::Same) } else { old };
        let are_odd = old.are_mixed() || new.are_mixed();
        if old != new && old != Ends::default() && new != Ends::default() {
            let words = |wanted: Change| {
                let lines = lines().filter(move |(change, _)| *change == wanted);
                lines.map(|(_, line)| line.trim_end_matches(['\r', '\n']))
            };
            let only = if words(Change::Removed).eq(words(Change::Added)) { "Only the" } else { "The" };
            self.ends = Some(format!("{only} line ends change: {} to {}", old.name(), new.name()));
        }
        for (_, line) in self.hunks.iter_mut().flat_map(|hunk| &mut hunk.lines) {
            let has_end = line.ends_with('\n');
            line.truncate(line.len() - usize::from(has_end));
            if has_end && !are_odd && line.ends_with('\r') {
                line.pop();
            }
        }
        self
    }

    /// What was changed in the same file after this, below it.
    pub fn follow(&mut self, later: &Self) {
        self.added += later.added;
        self.removed += later.removed;
        self.hunks.extend(later.hunks.iter().cloned());
        self.ends = self.ends.take().or_else(|| later.ends.clone());
    }

    /// Lines in all parts.
    pub fn len(&self) -> usize {
        self.hunks.iter().map(|hunk| hunk.lines.len()).sum()
    }

    /// How often this stands in its lines.
    pub fn places(&self, wanted: &str) -> usize {
        let lines = self.hunks.iter().flat_map(|hunk| &hunk.lines);
        lines.map(|(_, line)| crate::search::count(line, wanted)).sum()
    }

    /// As a unified diff again.
    pub fn to_text(&self) -> String {
        let mut out = format!("--- {0}\n+++ {0}\n", self.path);
        for hunk in &self.hunks {
            let count = |not: Change| hunk.lines.iter().filter(|(change, _)| *change != not).count();
            let (old, new) = (count(Change::Added), count(Change::Removed));
            out.push_str(&format!("@@ -{},{old} +{},{new} @@\n", hunk.old_start, hunk.new_start));
            for (change, line) in &hunk.lines {
                out.push(match change {
                    Change::Same => ' ',
                    Change::Added => '+',
                    Change::Removed => '-',
                });
                out.push_str(line);
                out.push('\n');
            }
        }
        out
    }

    /// `+18 −4`, with the sign that says nothing left out.
    pub fn summary(&self) -> Line {
        let mut line = Line::default();
        if self.added > 0 || self.removed == 0 {
            line.push(&format!("+{}", self.added), GOOD);
        }
        if self.removed > 0 {
            line.push(if line.is_empty() { "" } else { " " }, TEXT);
            line.push(&format!("−{}", self.removed), BAD);
        }
        line
    }

    /// The first `most` changed lines without those around them, and how many more there are.
    pub fn beginning(&self, most: usize, width: usize, out: &mut Vec<Line>) {
        let mut left = most;
        let mut begun = Self { path: self.path.clone(), ends: self.ends.clone(), ..Self::default() };
        for hunk in &self.hunks {
            let mut lines = Vec::new();
            for line in &hunk.lines {
                if line.0 != Change::Same {
                    if left == 0 {
                        break;
                    }
                    left -= 1;
                }
                lines.push(line.clone());
            }
            if lines.iter().any(|(change, _)| *change != Change::Same) {
                begun.hunks.push(Hunk { lines, ..*hunk });
            }
            if left == 0 {
                break;
            }
        }
        begun.draw(width, (usize::MAX, 0), out);
        let more = (self.added + self.removed).saturating_sub(most - left);
        if more > 0 {
            out.push(more_of_a_change(more));
        }
    }

    /// At most `limit` rows, then a line that says how many are left. A short look at it has one line around
    /// each change.
    pub fn rows(&self, width: usize, limit: usize, out: &mut Vec<Line>) {
        let around = if limit > DIFF_PREVIEW { usize::MAX } else { 1 };
        self.draw(width, (limit, around), out);
    }

    fn draw(&self, width: usize, (limit, around): (usize, usize), out: &mut Vec<Line>) {
        // Instead of saying that one or two are hidden, they can stand there.
        let limit = if self.len() <= limit.saturating_add(2) { usize::MAX } else { limit };
        let last = self.hunks.iter().map(|hunk| hunk.old_start.max(hunk.new_start) + hunk.lines.len()).max();
        let digits = last.unwrap_or(0).to_string().len().max(2);
        let language = Language::of_file(&self.path);
        if let Some(ends) = &self.ends {
            out.push(Line::new(&text::shorten(ends, width), SOFT));
        }
        let begin = out.len();
        let mut hidden = 0;
        for (index, hunk) in self.hunks.iter().enumerate() {
            if out.len() - begin >= limit {
                hidden += hunk.lines.len();
                continue;
            }
            if index > 0 {
                out.push(Line::new(&format!("{:>digits$}", "⋯"), SOFT));
            }
            hidden += hunk.rows(width, (digits, around), language, begin.saturating_add(limit), out);
        }
        if hidden > 0 {
            out.push(more_lines(hidden, width));
        }
    }
}

fn hunk_header(line: &str) -> Option<(usize, usize)> {
    let mut parts = line.trim_end().strip_prefix("@@ -")?.split(' ');
    let number = |part: &str| part.split(',').next()?.parse().ok();
    let old = number(parts.next()?)?;
    let new = number(parts.next()?.strip_prefix('+')?)?;
    Some((old, new))
}

impl Hunk {
    /// Draws rows until `end` is reached. Returns how many lines were left out.
    fn rows(
        &self,
        width: usize,
        (digits, around): (usize, usize),
        language: Option<&'static Language>,
        end: usize,
        out: &mut Vec<Line>,
    ) -> usize {
        let changed = self.changed_words(end - out.len());
        let is_shown = |index: usize| {
            let near = index.saturating_sub(around)
                ..index.saturating_add(around).saturating_add(1).min(self.lines.len());
            around == usize::MAX || self.lines[near].iter().any(|(change, _)| *change != Change::Same)
        };
        let (mut old, mut new) = (self.old_start, self.new_start);
        // The two versions are colored apart: a comment opened in one isn't open in the other.
        let (mut old_open, mut new_open) = (Open::default(), Open::default());
        for (index, (change, source)) in self.lines.iter().enumerate() {
            if out.len() >= end {
                return self.lines.len() - index;
            }
            let (number, sign, sign_style, paper) = match change {
                Change::Same => (new, " ", SOFT, Paper::None),
                Change::Added => (new, "+", GOOD.bold(), Paper::Added),
                Change::Removed => (old, "−", BAD.bold(), Paper::Removed),
            };
            let source = text::exact(source);
            let mut line = Line::default().with_fill(TEXT.on(paper));
            let open = if *change == Change::Removed { &mut old_open } else { &mut new_open };
            code::color(language, open, &source, paper, &mut line);
            if *change == Change::Same {
                old_open = new_open;
            }
            for &(from, to) in changed.get(index).into_iter().flatten() {
                let word = if *change == Change::Added { Paper::AddedWord } else { Paper::RemovedWord };
                line.restyle(from, to, |style| style.on(word));
            }
            let number = if self.old_start == 0 { String::new() } else { number.to_string() };
            old += usize::from(*change != Change::Added);
            new += usize::from(*change != Change::Removed);
            if !is_shown(index) {
                // What is left out in the middle leaves a mark, and what is left out at an end doesn't.
                if index > 0 && is_shown(index - 1) && (index..self.lines.len()).any(is_shown) {
                    out.push(Line::new(&format!("{:>digits$}", "⋯"), SOFT));
                }
                continue;
            }

            let number_style = SOFT.on(paper);
            let mut first = Line::new(&format!("{number:>digits$}  "), number_style);
            first.push(sign, sign_style.on(paper));
            first.push("  ", number_style);
            let rest = Line::new(&" ".repeat(digits + 5), number_style);
            wrap(&line, width, &first, &rest, out);
        }
        0
    }

    /// For each line, the byte ranges that differ from the line it replaces. Only the first
    /// `shown` lines are looked at.
    fn changed_words(&self, shown: usize) -> Vec<Vec<(usize, usize)>> {
        let mut out = vec![Vec::new(); self.lines.len()];
        let mut at = 0;
        while at < self.lines.len().min(shown) {
            let run = |from: usize, wanted: Change| {
                self.lines[from..].iter().take_while(|(change, _)| *change == wanted).count()
            };
            let removed = run(at, Change::Removed);
            let added = run(at + removed, Change::Added);
            if removed == 0 {
                at += added.max(1);
                continue;
            }
            for pair in 0..removed.min(added).min(shown) {
                let (old, new) = (at + pair, at + removed + pair);
                if let Some((before, after)) = compare(&self.lines[old].1, &self.lines[new].1) {
                    (out[old], out[new]) = (before, after);
                }
            }
            at += removed + added;
        }
        out
    }
}

type Ranges = Vec<(usize, usize)>;

/// The words that differ, or `None` when the lines have too little in common for that to help.
fn compare(old: &str, new: &str) -> Option<(Ranges, Ranges)> {
    // What is drawn is the cleaned text, whose bytes may be others.
    if text::exact(old) != old || text::exact(new) != new {
        return None;
    }
    let (a, b) = (words(old), words(new));
    let start = a.iter().zip(&b).take_while(|(a, b)| a.1 == b.1).count();
    let end = a[start..].iter().rev().zip(b[start..].iter().rev()).take_while(|(a, b)| a.1 == b.1).count();
    let (middle_a, middle_b) = (&a[start..a.len() - end], &b[start..b.len() - end]);
    let mut same_a = vec![false; middle_a.len()];
    let mut same_b = vec![false; middle_b.len()];
    if middle_a.len() <= MAX_WORDS && middle_b.len() <= MAX_WORDS {
        mark_common(middle_a, middle_b, &mut same_a, &mut same_b);
    }
    let letters = |words: &[(usize, &str)]| words.iter().map(|(_, word)| word.trim().len()).sum::<usize>();
    let total = letters(&a) + letters(&b);
    let ranges = |words: &[(usize, &str)], same: &[bool]| {
        let mut out: Ranges = Vec::new();
        for ((at, word), _) in words.iter().zip(same).filter(|(_, same)| !**same) {
            match out.last_mut() {
                Some(last) if last.1 == *at => last.1 += word.len(),
                _ => out.push((*at, at + word.len())),
            }
        }
        out
    };
    let (old_ranges, new_ranges) = (ranges(middle_a, &same_a), ranges(middle_b, &same_b));
    let changed: usize = old_ranges.iter().chain(&new_ranges).map(|(from, to)| to - from).sum();
    (changed * 10 <= total * 6).then_some((old_ranges, new_ranges))
}

/// Longest common subsequence, by the book. Both sides are short.
fn mark_common(a: &[(usize, &str)], b: &[(usize, &str)], same_a: &mut [bool], same_b: &mut [bool]) {
    let cols = b.len() + 1;
    let mut best = vec![0u16; (a.len() + 1) * cols];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            best[i * cols + j] = if a[i].1 == b[j].1 {
                best[(i + 1) * cols + j + 1] + 1
            } else {
                best[(i + 1) * cols + j].max(best[i * cols + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].1 == b[j].1 {
            (same_a[i], same_b[j]) = (true, true);
            (i, j) = (i + 1, j + 1);
        } else if best[(i + 1) * cols + j] >= best[i * cols + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
}

/// Words, runs of spaces and single signs, with where they start.
fn words(line: &str) -> Vec<(usize, &str)> {
    let class = |c: char| {
        if c.is_alphanumeric() || c == '_' {
            0
        } else if c.is_whitespace() {
            1
        } else {
            2
        }
    };
    let mut out: Vec<(usize, &str)> = Vec::new();
    let mut previous = 3;
    for (at, letter) in line.char_indices() {
        let class = class(letter);
        match out.last_mut() {
            Some(last) if class == previous && class != 2 => last.1 = &line[last.0..at + letter.len_utf8()],
            _ => out.push((at, &line[at..at + letter.len_utf8()])),
        }
        previous = class;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const EDIT: &str = "--- a/src/a.rs\n+++ b/src/a.rs\n@@ -9,4 +9,5 @@ fn f() {\n     let a = 1;\n-    let wait = header.parse();\n+    let wait = parse_wait(header);\n+    log(wait);\n     a\n }\n";

    fn seen(diff: &Diff) -> String {
        let mut rows = Vec::new();
        diff.rows(80, usize::MAX, &mut rows);
        rows.iter().map(|row| format!("{}\n", row.text.trim_end())).collect()
    }

    /// What another language takes for the end of a line stands in the row, so nothing behind it looks like a part of what
    /// is before.
    #[test]
    fn what_ends_a_line_elsewhere_is_seen() {
        for (end, shown) in
            [("\u{2028}", "<U+2028>"), ("\u{2029}", "<U+2029>"), ("\u{85}", "<U+0085>"), ("\r", "␍")]
        {
            let text =
                seen(&Diff::parse("a.js", &format!("@@ -1,1 +1,1 @@\n-old();\n+// harmless{end}evil();\n")));
            assert!(text.contains(&format!("+  // harmless{shown}evil();")), "{text}");
        }
    }

    /// A file of Windows looks like any other. Only where the two sides differ, or one has both kinds, is there
    /// something to say.
    #[test]
    fn the_ends_of_lines_are_named_when_they_change() {
        let unix = "@@ -1,3 +1,3 @@\n one\n-two\n+too\n three\n";
        let windows = unix.replace('\n', "\r\n").replace("@@\r\n", "@@\n");
        assert_eq!(seen(&Diff::parse("a", &windows)), seen(&Diff::parse("a", unix)));
        assert!(!seen(&Diff::parse("a", unix)).contains("line ends"));

        let only = |from: &str, to: &str| format!("@@ -1,2 +1,2 @@\n-one{from}-two{from}+one{to}+two{to}");
        for (from, to, words) in [("\r\n", "\n", "CRLF to LF"), ("\n", "\r\n", "LF to CRLF")] {
            let text = seen(&Diff::parse("a", &only(from, to)));
            assert!(text.starts_with(&format!("Only the line ends change: {words}\n")), "{text}");
            assert!(!text.contains('␍') && text.contains("−  two") && text.contains("+  two"), "{text}");
        }
        // With other words in it, and where nothing was taken away.
        let text = seen(&Diff::parse("a", "@@ -1,1 +1,1 @@\n-one\r\n+two\n"));
        assert!(text.starts_with("The line ends change: CRLF to LF\n"), "{text}");
        let text = seen(&Diff::parse("a", "@@ -1,1 +1,2 @@\n one\r\n+two\n"));
        assert!(text.starts_with("The line ends change: CRLF to LF\n"), "{text}");
        // A last line without an end says nothing about the others.
        let last = "@@ -1,2 +1,2 @@\n one\r\n-two\n\\ No newline at end of file\n+too\n\\ No newline at end of file\n";
        let text = seen(&Diff::parse("a", last));
        assert!(!text.contains("line ends") && !text.contains('␍'), "{text}");
        // Both kinds on one side: here it is odd, and each one is shown.
        let text = seen(&Diff::parse("a", "@@ -1,1 +1,2 @@\n-one\n+one\r\n+two\n"));
        assert!(
            text.contains("one␍\n") && text.contains("two\n") && text.contains("LF to CRLF and LF"),
            "{text}"
        );
    }

    #[test]
    fn a_diff_has_numbers_signs_and_counts() {
        let diff = Diff::parse("src/a.rs", EDIT);
        assert_eq!((diff.added, diff.removed), (2, 1));
        assert_eq!(Diff::parse("src/a.rs", &diff.to_text()), diff);
        let mut rows = Vec::new();
        diff.rows(60, 100, &mut rows);
        let text: Vec<_> = rows.iter().map(|row| row.text.as_str()).collect();
        assert_eq!(
            text,
            [
                " 9         let a = 1;",
                "10  −      let wait = header.parse();",
                "10  +      let wait = parse_wait(header);",
                "11  +      log(wait);",
                "12         a",
                "13     }",
            ]
        );
        assert_eq!(&rows[1].text[rows[1].skip..], "    let wait = header.parse();");
    }

    #[test]
    fn only_the_words_that_changed_are_marked() {
        let (old, new) = ("    let wait = secs(3);", "    let wait = millis(3);");
        let (before, after) = compare(old, new).unwrap();
        assert_eq!(before.iter().map(|r| &old[r.0..r.1]).collect::<Vec<_>>(), ["secs"]);
        assert_eq!(after.iter().map(|r| &new[r.0..r.1]).collect::<Vec<_>>(), ["millis"]);
        assert_eq!(compare("completely different", "nothing shared here at all"), None);
    }

    /// TUI-074
    #[test]
    fn a_huge_diff_costs_what_is_shown() {
        let body: String = (0..50_000).map(|n| format!("-old {n}\n+new {n}\n")).collect();
        let diff = Diff::parse("a.txt", &format!("@@ -1,50000 +1,50000 @@\n{body}"));
        assert_eq!((diff.added, diff.removed), (50_000, 50_000));
        let mut rows = Vec::new();
        diff.rows(80, 20, &mut rows);
        assert_eq!(rows.len(), 21);
        assert!(rows[20].text.contains("99980 more lines"));
    }
}
