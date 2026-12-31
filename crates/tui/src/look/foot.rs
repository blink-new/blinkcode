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

pub struct Foot<'a> {
    pub mode: Option<PermissionMode>,
    pub model: &'a str,
    pub effort: Option<Effort>,
    pub has_no_sandbox: bool,
    /// How many agents are at work.
    pub agents: usize,
    pub pull_request: Option<&'a PullRequest>,
    pub meter: &'a Meter,
    /// An agent has its own model, and nothing of it can be changed from here.
    pub can_change: bool,
}

impl Foot<'_> {
    pub fn draw(&self, screen: &mut Screen, place: &Place, row: usize) {
        let (left, areas) = self.left(place.width);
        for (cols, hit) in areas {
            screen.areas.push(Area::new(row, place.left + cols.start..place.left + cols.end, hit));
        }
        let right = self.meter.line(place.width.saturating_sub(left.width() + 3));
        let end = screen.put_line(place.left, row, place.right, &left);
        let start = (place.right.saturating_sub(right.width())).max(end + 1);
        screen.put_line(start, row, place.right, &right);
    }

    /// Everything but the meter, and what a click on each part does.
    fn left(&self, width: usize) -> (Line, Vec<(std::ops::Range<usize>, Hit)>) {
        let (mut line, mut areas) = (Line::default(), Vec::new());
        let mut put = |line: &mut Line, words: &str, style: Style, hit: Option<Hit>| {
            let from = line.width();
            line.push(words, style);
            areas.extend(hit.filter(|_| !words.is_empty()).map(|hit| (from..line.width(), hit)));
        };
        let list = |command| self.can_change.then_some(Hit::List(command));
        let mode = self.mode.map_or("", mode_name);
        put(&mut line, mode, self.mode.map_or(SOFT, mode_style), list("/mode "));
        line.push(GAP, TEXT);
        // An amount that is cut off is a wrong amount, so all others make room for it.
        let most = width.saturating_sub(self.meter.line(0).width() + 3);
        let model = text::exact(self.model);
        let model = text::shorten(&model, most.saturating_sub(line.width()));
        put(&mut line, &model, TEXT, list("/model "));
        let effort = self.effort.map(|effort| (effort_name(effort).to_owned(), SOFT));
        let walls = self.has_no_sandbox.then(|| ("no sandbox".to_owned(), SOFT));
        let agents = (self.agents > 0).then(|| (format::plural(self.agents, "agent", "agents"), TEXT));
        let pull = self.pull_request.map(in_short);
        let address = self.pull_request.map(|pull| Hit::Address(pull.url.clone()));
        let parts = [
            (" ", effort, list("/effort ")),
            (GAP, walls, None),
            (GAP, agents, Some(Hit::Agents)),
            (GAP, pull, address),
        ];
        for (gap, part, hit) in parts {
            let Some((words, style)) = part else { continue };
            if line.width() + gap.len() + words.len() <= most {
                line.push(gap, TEXT);
                put(&mut line, &words, style, hit);
            }
        }
        (line, areas)
    }
}

/// What matters most comes first: a check that failed doesn't get better by waiting.
fn in_short(pull: &PullRequest) -> (String, Style) {
    let (how, style) = match pull {
        PullRequest { failed: 1.., .. } => (format!(" {} failed", pull.failed), BAD),
        PullRequest { running: 1.., .. } => (format!(" {} running", pull.running), SOFT),
        PullRequest { passed: 1.., .. } => (" passed".to_owned(), GOOD),
        _ => (String::new(), SOFT),
    };
    (format!("#{}{how}", pull.number), style)
}

pub fn mode_name(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::Default => "Asks first",
        PermissionMode::AcceptEdits => "Edits freely",
        PermissionMode::Plan => "Plans only",
        PermissionMode::Auto => "Auto",
        PermissionMode::DontAsk => "Never asks",
        PermissionMode::Bypass => "No questions",
    }
}

fn mode_style(mode: PermissionMode) -> Style {
    match mode {
        PermissionMode::Bypass => BAD.bold(),
        _ => SOFT,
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
