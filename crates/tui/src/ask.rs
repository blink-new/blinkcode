//! Questions the model asks: one after the other, with choices, or in the person's own words.

use blinkcode_protocol::event::Question;

use crate::{
    composer::Composer,
    input::{Code, Key},
    question::{Asker, Panel},
    style::{GOOD, SOFT, TEXT},
    text::{self, Line, wrap},
};

#[derive(Debug)]
pub struct Ask {
    pub request_id: String,
    pub agent: Option<Asker>,
    questions: Vec<Question>,
    /// Which question is on screen.
    at: usize,
    /// The marked row: a choice, or behind the last one the person's own words.
    selected: usize,
    /// For every question: the chosen rows, and the words.
    chosen: Vec<Vec<usize>>,
    words: Vec<Composer>,
}

impl Ask {
    pub fn new(request_id: String, agent: Option<Asker>, questions: Vec<Question>) -> Self {
        let count = questions.len();
        Self {
            request_id,
            agent,
            questions,
            at: 0,
            selected: 0,
            chosen: vec![Vec::new(); count],
            words: (0..count).map(|_| Composer::default()).collect(),
        }
    }

    fn own_words(&self) -> usize {
        self.questions.get(self.at).map_or(0, |question| question.options.len())
    }

    /// Returns the answers once the last question is answered.
    pub fn key(&mut self, key: Key) -> Option<Vec<String>> {
        let own_words = self.own_words();
        let is_plain = !(key.shift || key.alt || key.ctrl);
        let is_multi = self.questions.get(self.at).is_some_and(|question| question.multi_select);
        match key.code {
            Code::Up if self.selected < own_words || !self.words[self.at].go_row(false) => {
                self.selected = self.selected.saturating_sub(1);
            }
            Code::Down if self.selected < own_words => self.selected += 1,
            Code::Enter if is_plain => return self.enter(is_multi),
            Code::Char(' ') if is_multi && self.selected < own_words => self.toggle(),
            Code::Char(digit @ '1'..='9') if is_plain && self.selected < own_words => {
                let row = digit as usize - '1' as usize;
                if row < own_words {
                    self.selected = row;
                    if is_multi { self.toggle() } else { return self.enter(false) }
                } else {
                    self.write(key);
                }
            }
            Code::Tab => self.selected = (self.selected + 1) % (own_words + 1),
            _ => self.write(key),
        }
        None
    }

    /// Whoever types has something of their own to say.
    fn write(&mut self, key: Key) {
        let Some(words) = self.words.get_mut(self.at) else { return };
        if words.key(key) && matches!(key.code, Code::Char(_)) {
            self.selected = self.own_words();
        }
    }

    pub fn paste(&mut self, text: &str) {
        if let Some(words) = self.words.get_mut(self.at) {
            words.paste(text);
            self.selected = self.own_words();
        }
    }

    fn toggle(&mut self) {
        let chosen = &mut self.chosen[self.at];
        match chosen.iter().position(|row| *row == self.selected) {
            Some(at) => drop(chosen.remove(at)),
            None => chosen.push(self.selected),
        }
    }

    fn enter(&mut self, is_multi: bool) -> Option<Vec<String>> {
        let has_words = !self.words[self.at].is_blank();
        if self.selected == self.own_words() {
            // An empty line is no answer.
            if !has_words && !(is_multi && !self.chosen[self.at].is_empty()) {
                return None;
            }
        } else if !is_multi {
            self.chosen[self.at] = vec![self.selected];
        } else if self.chosen[self.at].is_empty() {
            self.toggle();
        }
        if !is_multi && self.selected == self.own_words() {
            self.chosen[self.at].clear();
        }
        self.at += 1;
        if self.at < self.questions.len() {
            self.selected = 0;
            return None;
        }
        self.at = self.questions.len() - 1;
        Some((0..self.questions.len()).map(|at| self.answer(at)).collect())
    }

    fn answer(&self, at: usize) -> String {
        let question = &self.questions[at];
        let mut chosen = self.chosen[at].clone();
        chosen.sort_unstable();
        let mut parts: Vec<String> = chosen
            .iter()
            .filter_map(|row| question.options.get(*row))
            .map(|option| option.label.clone())
            .collect();
        let words = self.words[at].full_text();
        if !words.trim().is_empty() && (parts.is_empty() || question.multi_select) {
            parts.push(words.trim().to_owned());
        }
        parts.join(", ")
    }

    /// One question back. False at the first one.
    pub fn back(&mut self) -> bool {
        let can = self.at > 0;
        self.at -= usize::from(can);
        self.selected = 0;
        can
    }

    pub fn rows(&mut self, width: usize, height: usize, armed: bool) -> Panel {
        let own_words = self.own_words();
        let Some(question) = self.questions.get(self.at) else { return Panel::default() };
        let mut head = Vec::new();
        let mut title = text::prose(&question.question).into_owned();
        if let Some(agent) = &self.agent {
            title = format!("{}: {title}", text::exact(&agent.name));
        }
        let none = Line::default();
        for line in title.trim().split('\n') {
            wrap(&Line::new(line, TEXT.bold()), width, &none, &none, &mut head);
        }
        if self.questions.len() > 1 {
            head.push(Line::new(&format!("Question {} of {}", self.at + 1, self.questions.len()), SOFT));
        }
        head.push(Line::default());

        // Every choice in full: what a person can't read they can't choose.
        let mut body = Vec::new();
        let mut starts = Vec::new();
        for (row, option) in question.options.iter().enumerate() {
            starts.push(body.len());
            let style = match (armed, row == self.selected) {
                (true, true) => TEXT.bold(),
                (true, false) => TEXT,
                (false, _) => SOFT,
            };
            let mut first = Line::new(&format!("{}  ", row + 1), SOFT);
            if question.multi_select {
                let is_chosen = self.chosen[self.at].contains(&row);
                first.push(if is_chosen { "✓ " } else { "○ " }, if is_chosen { GOOD } else { SOFT });
            }
            let rest = Line::new(&" ".repeat(first.width()), TEXT);
            wrap(
                &Line::new(&text::prose(&option.label).replace('\n', " "), style),
                width,
                &first,
                &rest,
                &mut body,
            );
            if !option.description.trim().is_empty() {
                let description = Line::new(&text::prose(&option.description).replace('\n', " "), SOFT);
                wrap(&description, width, &rest, &rest, &mut body);
            }
        }
        starts.push(body.len());
        let label = Line::new(&format!("{}  ", own_words + 1), SOFT);
        let indent = Line::new("   ", TEXT);
        let mut cursor = None;
        if self.words[self.at].is_empty() {
            let mut line = label;
            line.push("In your own words", if armed { TEXT } else { SOFT });
            if armed && self.selected == own_words {
                cursor = Some((3, body.len()));
            }
            body.push(line);
        } else {
            let rows = self.words[self.at].rows(width.saturating_sub(3).max(1));
            let (col, row) = self.words[self.at].place(&rows);
            if self.selected == own_words {
                cursor = Some((col + 3, body.len() + row));
            }
            for (at, row) in rows.iter().enumerate() {
                let mut line = if at == 0 { label.clone() } else { indent.clone() };
                line.push_line(&row.line);
                body.push(line);
            }
        }

        // The marked choice stays in view, whole.
        let room = height.saturating_sub(head.len()).max(1);
        let marked = starts[self.selected.min(own_words)];
        let end = starts.get(self.selected + 1).copied().unwrap_or(body.len());
        let skipped = end.saturating_sub(room).min(marked);
        let is_cut = body.len() > room;
        let mut rows = head;
        let above = rows.len();
        rows.extend(body.into_iter().skip(skipped).take(room));
        if is_cut && let Some(title) = rows.first_mut() {
            let hint = "↑↓ shows more";
            let spare = width.saturating_sub(title.width() + text::width(hint));
            if spare > 2 {
                title.push(&" ".repeat(spare), TEXT);
                title.push(hint, SOFT);
            }
        }
        let place = |row: usize| row.checked_sub(skipped).map(|row| row + above);
        Panel {
            rows,
            mark: armed.then(|| place(marked)).flatten(),
            cursor: cursor.and_then(|(col, row)| Some((col, place(row)?))),
        }
    }
}

#[cfg(test)]
mod tests {
    use blinkcode_protocol::event::QuestionOption;

    use super::*;

    fn question(options: &[&str], multi_select: bool) -> Question {
        let option =
            |label: &&str| QuestionOption { label: (*label).into(), description: format!("{label}: why") };
        Question {
            question: "Which database?".into(),
            header: "Database".into(),
            options: options.iter().map(option).collect(),
            multi_select,
        }
    }

    fn press(ask: &mut Ask, codes: &[Code]) -> Option<Vec<String>> {
        codes.iter().fold(None, |_, code| ask.key(Key::new(*code)))
    }

    fn shown(ask: &mut Ask, width: usize, height: usize) -> String {
        ask.rows(width, height, true).rows.iter().map(|row| format!("{}\n", row.text)).collect()
    }

    #[test]
    fn questions_are_answered_one_after_the_other() {
        let questions =
            vec![question(&["Postgres", "SQLite"], false), question(&["api", "web", "docs"], true)];
        let mut ask = Ask::new("q".into(), None, questions);
        assert!(shown(&mut ask, 60, 30).contains("Question 1 of 2"));
        assert_eq!(press(&mut ask, &[Code::Down, Code::Enter]), None);
        let answers =
            press(&mut ask, &[Code::Char(' '), Code::Down, Code::Down, Code::Char(' '), Code::Enter]);
        assert_eq!(answers.unwrap(), ["SQLite", "api, docs"]);
    }

    /// TUI-333
    #[test]
    fn own_words_are_kept_whole() {
        let mut ask = Ask::new("q".into(), None, vec![question(&["Postgres", "SQLite"], false)]);
        assert_eq!(
            press(&mut ask, &[Code::Down, Code::Down, Code::Enter]),
            None,
            "an empty line is no answer"
        );
        for letter in "neither, ".chars() {
            press(&mut ask, &[Code::Char(letter)]);
        }
        let long = "because it has to run in the browser ".repeat(11);
        ask.paste(&long);
        ask.key(Key { shift: true, ..Key::new(Code::Enter) });
        press(&mut ask, &[Code::Char('1')]);
        press(&mut ask, &[Code::Tab, Code::Down, Code::Down]);
        assert!(shown(&mut ask, 50, 40).contains("neither, because"));
        assert_eq!(press(&mut ask, &[Code::Enter]).unwrap(), [format!("neither, {}\n1", long)]);
    }

    /// TUI-334
    #[test]
    fn many_long_choices_scroll_and_the_marked_one_is_whole() {
        let long: Vec<String> =
            (0..20).map(|n| format!("choice {n} {} end{n}.", "word ".repeat(55))).collect();
        let labels: Vec<&str> = long.iter().map(String::as_str).collect();
        let mut ask = Ask::new("q".into(), None, vec![question(&labels, false)]);
        for number in 0..20 {
            let panel = ask.rows(76, 20, true);
            let text: String = panel.rows.iter().map(|row| format!("{}\n", row.text)).collect();
            assert!(panel.rows.len() <= 20 && text.contains(&format!("choice {number} ")), "{text}");
            assert!(text.contains(&format!("end{number}.")), "{text}");
            assert!(panel.rows[panel.mark.unwrap()].text.contains(&format!("choice {number} ")));
            press(&mut ask, &[Code::Down]);
        }
        assert!(shown(&mut ask, 76, 20).contains("In your own words"));
    }
}
