//! The first thing a person sees: what this is, where it is, and what it may do.

use super::{
    frame::{self, Place, put_sign},
    signs::{self, GAP},
};
use crate::{
    screen::Screen,
    style::{SOFT, TEXT},
    text::{self, Line},
};

pub struct Start<'a> {
    pub folder: &'a str,
    pub branch: Option<&'a str>,
    pub model: &'a str,
    pub price: Option<&'a str>,
    /// What commands may do.
    pub safety: Option<&'a str>,
    /// What the project brings and may not run yet.
    pub held: Option<String>,
    pub can_undo: bool,
    /// Things to try first.
    pub ideas: &'a [String],
}

impl Start<'_> {
    /// At the lower end of `height` rows, next to the prompt.
    pub fn draw(&self, screen: &mut Screen, place: &Place, height: usize) {
        let rows = self.rows(place.width);
        let top = height.saturating_sub(rows.len());
        for (at, line) in rows.iter().take(height).enumerate() {
            screen.put_line(place.left, top + at, place.right, line);
        }
        put_sign(screen, place, top, signs::OURS);
    }

    fn rows(&self, width: usize) -> Vec<Line> {
        let mut title = Line::new("Blink Code", TEXT.bold());
        title.push(&format!("   {}", env!("CARGO_PKG_VERSION")), SOFT);
        let mut rows = vec![title];
        let mut place_line = Line::new(&text::exact(self.folder), TEXT);
        if let Some(branch) = self.branch {
            place_line.push(GAP, TEXT);
            place_line.push(&text::exact(branch), SOFT);
        }
        rows.push(place_line);
        rows.push(Line::default());
        let mut fact = |name: &str, value: &str, note: Option<&str>| {
            let mut line = Line::new(&text::exact(value), TEXT);
            if let Some(note) = note {
                line.push(GAP, TEXT);
                line.push(&text::exact(note), SOFT);
            }
            frame::fact(name, SOFT, &line, width, &mut rows);
        };
        fact("Model", self.model, self.price);
        if let Some(safety) = self.safety {
            fact("Sandbox", safety, None);
        }
        if let Some(held) = &self.held {
            fact("Trust", held, None);
        }
        if self.can_undo {
            fact("Undo", "/undo takes back changes to files, also those a command made", None);
        }
        for (index, idea) in self.ideas.iter().enumerate() {
            fact(if index == 0 { "Try" } else { "" }, idea, None);
        }
        rows.push(Line::default());
        rows.push(Line::new("Screen reader? Start with --plain", SOFT));
        rows
    }
}
