//! The models of an endpoint: what they can do, how much fits, what they cost.
//!
//! Three sources, the later one wins: a small list built into the program, the list the
//! provider sent last (kept on disk, so it is there without a network), and what the person
//! or an error message told us.

use std::{
    collections::{BTreeMap, HashMap},
    fs, io,
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Prices, json::Read, price::Rates, price::Tier};

/// The window we assume for a model nobody described. Too small only means compacting early;
/// too large means refused requests.
pub const GUESSED_WINDOW: u64 = 128_000;

const BUILT_IN: &str = include_str!("models.json");
const FILE_VERSION: u32 = 1;

/// One model as its provider describes it. What is `None` or empty was not said.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_output: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub images: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pdfs: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tools: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_schema: Option<bool>,
    /// The words for effort this model takes, `none` included where it can stop thinking.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub efforts: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prices: Option<Prices>,
    /// It answers yes-or-no questions with probabilities, see `Client::decide`. It can't talk.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub decides: bool,
    /// Whether a provider behind the gateway keeps nothing when asked for that. It says nothing about
    /// the gateway itself, so nobody may be told that this model keeps nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keeps_nothing: Option<bool>,
    /// The smallest Blink plan that has it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    /// Why it can't be used right now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unavailable: Option<String>,
    /// Seconds since 1970.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub released: Option<u64>,
    /// Seconds since 1970.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retires: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub successor: Option<String>,
    /// The model behind a moving name such as `~zai/glm-latest`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alias_of: Option<String>,
    /// The context of the model that Blink has by the same name, where the provider says nothing about its own. A guess,
    /// so it is never saved.
    #[serde(skip)]
    pub likely_window: Option<u64>,
}

impl ModelInfo {
    /// The size of the context, and whether that is only our guess.
    pub fn window(&self) -> (u64, bool) {
        match self.context_window {
            Some(window) if window > 0 => (window, false),
            _ => (self.likely_window.unwrap_or(GUESSED_WINDOW), true),
        }
    }

    pub fn is_retired(&self, now: SystemTime) -> bool {
        self.retires.is_some_and(|at| at <= seconds(now))
    }

    /// Reads one row of a model list. It knows the field names of Blink, OpenRouter,
    /// Anthropic, vLLM, LM Studio and llama.cpp. `None` for a row that is no language model.
    pub fn from_row(row: &Value) -> Option<Self> {
        // LiteLLM has the name of a model first and an id of its own further in.
        let id = row.text("model_name").or_else(|| row.text("id")).or_else(|| row.text("key"))?.trim();
        let kind =
            row.text("type").or_else(|| row.text("kind")).or_else(|| row.at("model_info.mode")?.as_str());
        let other = [
            "embedding",
            "embeddings",
            "image",
            "video",
            "speech",
            "transcription",
            "reranking",
            "image_generation",
            "video_generation",
            "audio_speech",
            "audio_transcription",
            "moderation",
            "moderations",
            "rerank",
        ];
        if id.is_empty() || kind.is_some_and(|kind| other.contains(&kind)) {
            return None;
        }
        let first = |names: &[&str]| names.iter().find_map(|name| row.at(name)?.count());
        let parameters = row.list("supported_parameters");
        // Many proxies list everything they have by name alone.
        if kind.is_none() && parameters.is_none() && is_named_for_other_work(id) {
            return None;
        }
        let knows =
            |name: &str| parameters.map(|all| all.iter().any(|parameter| parameter.as_str() == Some(name)));
        let inputs = row.at("modalities.input").or_else(|| row.at("architecture.input_modalities"));
        let reads = |names: &[&str]| {
            let list = inputs?.as_array()?;
            Some(list.iter().filter_map(Value::as_str).any(|input| names.contains(&input)))
        };
        let decides = kind.is_some_and(|kind| ["evaluation", "decision"].contains(&kind));
        let capability = |name: &str| row.at(&format!("capabilities.{name}.supported"))?.as_bool();
        Some(Self {
            id: id.to_owned(),
            name: row.text("name").or_else(|| row.text("display_name")).unwrap_or(id).to_owned(),
            context_window: first(&[
                // A server that runs with less than the model could take says so here.
                "loaded_context_length",
                "meta.n_ctx",
                "context_window",
                "context_length",
                "max_model_len",
                "max_input_tokens",
                "max_context_length",
                "meta.n_ctx_train",
                "model_info.max_input_tokens",
            ])
            .filter(|window| *window > 0),
            max_output: first(&[
                "max_tokens",
                "top_provider.max_completion_tokens",
                "max_output_tokens",
                "model_info.max_output_tokens",
            ])
            .filter(|limit| *limit > 0),
            images: reads(&["image"])
                .or_else(|| row.at("model_info.supports_vision")?.as_bool())
                .or_else(|| capability("image_input"))
                .or_else(|| (row.text("type") == Some("vlm")).then_some(true)),
            pdfs: reads(&["pdf", "file"]).or_else(|| capability("pdf_input")),
            tools: decides
                .then_some(false)
                .or_else(|| knows("tools"))
                .or_else(|| row.at("model_info.supports_function_calling")?.as_bool())
                .or_else(|| {
                    let list = row.list("capabilities")?;
                    Some(list.iter().any(|capability| capability.as_str() == Some("tool_use")))
                }),
            output_schema: knows("structured_outputs").or_else(|| capability("structured_outputs")),
            efforts: efforts(row),
            prices: prices(row),
            decides,
            // "some": there are providers that keep nothing, and only those are asked when we say so.
            keeps_nothing: row.text("zdr").map(|zdr| ["all", "some"].contains(&zdr)),
            plan: row.text("required_plan").map(str::to_owned),
            unavailable: (row.at("callable") == Some(&Value::Bool(false)))
                .then(|| row.text("callable_reason").unwrap_or("not available").to_owned()),
            released: first(&["released"]).map(as_seconds),
            retires: first(&["deprecated_at"]).map(as_seconds),
            successor: row.text("successor").map(str::to_owned),
            alias_of: row.at("alias_target.slug").and_then(Value::as_str).map(str::to_owned),
            likely_window: None,
        })
    }
}

/// `gpt-image-2`, `grok-imagine-video`. It makes pictures, sounds or numbers, and can't hold a conversation.
fn is_named_for_other_work(id: &str) -> bool {
    const WORDS: &[&str] = &[
        "image",
        "images",
        "imagine",
        "imagen",
        "video",
        "videos",
        "veo",
        "sora",
        "tts",
        "stt",
        "speech",
        "voice",
        "audio",
        "music",
        "transcribe",
        "transcription",
        "whisper",
        "embed",
        "embedding",
        "embeddings",
        "rerank",
        "reranker",
        "realtime",
        "live",
        "moderation",
        "dall",
    ];
    id.to_lowercase().split(|letter: char| !letter.is_alphanumeric()).any(|word| WORDS.contains(&word))
}

/// What is left of a name when nobody cares who writes it: `claude-opus-5-6` of `anthropic/claude-opus-5.6`.
fn plain_name(id: &str) -> String {
    let name = id.rsplit('/').next().unwrap_or(id).to_lowercase().replace('.', "-");
    // The day of a snapshot, as Anthropic writes it.
    match name.rsplit_once('-') {
        Some((front, day)) if day.len() == 8 && day.chars().all(|c| c.is_ascii_digit()) => front.to_owned(),
        _ => name,
    }
}

/// How much the models can read that Blink has, by their plain names.
#[derive(Default)]
pub(crate) struct Sizes(HashMap<String, u64>);

impl Sizes {
    /// From the list of Blink, as it was fetched last or as this program brings it along.
    pub(crate) fn read(cache_folder: Option<PathBuf>) -> Self {
        let list = Catalog::new("blink", cache_folder).list();
        let size = |model: &Arc<ModelInfo>| Some((plain_name(&model.id), model.context_window?));
        Self(list.iter().filter_map(size).collect())
    }

    pub(crate) fn of(&self, id: &str) -> Option<u64> {
        self.0.get(&plain_name(id)).copied()
    }
}

fn efforts(row: &Value) -> Option<Vec<String>> {
    let options = row.list("reasoning_options")?;
    let words = options.iter().find(|option| option.text("type") == Some("effort"))?.list("values")?;
    let words: Vec<String> = words.iter().filter_map(Value::as_str).map(str::to_owned).collect();
    (!words.is_empty()).then_some(words)
}

fn prices(row: &Value) -> Option<Prices> {
    blink_prices(row).or_else(|| litellm_prices(row)).or_else(|| {
        // OpenRouter: dollars for one token, as text.
        let rate = |name: &str| {
            let value = row.at("pricing")?.at(name)?;
            let price = value.as_f64().or_else(|| value.as_str()?.trim().parse().ok())?;
            (price.is_finite() && price >= 0.0).then_some(price * 1e6)
        };
        let base = Rates {
            input: rate("prompt")?,
            output: rate("completion")?,
            cache_read: rate("input_cache_read"),
            cache_write: rate("input_cache_write"),
        };
        Some(Prices { base, tiers: Vec::new() })
    })
}

/// Dollars for one token, as numbers. LiteLLM says 0 where it doesn't know a price.
fn litellm_prices(row: &Value) -> Option<Prices> {
    let rate = |name: &str| {
        let price = row.at("model_info")?.at(name)?.as_f64()?;
        (price.is_finite() && price > 0.0).then_some(price * 1e6)
    };
    let base = Rates {
        input: rate("input_cost_per_token")?,
        output: rate("output_cost_per_token")?,
        cache_read: rate("cache_read_input_token_cost"),
        cache_write: rate("cache_creation_input_token_cost"),
    };
    Some(Prices { base, tiers: Vec::new() })
}

/// `prices: [{unit, per, usd, when?}]`. Rows without `when` are the usual price; of the others
/// only those for long requests can apply to us, because we never ask for a region or a speed.
fn blink_prices(row: &Value) -> Option<Prices> {
    let rows = row.list("prices")?;
    let rate = |unit: &str, from: Option<u64>| {
        rows.iter().find_map(|price| {
            let when = price.at("when").and_then(Value::as_object);
            let applies = match (from, when) {
                (None, None) => true,
                (Some(from), Some(when)) => {
                    when.len() == 1 && when.get("min_tokens").and_then(Read::count) == Some(from)
                }
                _ => false,
            };
            let per = price.at("per").and_then(Value::as_f64).filter(|per| *per > 0.0)?;
            let usd = price.at("usd").and_then(Value::as_f64).filter(|usd| *usd >= 0.0)?;
            (applies && price.text("unit") == Some(unit)).then_some(usd / per * 1e6)
        })
    };
    let rates = |from: Option<u64>| {
        Some(Rates {
            input: rate("input_token", from)?,
            output: rate("output_token", from)?,
            cache_read: rate("cache_read_token", from),
            cache_write: rate("cache_write_token", from),
        })
    };
    let base = rates(None)?;
    let mut starts: Vec<u64> = rows.iter().filter_map(|price| price.at("when.min_tokens")?.count()).collect();
    starts.sort_unstable();
    starts.dedup();
    let tiers = starts
        .into_iter()
        .filter_map(|min_input| Some(Tier { min_input, rates: rates(Some(min_input))? }))
        .collect();
    Some(Prices { base, tiers })
}

/// Some fields count seconds and some milliseconds. Nothing here is from after the year 5000.
fn as_seconds(time: u64) -> u64 {
    if time > 100_000_000_000 { time / 1000 } else { time }
}

fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

#[derive(Serialize, Deserialize)]
struct File {
    version: u32,
    /// Seconds since 1970.
    fetched: u64,
    models: Vec<ModelInfo>,
}

#[derive(Default)]
struct State {
    listed: BTreeMap<String, Arc<ModelInfo>>,
    /// What the person set, and what error messages taught us.
    known: BTreeMap<String, ModelInfo>,
    fetched: Option<u64>,
}

/// The model list of one endpoint. Cheap to clone; clones share the list. Making one reads
/// nothing: the file is read when the first question comes.
#[derive(Clone)]
pub struct Catalog(Arc<Inner>);

struct Inner {
    file: Option<PathBuf>,
    built_in: bool,
    state: RwLock<State>,
    loaded: OnceLock<()>,
    /// How often somebody began to ask the provider.
    asked: AtomicU64,
    /// Which of those the list is from. Held until the list is on disk and in use, so that two answers never
    /// mix.
    answered: Mutex<u64>,
}

/// One question to the provider for its list, from [`Catalog::ask`].
#[derive(Debug)]
pub struct Asked(u64);

impl Catalog {
    /// `cache_folder` is where the list is kept between runs. `endpoint` names the file, and
    /// for `blink` the built-in list counts as well.
    pub fn new(endpoint: &str, cache_folder: Option<PathBuf>) -> Self {
        let name: String =
            endpoint.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
        Self(Arc::new(Inner {
            file: cache_folder.map(|folder| folder.join(format!("models-{name}.json"))),
            built_in: endpoint == "blink",
            state: RwLock::default(),
            loaded: OnceLock::new(),
            asked: AtomicU64::default(),
            answered: Mutex::default(),
        }))
    }

    /// Everything known about a model. An unknown name is no error: it can be used, and what
    /// we don't know about it is `None`.
    pub fn get(&self, id: &str) -> Arc<ModelInfo> {
        let state = self.read();
        let listed = state.listed.get(id);
        match state.known.get(id) {
            Some(known) => Arc::new(overlay(listed.map(|listed| (**listed).clone()), known)),
            None => listed.cloned().unwrap_or_else(|| {
                Arc::new(ModelInfo { id: id.to_owned(), name: id.to_owned(), ..ModelInfo::default() })
            }),
        }
    }

    /// Every model that can be chosen, by id. Those that can't be used now say why.
    pub fn list(&self) -> Vec<Arc<ModelInfo>> {
        let state = self.read();
        let mut all: BTreeMap<&str, Arc<ModelInfo>> =
            state.listed.iter().map(|(id, model)| (id.as_str(), Arc::clone(model))).collect();
        for (id, known) in &state.known {
            let listed = state.listed.get(id).map(|listed| (**listed).clone());
            all.insert(id, Arc::new(overlay(listed, known)));
        }
        all.into_values().collect()
    }

    /// Up to `limit` names that look like a wrong one, best first.
    pub fn similar(&self, id: &str, limit: usize) -> Vec<String> {
        let wanted = pairs(id);
        let state = self.read();
        let mut scored: Vec<(usize, &str)> = state
            .listed
            .keys()
            .map(|other| (pairs(other).iter().filter(|pair| wanted.contains(pair)).count(), other.as_str()))
            .filter(|(score, _)| score * 2 >= wanted.len().max(1))
            .collect();
        scored.sort_by_key(|(score, other)| (std::cmp::Reverse(*score), other.len()));
        scored.into_iter().take(limit).map(|(_, other)| other.to_owned()).collect()
    }

    /// Sets what the provider doesn't say or says wrongly, for a model in the person's
    /// settings. Only the fields that are set count.
    pub fn define(&self, model: ModelInfo) {
        let mut state = self.write();
        let before = state.known.remove(&model.id);
        state.known.insert(model.id.clone(), overlay(before, &model));
    }

    /// The provider refused a request and named the real size. It holds until the program ends.
    pub fn learn_window(&self, id: &str, window: u64) {
        // A refusal never makes a window larger. Its number can be that of a machine on the way.
        if self.get(id).context_window.is_some_and(|known| known <= window) {
            return;
        }
        let learned = ModelInfo { id: id.to_owned(), context_window: Some(window), ..ModelInfo::default() };
        self.define(learned);
    }

    /// How old the list is, or `None` when it never came from the provider.
    pub fn age(&self) -> Option<Duration> {
        let fetched = self.read().fetched?;
        Some(Duration::from_secs(seconds(SystemTime::now()).saturating_sub(fetched)))
    }

    /// Call it before `GET /models` goes out.
    pub fn ask(&self) -> Asked {
        Asked(self.0.asked.fetch_add(1, Ordering::SeqCst) + 1)
    }

    /// Takes the answer to `GET /models` and keeps it on disk. Rows that make no sense are
    /// skipped. An answer without a single model changes nothing, and neither does one that comes after
    /// the answer to a later question: what it lists is older.
    pub fn accept(&self, asked: &Asked, answer: &Value) -> Result<usize, CatalogError> {
        let models = models_in(answer).ok_or(CatalogError::NoList)?;
        if models.is_empty() {
            return Err(CatalogError::NoList);
        }
        let count = models.len();
        let mut answered = self.0.answered.lock().unwrap_or_else(PoisonError::into_inner);
        if asked.0 < *answered {
            return Ok(self.list().len());
        }
        *answered = asked.0;
        let file = File { version: FILE_VERSION, fetched: seconds(SystemTime::now()), models };
        let saved = self.save(&file);
        let mut state = self.write();
        state.fetched = Some(file.fetched);
        // The provider's list is the whole truth: a model that left it is gone.
        state.listed = index(file.models);
        saved.map(|()| count).map_err(CatalogError::NotSaved)
    }

    fn save(&self, file: &File) -> io::Result<()> {
        let Some(path) = &self.0.file else { return Ok(()) };
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        // Another program may read it at this moment, so it changes in one step.
        let half = path.with_extension(format!("{}.tmp", std::process::id()));
        let written = fs::write(&half, serde_json::to_vec(file)?).and_then(|()| fs::rename(&half, path));
        if written.is_err() {
            // The first error is the one to tell; a leftover is harmless.
            fs::remove_file(&half).ok();
        }
        written
    }

    fn load(&self) {
        self.0.loaded.get_or_init(|| {
            let saved = self
                .0
                .file
                .as_ref()
                // No file yet, or one from another version: the built-in list serves.
                .and_then(|path| fs::read(path).ok())
                .and_then(|bytes| serde_json::from_slice::<File>(&bytes).ok())
                .filter(|file| file.version == FILE_VERSION && !file.models.is_empty());
            let mut state = self.0.state.write().unwrap_or_else(PoisonError::into_inner);
            if let Some(file) = saved {
                state.fetched = Some(file.fetched);
                state.listed = index(file.models);
            } else if self.0.built_in {
                state.listed = index(built_in());
            }
        });
    }

    fn read(&self) -> RwLockReadGuard<'_, State> {
        self.load();
        self.0.state.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self) -> RwLockWriteGuard<'_, State> {
        self.load();
        self.0.state.write().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
    #[error("the answer holds no list of models")]
    NoList,
    /// The new list is in use, and the next start will not have it.
    #[error("the model list could not be saved: {0}")]
    NotSaved(io::Error),
}

/// The language models of a list, or `None` when this is no list.
pub(crate) fn models_in(answer: &Value) -> Option<Vec<ModelInfo>> {
    let rows = ["data", "models"]
        .into_iter()
        .find_map(|name| answer.list(name))
        .or_else(|| answer.as_array().map(Vec::as_slice))?;
    Some(rows.iter().filter_map(ModelInfo::from_row).collect())
}

fn built_in() -> Vec<ModelInfo> {
    // Part of the program, and a test reads it.
    serde_json::from_str(BUILT_IN).unwrap_or_default()
}

fn index(models: Vec<ModelInfo>) -> BTreeMap<String, Arc<ModelInfo>> {
    models.into_iter().map(|model| (model.id.clone(), Arc::new(model))).collect()
}

/// `top` over `below`, field by field.
fn overlay(below: Option<ModelInfo>, top: &ModelInfo) -> ModelInfo {
    let below = below.unwrap_or_default();
    let top = top.clone();
    ModelInfo {
        name: [top.name, below.name, top.id.clone()].into_iter().find(|n| !n.is_empty()).unwrap_or_default(),
        id: top.id,
        context_window: top.context_window.or(below.context_window),
        max_output: top.max_output.or(below.max_output),
        images: top.images.or(below.images),
        pdfs: top.pdfs.or(below.pdfs),
        tools: top.tools.or(below.tools),
        output_schema: top.output_schema.or(below.output_schema),
        efforts: top.efforts.or(below.efforts),
        prices: top.prices.or(below.prices),
        decides: top.decides || below.decides,
        keeps_nothing: top.keeps_nothing.or(below.keeps_nothing),
        plan: top.plan.or(below.plan),
        unavailable: top.unavailable.or(below.unavailable),
        released: top.released.or(below.released),
        retires: top.retires.or(below.retires),
        successor: top.successor.or(below.successor),
        alias_of: top.alias_of.or(below.alias_of),
        likely_window: top.likely_window.or(below.likely_window),
    }
}

/// Neighbouring letters, for comparing names.
fn pairs(name: &str) -> Vec<[char; 2]> {
    let letters: Vec<char> = name.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
    letters.windows(2).map(|pair| [pair[0], pair[1]]).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn blink_row() -> Value {
        json!({
            "id": "openai/gpt-6.2-sol", "name": "GPT-6.2 Sol", "type": "language", "released": 1794873600,
            "context_window": 1050000, "max_tokens": 128000, "modalities": {"input": ["text", "image", "pdf"]},
            "supported_parameters": ["max_tokens", "tools", "structured_outputs"],
            "reasoning_options": [{"type": "toggle"}, {"type": "effort", "values": ["low", "high"]}],
            "prices": [
                {"unit": "input_token", "per": 1000000, "usd": 2}, {"unit": "output_token", "per": 1000000, "usd": 10},
                {"unit": "cache_read_token", "per": 1000000, "usd": 0.1},
                {"unit": "input_token", "per": 1000000, "usd": 9, "when": {"region": "eu"}},
                {"unit": "input_token", "per": 1000000, "usd": 8, "when": {"min_tokens": 272001, "region": "eu"}},
                {"unit": "input_token", "per": 1000000, "usd": 4, "when": {"min_tokens": 272001}},
                {"unit": "output_token", "per": 1000000, "usd": 15, "when": {"min_tokens": 272001}}
            ],
            "required_plan": "starter", "callable": true, "deprecated_at": null
        })
    }

    #[test]
    fn a_row_of_the_gateway_is_read_whole() {
        let model = ModelInfo::from_row(&blink_row()).unwrap();
        assert_eq!(model.window(), (1_050_000, false));
        assert_eq!((model.images, model.pdfs, model.tools), (Some(true), Some(true), Some(true)));
        assert_eq!(model.efforts.as_deref(), Some(&["low".to_owned(), "high".to_owned()][..]));
        let prices = model.prices.unwrap();
        assert_eq!((prices.base.input, prices.base.output, prices.base.cache_read), (2.0, 10.0, Some(0.1)));
        assert_eq!(prices.tiers.len(), 1);
        assert_eq!((prices.tiers[0].min_input, prices.tiers[0].rates.input), (272_001, 4.0));
        assert_eq!(model.unavailable, None);
    }

    #[test]
    fn a_decision_model_is_none_to_talk_to() {
        let row =
            |zdr: &str| json!({"id": "acme/yes", "type": "evaluation", "context_window": 32000, "zdr": zdr});
        let read = |row: Value| ModelInfo::from_row(&row).unwrap();
        let model = read(row("all"));
        assert!(model.decides);
        assert_eq!((model.tools, model.keeps_nothing), (Some(false), Some(true)));
        assert_eq!(read(row("some")).keeps_nothing, Some(true), "some of its providers do");
        assert_eq!(read(row("none")).keeps_nothing, Some(false));
        let other = read(blink_row());
        assert_eq!((other.decides, other.keeps_nothing), (false, None), "it wasn't said");
    }

    #[test]
    fn rows_of_other_servers_are_read() {
        let read = |row: Value| ModelInfo::from_row(&row).unwrap();
        let router = read(
            json!({"id": "a/b", "context_length": 1000, "architecture": {"input_modalities": ["text"]},
            "pricing": {"prompt": "0.000002", "completion": "0.00001"}, "top_provider": {"max_completion_tokens": 50}}),
        );
        assert_eq!(
            (router.context_window, router.max_output, router.images),
            (Some(1000), Some(50), Some(false))
        );
        assert!((router.prices.unwrap().base.output - 10.0).abs() < 1e-9);
        let vllm = read(json!({"id": "m", "max_model_len": 32768, "object": "model"}));
        assert_eq!(vllm.context_window, Some(32768));
        // The server was started with less than the model can take.
        let llama = read(json!({"id": "m", "meta": {"n_ctx_train": 131072, "n_ctx": 4096}}));
        assert_eq!(llama.context_window, Some(4096));
        let studio =
            read(json!({"id": "m", "type": "vlm", "max_context_length": 8192, "loaded_context_length": 4096,
            "capabilities": ["tool_use"]}));
        assert_eq!(
            (studio.context_window, studio.images, studio.tools),
            (Some(4096), Some(true), Some(true))
        );
        let claude = read(json!({"id": "claude-x", "display_name": "Claude X", "max_input_tokens": 1000000,
            "max_tokens": 128000, "capabilities": {"image_input": {"supported": true}}}));
        assert_eq!(
            (claude.name.as_str(), claude.window().0, claude.images),
            ("Claude X", 1_000_000, Some(true))
        );
    }

    /// MODEL-337
    #[test]
    fn dates_in_seconds_and_in_milliseconds_are_the_same_day() {
        let model = ModelInfo::from_row(
            &json!({"id": "m", "released": 1765000000, "deprecated_at": 1765000000000_u64}),
        )
        .unwrap();
        assert_eq!((model.released, model.retires), (Some(1_765_000_000), Some(1_765_000_000)));
        let at = |seconds| UNIX_EPOCH + Duration::from_secs(seconds);
        assert!(!model.is_retired(at(1_764_999_999)) && model.is_retired(at(1_765_000_000)));
        assert!(!ModelInfo::default().is_retired(at(9_000_000_000)));
    }

    /// MODEL-172, MODEL-173, MODEL-267
    #[test]
    fn an_unknown_model_can_be_used_and_is_marked_as_a_guess() {
        let catalog = Catalog::new("corp", None);
        let model = catalog.get("my-model");
        assert_eq!((model.name.as_str(), model.window()), ("my-model", (GUESSED_WINDOW, true)));
        assert_eq!((model.prices.as_ref(), model.images), (None, None));
        assert!(catalog.list().is_empty());

        catalog.define(ModelInfo {
            id: "my-model".into(),
            context_window: Some(32_000),
            ..ModelInfo::default()
        });
        assert_eq!(catalog.get("my-model").window(), (32_000, false));
        assert_eq!(catalog.list().len(), 1);
    }

    /// MODEL-173
    #[test]
    fn a_bad_list_changes_nothing_and_bad_rows_are_skipped() {
        let catalog = Catalog::new("blink", None);
        let before = catalog.list().len();
        for bad in [
            json!([]),
            json!({}),
            json!({"data": []}),
            json!({"data": [{"x": 1}]}),
            json!("<html>"),
            json!(null),
        ] {
            assert!(catalog.accept(&catalog.ask(), &bad).is_err(), "{bad}");
        }
        assert_eq!(catalog.list().len(), before);
        let mixed = json!({"data": [null, 5, {"id": ""}, {"id": "e", "type": "embedding"}, {"id": "m", "context_window": "x"}]});
        assert_eq!(catalog.accept(&catalog.ask(), &mixed).unwrap(), 1);
        assert!(catalog.get("m").window().1);
    }

    #[test]
    fn the_list_is_there_in_the_next_run_without_a_network() {
        let folder = tempfile::tempdir().unwrap();
        let cache = || Some(folder.path().join("deep").join("cache"));
        let first = Catalog::new("blink", cache());
        assert_eq!(first.age(), None);
        first.accept(&first.ask(), &json!({"data": [blink_row()]})).unwrap();
        assert!(first.age().unwrap() < Duration::from_secs(60));

        let second = Catalog::new("blink", cache());
        assert_eq!(second.list(), first.list());
        assert!(second.age().is_some());

        let file = folder.path().join("deep/cache/models-blink.json");
        fs::write(&file, "{\"version\":1,\"fet").unwrap();
        assert!(Catalog::new("blink", cache()).list().len() > 1, "a broken file gives the built-in list");
    }

    /// MODEL-171
    #[test]
    fn a_window_learned_from_an_error_outlives_a_new_list() {
        let catalog = Catalog::new("blink", None);
        catalog.learn_window("openai/gpt-6.2-sol", 262_144);
        catalog.accept(&catalog.ask(), &json!({"data": [blink_row()]})).unwrap();
        let model = catalog.get("openai/gpt-6.2-sol");
        assert_eq!((model.context_window, model.max_output), (Some(262_144), Some(128_000)));
        catalog.learn_window("openai/gpt-6.2-sol", 500_000);
        assert_eq!(catalog.get("openai/gpt-6.2-sol").context_window, Some(262_144), "never larger");
    }

    #[test]
    fn the_built_in_list_has_what_a_first_run_needs() {
        let all: Vec<ModelInfo> = serde_json::from_str(BUILT_IN).unwrap();
        for id in ["deepseek/deepseek-v4.1-flash-1214", "moonshotai/kimi-k3.1-pro", "zai/glm-5.4"] {
            let model = all.iter().find(|model| model.id == id).unwrap();
            assert!(!model.window().1 && model.tools == Some(true), "{id}");
        }
        // Prices and plans are the gateway's to say, and it can change them any day.
        assert!(all.iter().all(|model| model.prices.is_none() && model.plan.is_none()));
        assert!(BUILT_IN.len() < 32_000);
    }

    /// MODEL-226
    #[test]
    fn a_wrong_name_finds_its_neighbours() {
        let catalog = Catalog::new("blink", None);
        assert_eq!(catalog.similar("deepseek-v4.1-flash", 1), ["deepseek/deepseek-v4.1-flash-1214"]);
        assert!(catalog.similar("", 3).len() <= 3 && catalog.similar("xyzzy", 3).is_empty());
    }
}
