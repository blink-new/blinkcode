//! Choosing a model: the page for it, and the level it thinks at.

use blinkcode_protocol::Effort;

use super::{App, draw::HIGH, keys::is};
use crate::{
    commands::Model,
    look::{
        frame::Place,
        models::{LEAST, Page, Row},
    },
    menu::Kind,
    screen::Screen,
    text,
};

impl App {
    /// The list behind `/model` is open.
    pub(super) fn is_choosing_model(&self) -> bool {
        self.menu.as_ref().is_some_and(|menu| menu.kind == Kind::Argument) && is("model", self.command_name())
    }

    /// By what is typed for it, which may be a short name.
    pub(super) fn model_known_as(&self, value: &str) -> Option<&Model> {
        self.models.iter().find(|choice| choice.value == value)?.model.as_ref()
    }

    /// `Kimi K3.2 Flash`, or what requests call it as long as nobody has said more.
    pub(super) fn model_title(&self, id: &str) -> String {
        let mut known = self.models.iter().filter_map(|choice| choice.model.as_ref());
        // Some providers have no other name for it than what requests call it.
        let named = known.find(|model| model.id == id).map(|model| &*model.name).filter(|name| *name != id);
        let name = named.unwrap_or_else(|| id.rsplit('/').next().unwrap_or(id));
        text::exact(name).into_owned()
    }

    fn marked_model(&self) -> Option<&Model> {
        self.model_known_as(&self.menu.as_ref()?.marked()?.label)
    }

    /// The level that this model would think at: the one chosen here, or that of the session.
    fn level_of(&self, model: &Model) -> Option<Effort> {
        [self.level, self.effort].into_iter().flatten().find(|level| model.efforts.contains(level))
    }

    /// The next level of the marked model, up or down.
    pub(super) fn next_level(&mut self, is_up: bool) {
        let Some(model) = self.marked_model() else { return };
        let levels = &model.efforts;
        let at = self.level_of(model).and_then(|level| levels.iter().position(|known| *known == level));
        let next = match (at, is_up) {
            (None, _) => levels.first(),
            (Some(at), true) => levels.get(at + 1),
            (Some(at), false) => at.checked_sub(1).and_then(|at| levels.get(at)),
        };
        if let Some(next) = next.copied() {
            self.level = Some(next);
        }
    }

    /// The level that was chosen for this model, when that changes something.
    pub(super) fn chosen_level(&mut self, value: &str) -> Option<Effort> {
        let level = self.level.take()?;
        let knows = self.model_known_as(value).is_some_and(|model| model.efforts.contains(&level));
        (knows && Some(level) != self.effort).then_some(level)
    }

    /// False when it isn't open, or has no room. Then the list stands at the prompt.
    pub(super) fn draw_models(&mut self, screen: &mut Screen, place: &Place, floor: usize) -> bool {
        self.places.has_models = false;
        let is_free = self.questions.is_empty() && self.panel.is_none() && !self.is_inline;
        let head = if screen.rows() >= HIGH { 4 } else { 0 };
        if !is_free || !self.is_choosing_model() || place.width < 40 || floor < head + LEAST + 3 {
            return false;
        }
        let bottom = self.draw_meter(screen, place, floor).saturating_sub(1);
        let top = self.draw_header(screen, place);
        let Some(menu) = &self.menu else { return false };
        let rows = menu.items.iter().map(|item| Row {
            value: &item.label,
            model: self.model_known_as(&item.label),
            is_in_use: self.is_in_use("model", &item.label),
        });
        let page = Page {
            rows: rows.collect(),
            selected: menu.selected,
            filter: &menu.query,
            tokens: self.meter.context,
            effort: self.marked_model().and_then(|model| self.level_of(model)),
            more_come: self.more_models_come,
        };
        screen.cursor = Some(page.draw(screen, place, top, bottom));
        self.places.has_models = true;
        (self.places.prompt, self.places.transcript) = ((0, 0, 0), (0, 0));
        self.places.spots.clear();
        true
    }
}
