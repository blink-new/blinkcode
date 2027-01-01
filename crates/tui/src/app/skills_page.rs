//! `/skills`: the skills and commands of the person. Typing finds one, and Enter puts it into the prompt.

use std::cmp::Reverse;

use super::*;
use crate::{
    fuzzy::{self, Nearness},
    page::Sheet,
    search,
    transcript::one_line,
};

/// Between a name and what it is for.
const GAP: usize = 3;

impl App {
    pub(super) fn show_skills(&mut self) {
        self.open_page(Page::new("Skills", About::Skills(Composer::default())));
    }

    /// Those that fit what is typed: by their names, then by what they are for, where that begins with it first, and
    /// then those that have each of the words somewhere.
    fn skills_found(&self, filter: &Composer) -> Vec<&CustomCommand> {
        let text = filter.full_text();
        let words: Vec<&str> = text.split_whitespace().collect();
        let wanted = search::query(&words.join(" "));
        let fits = |custom: &CustomCommand| {
            // A name has signs where somebody types spaces.
            let near = fuzzy::nearness(&words.concat(), &custom.name);
            let near = near.filter(|near| *near > Nearness::Scattered);
            let has =
                |word| [&custom.name, &custom.description].iter().any(|text| search::contains(text, word));
            let at = match near {
                Some(_) => 0,
                None => search::word_at(&custom.description, &wanted)
                    .or_else(|| wanted.split(' ').all(has).then_some(usize::MAX))?,
            };
            Some((Reverse(near), at))
        };
        let mut found: Vec<_> =
            self.custom.iter().filter_map(|custom| Some((fits(custom)?, custom))).collect();
        if !words.is_empty() {
            found.sort_by_key(|(fit, _)| *fit);
        }
        found.into_iter().map(|(_, custom)| custom).collect()
    }

    /// One row for each, because people have hundreds.
    pub(super) fn skills_sheet(&self, filter: &Composer, width: usize) -> Sheet {
        if self.custom.is_empty() {
            // Right after the start they may not have been read yet. Then they come a moment later.
            let none = "None yet. A skill is a folder with a SKILL.md in ~/.claude/skills or .claude/skills.";
            let (mut rows, indent) = (Vec::new(), Line::default());
            text::wrap(&Line::new(none, SOFT), width, &indent, &indent, &mut rows);
            return Sheet { rows, ..Sheet::default() };
        }
        let found = self.skills_found(filter);
        let name = |custom: &CustomCommand| text::exact(&format!("/{}", custom.name)).into_owned();
        // Of all of them, so that nothing moves aside while somebody types.
        let widest = self.custom.iter().map(|custom| text::width(&name(custom))).max().unwrap_or(0);
        let widest = widest.min(width / 2);
        let row = |custom: &&CustomCommand| {
            let mut line = Line::new(&text::shorten(&name(custom), widest), TEXT);
            line.push(&" ".repeat((widest + GAP).saturating_sub(line.width())), TEXT);
            let what = text::exact(&one_line(&custom.description)).into_owned();
            line.push(&text::shorten(&what, width.saturating_sub(widest + GAP)), SOFT);
            line
        };
        let all = self.custom.len();
        let aside = if filter.is_empty() { all.to_string() } else { format!("{} of {all}", found.len()) };
        if found.is_empty() {
            return Sheet { rows: vec![Line::new("No skill fits", SOFT)], aside, ..Sheet::default() };
        }
        let rows: Vec<Line> = found.iter().map(row).collect();
        Sheet { choices: (0..rows.len()).collect(), rows, aside, enter: "use", ..Sheet::default() }
    }

    /// What is typed finds a skill, and Enter takes the marked one. Says whether the key was for that.
    pub(super) fn skills_key(&mut self, key: Key) -> bool {
        let Some(page) = &mut self.page else { return false };
        let About::Skills(filter) = &mut page.about else { return false };
        match key.code {
            Code::Enter if key.repeat || key.burst => {}
            Code::Enter => {
                let at = page.selected;
                self.take_skill(at);
            }
            Code::Escape | Code::Up | Code::Down | Code::PageUp | Code::PageDown => return false,
            Code::Home | Code::End if filter.is_empty() => return false,
            _ => {
                filter.key(key);
                page.begin();
            }
        }
        true
    }

    /// Into the prompt, where words for it can follow.
    pub(super) fn take_skill(&mut self, at: usize) {
        let Some(Page { about: About::Skills(filter), .. }) = &self.page else { return };
        let Some(name) = self.skills_found(filter).get(at).map(|custom| custom.name.clone()) else { return };
        self.page = None;
        self.type_command(&format!("/{name} "));
    }

    /// Behind the title, which ends at `from`.
    pub(super) fn draw_skill_filter(
        &self,
        screen: &mut Screen,
        (from, right): (usize, usize),
        row: usize,
        filter: &mut Composer,
    ) {
        let rows = filter.rows(right.saturating_sub(from + 1).max(1));
        let (col, at) = filter.place(&rows);
        if filter.is_empty() {
            screen.put(from, row, right, "Type to search", SOFT);
        } else {
            screen.put_line(from, row, right, &rows[at].line);
        }
        screen.cursor = Some(((from + col).min(screen.cols() - 1), row));
    }
}
