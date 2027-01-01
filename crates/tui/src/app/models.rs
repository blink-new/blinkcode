//! Choosing a model: the page for it, and the level it thinks at.

use std::collections::{HashMap, HashSet};

use blinkcode_protocol::Effort;

use super::{App, Effect, keys::is};
use crate::{
    commands::{self, Model},
    fuzzy,
    input::{Code, Key},
    look::{
        frame::Place,
        models::{LEAST, Page, Row, Scroll},
    },
    menu::{Item, Kind},
    screen::Screen,
    text,
};

/// Whoever types this finds the models that have a faster way.
const FASTER: &str = "fast";
/// What `Enter` opens in place of the older models of a maker.
const OLDER: &str = "older models of ";
const FAVORITES: &str = "Favorites";
const LATELY: &str = "Used lately";
const RECOMMENDED: &str = "Recommended";
const YOURS: &str = "Your models";

/// What the page of models remembers while it is open.
#[derive(Debug, Default)]
pub(super) struct ModelList {
    /// The makers whose older models are shown.
    open: HashSet<String>,
    /// By the ids of models with a faster way: whether that one stands in their row.
    is_fast: HashMap<String, bool>,
    scroll: Scroll,
}

/// The head a model stands under among all of them. Nobody says who made those that the person has picked for the list:
/// they chose the order as well.
fn maker_of(model: Option<&Model>) -> &str {
    match model {
        Some(model) if model.is_own => &model.provider,
        Some(model) if !model.maker.is_empty() => &model.maker,
        _ => YOURS,
    }
}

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

    /// How full the conversation is depends on how much its model reads at once. Before that one has answered only the
    /// list knows it.
    pub(super) fn window_of_model(&mut self) {
        let models = self.models.iter().filter_map(|choice| choice.model.as_ref());
        let window = models.filter(|model| model.id == self.model).find_map(|model| model.window);
        if let Some(window) = window.filter(|_| self.meter.window > 0 && self.meter.counted_for != self.model)
        {
            self.meter.window = window;
        }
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

    /// What is known about each, by what is typed for it.
    fn known_models(&self) -> HashMap<&str, &Model> {
        self.models.iter().filter_map(|choice| Some((&*choice.value, choice.model.as_ref()?))).collect()
    }

    /// The faster way to this model, or from that one back to it, as it is typed.
    fn other_speed(&self, id: &str) -> Option<&commands::Choice> {
        let model = |choice: &commands::Choice| choice.model.as_ref().is_some_and(|model| model.id == id);
        let known = self.models.iter().find(|choice| model(choice))?.model.as_ref()?;
        self.models.iter().find(|choice| {
            choice.model.as_ref().is_some_and(|other| match &*known.faster_than {
                "" => other.faster_than == id,
                usual => other.id == usual,
            })
        })
    }

    /// Among these each model has one row, for the speed that was chosen or is in use.
    fn of_one_speed(&self, all: &[Item]) -> Vec<Item> {
        let faster: HashMap<&str, &commands::Choice> = self
            .models
            .iter()
            .filter_map(|choice| Some((&*choice.model.as_ref()?.faster_than, choice)))
            .filter(|(usual, _)| !usual.is_empty())
            .collect();
        let known = self.known_models();
        let ids: HashSet<&str> = known.values().map(|model| &*model.id).collect();
        let row = |item: &Item| {
            let Some(model) = known.get(&*item.label) else { return Some(item.clone()) };
            if ids.contains(&*model.faster_than) {
                return None;
            }
            let Some(fast) = faster.get(&*model.id) else { return Some(item.clone()) };
            let in_use = fast.model.as_ref().is_some_and(|model| model.id == self.model);
            let is_fast = self.model_list.is_fast.get(&model.id).copied().unwrap_or(in_use);
            // It is found by the name of both.
            let also = Some(format!("{} {} {}", item.sought(), fast.value, FASTER));
            let label = if is_fast { fast.value.clone() } else { item.label.clone() };
            Some(Item { label, also, ..item.clone() })
        };
        all.iter().filter_map(row).collect()
    }

    /// The marked model goes faster, or as usual again.
    fn change_speed(&mut self) {
        let Some(model) = self.marked_model() else { return };
        let (usual, is_fast) = match &*model.faster_than {
            "" => (model.id.clone(), true),
            usual => (usual.to_owned(), false),
        };
        if self.other_speed(&model.id).is_none() {
            return;
        }
        let at = self.menu.as_ref().map_or(0, |menu| menu.selected);
        self.model_list.is_fast.insert(usual, is_fast);
        self.list_again();
        self.mark_model(at);
    }

    /// All of them, each under its head. Without words the favorites come first, then the person's own, those used lately
    /// and the recommended ones, and then every maker with its models. Those above stand under their maker as well. With
    /// words there are only the makers, the one with the best fit first.
    pub(super) fn models_to_show(&self, query: &str, all: &[Item]) -> Vec<Item> {
        let all = &self.of_one_speed(all)[..];
        let known = self.known_models();
        // A faster way is recommended, folded and marked with the model it leads to.
        let by_id: HashMap<&str, &Model> = known.values().map(|model| (&*model.id, *model)).collect();
        let model = |at: usize| {
            let model = known.get(&*all[at].label).copied()?;
            by_id.get(&*model.faster_than).copied().or(Some(model))
        };
        let under = |at: usize, group: &str| Item { group: group.to_owned(), ..all[at].clone() };
        // In the order in which each comes first.
        let by_maker = |these: &[usize]| {
            let mut makers: Vec<(&str, Vec<usize>)> = Vec::new();
            for at in these {
                let maker = maker_of(model(*at));
                match makers.iter_mut().find(|(name, _)| *name == maker) {
                    Some((_, its)) => its.push(*at),
                    None => makers.push((maker, vec![*at])),
                }
            }
            makers
        };
        if !query.trim().is_empty() {
            let makers = by_maker(&self.models_that_fit(query, all));
            return makers.iter().flat_map(|(name, its)| its.iter().map(|at| under(*at, name))).collect();
        }
        let in_use = |at: usize| self.is_model_in_use(&all[at].label, known.get(&*all[at].label).copied());
        // Alone the one in use says nothing there that its own row doesn't.
        let is_lately = |at: usize| !in_use(at) && model(at).is_some_and(|model| model.is_known);
        let has_lately = (0..all.len()).any(is_lately);
        let above = |at: usize| match model(at) {
            Some(model) if model.is_favorite => Some((0, FAVORITES)),
            Some(model) if model.is_own => Some((1, &*model.provider)),
            _ if in_use(at) && has_lately => Some((2, LATELY)),
            Some(model) if model.is_known => Some((2, LATELY)),
            Some(model) if !model.good_for.is_empty() => Some((3, RECOMMENDED)),
            _ => None,
        };
        let mut first: Vec<_> = (0..all.len()).filter_map(|at| Some((above(at)?, at))).collect();
        // The one used last and the best known first. The others keep their order.
        let place = |rank: u8, at: usize| {
            let known = model(at).filter(|_| rank >= 2).map_or(0, |model| model.place);
            (rank == 2 && !in_use(at), known)
        };
        first.sort_by_key(|((rank, _), at)| (*rank, place(*rank, *at)));
        let mut out: Vec<Item> = first.into_iter().map(|((_, head), at)| under(at, head)).collect();
        let others: Vec<usize> =
            (0..all.len()).filter(|at| !model(*at).is_some_and(|model| model.is_own)).collect();
        for (name, its) in by_maker(&others) {
            let (older, current): (Vec<usize>, Vec<usize>) =
                its.iter().partition(|at| model(**at).is_some_and(|model| model.is_older));
            out.extend(current.iter().map(|at| under(*at, name)));
            if self.model_list.open.contains(name) {
                out.extend(older.iter().map(|at| under(*at, name)));
            } else if !older.is_empty() {
                let row = Item::new(format!("+{} older", older.len()), name);
                out.push(Item { value: Some(format!("{OLDER}{name}")), group: name.to_owned(), ..row });
            }
        }
        out
    }

    fn is_model_in_use(&self, value: &str, model: Option<&Model>) -> bool {
        value == self.model || model.is_some_and(|model| model.id == self.model)
    }

    /// The maker whose older models the marked row stands for.
    fn marked_older(&self) -> Option<&str> {
        self.menu.as_ref()?.marked()?.value.as_deref()?.strip_prefix(OLDER)
    }

    /// A key of this page. False when it is one of any list, or for the words.
    pub(super) fn model_key(&mut self, key: Key) -> bool {
        let is_plain = !(key.shift || key.alt || key.ctrl);
        if matches!(key.code, Code::Enter | Code::Tab)
            && let Some(maker) = self.marked_older().map(str::to_owned)
        {
            if key.code == Code::Enter {
                // The first of them takes the place of this row.
                let at = self.menu.as_ref().map_or(0, |menu| menu.selected);
                self.model_list.open.insert(maker);
                self.list_again();
                self.mark_model(at);
            }
            return true;
        }
        let Some(menu) = self.menu.as_ref().filter(|_| self.places.has_models) else { return false };
        let (has_words, last) = (!menu.query.is_empty(), menu.count().saturating_sub(1));
        let page = self.model_list.scroll.rows.saturating_sub(1).max(1) as isize;
        match key.code {
            Code::Tab => self.next_level(!key.shift),
            Code::PageUp => self.models_by(-page),
            Code::PageDown => self.models_by(page),
            Code::Home if !has_words => self.mark_model(0),
            Code::End if !has_words => self.mark_model(last),
            Code::Left | Code::Right if is_plain && !has_words => self.go_to_maker(key.code == Code::Right),
            Code::Char('f') if key.ctrl => self.mark_favorite(),
            Code::Char('s') if key.ctrl => self.change_speed(),
            _ => return false,
        }
        true
    }

    fn mark_model(&mut self, at: usize) {
        if let Some(menu) = &mut self.menu {
            menu.mark(at);
        }
    }

    /// The mark goes along with the wheel, for Enter takes what is marked.
    pub(super) fn models_by(&mut self, by: isize) {
        if let Some(menu) = &mut self.menu {
            menu.go_by(by);
        }
    }

    /// To the first model of the next maker, or back to the first one of this maker and then of the one before.
    fn go_to_maker(&mut self, is_next: bool) {
        let Some(menu) = &mut self.menu else { return };
        let is_first = |at: &usize| *at == 0 || menu.items[*at].group != menu.items[at - 1].group;
        // From the recommended ones it goes to the first that doesn't stand among them, so that each press shows more.
        let past_known = |first: usize| {
            let (above, rest) = menu.items.split_at(first);
            if above.last().is_none_or(|item| item.group != RECOMMENDED) {
                return first;
            }
            let its = rest.iter().take_while(|item| item.group == rest[0].group);
            let is_new =
                |item: &Item| item.value.is_none() && !above.iter().any(|known| known.label == item.label);
            let new = its.enumerate().find(|(_, item)| is_new(item));
            first + new.map_or(0, |(at, _)| at)
        };
        let to = match is_next {
            true => (menu.selected + 1..menu.items.len()).find(is_first).map(past_known),
            false => (0..menu.selected).rev().find(is_first),
        };
        if let Some(at) = to {
            menu.mark(at);
            self.model_list.scroll.is_at_top = true;
        }
    }

    /// Favorites stand on top from now on, in every session.
    fn mark_favorite(&mut self) {
        let Some(value) = self.menu.as_ref().and_then(|menu| Some(menu.marked()?.label.clone())) else {
            return;
        };
        let known = self.models.iter_mut().find(|choice| choice.value == value);
        let Some(model) = known.and_then(|choice| choice.model.as_mut()) else { return };
        model.is_favorite = !model.is_favorite;
        let is_on = model.is_favorite;
        if let Some(at) = self.menu.as_ref().map(|menu| menu.selected) {
            self.mark_model(at);
        }
        self.list_again();
        self.effects.push(Effect::Favorite { model: value, is_on });
    }

    /// Those with all of these words, by their place in `all`. The person's own go first, then those with a word that
    /// begins like that, and each in the order of the whole list.
    fn models_that_fit(&self, query: &str, all: &[Item]) -> Vec<usize> {
        let model = |item: &Item| self.model_known_as(&item.label);
        let is_own = |item: &Item| model(item).is_some_and(|model| model.is_own);
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let sought = |item: &Item| {
            let of = |model: &Model| format!("{} {} {}", model.name, model.provider, model.maker);
            format!("{} {}", item.sought(), model(item).map(of).unwrap_or_default()).to_lowercase()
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
        if !self.is_choosing_model() {
            self.model_list = ModelList::default();
        }
        let is_free = self.list_has_keyboard() && self.panel.is_none() && !self.is_inline;
        let top = self.page_top(screen);
        if !is_free || !self.is_choosing_model() || place.width < 40 || floor < top + LEAST + 3 {
            return false;
        }
        let bottom = self.draw_meter(screen, place, floor).saturating_sub(1);
        let Some(menu) = &self.menu else { return false };
        let known = self.known_models();
        let rows = menu.items.iter().map(|item| {
            let model = known.get(&*item.label).copied();
            let is_in_use = self.is_model_in_use(&item.label, model);
            Row { value: &item.label, model, is_in_use, head: &item.group, is_older: item.value.is_some() }
        });
        let marked = menu.marked().and_then(|item| known.get(&*item.label).copied());
        let other = marked.and_then(|model| self.other_speed(&model.id)?.model.as_ref());
        let page = Page {
            rows: rows.collect(),
            selected: menu.selected,
            filter: &menu.query,
            cursor: self.draft.cursor().saturating_sub(menu.from),
            // A short name is no model of its own.
            count: known.values().map(|model| &*model.id).collect::<HashSet<_>>().len(),
            above: &[FAVORITES, LATELY, RECOMMENDED, YOURS],
            other_speed: other,
            tokens: self.meter.context,
            effort: marked.and_then(|model| self.level_of(model)),
            has_own_level: marked.is_none_or(|model| self.has_own_level(model)),
            more_come: self.more_models_come,
            pays_in: self.pays_in,
        };
        let (cursor, scroll) = page.draw(screen, place, (top, bottom), self.model_list.scroll);
        (screen.cursor, self.model_list.scroll) = (Some(cursor), scroll);
        self.places.has_models = true;
        (self.places.prompt, self.places.transcript) = ((0, 0, 0), (0, 0));
        self.places.spots.clear();
        true
    }
}
