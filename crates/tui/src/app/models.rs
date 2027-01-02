//! Choosing a model: the page for it, and the level it thinks at.

use std::collections::HashSet;

use blinkcode_protocol::Effort;

use super::{App, draw::HIGH, keys::is};
use crate::{
    commands::{self, Model},
    fuzzy,
    look::{
        frame::Place,
        models::{LEAST, Page, Row},
    },
    menu::{Item, Kind},
    screen::Screen,
    text,
};

/// Whether somebody may have meant `name` with this word. In a short one nearly everything is a letter or two
/// away.
fn is_misspelled(word: &str, name: &str) -> bool {
    let length = word.chars().count();
    length > 3 && fuzzy::distance(word, name) * 4 <= length
}

impl App {
    /// The list behind `/model` is open.
    pub(super) fn is_choosing_model(&self) -> bool {
        self.menu.as_ref().is_some_and(|menu| menu.kind == Kind::Argument) && is("model", self.command_name())
    }

    /// A list is open that shows the models or what one of them can do.
    pub(crate) fn needs_models(&self) -> bool {
        let is_argument = self.menu.as_ref().is_some_and(|menu| menu.kind == Kind::Argument);
        is_argument && ["model", "effort"].iter().any(|name| is(name, self.command_name()))
    }

    /// The one in use has changed, and it stands first in the list.
    pub(super) fn models_again(&mut self) {
        if self.is_choosing_model() {
            self.list_again();
        }
    }

    /// By what is typed for it, which may be a short name.
    pub(super) fn model_known_as(&self, value: &str) -> Option<&Model> {
        self.models.iter().find(|choice| choice.value == value)?.model.as_ref()
    }

    /// The provider that names its models when this isn't one of them. Blink is never among them: what it doesn't
    /// have is refused by the engine, which knows the newest list.
    pub(super) fn who_does_not_list<'a>(&'a self, model: &'a str) -> Option<&'a str> {
        if self.more_models_come || self.model_known_as(model).is_some() {
            return None;
        }
        let of = |provider: &str| {
            let is_its = |choice: &commands::Choice| {
                choice.value.strip_prefix(provider).is_some_and(|rest| rest.starts_with(':'))
            };
            self.models.iter().any(is_its)
        };
        let has = |wanted: &str| self.models.iter().any(|choice| choice.value == wanted);
        if let Some((provider, _)) = model.split_once(':') {
            // Of any other provider, and of Blink, nobody here knows more than the engine.
            return of(provider).then_some(provider);
        }
        // A name without a provider is one of the provider the session began with, like the model in use.
        let in_use = |choice: &&commands::Choice| {
            choice.value.strip_suffix(&*self.model).is_some_and(|front| front.ends_with(':'))
        };
        let (provider, _) = self.models.iter().find(in_use)?.value.split_once(':')?;
        (!has(&self.model) && !has(&format!("{provider}:{model}"))).then_some(provider)
    }

    /// `Kimi K3.2 Flash`, or what requests call it as long as nobody has said more.
    pub(super) fn model_title(&self, id: &str) -> String {
        let mut known = self.models.iter().filter_map(|choice| choice.model.as_ref());
        // Some providers have no other name for it than what requests call it.
        let named = known.find(|model| model.id == id).map(|model| &*model.name).filter(|name| *name != id);
        let name = named.unwrap_or_else(|| id.rsplit('/').next().unwrap_or(id));
        text::exact(name).into_owned()
    }

    /// How many there are, each counted once.
    fn known_models(&self) -> usize {
        let ids = self
            .models
            .iter()
            .map(|choice| choice.model.as_ref().map_or(choice.value.as_str(), |model| model.id.as_str()));
        ids.collect::<HashSet<_>>().len()
    }

    fn marked_model(&self) -> Option<&Model> {
        self.model_known_as(&self.menu.as_ref()?.marked()?.label)
    }

    /// The level that this model would think at: the one chosen here, or that of the session.
    fn level_of(&self, model: &Model) -> Option<Effort> {
        [self.level, self.effort].into_iter().flatten().find(|level| model.efforts.contains(level))
    }

    /// Whether the model can think as it does by itself: the session has no level, or none that it knows.
    fn has_own_level(&self, model: &Model) -> bool {
        self.effort.is_none_or(|level| !model.efforts.contains(&level))
    }

    /// The next level of the marked model, up or down, round and round.
    pub(super) fn next_level(&mut self, is_up: bool) {
        let Some(model) = self.marked_model().filter(|model| !model.efforts.is_empty()) else { return };
        let own = self.has_own_level(model).then_some(None);
        let round: Vec<Option<Effort>> =
            own.into_iter().chain(model.efforts.iter().copied().map(Some)).collect();
        let now = self.level_of(model);
        let at = round.iter().position(|level| *level == now).unwrap_or(0);
        let step = if is_up { 1 } else { round.len() - 1 };
        self.level = round[(at + step) % round.len()];
    }

    /// Those to show, by their place in `all`. Without words the person's own, then the ones used lately and the
    /// recommended ones; with words every one that has them all. There the person's own go first as well, then those
    /// with a word that begins like that, and each in the order of the whole list: the best known first, then the
    /// newest.
    pub(super) fn models_that_fit(&self, query: &str, all: &[Item]) -> Vec<usize> {
        let model = |item: &Item| self.model_known_as(&item.label);
        let is_own = |item: &Item| model(item).is_some_and(|model| model.is_own);
        if query.trim().is_empty() {
            let is_known = |item: &Item| {
                self.is_in_use("model", &item.label) || model(item).is_some_and(|model| model.is_known)
            };
            let is_recommended = |item: &Item| model(item).is_some_and(|model| !model.good_for.is_empty());
            let is_first = |item: &Item| is_own(item) || is_known(item) || is_recommended(item);
            // Nobody knows which are good among those of a server of one's own.
            let has_recommended = all.iter().any(is_recommended);
            let mut first: Vec<usize> =
                (0..all.len()).filter(|at| !has_recommended || is_first(&all[*at])).collect();
            first.sort_by_key(|at| (!is_own(&all[*at]), has_recommended && !is_known(&all[*at])));
            return first;
        }
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let sought = |item: &Item| {
            let (name, provider) = model(item).map_or(("", ""), |model| (&model.name, &model.provider));
            format!("{} {name} {provider}", item.sought()).to_lowercase()
        };
        let of = |fits: &dyn Fn(&str, &str) -> bool| -> Vec<usize> {
            let has_all = |item: &Item| {
                let sought = sought(item);
                words.iter().all(|word| fits(word, &sought))
            };
            (0..all.len()).filter(|at| has_all(&all[*at])).collect()
        };
        let mut found = of(&|word, sought| sought.contains(word));
        if !found.is_empty() {
            // "work" stands in "fireworks", too, and nobody means that.
            let begins = |word: &String, sought: &str| {
                sought.match_indices(word).any(|(at, _)| !sought[..at].ends_with(char::is_alphanumeric))
            };
            found.sort_by_cached_key(|at| {
                let item = &all[*at];
                let sought = sought(item);
                (!is_own(item), !words.iter().all(|word| begins(word, &sought)))
            });
            return found;
        }
        // A letter may be wrong, missing or in the wrong place. Letters that only happen to stand somewhere in
        // a name mean nothing, and Enter would take it.
        of(&|word, sought| {
            let mut parts = sought.split(|letter: char| !letter.is_alphanumeric());
            sought.contains(word) || parts.any(|part| is_misspelled(word, part))
        })
    }

    /// After a key that moved the cursor or cut something out of what is looked for.
    pub(super) fn search_again(&mut self) {
        let Some((kind, from)) = self.menu.as_ref().map(|menu| (menu.kind, menu.from)) else { return };
        // Ctrl+_ can take the command away as well.
        let before = self.draft.text().get(..from);
        if before.is_none_or(|before| kind == Kind::Argument && self.argument_start(before) != Some(from)) {
            self.menu = None;
            return;
        }
        self.draft.hold_behind(from);
        let query = self.draft.text()[from..].to_owned();
        if self.menu.as_ref().is_some_and(|menu| menu.query != query) {
            self.search(query);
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
        let is_free = self.list_has_keyboard() && self.panel.is_none() && !self.is_inline;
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
            cursor: self.draft.cursor().saturating_sub(menu.from),
            hidden: if menu.query.is_empty() {
                self.known_models().saturating_sub(menu.items.len())
            } else {
                0
            },
            tokens: self.meter.context,
            effort: self.marked_model().and_then(|model| self.level_of(model)),
            has_own_level: self.marked_model().is_none_or(|model| self.has_own_level(model)),
            more_come: self.more_models_come,
            pays_in: self.pays_in,
        };
        screen.cursor = Some(page.draw(screen, place, top, bottom));
        self.places.has_models = true;
        (self.places.prompt, self.places.transcript) = ((0, 0, 0), (0, 0));
        self.places.spots.clear();
        true
    }
}
