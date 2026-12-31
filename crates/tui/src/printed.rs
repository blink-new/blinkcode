//! What a call printed, as far as the screen has it, and how much more there was.
//!
//! The tool cuts the middle out of a long output, and the screen forgets the beginning of old ones. How many lines
//! somebody doesn't see is counted from what was printed, and never from what is left of it.

use serde_json::Value;

use crate::{terminal::keep_end, transcript::end_of};

/// Bytes of one output that are kept.
const MOST: usize = 64 * 1024;
/// The rows that stand in place of the middle: what is missing, between two blank ones.
const SIGN: usize = 3;

#[derive(Debug, Default)]
pub struct Printed {
    /// The end of it, or all.
    pub text: String,
    /// Lines of the whole text that came, with the sign for the middle.
    lines: usize,
    /// `text` still has the first line that was printed.
    begins: bool,
    hole: Option<Hole>,
    /// Where all of it is.
    file: Option<String>,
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
        let kept = end_of(output, MOST);
        Self { text: kept.to_owned(), lines, begins: kept.len() == output.len(), hole, file }
    }

    /// The same when `count` lines were taken from its end.
    pub fn without_last(mut self, count: usize) -> Self {
        if let Some(hole) = &mut self.hole {
            hole.after = hole.after.saturating_sub(count);
        }
        self
    }

    /// More arrives while it runs.
    pub fn push(&mut self, output: &str) {
        self.lines += output.matches('\n').count();
        self.text.push_str(output);
        let before = self.text.len();
        keep_end(&mut self.text, MOST);
        self.begins &= self.text.len() == before;
    }

    /// Only about the last `most` bytes are kept.
    pub fn forget(&mut self, most: usize) {
        self.begins &= self.text.len() <= most;
        self.text = end_of(&self.text, most).to_owned();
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

/// How many lines stand behind one like `[… 900 lines, 48 KB left out. …]`.
fn sign_in(text: &str) -> Option<usize> {
    let is_sign = |line: &str| {
        line.len() < 2_000 && line.starts_with('[') && line.ends_with(']') && line.contains(" left out")
    };
    text.rsplit('\n').position(is_sign)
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

    #[test]
    fn without_a_number_nobody_says_one() {
        let (text, _) = cut();
        assert_eq!(Printed::new(&text, None).before(16), Hidden::Many);
        assert_eq!(Printed::new(&text, None).before(250), Hidden::Lines(53));
        let whole = Printed::new("one\ntwo\nthree\n", None);
        assert_eq!((whole.before(1), whole.before(3)), (Hidden::Lines(2), Hidden::Nothing));
    }
}
