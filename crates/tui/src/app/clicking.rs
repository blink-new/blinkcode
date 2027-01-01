//! The mouse chooses what the keys can choose.

use super::*;
use crate::{areas::Hit, commands, find::Find, input::Mouse};

/// Two presses this close together are one gesture, and not a second thought.
const DOUBLE_MS: u64 = 400;

/// The answer that was clicked last, and when. A second click on it means yes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Clicked {
    /// The question it belongs to.
    id: String,
    choice: usize,
    at: u64,
}

impl App {
    /// The button goes down somewhere. Lists and the model's own questions act at once. What allows
    /// something needs a second click on the same answer, so that a stray one allows nothing.
    pub(super) fn click(&mut self, mouse: Mouse) -> bool {
        let area = self.places.areas.iter().rev().find(|area| area.covers(mouse.col, mouse.row));
        let Some(hit) = area.map(|area| area.hit.clone()) else { return false };
        match hit {
            Hit::Choice(choice) if self.has_page() => self.click_on_page(choice),
            Hit::Choice(choice) => self.click_choice(choice),
            Hit::Tab(at) => {
                if let Some(ask) = self.questions.asked() {
                    ask.open(at);
                }
            }
            Hit::Item(at) => {
                if let Some(menu) = &mut self.menu {
                    menu.mark(at);
                    self.menu_key(Key::new(Code::Enter));
                }
            }
            Hit::Agent(id) => {
                self.agent_list = None;
                self.show_agent(Some(id));
            }
            Hit::Agents => self.open_agents(),
            Hit::Key(key) => self.known_key(key),
            Hit::Address(address) => self.effects.push(Effect::Open(address)),
            Hit::Call(item) => self.open_call(item, Find::default()),
            Hit::Newest => self.transcript.go_to_end(),
            Hit::Undo => self.commands.push(Command::PlanRewind { to_event: None }),
            Hit::List(command) if self.questions.is_empty() => self.type_command(command),
            Hit::Run(command) if self.questions.is_empty() => {
                self.is_answering = true;
                self.carry_out(commands::read(command));
            }
            Hit::Run(_) | Hit::List(_) => {}
        }
        true
    }

    fn click_choice(&mut self, choice: usize) {
        let enter = Key::new(Code::Enter);
        if self.questions.is_empty() {
            if !self.panel_is_armed() || !self.is_second_click("panel", choice) {
                if let Some(panel) = &mut self.panel {
                    panel.selected = choice;
                }
                return;
            }
            return self.take_panel(choice);
        }
        if !self.questions.takes_clicks() {
            return;
        }
        self.questions.has_words = !self.draft.is_blank();
        self.questions.lend(self.now);
        let is_new = self.questions.is_last_page_new();
        if let Some(ask) = self.questions.asked() {
            let done = if is_new && ask.sends(choice) { None } else { ask.choose(choice) };
            return self.asked_and_done(done);
        }
        let id = self.questions.id().unwrap_or_default().to_owned();
        if let Some(plan) = self.questions.planned() {
            // The line to write in, or a yes.
            if plan.mark(choice) && self.is_second_click(&id, choice) {
                self.plan_key(enter);
            }
        } else if let Some(card) = self.questions.secret() {
            // Opening the field gives nothing away. The value itself takes a second click.
            let is_typing = card.is_typing();
            if card.mark(choice) && (!is_typing || self.is_second_click(&id, choice)) {
                let said = self.questions.secret().and_then(SecretCard::take);
                self.secret_said(said);
            }
        } else if self.questions.mark(choice) && self.is_second_click(&id, choice) {
            self.question_key(enter);
        }
    }

    fn is_second_click(&mut self, id: &str, choice: usize) -> bool {
        let before = self.clicked.replace(Clicked { id: id.to_owned(), choice, at: self.now });
        let is_same = |before: &Clicked| before.id == id && before.choice == choice;
        match before.filter(is_same) {
            Some(before) if self.now.saturating_sub(before.at) > DOUBLE_MS => {
                // It is taken, so nothing is left to be said about it.
                (self.clicked, self.said) = (None, None);
                true
            }
            before => {
                // A third one shortly after still counts from the first.
                self.clicked = before.or(self.clicked.take());
                self.say("Click it once more, or press enter");
                false
            }
        }
    }

    /// The pointer moves without a button.
    pub(super) fn hover(&mut self, mouse: Mouse) {
        self.pointer = Some((mouse.col, mouse.row));
    }

    /// Show what a click would act on.
    pub(super) fn draw_pointer(&self, screen: &mut Screen) {
        let Some((col, row)) = self.pointer else { return };
        if let Some(area) = self.places.areas.iter().rev().find(|area| area.covers(col, row)) {
            screen.highlight(area.cols.start, row, area.cols.end, Paper::Selected);
        } else if self.can_open(col, row) {
            screen.highlight(self.places.left, row, self.places.left + self.places.width, Paper::Selected);
        }
    }
}
