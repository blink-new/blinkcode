//! Everything there is to choose from, in one list: each model once, maker by maker, the newest first. Which ones a maker
//! has replaced is told by their names and dates, so nobody keeps a list of them by hand.

use std::collections::{HashMap, HashSet};

use blinkcode_models::{ModelInfo, RECOMMENDED};

/// What people call those who make models, in the order in which the list has them: by how much they are used for code.
/// All others follow by name.
const MAKERS: [(&str, &str); 22] = [
    ("anthropic", "Anthropic"),
    ("openai", "OpenAI"),
    ("google", "Google"),
    ("deepseek", "DeepSeek"),
    ("zai", "Z.ai"),
    ("moonshotai", "Moonshot AI"),
    ("alibaba", "Alibaba"),
    ("spacexai", "xAI"),
    ("meta", "Meta"),
    ("mistral", "Mistral"),
    // From here on only their spelling counts.
    ("bytedance", "ByteDance"),
    ("humansand", "humans&"),
    ("inclusionai", "InclusionAI"),
    ("liquid", "Liquid AI"),
    ("minimax", "MiniMax"),
    ("nvidia", "NVIDIA"),
    ("quiverai", "QuiverAI"),
    ("sakana", "Sakana AI"),
    ("scaledown", "ScaleDown"),
    ("stepfun", "StepFun"),
    ("thinkingmachines", "Thinking Machines"),
    ("paperinstruments", "Paper Instruments"),
];
const FIRST: usize = 10;
/// A model that came so long before the newest one of its maker is an old one, also without a successor.
const FOUR_MONTHS: u64 = 120 * 24 * 60 * 60;
/// The same model, which answers faster and costs more.
const FASTER: [&str; 5] = ["-fast", "-ultrafast", "-highspeed", "-ultraspeed", "-prime"];

/// The models of all makers, in the order of the list, and what is known of some.
pub struct Ordered {
    pub models: Vec<ModelInfo>,
    /// A newer one has taken their place.
    pub old: HashSet<String>,
    /// For a faster way to the same model: the model.
    pub faster_than: HashMap<String, String>,
}

/// `anthropic` of `anthropic/claude-opus-5.6`. Empty for a name without one.
fn maker(id: &str) -> &str {
    id.split_once('/').map_or("", |(maker, _)| maker)
}

/// `Anthropic`, as people write it.
pub fn maker_name(id: &str) -> String {
    let maker = maker(id);
    let known = MAKERS.iter().find(|(known, _)| *known == maker).map(|(_, name)| (*name).to_owned());
    known.unwrap_or_else(|| {
        let words = maker.split('-').map(|word| {
            let mut letters = word.chars();
            letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
        });
        words.collect::<Vec<String>>().join(" ")
    })
}

/// What stands over the models of a provider that isn't Blink. One that makes models itself has them at Blink, too.
pub fn provider_name(title: &str) -> String {
    if MAKERS.iter().any(|(_, name)| *name == title) {
        format!("{title}, not through Blink")
    } else {
        title.to_owned()
    }
}

/// A name that moves, such as `~openai/gpt-latest`. The model behind it has a row of its own.
pub fn is_moving(id: &str) -> bool {
    id.starts_with('~')
}

/// It answers hours later, and nobody means it here.
pub fn is_for_later(id: &str) -> bool {
    id.ends_with(":batch") || id.ends_with("-batch")
}

fn without_speed(id: &str) -> &str {
    FASTER.iter().find_map(|end| id.strip_suffix(end)).unwrap_or(id)
}

/// What the versions of a model have in common: `claude-opus` of `anthropic/claude-opus-5.6`, `qwen-max` of
/// `alibaba/qwen3.8-max-0902`. Sizes such as `27b` stay, because a small one doesn't take the place of a large one.
fn family(id: &str) -> String {
    let name = without_speed(id).rsplit('/').next().unwrap_or(id);
    let is_number = |letter: char| letter.is_ascii_digit() || letter == '.';
    let parts = name.split('-').filter_map(|part| {
        let word = part.trim_end_matches(is_number);
        let is_nothing = word.is_empty() || ["v", "preview", "exp", "beta"].contains(&word);
        (!is_nothing).then_some(word)
    });
    parts.collect::<Vec<_>>().join("-")
}

/// Puts the models of each maker together, the recommended ones first and then the newest, and the makers in their order.
pub fn by_maker(mut models: Vec<ModelInfo>) -> Ordered {
    let ids: HashSet<&str> = models.iter().map(|model| model.id.as_str()).collect();
    let faster_than: HashMap<String, String> = models
        .iter()
        .map(|model| (model.id.clone(), without_speed(&model.id)))
        .filter(|(id, model)| id != model && ids.contains(model))
        .map(|(id, model)| (id, model.to_owned()))
        .collect();
    let dates: HashMap<&str, u64> =
        models.iter().filter_map(|model| Some((model.id.as_str(), model.released?))).collect();
    // A faster way to the same model is as old as the model.
    let date = |model: &ModelInfo| dates.get(without_speed(&model.id)).copied().or(model.released);
    let mut families: HashMap<&str, HashMap<String, u64>> = HashMap::new();
    for model in &models {
        let of_maker = families.entry(maker(&model.id)).or_default();
        let newest = of_maker.entry(family(&model.id)).or_default();
        *newest = date(model).unwrap_or_default().max(*newest);
    }
    let is_old = |model: &ModelInfo| {
        let (families, own) = (&families[maker(&model.id)], family(&model.id));
        let newest = families.values().copied().max().unwrap_or_default();
        let is_replaced =
            date(model).is_some_and(|date| date < families[&own] || date + FOUR_MONTHS < newest);
        model.successor.is_some() || is_replaced || is_very_special(&own, families)
    };
    let old = models.iter().filter(|model| is_old(model)).map(|model| model.id.clone()).collect();
    let key = |model: &ModelInfo| {
        let maker = maker(&model.id);
        let place = MAKERS[..FIRST].iter().position(|(known, _)| *known == maker).unwrap_or(FIRST);
        let recommended = RECOMMENDED.iter().position(|(id, _)| *id == model.id).unwrap_or(RECOMMENDED.len());
        let date = std::cmp::Reverse(date(model));
        (place, maker_name(&model.id).to_lowercase(), recommended, date, model.name.clone())
    };
    let keys: HashMap<String, _> = models.iter().map(|model| (model.id.clone(), key(model))).collect();
    models.sort_by(|a, b| keys[&a.id].cmp(&keys[&b.id]));
    Ordered { models, old, faster_than }
}

/// A special kind of a special kind, such as `glm-flashx-legal` beside `glm-flashx` and `glm`. Who needs it knows its
/// name, and `glm-flashx` is what others look for.
fn is_very_special(own: &str, families: &HashMap<String, u64>) -> bool {
    let holds = |whole: &str, part: &str| {
        whole != part && part.split('-').all(|word| whole.split('-').any(|other| other == word))
    };
    families.keys().any(|kind| holds(own, kind) && families.keys().any(|whole| holds(kind, whole)))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    /// What the gateway answered on January 1, 2027, without what the list doesn't show.
    fn today() -> Vec<ModelInfo> {
        let answer: Value =
            serde_json::from_str(include_str!("../../tests/recorded/models-of-blink.json")).unwrap();
        let rows = answer["data"].as_array().unwrap();
        assert_eq!(rows.len(), 632);
        let models = rows.iter().filter_map(ModelInfo::from_row);
        models
            .filter(|model| model.tools == Some(true) && !is_for_later(&model.id) && !is_moving(&model.id))
            .collect()
    }

    #[test]
    fn what_the_versions_of_a_model_have_in_common() {
        for (ids, common) in [
            (
                &["anthropic/claude-opus-5.6", "anthropic/claude-opus-5", "anthropic/claude-opus-5.5-fast"][..],
                "claude-opus",
            ),
            (&["openai/gpt-5.5", "openai/gpt-5"], "gpt"),
            (&["openai/gpt-6.3-astra", "openai/gpt-6.3-astra-fast"], "gpt-astra"),
            (&["alibaba/qwen4-max", "alibaba/qwen3.8-max-0902"], "qwen-max"),
            (&["alibaba/qwen3.8-27b"], "qwen-27b"),
            (
                &["deepseek/deepseek-v4.1-flash-1214-ultrafast", "deepseek/deepseek-v4-flash"],
                "deepseek-flash",
            ),
            (&["moonshotai/kimi-k3.2-flash", "moonshotai/kimi-k3-flash"], "kimi-k-flash"),
            (&["tencent/hy4-preview", "tencent/hy4"], "hy"),
        ] {
            for id in ids {
                assert_eq!(family(id), common, "{id}");
            }
        }
    }

    #[test]
    fn the_real_list_has_every_maker_once_and_folds_what_was_replaced() {
        let Ordered { models, old, faster_than } = by_maker(today());
        let mut makers: Vec<String> = models.iter().map(|model| maker_name(&model.id)).collect();
        makers.dedup();
        let first = [
            "Anthropic",
            "OpenAI",
            "Google",
            "DeepSeek",
            "Z.ai",
            "Moonshot AI",
            "Alibaba",
            "xAI",
            "Meta",
            "Mistral",
        ];
        assert_eq!(makers[..10], first);
        assert!(makers[10..].is_sorted_by_key(|name| name.to_lowercase()), "{makers:?}");
        let current = |of: &str| -> Vec<&str> {
            let is_shown = |id: &str| maker(id) == of && !old.contains(id) && !faster_than.contains_key(id);
            let of = models.iter().filter(|model| is_shown(&model.id));
            of.map(|model| model.id.split_once('/').unwrap().1).collect()
        };
        let five = [
            (
                "anthropic",
                &["claude-opus-5.6", "claude-sonnet-5.6", "claude-fable-5.2", "claude-haiku-5.5"][..],
            ),
            ("openai", &["gpt-6.3-astra", "gpt-6-luna", "gpt-6.2-sol", "gpt-6.1-terra"]),
            ("deepseek", &["deepseek-v4.1-flash-1214"]),
            ("zai", &["glm-5.4", "glm-5.3-flashx", "glm-5.3-flash"]),
            ("moonshotai", &["kimi-k3.2-flash", "kimi-k3.1-pro"]),
        ];
        for (maker, ids) in five {
            assert_eq!(current(maker), ids);
        }
        assert_eq!(current("google")[0], "gemini-4-neon", "the recommended one goes first");
        assert!(!current("google").contains(&"gemini-3.5-flash-lite"));
        assert_eq!(faster_than["openai/gpt-6.3-astra-fast"], "openai/gpt-6.3-astra");
        // Nobody is left with nothing but a fold.
        for model in &models {
            assert!(!current(maker(&model.id)).is_empty(), "{}", model.id);
        }
        for (id, _) in blinkcode_models::RECOMMENDED {
            assert!(!old.contains(id), "{id} is recommended and stands folded");
        }
    }

    /// A list of somebody else says less. Nothing is called old without a reason.
    #[test]
    fn without_dates_nothing_is_old() {
        let rows = ["a/big-2", "a/big-1", "small"].map(|id| ModelInfo::from_row(&json!({"id": id})).unwrap());
        assert!(by_maker(rows.to_vec()).old.is_empty());
    }
}
