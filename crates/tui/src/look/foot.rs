//! The last line: what it may do, what it runs on, and what that costs. Each part can be clicked.

use blinkcode_protocol::{Effort, PermissionMode};

use super::{frame::Place, signs::GAP};
use crate::{
    app::PullRequest,
    areas::{Area, Hit},
    format,
    input::{Code, Key},
    meter::Meter,
    screen::Screen,
    style::{ACCENT, BAD, GOOD, Ink, ROSE, SOFT, Style, TEXT},
    text::{self, Line},
};

/// From this width on the tokens and the budget keep their place, and names make room for them.
const ROOM_FOR_ALL: usize = 44;
/// Room for both, without the word that says what the tokens are.
const BRIEF: usize = 33;
/// `12%`, the least that says how full the window is.
const LEAST_METER: usize = 4;
/// Less of a name than this says nothing.
const LEAST_MODEL: usize = 8;
/// Below this width everything stands closer together, so that the model has a place.
const TIGHT: usize = 60;
/// From this width on, in a window of 100 columns, nothing has to be short.
const WIDE: usize = 84;

pub struct Foot<'a> {
    pub mode: Option<PermissionMode>,
    pub model: String,
    pub effort: Option<Effort>,
    /// How much is shown of the work, when that isn't the usual.
    pub view: Option<&'static str>,
    /// Nothing holds the commands. That they are held is the usual thing, and not worth a word.
    pub has_no_walls: bool,
    /// How many agents are at work.
    pub agents: usize,
    /// And how many commands go on in the background.
    pub commands: usize,
    pub pull_request: Option<&'a PullRequest>,
    pub meter: &'a Meter,
    /// What was spent, for those who want to see it all the time.
    pub has_cost: bool,
    /// It stands below the large name otherwise.
    pub has_model: bool,
    /// Nothing was said yet, so there is room for how to change the mode.
    pub is_start: bool,
    /// The keys that change the mode and show the agents, when there are some.
    pub mode_key: Option<String>,
    pub agents_key: Option<String>,
    /// An agent has its own model, and nothing of it can be changed from here.
    pub can_change: bool,
}

/// The row, and what a click on its parts does.
type Left = (Line, Vec<(std::ops::Range<usize>, Hit)>);

impl Foot<'_> {
    /// Under the text, so that the column of the signs stays free.
    pub fn draw(&self, screen: &mut Screen, place: &Place, row: usize) {
        let (left, areas) = self.left(place.width);
        for (cols, hit) in areas {
            screen.areas.push(Area::new(row, place.left + cols.start..place.left + cols.end, hit));
        }
        let right = self.meter(place.width, place.width.saturating_sub(left.width() + 2));
        let end = screen.put_line(place.left, row, place.right, &left);
        let start = (place.right.saturating_sub(right.width())).max(end + 1);
        // How full the conversation is opens what fills it. What an agent holds has no page.
        let context = self.meter.width_of_context(&right);
        if self.can_change && context > 0 {
            screen.areas.push(Area::new(row, start..start + context, Hit::Run("/context")));
        }
        screen.put_line(start, row, place.right, &right);
    }

    fn meter(&self, width: usize, room: usize) -> Line {
        let tight = self.meter.tight(self.has_cost);
        if (ROOM_FOR_ALL..TIGHT).contains(&width) && tight.width() <= room {
            tight
        } else {
            self.meter.line(room, self.has_cost, width >= WIDE)
        }
    }

    /// Everything but the meter, and what a click on each part does. It stands closer together when only that leaves
    /// room for how long the model thinks.
    fn left(&self, width: usize) -> Left {
        let (left, has_effort) = self.arranged(width, width < TIGHT);
        if has_effort || width < TIGHT {
            return left;
        }
        let (close, has_effort) = self.arranged(width, true);
        if has_effort { close } else { left }
    }

    /// Whether how long the model thinks has found a place, or needs none.
    fn arranged(&self, width: usize, is_tight: bool) -> (Left, bool) {
        let list = |command| self.can_change.then_some(Hit::List(command));
        let next_mode = Key { shift: true, ..Key::new(Code::Tab) };
        let wide = if is_tight { 2 } else { GAP.len() + 1 };
        let before_meter = if is_tight && width >= TIGHT { 2 } else { GAP.len() };
        // An amount that is cut off is a wrong amount, so all others make room for it.
        let meter = self.meter(width, if width < ROOM_FOR_ALL { 0 } else { BRIEF });
        let mut room = width.saturating_sub(meter.width() + before_meter);
        let mode = self.mode.map(mode_label);
        // Every name begins with what it is, so one that is too long loses its end, and takes no room from the rest:
        // how many are at work, and how full the window is.
        let beside_mode = room.saturating_sub(mode.as_ref().map_or(0, |(name, _)| text::width(name) + wide));
        let model = text::exact(&self.model);
        let is_whole = text::width(&model) <= beside_mode && width >= ROOM_FOR_ALL;
        let agents = self.agents().map_or(0, |(agents, _)| text::width(&agents) + wide);
        let least = if width < ROOM_FOR_ALL { LEAST_METER } else { 0 };
        // Where there is no room for the agents as well, how full the window is still keeps its place.
        let rooms = [agents + least, least].map(|taken| beside_mode.saturating_sub(taken));
        let model = match rooms.into_iter().find(|room| *room >= LEAST_MODEL) {
            Some(room) if !is_whole => text::shorten(&model, room).into_owned().into(),
            _ => model,
        };
        let address = self.pull_request.map(|pull| Hit::Address(pull.url.clone()));
        let words = |words: &str, style: Style| Some((words.to_owned(), style));
        // As they stand from left to right, each with how much it matters.
        let parts = [
            (1, 0, words(&model, TEXT).filter(|_| self.has_model), list("/model ")),
            (
                2,
                2,
                self.effort
                    .filter(|_| self.has_model)
                    .and_then(|effort| words(&effort_beside(effort, width >= WIDE), SOFT)),
                list("/effort "),
            ),
            (0, wide, mode, list("/mode ")),
            (
                3,
                1,
                self.mode
                    .filter(|_| self.is_start && self.can_change)
                    .and(self.mode_key.as_ref())
                    .and_then(|key| words(&format!("({key} change)"), SOFT)),
                Some(Hit::Key(next_mode)),
            ),
            (4, wide, words("No sandbox", SOFT).filter(|_| self.has_no_walls), None),
            (8, wide, self.view.and_then(|view| words(view, SOFT)), list("/view ")),
            (5, wide, self.agents(), Some(Hit::Agents)),
            (
                7,
                1,
                self.agents_key
                    .as_ref()
                    .filter(|_| self.agents + self.commands > 0)
                    .and_then(|key| words(&format!("({key})"), SOFT)),
                Some(Hit::Agents),
            ),
            (6, wide, self.pull_request.map(in_short), address),
        ];
        let mut fits = [false; 9];
        for matters in 0..parts.len() {
            for (at, (_, gap, part, _)) in parts.iter().enumerate().filter(|(_, part)| part.0 == matters) {
                let needs = part.as_ref().map_or(usize::MAX, |(words, _)| text::width(words) + gap);
                // How long it thinks says nothing without who does, and a key nothing without what it is for.
                if needs <= room && (at != 1 || fits[0]) && (at != 3 || fits[2]) && (at != 7 || fits[6]) {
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
        let has_effort = fits[1] || self.effort.is_none() || !self.has_model;
        ((line, areas), has_effort)
    }

    fn agents(&self) -> Option<(String, Style)> {
        let count = |count: usize, one, many| (count > 0).then(|| format::plural(count, one, many));
        let both = [count(self.agents, "agent", "agents"), count(self.commands, "command", "commands")];
        let both: Vec<String> = both.into_iter().flatten().collect();
        (!both.is_empty()).then(|| (both.join(", "), TEXT))
    }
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

/// The mark works without color. Two cells keep all six names on the same edge.
fn mode_label(mode: PermissionMode) -> (String, Style) {
    let (mark, style) = match mode {
        PermissionMode::Default => ("?", SOFT),
        PermissionMode::AcceptEdits => ("+", GOOD),
        PermissionMode::Plan => ("=", Style::ink(Ink::Type)),
        PermissionMode::Auto => ("▸", ACCENT),
        PermissionMode::DontAsk => ("✓", TEXT),
        PermissionMode::Bypass => ("▸▸", ROSE),
    };
    (format!("{mark:<2} {} on", mode_name(mode)), style)
}

/// The names that people know.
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

/// Beside the name of a model. `low` alone is for who knows it already, and `off` alone would say something else.
pub fn effort_beside(effort: Effort, has_room: bool) -> String {
    let name = effort_name(effort);
    if has_room || effort == Effort::Off { format!("thinking {name}") } else { name.to_owned() }
}

/// As it is typed after `/effort`.
pub fn effort_name(effort: Effort) -> &'static str {
    match effort {
        Effort::Off => "off",
        Effort::Minimal => "minimal",
        Effort::Low => "low",
        Effort::Medium => "medium",
        Effort::High => "high",
        Effort::Xhigh => "xhigh",
        Effort::Max => "max",
    }
}
