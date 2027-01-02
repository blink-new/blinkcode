//! One way to choose, everywhere: rows with a mark, and the key that acts named on the row.

use crate::{
    look::signs,
    style::{ACCENT, Paper, SOFT, Style, TEXT},
    text::{self, Line},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub label: String,
    /// The key that takes this row without marking it first.
    pub key: &'static str,
}

impl Choice {
    pub fn new(label: impl Into<String>, key: &'static str) -> Self {
        Self { label: label.into(), key }
    }
}

fn style_of(armed: bool, is_marked: bool) -> Style {
    match (armed, is_marked) {
        (true, true) => TEXT.bold(),
        (true, false) => TEXT,
        (false, _) => SOFT,
    }
}

/// Draw the rows, with as many more between them as there is room for. While `armed` is false nothing can be
/// chosen, and it shows.
pub fn rows(choices: &[Choice], selected: usize, armed: bool, width: usize) -> Vec<Line> {
    let row = |(index, choice): (usize, &Choice)| {
        let is_marked = armed && index == selected;
        let style = style_of(armed, is_marked);
        let mut row = [Line::new(&text::shorten(&choice.label, width), style)];
        number(&mut row, index, is_marked);
        let [row] = row;
        row
    };
    choices.iter().enumerate().map(row).collect()
}

/// The same with every choice in full, on as many rows as it needs: for one that says itself what it allows.
pub fn whole_rows(choices: &[Choice], selected: usize, armed: bool, width: usize) -> Vec<Vec<Line>> {
    let none = Line::default();
    let row = |(index, choice): (usize, &Choice)| {
        let is_marked = armed && index == selected;
        let style = style_of(armed, is_marked);
        let mut rows = Vec::new();
        text::wrap(&Line::new(&choice.label, style), width, &none, &none, &mut rows);
        number(&mut rows, index, is_marked);
        rows
    };
    choices.iter().enumerate().map(row).collect()
}

/// `↑↓ move    enter choose    esc no`: how to answer, as soon as an answer counts. Parts that don't fit
/// are left out from the front, for the way out matters most.
pub fn keys(enter: &str, esc: &str, armed: bool, width: usize) -> Line {
    if armed {
        keys_of(&[("↑↓", "move"), ("enter", enter), ("esc", esc)], width)
    } else {
        Line::default()
    }
}

/// Who has the keyboard while something is asked. Words in the prompt keep it: no time that passes tells whether
/// somebody has ended a sentence or thinks about its next word, so only an arrow or a click goes to the question.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Keyboard {
    /// Nothing is written, so the question has it.
    #[default]
    Question,
    /// The question, since somebody went there. Esc goes back to the words.
    Lent,
    Words,
    /// Nothing is written now, but words were sent while this question stood there. Who has done that goes on writing.
    NextWords,
}

impl Keyboard {
    /// The next letter goes into the prompt.
    pub fn is_for_words(self) -> bool {
        matches!(self, Self::Words | Self::NextWords)
    }

    /// The row that says what the keys do at this moment. `sends` is what Enter does with the words, if anything.
    pub fn keys(self, (enter, esc): (&str, &str), sends: &str, armed: bool, width: usize) -> Line {
        match self {
            Self::Question => keys(enter, esc, armed, width),
            Self::Lent => keys(enter, "back", armed, width),
            Self::NextWords | Self::Words => {
                let enter = (self == Self::Words && !sends.is_empty()).then_some(("enter", sends));
                // At a question Esc is for the question, whatever stands in the prompt.
                let esc = (esc == STOP || esc.starts_with("no")).then_some(("esc", esc));
                // What nobody guesses goes last: how to answer, and then how to stop.
                let rows = [[enter, esc], [None, esc], [None, None]].map(|more| {
                    let parts: Vec<_> = [Some(("↑↓", "answer"))].into_iter().chain(more).flatten().collect();
                    keys_of(&parts, width)
                });
                let fits = rows.iter().position(|row| row.text.starts_with('↑'));
                rows.into_iter().nth(fits.unwrap_or(0)).unwrap_or_default()
            }
        }
    }
}

/// What Esc does wherever the main agent is at work, also at what it asks.
pub const STOP: &str = "stop";
/// What Enter does with the words while the agent waits for an answer.
pub const LATER: &str = "send after this";
/// Nothing: what stands there has the place of the prompt, and nobody sends words they can't see.
pub const NOTHING: &str = "";

/// Keys with what they do.
pub fn keys_of(parts: &[(&str, &str)], width: usize) -> Line {
    let mut line = Line::default();
    let wide = |(key, does): &(&str, &str)| text::width(key) + 1 + text::width(does) + 4;
    let first = (0..parts.len()).find(|at| parts[*at..].iter().map(wide).sum::<usize>() <= width + 4);
    for (key, does) in &parts[first.unwrap_or(parts.len())..] {
        line.push(if line.is_empty() { "" } else { "    " }, TEXT);
        line.push(key, ACCENT.bold());
        line.push(&format!(" {does}"), SOFT);
    }
    line
}

/// The same where not the first ones go when there is too little room, but those at these places, one after the other.
pub fn keys_without(parts: &[(&str, &str)], goes_first: &[usize], width: usize) -> Line {
    let mut left: Vec<usize> = (0..parts.len()).collect();
    for goes in std::iter::once(None).chain(goes_first.iter().map(Some)) {
        left.retain(|at| Some(at) != goes);
        let parts: Vec<_> = left.iter().map(|at| parts[*at]).collect();
        let whole = keys_of(&parts, usize::MAX / 2);
        if whole.width() <= width {
            return whole;
        }
    }
    keys_of(parts, width)
}

/// In the place of a question that has no room. Nobody can have read it, so it takes no answer but a no.
pub fn too_small(width: usize, height: usize, esc: &str) -> Vec<Line> {
    let none = Line::default();
    let mut out = Vec::new();
    text::wrap(&Line::new("Make the window larger to answer", TEXT.bold()), width, &none, &none, &mut out);
    out.push(keys_of(&[("esc", esc)], width));
    out.truncate(height.max(1));
    out
}

/// From this height on a card keeps a row free for its keys.
pub const FOR_KEYS: usize = 14;

/// That row at the foot of a card of `height` rows, when there is room for it, and where it is then.
pub fn end(out: &mut Vec<Line>, keys: Line, height: usize) -> Option<usize> {
    let has_room = out.len() + 2 <= height;
    has_room.then(|| {
        out.extend([Line::default(), keys]);
        out.len() - 1
    })
}

/// Give the rows of a choice its number at the left edge, and a band while Enter takes it.
pub fn number(rows: &mut [Line], at: usize, is_chosen: bool) {
    for (row, line) in rows.iter_mut().enumerate() {
        line.sign = (row == 0).then(|| signs::number(at, is_chosen));
        if is_chosen {
            line.fill = TEXT.on(Paper::Chosen);
        }
    }
}
