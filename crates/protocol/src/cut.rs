//! What a model reads of a text that is too long for it. One rule for commands, files, servers,
//! instructions and messages.
//!
//! The start and the end stay, because what was asked is at the start and what came of it at the
//! end. Between them stands how much is missing and where the whole is. Lines from the middle
//! that report an error stay too. No line is cut that isn't too long by itself, and no letter
//! ever is.

use std::sync::OnceLock;

use aho_corasick::{AhoCorasick, MatchKind};

/// How far a cut moves to end at a line.
const LINE_END: usize = 500;
/// One reported line. A longer one is data.
const LONGEST_ERROR: usize = 300;
/// The share of the room for errors from the middle.
const FOR_ERRORS: usize = 5;
/// The first errors say most. Those behind them often come from them.
const MOST_ERRORS: usize = 40;

/// Shortens `text` to about `most` bytes. `None` when it is short enough. `whole` is a sentence
/// that says where all of it is.
pub fn cut(text: &str, most: usize, whole: &str) -> Option<String> {
    if text.len() <= most {
        return None;
    }
    let mut errors = Errors::new(most);
    let (head, tail) = ends(text, most, 0);
    errors.look_at(&text[head..tail], text[..head].matches('\n').count() as u64);
    // What errors take is taken from the end, which is the longer part.
    let (head, tail) = if errors.is_empty() { (head, tail) } else { ends(text, most, errors.size()) };
    let middle = &text[head..tail];
    let first = text[..head].matches('\n').count() as u64;
    let lines = middle.matches('\n').count() as u64;
    let gap = gap(lines, middle.len() as u64, whole, &errors.between(first, first + lines));
    Some(format!("{}\n{gap}\n{}", text[..head].trim_end_matches('\n'), &text[tail..]))
}

/// The most each of several texts may take, so that all of them have `room` together. Short ones
/// stay whole, and the long ones share what is left.
pub fn share_of(sizes: &[u64], room: u64) -> u64 {
    let mut sorted = sizes.to_vec();
    sorted.sort_unstable();
    let (mut left, mut count) = (room, sorted.len() as u64);
    for size in sorted {
        if size.saturating_mul(count) > left {
            return left / count;
        }
        left -= size;
        count -= 1;
    }
    u64::MAX
}

/// The line that stands in place of what is left out, with the errors it held.
pub fn gap(lines: u64, bytes: u64, whole: &str, errors: &str) -> String {
    let lines = match lines {
        0 => String::new(),
        1 => "1 line, ".into(),
        lines => format!("{lines} lines, "),
    };
    let size = in_words(bytes);
    if errors.is_empty() {
        format!("[… {lines}{size} left out. {whole} …]\n")
    } else {
        format!("[… {lines}{size} left out. {whole} Errors in the part that is left out:\n{errors}…]\n")
    }
}

/// Where the start ends and where the end begins: a third and two thirds of the room.
fn ends(text: &str, most: usize, for_errors: usize) -> (usize, usize) {
    let room = most.saturating_sub(for_errors);
    let head = floor(text, room / 3);
    let head = text[..head].rfind('\n').map(|at| at + 1).filter(|at| head - at < near(room)).unwrap_or(head);
    let tail = ceil(text, text.len() - (room - room / 3).min(text.len()));
    let tail = text[tail..].find('\n').filter(|at| *at < near(room)).map_or(tail, |at| tail + at + 1);
    (head, tail.max(head))
}

/// In a small room a whole line can be too much to give up for a clean end.
fn near(room: usize) -> usize {
    LINE_END.min(room / 6)
}

/// Whether something is missing in this text. Whoever writes the same line only seems to have cut it.
pub fn is_cut(text: &str) -> bool {
    text.split("[… ").skip(1).any(|gap| gap.lines().next().is_some_and(|line| line.contains(" left out. ")))
}

/// The sentence in an already shortened text that says where the whole is.
pub fn named_in(text: &str) -> Option<&str> {
    let gap = &text[text.find("[… ")?..];
    let start = gap.find("The whole ")?;
    let sentence = gap[start..].lines().next()?;
    let end = [" …]", " Errors in the part"].iter().filter_map(|end| sentence.find(end)).min()?;
    Some(&sentence[..end])
}

pub fn floor(text: &str, at: usize) -> usize {
    (0..=at.min(text.len())).rev().find(|at| text.is_char_boundary(*at)).unwrap_or(0)
}

fn ceil(text: &str, at: usize) -> usize {
    (at..=text.len()).find(|at| text.is_char_boundary(*at)).unwrap_or(text.len())
}

pub fn in_words(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} bytes"),
        1_000..1_000_000 => format!("{} KB", bytes.div_ceil(1_000)),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

/// Lines that report an error, with their numbers, while a text goes by.
#[derive(Debug, Default, Clone)]
pub struct Errors {
    room: usize,
    used: usize,
    kept: Vec<(u64, String)>,
}

impl Errors {
    /// `most` is the room of the whole text they belong to.
    pub fn new(most: usize) -> Self {
        Self { room: most / FOR_ERRORS, ..Self::default() }
    }

    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    pub fn is_full(&self) -> bool {
        self.kept.len() >= MOST_ERRORS || self.used >= self.room
    }

    fn size(&self) -> usize {
        self.used
    }

    fn look_at(&mut self, text: &str, first: u64) {
        // One search over the whole text is much faster than one for each line.
        let mut from = 0;
        let (mut counted, mut number) = (0, first);
        while !self.is_full()
            && let Some(at) = next_sign(&text[from..]).map(|at| from + at)
        {
            let start = text[..at].rfind('\n').map_or(0, |at| at + 1);
            let end = text[at..].find('\n').map_or(text.len(), |end| at + end);
            number += text[counted..start].matches('\n').count() as u64;
            counted = start;
            self.line(number, &text[start..end]);
            from = end;
        }
    }

    /// Takes a line in when it reports an error. `number` counts from zero.
    pub fn line(&mut self, number: u64, line: &str) {
        if self.is_full() || !reports_an_error(line) {
            return;
        }
        let line = line.trim_end();
        let end = floor(line, LONGEST_ERROR);
        let kept = if end < line.len() { format!("{}…", &line[..end]) } else { line.to_owned() };
        self.used += kept.len() + 12;
        self.kept.push((number, kept));
    }

    /// Those of the lines from `first` up to `end`, one below the other.
    pub fn between(&self, first: u64, end: u64) -> String {
        let of = self.kept.iter().filter(|(number, _)| (first..end).contains(number));
        of.map(|(number, line)| format!("line {}: {line}\n", number + 1)).collect()
    }
}

const SIGNS: [&str; 14] = [
    "rror:",
    "rror[",
    "RROR",
    "rror ",
    "xception",
    "FAIL",
    "✗",
    "✘",
    "panicked at",
    "Traceback (",
    "fatal:",
    "not ok ",
    "Segmentation fault",
    "undefined reference",
];

fn signs() -> Option<&'static AhoCorasick> {
    static SEARCH: OnceLock<Option<AhoCorasick>> = OnceLock::new();
    SEARCH
        .get_or_init(|| AhoCorasick::builder().match_kind(MatchKind::LeftmostFirst).build(SIGNS).ok())
        .as_ref()
}

fn next_sign(text: &str) -> Option<usize> {
    signs()?.find(text).map(|found| found.start())
}

/// Whether a line says that something went wrong. "0 errors" and "no error" say the opposite.
fn reports_an_error(line: &str) -> bool {
    let Some(at) = next_sign(line) else { return false };
    let before = line[..at].trim_end_matches(['e', 'E', '_', ' ']);
    let word = before.rsplit(|c: char| !c.is_alphanumeric()).next().unwrap_or_default();
    !matches!(word, "0" | "no" | "No" | "without" | "zero" | "any" | "if" | "on")
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: &str = "The whole output is in /tmp/out.txt.";

    /// CC-252, CC-351
    #[test]
    fn the_start_and_the_end_stay() {
        assert_eq!(cut("short", 100, WHOLE), None);
        let text: String = (0..10_000).map(|n| format!("line {n}\n")).collect();
        let shown = cut(&text, 3_000, WHOLE).unwrap();
        assert!(shown.len() < 3_300, "{}", shown.len());
        assert!(shown.starts_with("line 0\n") && shown.ends_with("line 9999\n"));
        assert!(shown.contains("KB left out. The whole output is in /tmp/out.txt."), "{shown}");
        // No line is cut, and none is lost without being counted.
        let whole = shown.lines().filter(|line| line.starts_with("line ")).inspect(|line| {
            assert!(text.contains(&format!("{line}\n")), "{line}");
        });
        let left_out: usize = shown.split("[… ").nth(1).unwrap().split(' ').next().unwrap().parse().unwrap();
        assert_eq!(whole.count() + left_out, 10_000);
    }

    /// The first error of a compiler stands in the middle, and is why the output is read at all.
    #[test]
    fn an_error_in_the_middle_is_never_left_out() {
        let mut lines: Vec<String> = (0..5_000).map(|n| format!("   Compiling part-{n}")).collect();
        lines[2_000] = "error[E0308]: mismatched types".into();
        lines[2_001] = "  --> src/main.rs:7:5".into();
        lines[3_000] = "test result: ok. 12 passed; 0 failed; no error found; 0 errors".into();
        let shown = cut(&lines.join("\n"), 2_000, WHOLE).unwrap();
        assert!(shown.contains("line 2001: error[E0308]: mismatched types\n"), "{shown}");
        assert!(!shown.contains("0 errors") && shown.len() < 2_400, "{shown}");
        // Thousands of them don't fill the room either.
        let many: String = (0..5_000).map(|n| format!("error: number {n}\n")).collect();
        let shown = cut(&many, 2_000, WHOLE).unwrap();
        assert!(shown.len() < 2_400 && shown.contains("error: number 0\n"), "{}", shown.len());
        assert!(shown.ends_with("error: number 4999\n"));
    }

    #[test]
    fn short_texts_stay_whole_and_long_ones_share_the_rest() {
        assert_eq!(share_of(&[10, 1_000, 1_000], 1_000), 495);
        assert_eq!(share_of(&[10, 20], 1_000), u64::MAX);
        assert_eq!((share_of(&[5_000], 100), share_of(&[], 5)), (100, u64::MAX));
    }

    /// What is shortened twice still names the file with all of it.
    #[test]
    fn a_shortened_text_knows_where_the_whole_is() {
        let text = format!("{}\nerror: a\n{}", "one line\n".repeat(900), "more\n".repeat(900));
        let once = cut(&text, 4_000, WHOLE).unwrap();
        assert_eq!(named_in(&once), Some(WHOLE));
        assert_eq!(named_in(&cut(&once, 1_000, WHOLE).unwrap()), Some(WHOLE));
        assert!(is_cut(&once) && !is_cut(&text) && !is_cut("[… and that is left out"));
        assert_eq!((named_in(&text), named_in("[… no")), (None, None));
    }

    #[test]
    fn letters_stay_whole_and_one_endless_line_is_cut() {
        for text in ["日本語".repeat(5_000), "é".repeat(20_000), "x".repeat(50_000), "👩‍💻".repeat(3_000)]
        {
            for most in [0, 1, 100, 1_001, 10_000] {
                let shown = cut(&text, most, WHOLE).unwrap();
                assert!(shown.len() <= most + 120, "{} for {most}", shown.len());
                assert!(!shown.contains('\u{fffd}'));
            }
        }
    }

    #[test]
    fn a_line_that_reports_no_error_is_known() {
        for line in ["0 errors", "no error", "without error: fine", "if error: retry", "handle on_error "] {
            assert!(!reports_an_error(line), "{line}");
        }
        for line in [
            "error: a",
            "TypeError: x is not a function",
            "E   AssertionError: 1",
            "--- FAIL: TestA (0.00s)",
            "thread 'main' panicked at src/main.rs:3:5:",
            "ERROR in ./src/index.ts",
            "npm error code E404",
            "FAILED tests/test_a.py",
        ] {
            assert!(reports_an_error(line), "{line}");
        }
    }
}
