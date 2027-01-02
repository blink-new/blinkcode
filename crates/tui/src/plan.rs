//! The plan of the agent: read to its end, changed if the person likes, and answered. Nothing
//! happens before the yes, and a yes to a plan nobody has seen the end of can't be given.

use blinkcode_protocol::{PermissionMode, PlanAnswer};

use crate::{
    areas::{Area, Hit},
    choices::{self, Choice, Keyboard},
    composer::Composer,
    input::{Code, Key},
    markdown::Document,
    question::Panel,
    style::{SOFT, TEXT},
    text::Line,
    whole::{Whole, with_hint},
};

/// How a yes goes on, the one with fewer rights first: that is where a careless Enter lands.
const MODES: [(PermissionMode, &str); 2] = [
    (PermissionMode::Default, "Yes, and ask before each change"),
    (PermissionMode::AcceptEdits, "Yes, and change files without asking"),
];

pub fn yeses(forbidden: &[PermissionMode]) -> Vec<(PermissionMode, &'static str)> {
    MODES.into_iter().filter(|(mode, _)| !forbidden.contains(mode)).collect()
}

const EDITOR: &str = "ctrl+g opens it in your editor";

#[derive(Debug)]
pub struct Plan {
    pub request_id: String,
    text: Document,
    /// The person changed it in their editor.
    is_changed: bool,
    modes: Vec<(PermissionMode, &'static str)>,
    /// The marked row: a yes, or behind the last one the person's own words.
    selected: usize,
    window: Whole,
    words: Composer,
}

/// What the person wants.
#[derive(Debug, Clone, PartialEq)]
pub enum Said {
    Answer(PlanAnswer),
    /// Stop here. These words were written and not sent.
    Stop(String),
    /// Change this text in the editor.
    Edit(String),
}

impl Plan {
    pub fn new(request_id: String, text: &str, forbidden: &[PermissionMode]) -> Self {
        Self {
            request_id,
            text: Document::new(text),
            is_changed: false,
            modes: yeses(forbidden),
            selected: 0,
            window: Whole::default(),
            words: Composer::default(),
        }
    }

    pub fn is_read(&self) -> bool {
        self.window.is_read()
    }

    /// Its last row is in the last frame, and has not been on the terminal before.
    pub fn is_end_new(&self) -> bool {
        self.window.is_end_new()
    }

    /// Its last row is in the last frame that was drawn.
    pub fn end_is_in_frame(&self) -> bool {
        self.window.end_is_in_frame()
    }

    /// The last frame is on the terminal. True when the end of the plan is there for the first time.
    pub fn shown(&mut self) -> bool {
        self.window.shown()
    }

    fn is_writing(&self) -> bool {
        self.selected == self.modes.len()
    }

    pub fn scroll_page(&mut self, forward: bool) {
        self.window.scroll_page(forward);
    }

    /// Mark a row that was clicked. True when it is a yes that could be given now.
    pub fn mark(&mut self, row: usize) -> bool {
        self.selected = row.min(self.modes.len());
        self.is_read() && !self.is_writing()
    }

    /// The person saw all of it in the editor.
    pub fn change(&mut self, text: &str) -> Result<(), &'static str> {
        if text.trim().is_empty() {
            return Err("An empty plan is no plan, so it is as it was");
        }
        if text.trim() != self.text.source().trim() {
            (self.text, self.is_changed) = (Document::new(text), true);
        }
        self.window.was_read();
        Ok(())
    }

    /// A key that counts. Before the end was seen, those that would answer read on.
    pub fn key(&mut self, key: Key) -> Option<Said> {
        let is_plain = !(key.shift || key.alt || key.ctrl);
        match key.code {
            Code::Char('g') if key.ctrl => return Some(Said::Edit(self.text.source().to_owned())),
            // Nothing is approved, the work stops, and what was written about it is for the prompt.
            Code::Escape => return Some(Said::Stop(self.words.full_text())),
            Code::Tab => self.selected = (self.selected + 1) % (self.modes.len() + 1),
            Code::Enter if is_plain && self.is_writing() => {
                // An empty line says nothing about what should be different.
                let feedback = Some(self.words.full_text()).filter(|text| !text.trim().is_empty())?;
                return Some(Said::Answer(PlanAnswer::Revise { feedback: Some(feedback) }));
            }
            Code::Enter if is_plain && self.is_read() => return self.approve(self.selected),
            Code::Enter if is_plain => self.window.scroll_page(true),
            Code::Up if self.is_writing() && self.words.go_row(false) => {}
            Code::Up if self.selected == 0 => self.window.scroll(-3),
            Code::Up => self.selected -= 1,
            Code::Down if self.is_writing() => drop(self.words.go_row(true)),
            Code::Down if !self.window.is_at_end() => self.window.scroll(3),
            Code::Down => self.selected += 1,
            Code::Char(' ') if !key.burst && !self.is_writing() => self.window.scroll_page(true),
            Code::Char('1'..='9') if key.repeat && !self.is_writing() => {}
            Code::Char(digit @ '1'..='9') if key.is_alone() && !self.is_writing() => {
                let row = digit as usize - '1' as usize;
                if row < self.modes.len() && self.is_read() {
                    return self.approve(row);
                } else if row == self.modes.len() {
                    self.selected = row;
                }
            }
            // Whoever types has something to say about it.
            _ => {
                if self.words.key(key) && matches!(key.code, Code::Char(_)) {
                    self.selected = self.modes.len();
                }
            }
        }
        None
    }

    pub fn paste(&mut self, text: &str) {
        self.words.paste(text);
        self.selected = self.modes.len();
    }

    fn approve(&self, row: usize) -> Option<Said> {
        let (mode, _) = *self.modes.get(row)?;
        let plan = self.is_changed.then(|| self.text.source().to_owned());
        Some(Said::Answer(PlanAnswer::Approve { mode, plan }))
    }

    pub fn rows(&mut self, width: usize, height: usize, armed: bool, keyboard: Keyboard) -> Panel {
        let mut rows = vec![title(self.is_changed, width), Line::default()];
        let editor = Hit::Key(Key { ctrl: true, ..Key::new(Code::Char('g')) });
        let mut areas = vec![Area::new(0, width.saturating_sub(EDITOR.len())..width, editor)];
        let (place, own_words) = self.word_rows(width, height, armed);
        let keys = if height >= choices::FOR_KEYS { 2 } else { 0 };
        let fixed = rows.len() + 1 + self.modes.len() + own_words.len() + keys;
        let room = height.saturating_sub(fixed).max(1);
        self.text.height(width);
        let text: Vec<Line> = self.text.drawn().cloned().collect();
        self.window.rows(text, room, width, &mut rows, &mut areas);
        rows.push(Line::default());

        let first = rows.len();
        let labels: Vec<_> = self.modes.iter().map(|(_, label)| Choice::new(*label, "")).collect();
        rows.extend(choices::rows(&labels, self.selected, armed && self.is_read(), width));
        let start = rows.len();
        rows.extend(own_words);
        areas.extend((first..start).enumerate().map(|(at, row)| Area::new(row, 0..width, Hit::Choice(at))));
        let own = self.modes.len();
        areas.extend((start..rows.len()).map(|row| Area::new(row, 0..width, Hit::Choice(own))));
        let cursor = (armed && self.is_writing()).then_some((place.0, start + place.1));
        let is_shown = armed && (self.is_read() || self.is_writing());
        let enter = if self.is_writing() { "send" } else { "choose" };
        // A prompt while a plan waits is what somebody thinks of it.
        let keys_at = choices::end(
            &mut rows,
            keyboard.keys((enter, choices::STOP), "send as feedback", is_shown, width),
            height,
        );
        Panel { rows, mark: is_shown.then_some(first + self.selected), cursor, areas, keys_at }
    }

    /// The last choice is a line to write in. Column and row of the cursor, and the rows.
    fn word_rows(&mut self, width: usize, height: usize, armed: bool) -> ((usize, usize), Vec<Line>) {
        let is_writing = self.is_writing();
        if self.words.is_empty() {
            let label = if is_writing { "What should be different?" } else { "No, go on planning" };
            let mut rows = vec![Line::new(label, if armed && !is_writing { TEXT } else { SOFT })];
            choices::number(&mut rows, self.modes.len(), armed && is_writing);
            return ((0, 0), rows);
        }
        let (place, mut rows) = self.words.rows_at_cursor(width, height / 3);
        choices::number(&mut rows, self.modes.len(), armed && is_writing);
        (place, rows)
    }
}

fn title(is_changed: bool, width: usize) -> Line {
    let mut line = Line::new("Plan", TEXT.bold());
    if is_changed {
        line.push("   changed by you", SOFT);
    }
    with_hint(line, EDITOR, width)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn long() -> String {
        (1..=60).map(|n| format!("{n}. Step number {n} changes `src/part{n}.rs`.\n")).collect()
    }

    fn text(panel: &Panel) -> String {
        panel.rows.iter().map(|row| format!("{}\n", row.text.trim_end())).collect()
    }

    fn press(plan: &mut Plan, code: Code) -> Option<Said> {
        plan.key(Key::new(code))
    }

    fn yes(mode: PermissionMode, plan: Option<&str>) -> Option<Said> {
        Some(Said::Answer(PlanAnswer::Approve { mode, plan: plan.map(str::to_owned) }))
    }

    /// Every row of a long plan comes by, and only its end lets a yes through.
    #[test]
    fn a_long_plan_is_read_to_its_end_before_a_yes() {
        for (width, height) in [(60, 16), (100, 30), (30, 9)] {
            let mut plan = Plan::new("p".into(), &long(), &[]);
            let mut seen = String::new();
            for _ in 0..200 {
                let panel = plan.rows(width, height, true, Keyboard::Question);
                assert!(panel.rows.len() <= height, "{}", text(&panel));
                assert!(panel.rows.iter().all(|row| row.width() <= width), "{}", text(&panel));
                seen += &text(&panel);
                plan.shown();
                if plan.is_read() {
                    break;
                }
                assert_eq!(press(&mut plan, Code::Char('1')), None, "not read yet");
                assert_eq!(press(&mut plan, Code::Enter), None, "Enter reads on");
            }
            for n in 1..=60 {
                assert!(seen.contains(&format!("{n}. Step number {n} ")), "{n} at {width}x{height}");
            }
            assert_eq!(press(&mut plan, Code::Enter), yes(PermissionMode::Default, None));
            press(&mut plan, Code::Down);
            assert_eq!(press(&mut plan, Code::Enter), yes(PermissionMode::AcceptEdits, None));
        }
    }

    #[test]
    fn a_remark_goes_back_and_esc_approves_nothing() {
        let mut plan = Plan::new("p".into(), "1. Rename it.", &[]);
        plan.rows(80, 20, true, Keyboard::Question);
        plan.shown();
        assert_eq!(press(&mut plan, Code::Escape), Some(Said::Stop(String::new())));
        assert_eq!(press(&mut plan, Code::Tab), None);
        while !text(&plan.rows(80, 20, true, Keyboard::Question)).contains("What should be different?") {
            press(&mut plan, Code::Tab);
        }
        assert_eq!(press(&mut plan, Code::Enter), None, "an empty line is no answer");
        "looks good, but use 2 files".chars().for_each(|letter| {
            assert_eq!(press(&mut plan, Code::Char(letter)), None, "words approve nothing");
        });
        assert!(plan.rows(80, 20, true, Keyboard::Question).cursor.is_some());
        let feedback = Some("looks good, but use 2 files".to_owned());
        assert_eq!(press(&mut plan, Code::Enter), Some(Said::Answer(PlanAnswer::Revise { feedback })));
        assert_eq!(press(&mut plan, Code::Escape), Some(Said::Stop("looks good, but use 2 files".into())));
    }

    #[test]
    fn a_changed_plan_goes_with_the_yes_and_an_unchanged_one_does_not() {
        let mut plan = Plan::new("p".into(), "1. Rename it.", &[]);
        plan.rows(80, 20, true, Keyboard::Question);
        plan.shown();
        assert!(plan.change("  \n").is_err());
        plan.change("1. Rename it.\n").unwrap();
        assert_eq!(press(&mut plan, Code::Enter), yes(PermissionMode::Default, None));
        plan.change("1. Rename it.\n2. Test it.").unwrap();
        assert!(text(&plan.rows(80, 20, true, Keyboard::Question)).contains("changed by you"));
        let changed = Some("1. Rename it.\n2. Test it.");
        assert_eq!(press(&mut plan, Code::Char('2')), yes(PermissionMode::AcceptEdits, changed));
    }

    #[test]
    fn what_is_forbidden_is_not_offered() {
        let mut plan = Plan::new("p".into(), "1. Rename it.", &[PermissionMode::AcceptEdits]);
        let shown = text(&plan.rows(80, 20, true, Keyboard::Question));
        assert!(shown.contains("ask before each") && !shown.contains("without asking"), "{shown}");
        assert_eq!(press(&mut plan, Code::Char('2')), None);
        assert!(plan.is_writing());
        let mut plan = Plan::new("p".into(), "1. x", &[PermissionMode::AcceptEdits, PermissionMode::Default]);
        plan.rows(80, 20, true, Keyboard::Question);
        plan.shown();
        assert_eq!(press(&mut plan, Code::Enter), None, "nothing is left to say yes to");
    }
}
