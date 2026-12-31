//! Questions the model asks, as one form: with choices, or in the person's own words. Several of them
//! have a tab each, can be answered in any order and changed again, and are sent together.

use blinkcode_protocol::event::Question;

use crate::{
    areas::{Area, Hit},
    choices,
    composer::Composer,
    input::{Code, Key},
    look::signs,
    question::{Asker, Panel},
    style::{SOFT, TEXT, WARN},
    text::{self, Line, wrap},
};

/// Rows of one answer on the page that shows all of them.
const LONGEST: usize = 4;

#[derive(Debug)]
pub struct Ask {
    pub request_id: String,
    pub agent: Option<Asker>,
    questions: Vec<Question>,
    /// Which question is on screen. Behind the last of several is the page with all answers.
    at: usize,
    /// For every question the marked row: a choice, or behind the last one the person's own words.
    /// On the page with all answers a question, or behind the last one the row that sends them.
    marked: Vec<usize>,
    /// For every question: the chosen rows, and the words.
    chosen: Vec<Vec<usize>>,
    words: Vec<Composer>,
    /// The page with all answers was there long enough to be read.
    pub may_send: bool,
    /// Esc was pressed once with something to lose.
    is_leaving: bool,
}

/// What a key did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Done {
    /// All answers, in the order of the questions.
    Send(Vec<String>),
    /// Nothing is sent.
    Leave,
    /// Another key like this one leaves, and what was written is gone.
    Warn,
}

impl Ask {
    pub fn new(request_id: String, agent: Option<Asker>, questions: Vec<Question>) -> Self {
        let count = questions.len();
        let mut marked = vec![0; count + 1];
        marked[count] = count;
        Self {
            request_id,
            agent,
            questions,
            at: 0,
            marked,
            chosen: vec![Vec::new(); count],
            words: (0..count).map(|_| Composer::default()).collect(),
            may_send: false,
            is_leaving: false,
        }
    }

    fn is_form(&self) -> bool {
        self.questions.len() > 1
    }

    /// The page with all answers is on screen. It has to be seen before they are sent.
    pub fn is_last_page(&self) -> bool {
        self.at == self.questions.len()
    }

    /// The row behind the last one that is chosen: own words, or sending.
    fn last(&self) -> usize {
        self.questions.get(self.at).map_or(self.questions.len(), |question| question.options.len())
    }

    fn mark(&self) -> usize {
        self.marked[self.at]
    }

    fn is_writing(&self) -> bool {
        !self.is_last_page() && self.mark() == self.last()
    }

    fn is_multi(&self) -> bool {
        self.questions.get(self.at).is_some_and(|question| question.multi_select)
    }

    fn is_answered(&self, at: usize) -> bool {
        !self.chosen[at].is_empty() || !self.words[at].is_blank()
    }

    /// Returns something once the person is done with it.
    pub fn key(&mut self, key: Key) -> Option<Done> {
        let is_plain = !(key.shift || key.alt || key.ctrl);
        if key.code == Code::Escape {
            let loses = (0..self.questions.len()).any(|at| self.is_answered(at));
            let is_sure = std::mem::replace(&mut self.is_leaving, true);
            return Some(if loses && !is_sure { Done::Warn } else { Done::Leave });
        }
        self.is_leaving = false;
        let last = self.last();
        match key.code {
            Code::Left if is_plain && self.is_form() && self.is_at_edge(false) => self.go(false),
            Code::Right if is_plain && self.is_form() && self.is_at_edge(true) => self.go(true),
            Code::Tab if self.is_form() => self.go(!key.shift),
            Code::Tab => self.marked[self.at] = (self.mark() + 1) % (last + 1),
            Code::Up if !self.is_writing() || !self.words[self.at].go_row(false) => {
                self.marked[self.at] = self.mark().saturating_sub(1);
            }
            Code::Down if self.mark() < last => self.marked[self.at] += 1,
            Code::Enter if key.is_alone() => return self.enter(),
            Code::Char(' ') if key.is_alone() && self.is_multi() && !self.is_writing() => {
                self.toggle(self.mark());
            }
            // Held down, it was meant for the question before.
            Code::Char('1'..='9') if key.repeat && !self.is_writing() => {}
            Code::Char(digit @ '1'..='9') if key.is_alone() && !self.is_writing() => {
                let row = digit as usize - '1' as usize;
                if row < last || self.is_last_page() && row == last {
                    return self.choose(row);
                }
                self.write(key);
            }
            _ => self.write(key),
        }
        None
    }

    /// The cursor has nowhere to go in this direction, so the key means the next question.
    fn is_at_edge(&self, forward: bool) -> bool {
        let Some(words) = self.words.get(self.at).filter(|_| self.is_writing()) else { return true };
        words.cursor() == if forward { words.text().len() } else { 0 }
    }

    /// One question on or back. Nothing that was chosen or written changes by that.
    fn go(&mut self, forward: bool) {
        self.at = if forward { (self.at + 1).min(self.questions.len()) } else { self.at.saturating_sub(1) };
    }

    /// Whoever types has something of their own to say.
    fn write(&mut self, key: Key) {
        let last = self.last();
        let Some(words) = self.words.get_mut(self.at) else { return };
        if words.key(key) && matches!(key.code, Code::Char(_)) {
            self.marked[self.at] = last;
        }
    }

    pub fn paste(&mut self, text: &str) {
        self.is_leaving = false;
        let last = self.last();
        if let Some(words) = self.words.get_mut(self.at) {
            words.paste(text);
            self.marked[self.at] = last;
        }
    }

    fn toggle(&mut self, row: usize) {
        let chosen = &mut self.chosen[self.at];
        match chosen.iter().position(|at| *at == row) {
            Some(at) => drop(chosen.remove(at)),
            None => chosen.push(row),
        }
    }

    /// A row that was named or clicked: chosen at once, or opened on the last page.
    pub fn choose(&mut self, row: usize) -> Option<Done> {
        self.is_leaving = false;
        self.marked[self.at] = row.min(self.last());
        if self.is_multi() && row < self.last() {
            self.toggle(row);
            return None;
        }
        if self.is_writing() { None } else { self.enter() }
    }

    /// Would this row send the answers?
    pub fn sends(&self, row: usize) -> bool {
        self.is_last_page() && row >= self.questions.len()
    }

    /// Question number `at`, or behind the last one the page with all answers.
    pub fn open(&mut self, at: usize) {
        self.is_leaving = false;
        self.at = at.min(self.questions.len());
    }

    fn enter(&mut self) -> Option<Done> {
        let (row, count) = (self.mark(), self.questions.len());
        if self.is_last_page() {
            if row < count {
                self.at = row;
                return None;
            }
            return Some(Done::Send((0..count).map(|at| self.answer(at)).collect()));
        }
        if self.is_writing() {
            // An empty line is no answer.
            if !self.is_answered(self.at) || self.words[self.at].is_blank() && !self.is_multi() {
                return None;
            }
            if !self.is_multi() {
                self.chosen[self.at].clear();
            }
        } else if !self.is_multi() {
            self.chosen[self.at] = vec![row];
        } else if self.chosen[self.at].is_empty() {
            self.toggle(row);
        }
        if !self.is_form() {
            return Some(Done::Send(vec![self.answer(0)]));
        }
        // The next one that has no answer, wherever it is, and then the page with all of them.
        let mut open = (self.at + 1..count).chain(0..self.at).filter(|at| !self.is_answered(*at));
        self.at = open.next().unwrap_or(count);
        None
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

    pub fn rows(&mut self, width: usize, height: usize, armed: bool) -> Panel {
        let mut areas = Vec::new();
        let mut head = Vec::new();
        if self.is_form() {
            head.push(self.tabs(width, &mut areas));
            head.push(Line::default());
        }
        let mut title = match self.questions.get(self.at) {
            Some(question) => text::prose(&question.question).into_owned(),
            None => "Your answers".to_owned(),
        };
        if let Some(agent) = &self.agent {
            title = format!("{}: {title}", text::exact(&agent.name));
        }
        let none = Line::default();
        for line in title.trim().split('\n') {
            wrap(&Line::new(line, TEXT.bold()), width, &none, &none, &mut head);
        }
        // However long the question is, its answers stay in reach.
        head.truncate(height.saturating_sub(4).max(1));
        head.push(Line::default());

        let mut body = Body::default();
        let mut cursor = None;
        if self.is_last_page() {
            self.all_answers(width, armed, &mut body);
        } else {
            cursor = self.choices(width, armed, &mut body);
        }

        // The marked row stays in view, whole.
        let keys = if height >= choices::FOR_KEYS { 2 } else { 0 };
        let room = height.saturating_sub(head.len() + keys).max(1);
        let marked = body.starts[self.mark()];
        let end = body.starts.get(self.mark() + 1).copied().unwrap_or(body.rows.len());
        let skipped = end.saturating_sub(room).min(marked);
        let is_cut = body.rows.len() > room;
        let mut rows = head;
        let above = rows.len();
        let count = body.rows.len();
        rows.extend(body.rows.into_iter().skip(skipped).take(room));
        if is_cut && let Some(title) = rows.first_mut() {
            let hint = "↑↓ shows more";
            let spare = width.saturating_sub(title.width() + text::width(hint));
            if spare > 2 {
                title.push(&" ".repeat(spare), TEXT);
                title.push(hint, SOFT);
            }
        }
        for (choice, start) in body.starts.iter().enumerate() {
            let end = body.starts.get(choice + 1).copied().unwrap_or(count);
            let shown = (*start).max(skipped)..end.min(skipped + room);
            areas.extend(shown.map(|row| Area {
                row: row - skipped + above,
                cols: 0..width,
                hit: Hit::Choice(choice),
            }));
        }
        // The row that sends looks ready only once a key does it.
        let waits = self.is_last_page() && self.mark() == self.questions.len() && !self.may_send;
        let enter =
            if self.is_last_page() && self.mark() == self.questions.len() { "send" } else { "choose" };
        choices::end(&mut rows, choices::keys(enter, "no answer", armed && !waits, width), height);
        let place = |row: usize| row.checked_sub(skipped).map(|row| row + above);
        Panel {
            rows,
            mark: (armed && !waits).then(|| place(marked)).flatten(),
            cursor: cursor.and_then(|(col, row)| Some((col, place(row)?))),
            areas,
        }
    }

    /// `✓ Database   ○ Style   ○ Tests   Send`, with shorter names or only numbers where there is
    /// no room for that.
    fn tabs(&self, width: usize, areas: &mut Vec<Area>) -> Line {
        let name = |at: usize, longest: usize| {
            let header = text::prose(self.questions[at].header.trim()).replace('\n', " ");
            let number = (at + 1).to_string();
            if header.is_empty() || longest == 0 {
                number
            } else {
                text::shorten(&header, longest).into_owned()
            }
        };
        let count = self.questions.len();
        let needs = |longest: usize| {
            (0..count).map(|at| text::width(&name(at, longest)) + 5).sum::<usize>() + "Send".len()
        };
        let longest = [16, 10, 6, 0].into_iter().find(|longest| needs(*longest) <= width);
        // In the smallest windows there are signs and numbers only: `✓1 ○2 ○3 ›`.
        let is_tiny = longest.is_none();
        let (longest, gap, send) =
            (longest.unwrap_or(0), if is_tiny { " " } else { "   " }, if is_tiny { "›" } else { "Send" });
        let mut line = Line::default();
        for at in 0..=count {
            let start = line.width();
            let style = if at == self.at { TEXT.bold().underline() } else { SOFT };
            if at < count {
                let (sign, color) = if self.is_answered(at) { signs::DONE } else { signs::TO_DO };
                line.push(sign, color);
                line.push(if is_tiny { "" } else { " " }, TEXT);
                line.push(&name(at, longest), style);
            } else {
                line.push(send, style);
            }
            areas.push(Area { row: 0, cols: start..line.width(), hit: Hit::Tab(at) });
            if at < count {
                line.push(gap, TEXT);
            }
        }
        line
    }

    /// Every choice in full: what a person can't read they can't choose. Gives the place of the
    /// cursor in the person's own words.
    fn choices(&mut self, width: usize, armed: bool, body: &mut Body) -> Option<(usize, usize)> {
        let (mark, last) = (self.mark(), self.last());
        let question = &self.questions[self.at];
        for (row, option) in question.options.iter().enumerate() {
            body.starts.push(body.rows.len());
            let is_chosen = self.chosen[self.at].contains(&row);
            let style = match (armed, row == mark) {
                (true, true) => TEXT.bold(),
                (true, false) => TEXT,
                (false, _) => SOFT,
            };
            let mut first = Line::default();
            if question.multi_select || self.questions.len() > 1 {
                let (sign, color) = if is_chosen { signs::DONE } else { signs::TO_DO };
                first.push(&format!("{sign} "), color);
            }
            let rest = Line::new(&" ".repeat(first.width()), TEXT);
            let label = Line::new(&text::prose(&option.label).replace('\n', " "), style);
            let start = body.rows.len();
            wrap(&label, width, &first, &rest, &mut body.rows);
            if !option.description.trim().is_empty() {
                let description = Line::new(&text::prose(&option.description).replace('\n', " "), SOFT);
                wrap(&description, width, &rest, &rest, &mut body.rows);
            }
            choices::number(&mut body.rows[start..], row, armed && row == mark);
        }
        body.starts.push(body.rows.len());
        let start = body.rows.len();
        let words = &mut self.words[self.at];
        if words.is_empty() {
            body.rows.push(Line::new("In your own words", if armed { TEXT } else { SOFT }));
            choices::number(&mut body.rows[start..], last, armed && mark == last);
            return (armed && mark == last).then_some((0, start));
        }
        let rows = words.rows(width);
        let (col, row) = words.place(&rows);
        let cursor = (mark == last).then_some((col, start + row));
        body.rows.extend(rows.into_iter().map(|row| row.line));
        choices::number(&mut body.rows[start..], last, armed && mark == last);
        cursor
    }

    /// Each question with its answer, and the row that sends them all.
    fn all_answers(&self, width: usize, armed: bool, body: &mut Body) {
        let count = self.questions.len();
        let style = |row: usize| match (armed, row == self.mark()) {
            (true, true) => TEXT.bold(),
            (true, false) => TEXT,
            (false, _) => SOFT,
        };
        let mut open = 0;
        for (at, question) in self.questions.iter().enumerate() {
            body.starts.push(body.rows.len());
            let start = body.rows.len();
            let is_marked = armed && at == self.mark();
            let name = if question.header.trim().is_empty() { &question.question } else { &question.header };
            let name = text::prose(name.trim()).replace('\n', " ");
            body.rows.push(Line::new(&text::shorten(&name, width), style(at)));
            let indent = Line::default();
            let answer = self.answer(at);
            if answer.is_empty() {
                open += 1;
                body.rows.push(Line::new("no answer yet", WARN));
                choices::number(&mut body.rows[start..], at, is_marked);
                continue;
            }
            let mut rows = Vec::new();
            for line in text::prose(&answer).split('\n') {
                wrap(&Line::new(line, SOFT), width, &indent, &indent, &mut rows);
            }
            if rows.len() > LONGEST {
                rows.truncate(LONGEST - 1);
                rows.push(Line::new("…", SOFT));
            }
            body.rows.extend(rows);
            choices::number(&mut body.rows[start..], at, is_marked);
        }
        let start = body.rows.len();
        body.starts.push(start);
        let label = if open == 0 {
            "Send these answers".to_owned()
        } else {
            format!("Send them, {open} without an answer")
        };
        let style = if self.may_send { style(count) } else { SOFT };
        let is_marked = armed && self.may_send && self.mark() == count;
        let line = Line::new(&text::shorten(&label, width.saturating_sub(8)), style);
        body.rows.push(line);
        choices::number(&mut body.rows[start..], count, is_marked);
    }
}

/// The rows below the title, and where each choice begins in them.
#[derive(Default)]
struct Body {
    rows: Vec<Line>,
    starts: Vec<usize>,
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
        match codes.iter().fold(None, |_, code| ask.key(Key::new(*code))) {
            Some(Done::Send(answers)) => Some(answers),
            other => {
                assert_eq!(other, None);
                None
            }
        }
    }

    fn form() -> Ask {
        let mut questions = vec![
            question(&["Postgres", "SQLite"], false),
            question(&["Round", "Square"], false),
            question(&["api", "web", "docs"], true),
        ];
        questions[1].header = "Style".into();
        questions[2].header = "Tests".into();
        Ask::new("q".into(), None, questions)
    }

    fn shown(ask: &mut Ask, width: usize, height: usize) -> String {
        ask.rows(width, height, true).rows.iter().map(|row| format!("{}\n", row.text)).collect()
    }

    /// The second is answered first, the first one is changed afterwards, and all go together.
    #[test]
    fn a_form_is_answered_in_any_order_and_sent_once() {
        let mut ask = form();
        assert!(shown(&mut ask, 80, 30).starts_with("○ Database   ○ Style   ○ Tests   Send\n"));
        press(&mut ask, &[Code::Right, Code::Char('2')]);
        assert!(shown(&mut ask, 80, 30).contains("api"), "the next one that is open");
        press(&mut ask, &[Code::Char(' '), Code::Down, Code::Down, Code::Char(' '), Code::Enter]);
        assert!(shown(&mut ask, 80, 30).starts_with("○ Database   ✓ Style   ✓ Tests"), "and then the first");
        press(&mut ask, &[Code::Enter]);
        assert!(ask.is_last_page());
        let all = shown(&mut ask, 80, 30);
        for part in ["Postgres", "Square", "api, docs", "Send these answers"] {
            assert!(all.contains(part), "{part} is missing in\n{all}");
        }
        // Looking at the others again changes nothing, and choosing again does.
        press(
            &mut ask,
            &[Code::Left, Code::Left, Code::Left, Code::Right, Code::Left, Code::Down, Code::Enter],
        );
        assert!(ask.is_last_page());
        let answers = press(&mut ask, &[Code::Enter]).unwrap();
        assert_eq!(answers, ["SQLite", "Square", "api, docs"]);
    }

    /// Moving never costs a word, and the arrows move in a text first.
    #[test]
    fn words_stay_while_somebody_moves_about() {
        let mut ask = form();
        "neither".chars().for_each(|letter| drop(press(&mut ask, &[Code::Char(letter)])));
        press(&mut ask, &[Code::Left, Code::Left]);
        assert!(shown(&mut ask, 80, 30).contains("Which database?") && ask.at == 0);
        press(&mut ask, &[Code::Right, Code::Right, Code::Right]);
        assert_eq!(ask.at, 1, "behind the last letter it is the next question");
        press(&mut ask, &[Code::Left]);
        assert!(shown(&mut ask, 80, 30).contains("neither"));
        assert!(ask.is_answered(0), "and they count as the answer");
        assert_eq!(ask.key(Key::new(Code::Escape)), Some(Done::Warn));
        assert!(shown(&mut ask, 80, 30).contains("neither"));
        assert_eq!(ask.key(Key::new(Code::Escape)), Some(Done::Leave));
        assert_eq!(form().key(Key::new(Code::Escape)), Some(Done::Leave), "with nothing to lose");
    }

    #[test]
    fn a_form_fits_small_windows_and_a_click_finds_its_row() {
        let options: Vec<String> =
            (1..=4).map(|n| format!("answer {n} {}", "with many words ".repeat(5))).collect();
        let options: Vec<&str> = options.iter().map(String::as_str).collect();
        for (width, height) in [(76, 16), (36, 16), (36, 9), (20, 7)] {
            let mut ask = Ask::new("q".into(), None, (0..4).map(|_| question(&options, false)).collect());
            for page in 0..=4 {
                ask.open(page);
                ask.may_send = true;
                press(&mut ask, &[Code::Up; 4]);
                for row in 0..=4 {
                    let panel = ask.rows(width, height, true);
                    assert!(panel.rows.len() <= height, "{width}x{height}: {}", panel.rows.len());
                    assert!(panel.rows.iter().all(|line| line.width() <= width), "{width}x{height}");
                    let mark = panel.mark.unwrap();
                    let under = panel.areas.iter().find(|area| area.row == mark && area.cols.contains(&5));
                    assert_eq!(under.unwrap().hit, Hit::Choice(row), "{width}x{height} page {page}");
                    press(&mut ask, &[Code::Down]);
                }
            }
        }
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
