//! The last line: what it may do, what it runs on, and what that costs. Each part can be clicked.

use blinkcode_protocol::{Effort, PermissionMode};

use super::{frame::Place, signs::GAP};
use crate::{
    app::PullRequest,
    areas::{Area, Hit},
    format,
    meter::Meter,
    screen::Screen,
    style::{BAD, GOOD, SOFT, Style, TEXT},
    text::{self, Line},
};

/// From this width on the tokens and the budget keep their place, and names make room for them.
const ROOM_FOR_ALL: usize = 44;
/// Room for both, without the word that says what the tokens are.
const BRIEF: usize = 33;
/// Below this width everything stands closer together, so that the model has a place.
const TIGHT: usize = 60;

pub struct Foot<'a> {
    pub mode: Option<PermissionMode>,
    pub model: String,
    pub effort: Option<Effort>,
    pub sandbox: Option<bool>,
    /// How many agents are at work.
    pub agents: usize,
    pub pull_request: Option<&'a PullRequest>,
    pub meter: &'a Meter,
    /// What was spent, for those who want to see it all the time.
    pub has_cost: bool,
    /// An agent has its own model, and nothing of it can be changed from here.
    pub can_change: bool,
}

impl Foot<'_> {
    /// Under the text, so that the column of the signs stays free.
    pub fn draw(&self, screen: &mut Screen, place: &Place, row: usize) {
        let (left, areas) = self.left(place.width);
        for (cols, hit) in areas {
            screen.areas.push(Area::new(row, place.left + cols.start..place.left + cols.end, hit));
        }
        let right = self.meter(place.width, place.width.saturating_sub(left.width() + GAP.len()));
        let end = screen.put_line(place.left, row, place.right, &left);
        let start = (place.right.saturating_sub(right.width())).max(end + 1);
        screen.put_line(start, row, place.right, &right);
    }

    fn meter(&self, width: usize, room: usize) -> Line {
        let tight = self.meter.tight(self.has_cost);
        if (ROOM_FOR_ALL..TIGHT).contains(&width) && tight.width() <= room {
            tight
        } else {
            self.meter.line(room, self.has_cost)
        }
    }

    /// Everything but the meter, and what a click on each part does.
    fn left(&self, width: usize) -> (Line, Vec<(std::ops::Range<usize>, Hit)>) {
        let list = |command| self.can_change.then_some(Hit::List(command));
        let is_tight = width < TIGHT;
        let wide = if is_tight { 2 } else { GAP.len() + 1 };
        let model = text::exact(if is_tight { without_maker(&self.model) } else { &self.model });
        let address = self.pull_request.map(|pull| Hit::Address(pull.url.clone()));
        let words = |words: &str, style: Style| Some((words.to_owned(), style));
        // As they stand from left to right, each with how much it matters.
        let parts = [
            (1, 0, words(&model, TEXT), list("/model ")),
            (2, 2, self.effort.and_then(|effort| words(effort_name(effort), SOFT)), list("/effort ")),
            (0, wide, self.mode.and_then(|mode| words(mode_name(mode), SOFT)), list("/mode ")),
            (
                3,
                wide,
                self.sandbox.map(|holds| (if holds { "Sandbox" } else { "No sandbox" }.to_owned(), SOFT)),
                None,
            ),
            (4, wide, self.agents(), Some(Hit::Agents)),
            (5, wide, self.pull_request.map(in_short), address),
        ];
        // An amount that is cut off is a wrong amount, so all others make room for it.
        let meter = self.meter(width, if width < ROOM_FOR_ALL { 0 } else { BRIEF });
        let mut room = width.saturating_sub(meter.width() + GAP.len());
        let mut fits = [false; 6];
        for matters in 0..parts.len() {
            for (at, (_, gap, part, _)) in parts.iter().enumerate().filter(|(_, part)| part.0 == matters) {
                let needs = part.as_ref().map_or(usize::MAX, |(words, _)| text::width(words) + gap);
                // How long it thinks says nothing without who does.
                if needs <= room && (at != 1 || fits[0]) {
                    (fits[at], room) = (true, room - needs);
                }
            }
        }
        let (mut line, mut areas) = (Line::default(), Vec::new());
        for ((_, gap, part, hit), _) in parts.into_iter().zip(fits).filter(|(_, fits)| *fits) {
            line.push(&" ".repeat(if line.is_empty() { 0 } else { gap }), TEXT);
            let from = line.width();
            let (words, style) = part.unwrap_or_default();
            line.push(&words, style);
            areas.extend(hit.map(|hit| (from..line.width(), hit)));
        }
        (line, areas)
    }

    fn agents(&self) -> Option<(String, Style)> {
        (self.agents > 0).then(|| (format::plural(self.agents, "agent", "agents"), TEXT))
    }
}

/// `V4.1 Flash`: its maker is what one knows best. A name of two words stays whole.
fn without_maker(name: &str) -> &str {
    name.split_once(' ').filter(|(_, rest)| rest.contains(' ')).map_or(name, |(_, rest)| rest)
}

/// What matters most comes first: a check that failed doesn't get better by waiting.
pub fn in_short(pull: &PullRequest) -> (String, Style) {
    let (how, style) = match pull {
        PullRequest { failed: 1.., .. } => (format!(" {} failed", pull.failed), BAD),
        PullRequest { running: 1.., .. } => (format!(" {} running", pull.running), SOFT),
        PullRequest { passed: 1.., .. } => (" passed".to_owned(), GOOD),
        _ => (String::new(), SOFT),
    };
    (format!("#{}{how}", pull.number), style)
}

/// The names that people know. None of them is an alarm: the person has chosen it.
pub fn mode_name(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::Default => "Ask first",
        PermissionMode::AcceptEdits => "Accept edits",
        PermissionMode::Plan => "Plan mode",
        PermissionMode::Auto => "Auto mode",
        PermissionMode::DontAsk => "Allowed only",
        PermissionMode::Bypass => "Full access",
    }
}

pub fn effort_name(effort: Effort) -> &'static str {
    match effort {
        Effort::Off => "no thinking",
        Effort::Minimal => "minimal",
        Effort::Low => "low",
        Effort::Medium => "medium",
        Effort::High => "high",
        Effort::Xhigh => "extra high",
        Effort::Max => "max",
    }
}
