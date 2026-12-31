//! The list of skills a session begins with, and what is remembered about their use.

use std::{
    path::Path,
    sync::{Arc, OnceLock},
    time::Duration,
};

use blinkcode_config::{Config, Extensions, SkillList};
use blinkcode_models::Client;

use super::{Ground, Notes, facts::within, provider::Provider, setup};

/// Two of a hundred tokens of the window, however many skills there are, and never more than this:
/// a window of a million tokens is no reason to fill it.
const SHARE: u64 = 50;
const MOST: u64 = 8_000;
/// The first request waits this long for the real size of the window.
const PATIENCE: Duration = Duration::from_secs(3);
/// So many are offered when a name isn't there.
const CLOSEST: usize = 10;
/// Up to here all names fit into an answer.
const FEW: usize = 30;

/// Makes the list, unless the size of the window is only a guess: see [`later`].
pub fn begin(config: &Config, found: &Extensions, by: &Provider, notes: &Notes) -> Arc<OnceLock<String>> {
    let (window, is_guess) = window(config, &by.client, &by.model);
    let made = Arc::<OnceLock<String>>::default();
    if !(is_guess && found.offers_skills()) {
        let list = list(config, found, window);
        tell_what_is_missing(config, &list, notes);
        made.get_or_init(|| list.text);
    }
    made
}

/// The same once the real size of the window is there. At the very first start only a guess is
/// known, and the first request waits a moment for the answer. `None` when the list is made.
pub fn later(ground: &Ground<'_>) -> impl Future<Output = Option<String>> + Send + use<> {
    let is_made = ground.skills.get().is_some();
    let made = Arc::clone(&ground.skills);
    let (config, found) = (ground.config.clone(), Arc::clone(&ground.found));
    let (client, model) = (ground.provider.client.clone(), ground.provider.model.clone());
    async move {
        if is_made {
            return None;
        }
        // Without an answer the guess has to do.
        tokio::time::timeout(PATIENCE, client.refresh_models()).await.ok();
        let list = list(&config, &found, window(&config, &client, &model).0);
        Some(shown(made.get_or_init(|| list.text)))
    }
}

/// The list as the model reads it.
pub fn shown(list: &str) -> String {
    let use_it = "Load one with Skill, by its name or with a few words about the task:\n";
    within("skills", &if list.is_empty() { String::new() } else { format!("{use_it}{list}") })
}

/// The size of the window, and whether that is only our guess. The person's own word comes first.
fn window(config: &Config, client: &Client, model: &str) -> (u64, bool) {
    let own = config.settings().models.get(model).and_then(|own| own.context_window);
    own.map_or_else(|| client.model(model).window(), |own| (own, false))
}

fn list(config: &Config, found: &Extensions, window: u64) -> SkillList {
    found.skill_list((window / SHARE).min(MOST), &config.skill_uses())
}

/// Says once what the model doesn't see of the skills, and again when that has grown.
fn tell_what_is_missing(config: &Config, list: &SkillList, notes: &Notes) {
    let without = list.names_only + list.missing;
    let project = config.project().main.join("skills without words");
    if without == 0 || !setup::is_news(&config.paths().data, Path::new(&project), without as u64) {
        return;
    }
    let mut text = format!(
        "You have {} skills, more than fit into the list for the model. It knows {} by name only",
        list.all, list.names_only
    );
    if list.missing > 0 {
        text.push_str(&format!(", and {} not at all", list.missing));
    }
    text.push_str(". Those you used last keep their description. Switch off what you don't need.");
    notes.add(text);
}

/// The answer to a name nobody has: skills that fit the words, or all when there are few.
pub fn not_there(found: &Extensions, name: &str) -> String {
    let start = format!("There is no skill named {name}.");
    let all = found.skill_list(0, &Default::default());
    if all.all <= FEW {
        let names: Vec<&str> = all.text.lines().map(|line| line.trim_start_matches("- ")).collect();
        return format!("{start} There are: {}.", names.join(", "));
    }
    let closest = found.search_skills(name, CLOSEST);
    if closest.is_empty() {
        return format!("{start} None of the {} fits these words. Try others.", all.all);
    }
    let lines = closest.iter().map(|(name, about)| {
        let about: String = about.chars().take(200).collect();
        format!("\n- {name}: {about}")
    });
    format!("{start} Of {} skills these fit best:{}", all.all, lines.collect::<String>())
}
