//! What a call printed, as far as the screen has it, and how much more there was.
//!
//! The tool cuts the middle out of a long output, and the screen forgets the beginning of old ones. How many lines
//! somebody doesn't see is counted from what was printed, and never from what is left of it.

use std::{cell::OnceCell, collections::VecDeque, ops::Range};

use serde_json::Value;

use crate::{
    all_output::{MOST_BYTES, MOST_LINES},
    terminal::keep_end,
    transcript::end_of,
};

/// Bytes that are kept of one output while it comes. The event with the end of it brings no more than some hundred
/// thousand.
const MOST: usize = 64 * 1024;
/// The rows that stand in place of the middle: what is missing, between two blank ones.
const SIGN: usize = 3;

#[derive(Debug, Default)]
pub struct Printed {
    /// All that came of it, or the end of that.
    pub text: String,
    /// Blink Code wrote this explanation. Output from commands and servers is always literal.
    pub is_message: bool,
    /// Lines of the whole text that came, with the sign for the middle.
    lines: usize,
    /// `text` still has the first line that was printed.
    begins: bool,
    hole: Option<Hole>,
    /// Where all of it is.
    file: Option<String>,
    /// The bytes that file had when the command ended, and whether they were all.
    saved: (u64, bool),
    /// Somebody looked, and it isn't there any more.
    is_gone: bool,
    /// Lines at the end that the tool said, and not the command.
    notes: usize,
    /// Where in `text` the lines stand that say what went wrong, once somebody has asked.
    failure: OnceCell<Vec<Range<usize>>>,
}

/// The middle that never came.
#[derive(Debug, Clone, Copy)]
struct Hole {
    /// Not known in sessions of earlier versions, and of tools that don't tell.
    lines: Option<usize>,
    /// Lines behind it.
    after: usize,
}

/// What stands before the lines that are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hidden {
    Nothing,
    Lines(usize),
    /// Nobody knows how many.
    Many,
}

impl Printed {
    pub fn message(words: &str) -> Self {
        Self { is_message: true, ..Self::new(words, None) }
    }

    /// `display` is what the tool told about it for the screen.
    pub fn new(output: &str, display: Option<&Value>) -> Self {
        let text = output.trim_end();
        let left_out = display.and_then(|display| display.get("left_out"));
        let number = |name: &str| Some(left_out?.get(name)?.as_u64()? as usize);
        let hole = match number("after") {
            Some(after) => Some(Hole { lines: number("lines"), after }),
            None => sign_in(text).map(|after| Hole { lines: None, after }),
        };
        let file = display.and_then(|display| display.get("file")?.as_str()).map(str::to_owned);
        let lines = text.matches('\n').count() + 1;
        // Earlier versions didn't say how much of it the file has. It was nearly always all.
        let saved = display.and_then(|display| display.get("saved")).map_or((0, true), |saved| {
            (saved["bytes"].as_u64().unwrap_or(0), saved["all"].as_bool().unwrap_or(true))
        });
        let notes = display.and_then(|display| display.get("notes")?.as_u64()).unwrap_or(0) as usize;
        Self {
            text: output.to_owned(),
            is_message: false,
            lines,
            begins: true,
            hole,
            file,
            saved,
            is_gone: false,
            notes,
            failure: OnceCell::new(),
        }
    }

    /// The same when `count` lines were taken from its end.
    pub fn without_last(mut self, count: usize) -> Self {
        if let Some(hole) = &mut self.hole {
            hole.after = hole.after.saturating_sub(count);
        }
        self.notes = self.notes.saturating_sub(count);
        self
    }

    /// More arrives while it runs.
    pub fn push(&mut self, output: &str) {
        self.lines += output.matches('\n').count();
        self.text.push_str(output);
        let before = self.text.len();
        keep_end(&mut self.text, MOST);
        self.begins &= self.text.len() == before;
        self.failure.take();
    }

    /// Only about the last `most` bytes are kept.
    pub fn forget(&mut self, most: usize) {
        self.begins &= self.text.len() <= most;
        self.text = end_of(&self.text, most).to_owned();
        self.failure.take();
    }

    /// The first lines, if they are still there.
    pub fn first(&self, count: usize) -> Vec<&str> {
        if self.begins { self.text.lines().take(count).collect() } else { Vec::new() }
    }

    pub fn lines(&self) -> usize {
        self.lines
    }

    pub fn file(&self) -> Option<&str> {
        self.file.as_deref()
    }

    /// Its file has what isn't here, as far as anybody knows.
    pub fn to_read(&self) -> Option<&str> {
        self.file().filter(|_| !self.has_all())
    }

    pub fn file_is_gone(&mut self) {
        self.is_gone = true;
    }

    /// Whether nothing of what came was forgotten, and nothing was cut out before.
    fn has_all(&self) -> bool {
        self.hole.is_none() && self.before(self.lines_here()) == Hidden::Nothing
    }

    /// Whether a page of its own can show every line.
    pub fn can_be_read(&self) -> bool {
        let (bytes, is_all) = self.saved;
        let lines = self.lines + self.hole.and_then(|hole| hole.lines).unwrap_or(0);
        self.has_all()
            || (self.file.is_some() && !self.is_gone && is_all && bytes <= MOST_BYTES && lines <= MOST_LINES)
    }

    pub fn lines_here(&self) -> usize {
        self.text.trim_end().matches('\n').count() + 1
    }

    /// The last lines that came, those behind the hole: our own words, and before them what the command printed.
    pub fn after_the_hole(&self) -> (Vec<&str>, Vec<&str>) {
        let lines: Vec<&str> = self.text.trim_end().split('\n').collect();
        let after = self.hole.map_or(lines.len(), |hole| hole.after).min(lines.len());
        let (rest, notes) = lines[lines.len() - after..].split_at(after - self.notes.min(after));
        (rest.to_vec(), notes.to_vec())
    }

    /// Where in the text that is here the sign for the middle stands, and how many lines are missing there.
    pub fn sign(&self) -> Option<(usize, Option<usize>)> {
        let Hole { lines, after } = self.hole?;
        // A blank row can stand between the sign and what is counted as behind it.
        let mut near = self.text.trim_end().rsplit('\n').enumerate().skip(after).take(2);
        let (behind, _) = near.find(|(_, line)| is_sign(line))?;
        Some((self.lines_here() - 1 - behind, lines))
    }

    /// At most three lines that say what went wrong: the first that names an error, with what stands right before it
    /// or behind it. Without such a one the last lines. Stack traces and blank rows say nothing at a glance.
    pub fn failure(&self) -> Vec<&str> {
        // Asked for with every key that opens something, and this may have been printed for minutes.
        let places = self.failure.get_or_init(|| failure_in(&self.text));
        places.iter().filter_map(|place| self.text.get(place.clone())).collect()
    }

    /// What isn't seen when only so many lines are, wherever they stand. The row says that it failed, so nobody misses
    /// the line with its exit code.
    pub fn beside(&self, shown: usize) -> Hidden {
        let said = usize::from(self.text.trim_end().rsplit('\n').next().is_some_and(is_exit_code));
        match self.hole {
            Some(Hole { lines: None, .. }) => Hidden::Many,
            _ => self.before(shown + said),
        }
    }

    /// How many lines the command printed after its file had ended, when that has so many bytes and lines. `None`
    /// when it has all, as far as anybody knows.
    pub fn behind(&self, bytes: u64, lines: usize) -> Option<usize> {
        let is_cut = !self.saved.1 || bytes < self.saved.0;
        let all = (self.lines - self.notes + self.hole?.lines?).saturating_sub(SIGN);
        is_cut.then(|| all.saturating_sub(lines))
    }

    /// What isn't seen when only the last `shown` lines are.
    pub fn before(&self, shown: usize) -> Hidden {
        let here = self.lines.saturating_sub(shown);
        match self.hole.filter(|hole| shown <= hole.after) {
            Some(Hole { lines: Some(lines), .. }) => Hidden::Lines(here.saturating_sub(SIGN) + lines),
            Some(Hole { lines: None, .. }) => Hidden::Many,
            None if here == 0 => Hidden::Nothing,
            None => Hidden::Lines(here),
        }
    }

    /// Whether the middle was cut out before it came here.
    pub fn has_hole(&self) -> bool {
        self.hole.is_some()
    }
}

/// Looks for the first error in so much of the end.
const LOOKED_AT: usize = 1024 * 1024;

fn failure_in(text: &str) -> Vec<Range<usize>> {
    const MOST: usize = 3;
    let from = text.len().saturating_sub(LOOKED_AT);
    let from = (from..=text.len()).find(|at| text.is_char_boundary(*at)).unwrap_or(text.len());
    // Without the rest of the line in which that begins.
    let from = if from == 0 { 0 } else { text[from..].find('\n').map_or(from, |end| from + end + 1) };
    let mut at = from;
    let lines = text[from..].split('\n').map(|line| {
        let place = at..at + line.trim_end_matches('\r').len();
        at += line.len() + 1;
        place
    });
    let says = |place: &Range<usize>| {
        let line = &text[place.clone()];
        !line.trim().is_empty() && !is_trace(line) && !is_sign(line) && !is_exit_code(line)
    };
    let mut lines = lines.filter(says);
    let mut last: VecDeque<Range<usize>> = VecDeque::with_capacity(MOST + 1);
    while let Some(place) = lines.next() {
        let line = &text[place.clone()];
        last.push_back(place);
        if last.len() > MOST {
            last.pop_front();
        }
        if names_an_error(line) {
            // One that says where it is goes on in the next rows. Else the names of what failed stand above it.
            if has_place(line) {
                last.drain(..last.len() - 1);
            }
            let missing = MOST - last.len();
            last.extend(lines.by_ref().take(missing));
            break;
        }
    }
    last.into()
}

/// A row of a stack trace, as Node, Java, Python, Ruby and Rust print them.
fn is_trace(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with("at ") && line.contains(['(', '/', ':'])
        || line.starts_with("File \"")
        || line.starts_with("from ") && line.contains(":in ")
        || line.starts_with("note: run with `RUST_BACKTRACE")
}

fn is_exit_code(line: &str) -> bool {
    line.starts_with("[exit code ")
}

/// Not every line with the word: a test that passed can be called "should handle errors".
fn names_an_error(line: &str) -> bool {
    const SIGNS: [&str; 16] = [
        "Error:",
        "Error [",
        "error:",
        "error[",
        "error TS",
        "ERROR:",
        "ERR!",
        "panicked at",
        "Exception:",
        "fatal:",
        "FAILED",
        "command not found",
        ": not found",
        "No such file",
        "ermission denied",
        "assertion ",
    ];
    let has_passed = line.trim_start().starts_with(['✓', '✔', '√']) || line.trim_start().starts_with("ok ");
    !has_passed && SIGNS.iter().any(|sign| line.contains(sign))
}

/// `src/a.rs:12:5` or `src/a.ts(12,5)`
fn has_place(line: &str) -> bool {
    let is_place = |word: &str| {
        let after = word.find([':', '(']).map(|at| &word[at + 1..]);
        word.contains('.') && after.is_some_and(|after| after.starts_with(|sign: char| sign.is_ascii_digit()))
    };
    line.split_whitespace().any(is_place)
}

/// How many lines stand behind one like `[… 900 lines, 48 KB left out. …]`.
fn sign_in(text: &str) -> Option<usize> {
    text.rsplit('\n').position(is_sign)
}

fn is_sign(line: &str) -> bool {
    line.len() < 2_000 && line.starts_with('[') && line.ends_with(']') && line.contains(" left out")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// 20,000 lines, of which the first 100 and the last 200 came.
    fn cut() -> (String, Value) {
        let lines = |from: usize, to: usize| (from..=to).map(|n| format!("{n}\n")).collect::<String>();
        let text = format!(
            "{}\n[… 19700 lines, 100 KB left out. The whole output is in /out/a.txt …]\n\n{}",
            lines(1, 100),
            lines(19_801, 20_000)
        );
        (text, json!({"left_out": {"lines": 19_700, "after": 200}, "file": "/out/a.txt"}))
    }

    #[test]
    fn what_is_hidden_is_counted_from_what_was_printed() {
        let (text, display) = cut();
        let printed = Printed::new(&text, Some(&display));
        assert_eq!(printed.before(16), Hidden::Lines(19_984));
        assert_eq!(printed.before(200), Hidden::Lines(19_800));
        // Whoever sees the sign in the middle knows of the rest already.
        assert_eq!(printed.before(203), Hidden::Lines(100));
        assert_eq!(printed.before(usize::MAX), Hidden::Nothing);
        assert_eq!(printed.file(), Some("/out/a.txt"));
        // The screen took away the line with the exit code.
        let printed = Printed::new(text.trim_end().rsplit_once('\n').unwrap().0, Some(&display));
        assert_eq!(printed.without_last(1).before(199), Hidden::Lines(19_800));
    }

    /// 4S12: what the usual tools print when something fails.
    #[test]
    fn a_failure_is_the_line_that_failed() {
        let mocha = "\n  utils\n    ✔ should not send the message of unexpected errors\n\n  20 passing (9ms)\n  2 failing\n\n  \
            1) utils.compileETag()\n       should name accepted values:\n\n      AssertionError [ERR_ASSERTION]: The input \
            did not match\n      at Context.<anonymous> (test/utils.js:117:12)\n      at process.processImmediate \
            (node:internal/timers:574:21)\n";
        let cargo = "running 2 tests\ntest a ... ok\n\nthread 'b' panicked at src/a.rs:12:5:\nassertion `left == right` \
            failed\n  left: 1\n right: 2\nnote: run with `RUST_BACKTRACE=1` environment variable\n\ntest result: FAILED.";
        let python = "Traceback (most recent call last):\n  File \"a.py\", line 3, in <module>\n    go()\nValueError: no such colour";
        for (text, shown) in [
            (
                mocha,
                &[
                    "  1) utils.compileETag()",
                    "       should name accepted values:",
                    "      AssertionError [ERR_ASSERTION]: The input did not match",
                ][..],
            ),
            (
                cargo,
                &["thread 'b' panicked at src/a.rs:12:5:", "assertion `left == right` failed", "  left: 1"],
            ),
            (python, &["Traceback (most recent call last):", "    go()", "ValueError: no such colour"]),
            (
                "src/a.ts(3,5): error TS2322: Type 'a' is not assignable\n",
                &["src/a.ts(3,5): error TS2322: Type 'a' is not assignable"],
            ),
            ("zsh: command not found: jj\n", &["zsh: command not found: jj"]),
            ("one\ntwo\n\nthree\nfour\n\n", &["two", "three", "four"]),
            ("one\ntwo\nthree\n\n[exit code 1]", &["one", "two", "three"]),
        ] {
            assert_eq!(Printed::new(text, None).failure(), shown);
        }
        // What the row says by itself isn't missing.
        assert_eq!(Printed::new("one\ntwo\nthree\n[exit code 1]", None).beside(3), Hidden::Nothing);
        assert_eq!(Printed::new("no\none\ntwo\nthree\n[exit code 1]", None).beside(3), Hidden::Lines(1));
    }

    #[test]
    fn without_a_number_nobody_says_one() {
        let (text, _) = cut();
        assert_eq!(Printed::new(&text, None).before(16), Hidden::Many);
        assert_eq!(Printed::new(&text, None).before(250), Hidden::Lines(53));
        let whole = Printed::new("one\ntwo\nthree\n", None);
        assert_eq!((whole.before(1), whole.before(3)), (Hidden::Lines(2), Hidden::Nothing));
    }
}
