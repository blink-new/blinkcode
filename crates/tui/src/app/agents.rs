//! The keys on the page of `/agents`.

use super::{again::Again, *};
use crate::{
    agent_form::{AgentForm, Chosen, Part, Step},
    agents_page::{AgentOf, AgentOrder, AgentsNow, AgentsPage},
};

const TITLE: &str = "Agents";

impl App {
    /// The agents that can be started. A page that is open already goes on with them.
    pub fn show_kinds(&mut self, now: AgentsNow) {
        self.know_agents(&now);
        if let Some(Page { about: About::Agents(agents), .. }) = &mut self.page {
            agents.take(now);
        } else {
            self.open_page(Page::new(TITLE, About::Agents(Box::new(AgentsPage::new(now)))));
        }
    }

    /// The list behind `@` has those of this moment, too.
    fn know_agents(&mut self, now: &AgentsNow) {
        let counts = |is_ours: bool| {
            let rows = now.rows.iter().filter(|row| row.problem.is_none());
            let rows = rows.filter(|row| (row.whose == AgentOf::BuiltIn) == is_ours);
            rows.map(|row| (row.name.clone(), row.about.clone())).collect()
        };
        self.set_kinds([counts(false), counts(true)]);
    }

    /// Says whether the key was for this page.
    pub(super) fn agents_page_key(&mut self, key: Key) -> bool {
        let is_one_press = !(key.repeat || key.burst);
        let Some(Page { about: About::Agents(agents), .. }) = &self.page else { return false };
        if agents.form.is_some() {
            return self.form_key(key, is_one_press);
        }
        if key.code == Code::Escape {
            let Some(page) = &mut self.page else { return false };
            let About::Agents(agents) = &mut page.about else { return false };
            let Some(at) = agents.back() else { return false };
            page.begin();
            page.selected = at;
            return true;
        }
        match key.code {
            Code::Char(letter) if is_one_press && !(key.ctrl || key.alt) => self.agents_letter(letter),
            _ => false,
        }
    }

    fn agents_letter(&mut self, letter: char) -> bool {
        let Some(page) = &mut self.page else { return false };
        let About::Agents(agents) = &mut page.about else { return false };
        let row = agents.at_hand(page.selected).cloned();
        let file = row.as_ref().and_then(|row| row.at.clone());
        agents.problem = None;
        match (letter, row, file) {
            ('n', ..) => {
                agents.form = Some(Box::new(AgentForm::new(agents.folders.clone(), agents.names(), None)))
            }
            ('e', Some(row), Some(_)) => match AgentForm::of(&row) {
                Some(form) => agents.form = Some(Box::new(form)),
                None => return true,
            },
            ('c', Some(row), _) if row.copy.is_some() => {
                agents.form =
                    Some(Box::new(AgentForm::new(agents.folders.clone(), agents.names(), row.copy)));
            }
            ('o', _, Some(file)) => {
                // What somebody wrote there is on the page afterwards.
                self.effects.extend([Effect::EditFile(file.path), Effect::Kinds]);
                return true;
            }
            ('d', Some(row), Some(file)) if file.text.is_some() => {
                let again = Again::DeleteAgent(file.path);
                if self.is_second(&again) {
                    self.effects.push(Effect::ChangeAgents(AgentOrder::Delete(Box::new(row))));
                } else {
                    let file = row.file.unwrap_or_default();
                    self.ask_again(again, &format!("d again deletes {}", crate::text::exact(&file)));
                }
                return true;
            }
            ('u', ..) => {
                let last = agents.removed.last().cloned().map(Box::new);
                self.effects.extend(last.map(AgentOrder::PutBack).map(Effect::ChangeAgents));
                return true;
            }
            _ => return false,
        }
        self.form_moved(0);
        true
    }

    /// Something else stands on the form now, and this row of it is marked.
    fn form_moved(&mut self, row: usize) {
        let Some(page) = &mut self.page else { return };
        let About::Agents(agents) = &page.about else { return };
        agents.form.as_ref().map_or(TITLE, |form| form.title()).clone_into(&mut page.title);
        page.begin();
        page.selected = row;
        page.quiet = Quiet::default();
    }

    fn form_key(&mut self, key: Key, is_one_press: bool) -> bool {
        let Some(page) = &mut self.page else { return false };
        let selected = page.selected;
        let About::Agents(agents) = &mut page.about else { return false };
        let Some(form) = &mut agents.form else { return false };
        let is_enter = key.code == Code::Enter && !(key.shift || key.alt || key.ctrl);
        match (form.step, key.code) {
            (Step::Parts | Step::Begin, Code::Escape) => {
                let is_changed = form.is_changed();
                if is_changed && !self.is_second(&Again::DropAgent) {
                    self.ask_again(Again::DropAgent, "esc again throws away what you wrote");
                    return true;
                }
                let Some(Page { about: About::Agents(agents), .. }) = &mut self.page else { return true };
                agents.form = None;
                self.form_moved(0);
            }
            (step, Code::Escape) => {
                let row = form.back().unwrap_or(0);
                if step == Step::Drafting {
                    // An empty one ends the one before, and nothing else.
                    self.commands.push(Command::Draft { question: String::new() });
                }
                self.form_moved(row);
            }
            // A paste that comes as keys has lines, too.
            (Step::Words(Part::Prompt | Part::Wish), Code::Enter) if is_enter && key.burst => {
                form.text.type_text("\n")
            }
            (Step::Words(Part::Wish), Code::Enter) if is_enter => {
                if is_one_press && let Some(Chosen::Draft(question)) = form.asks() {
                    self.commands.push(Command::Draft { question });
                    self.form_moved(0);
                }
            }
            (Step::Words(_), Code::Enter) if is_enter => {
                if is_one_press {
                    let row = form.back().unwrap_or(0);
                    self.form_moved(row);
                }
            }
            (Step::Words(Part::Prompt | Part::Wish), Code::Up | Code::Down) => {
                form.text.go_row(key.code == Code::Down);
            }
            (Step::Words(Part::Prompt | Part::Wish), _) => drop(form.text.key(key)),
            (Step::Words(_), _) => {
                // These are one line.
                if key.code != Code::Enter && !(key.ctrl && key.code == Code::Char('j')) {
                    form.text.key(key);
                }
            }
            (Step::Model, Code::Enter) => {
                if is_one_press {
                    self.form_does(selected);
                }
            }
            (Step::Model, Code::Up | Code::Down | Code::PageUp | Code::PageDown) => return false,
            (Step::Model, _) => {
                form.text.key(key);
                page.begin();
            }
            (Step::Parts | Step::Begin | Step::Drafting | Step::Tools, _) => return false,
        }
        true
    }

    /// The model has answered to the sentence of a new agent, or the error says why there is no answer.
    pub(super) fn agent_drafted(&mut self, question: &str, answer: Result<&str, &str>) {
        let Some(Page { about: About::Agents(agents), .. }) = &mut self.page else { return };
        if agents.form.as_mut().is_some_and(|form| form.drafted(question, answer)) {
            self.form_moved(0);
        }
    }

    /// A paste while a part is written. Only what it is told has more than one line.
    pub(super) fn paste_in_form(&mut self, text: &str) -> bool {
        let Some(page) = self.page.as_mut().filter(|_| self.questions.is_empty()) else { return false };
        let About::Agents(agents) = &mut page.about else { return false };
        let Some(form) = agents.form.as_mut().filter(|form| form.is_writing()) else { return false };
        if matches!(form.step, Step::Words(Part::Prompt | Part::Wish)) {
            form.text.type_text(&text.replace("\r\n", "\n").replace('\r', "\n"));
        } else {
            form.text.type_text(&text.split_whitespace().collect::<Vec<_>>().join(" "));
        }
        true
    }

    /// Enter on a row of the page.
    pub(super) fn agents_enter(&mut self, at: usize) {
        let Some(page) = &mut self.page else { return };
        let About::Agents(agents) = &mut page.about else { return };
        if agents.form.is_some() {
            return self.form_does(at);
        }
        agents.choose(at);
        page.begin();
    }

    fn form_does(&mut self, at: usize) {
        let Some(Page { about: About::Agents(agents), .. }) = &mut self.page else { return };
        let Some(form) = &mut agents.form else { return };
        let before = form.step;
        match form.choose(at, &self.models) {
            Some(Chosen::Order(order)) => self.effects.push(Effect::ChangeAgents(*order)),
            Some(Chosen::Step) if form.step != before => {
                let row = form.row_of(before);
                self.form_moved(row);
            }
            _ => {}
        }
    }

    /// What came of an order, and the agents as they are now.
    pub fn agents_changed(&mut self, order: AgentOrder, now: AgentsNow, result: Result<(), String>) {
        self.know_agents(&now);
        let Some(page) = &mut self.page else { return };
        let About::Agents(agents) = &mut page.about else { return };
        agents.take(now);
        // Something else can stand under the mark now, so it is read again before a key does something to it.
        page.quiet = Quiet::default();
        if let Err(why) = result {
            match &mut agents.form {
                Some(form) => form.problem = Some(why),
                None => agents.problem = Some(why),
            }
            page.scroll = 0;
            return;
        }
        agents.problem = None;
        let file = match order {
            AgentOrder::Add { file, .. } => Some(file),
            AgentOrder::Change { row, .. } => row.at.map(|file| file.path),
            AgentOrder::PutBack(row) => {
                agents.removed.retain(|removed| *removed != *row);
                row.at.map(|file| file.path)
            }
            AgentOrder::Delete(row) => {
                agents.back();
                agents.removed.push(*row);
                None
            }
        };
        agents.form = None;
        let row = file.and_then(|file| agents.place_of(&file)).unwrap_or(page.selected);
        self.form_moved(row);
    }
}
