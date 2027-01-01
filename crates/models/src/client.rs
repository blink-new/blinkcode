use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    io::Write as _,
    path::PathBuf,
    pin::Pin,
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};

use blinkcode_api::{ModelClient, ModelError, ModelStream, Price, WaitsFor};
use blinkcode_net::{
    Net, NetError, Sent,
    reqwest::{
        RequestBuilder, Response,
        header::{HeaderName, HeaderValue},
    },
};
use blinkcode_protocol::{Cost, FinishReason, Masker, ModelEvent, ModelRequest, Part, Secret, model::Effort};
use flate2::{Compression, write::GzEncoder};
use serde_json::{Map, Value};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::{
    Catalog, CatalogError, ChosenEffort, Endpoint, Format, Key, ModelInfo, Own, Prices, Profile,
    ReasoningStyle, Temperature,
    catalog::Sizes,
    endpoint::{is_passed_on, safe_address},
    estimate_request,
    failure::{Place, Refusal, is_no_model, is_without_tools, retry_after, unreadable_call, window_in},
    full_name,
    history::Origin,
    json::Read,
    names::Names,
    printed::{PRINTED_LASTS, PrintedKey, Renews},
    profile::other_effort,
    reading::{Reading, was_cut},
    wire::{Call, Emitter, rough_size},
};

/// How often one call may be sent again with a field less. Nothing was answered by then.
const MOST_CORRECTIONS: usize = 5;
/// The slowest upload we wait for, in bytes a second.
const SLOWEST_UPLOAD: u64 = 10_000;
/// Less than this fits into one packet anyway.
const SMALLEST_PACKED: usize = 1_400;
/// The largest page of an error we read.
const LARGEST_REFUSAL: usize = 1024 * 1024;
const LARGEST_BODY: usize = crate::sse::MAX_EVENT_BYTES;
/// After its last word an answer gets this long to send its price and hang up.
const WAIT_FOR_PRICE: Duration = Duration::from_secs(10);
/// Many servers count tokens and never name a price, and some keep the line open.
const WAIT_AFTER_USAGE: Duration = Duration::from_secs(4);
const WAIT_FOR_END: Duration = Duration::from_secs(2);
/// A connection that says nothing this long after the computer woke up is dead.
const WAIT_AFTER_SLEEP: Duration = Duration::from_secs(10);
/// How long a server on this machine may take to list its models.
const LOCAL_PATIENCE: Duration = Duration::from_secs(1);
/// Keys of ours that a program for another provider has no business with.
const OUR_KEYS: [&str; 3] = ["BLINK_API_KEY", "BLINK_PROJECT_KEY", "BLINKCODE_API_KEY"];

/// Where values of the environment come from.
pub type Variables = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

#[derive(Clone)]
pub struct ClientOptions {
    /// Where the model list is kept between runs. Absent, it is fetched each time.
    pub cache_folder: Option<PathBuf>,
    /// Pay more for writing the prompt cache, and have it for an hour instead of five minutes.
    /// Only the Messages form lets us choose.
    pub cache_for_an_hour: bool,
    pub variables: Variables,
    /// For requests that name no effort, when nothing is set for their model either.
    pub effort: Option<Effort>,
    /// Nobody gets more than this, whatever they ask for.
    pub max_effort: Option<Effort>,
    /// Nothing goes to a provider that keeps anything of it.
    pub zero_retention: ZeroRetention,
    /// Is told every key this client uses, whenever it comes, so that all are hidden in what the
    /// session shows and saves.
    pub masker: Masker,
    /// What the person set for single models, by the name this endpoint knows them by.
    pub own: Arc<BTreeMap<String, Own>>,
    /// Runs a program that prints a key or headers, for whoever has to look at it before each start.
    /// Absent, it is just run.
    pub prints: Option<Prints>,
}

/// Gets `key` or `headers` and the line to run, and gives what was printed or why there is nothing.
pub type Prints = Arc<
    dyn Fn(&'static str, String) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send>>
        + Send
        + Sync,
>;

impl Default for ClientOptions {
    fn default() -> Self {
        Self {
            cache_folder: None,
            cache_for_an_hour: false,
            variables: Arc::new(|name| std::env::var(name).ok()),
            effort: None,
            max_effort: None,
            zero_retention: ZeroRetention::Off,
            masker: Masker::default(),
            own: Arc::default(),
            prints: None,
        }
    }
}

/// Whether requests may go to providers that keep something of them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ZeroRetention {
    #[default]
    Off,
    /// The person wants only those that keep nothing.
    Wanted,
    /// Their company does.
    Required,
}

/// What a person may be told about a gateway while `zeroRetention` is on, and no more than that.
pub const ASKS_BEHIND: &str =
    "asks the providers behind the gateway to keep nothing; the gateway itself isn't covered";

impl ZeroRetention {
    /// Why nothing may be sent to this model, by the name the person gave it and the one it has there.
    /// `behind` is whether a provider behind the gateway keeps nothing.
    pub fn problem(
        self,
        endpoint: &Endpoint,
        (model, there): (&str, &str),
        behind: Option<bool>,
    ) -> Option<String> {
        let (reason, whose) = match self {
            Self::Off => return None,
            Self::Wanted => ("`zeroRetention` is on", "you set `keepsNothing`"),
            Self::Required => {
                ("your company allows only providers that keep nothing", "your company sets `keepsNothing`")
            }
        };
        let is_gateway = endpoint.dialect.zero_retention;
        if is_gateway && behind == Some(false) {
            return Some(format!(
                "No provider of {model} keeps nothing, and {reason}. /model shows what can be used."
            ));
        }
        // A person may be content with a gateway that asks the providers behind it. For a company's rule
        // that isn't enough, because it says nothing of the gateway itself, wherever its address leads.
        let is_enough = endpoint.keeps_nothing
            || (is_gateway && self == Self::Wanted)
            || (!is_gateway && endpoint.stays_here() && !is_passed_on(there));
        (!is_enough).then(|| {
            format!(
                "{} doesn't promise to keep nothing of a request, and {reason}. Use a model on this \
                 computer, such as `--model ollama:NAME`, or a provider for which {whose}.",
                endpoint.title()
            )
        })
    }
}

/// Talks to the models of one [`Endpoint`]. Cheap to clone; clones share connections, the
/// model list, and what was learned about the server.
///
/// ```no_run
/// # async fn example() -> Result<(), blinkcode_api::ModelError> {
/// use blinkcode_models::{Client, ClientOptions, Endpoint};
/// use blinkcode_net::{Net, Settings};
///
/// let net = Net::new(Settings::from_env());
/// let client = Client::new(Endpoint::blink(), net, ClientOptions::default());
/// client.refresh_models().await?;
/// # Ok(()) }
/// ```
#[derive(Clone)]
pub struct Client(Arc<Inner>);

struct Inner {
    endpoint: Endpoint,
    net: Net,
    options: ClientOptions,
    catalog: Catalog,
    /// For models of others that don't say how much they can read.
    sizes: OnceLock<Sizes>,
    learned: Mutex<Learned>,
    /// Whose key pays now, when the program gave us the value itself. No other place keeps it, so
    /// after a change the old one is gone.
    signed_in: Mutex<Option<SignedIn>>,
    is_signed_out: AtomicBool,
    /// A key a program gave us.
    command_key: PrintedKey,
    /// Headers a program gave us, and when.
    headers: Mutex<BTreeMap<String, String>>,
    headers_asked: tokio::sync::Mutex<Option<Instant>>,
    /// A place for each request that may run at the same time, where there is a limit.
    places: Option<Arc<Semaphore>>,
    /// See [`Endpoint::is_ones_own`].
    is_ones_own: bool,
}

#[derive(Clone)]
struct SignedIn {
    /// Absent until the program in `renews` was asked for the first time.
    key: Option<Secret>,
    account: Option<String>,
    renews: Option<Renews>,
}

impl SignedIn {
    /// Nobody signed in or out since.
    fn is_still(&self, now: Option<&Self>) -> bool {
        match (&self.renews, now.and_then(|now| now.renews.as_ref())) {
            (Some(one), Some(other)) => Arc::ptr_eq(one, other),
            _ => false,
        }
    }
}

/// What this server refused, so that it isn't asked for the same twice.
#[derive(Default)]
struct Learned {
    refused: HashMap<String, BTreeSet<String>>,
    /// For a conversation: earlier reasoning up to this message is not accepted any more.
    reasoning_from: HashMap<String, usize>,
    /// What each conversation was told already. Some notices would come with every call.
    told: HashSet<(Option<String>, String)>,
    /// Whether the form that is only tried works for a model. Nobody knows before its first answer.
    tried: HashMap<String, bool>,
    /// For a model: what the person should hear with its next answer, because the last request got none.
    untold: HashMap<String, Vec<String>>,
    packing: Packing,
}

/// Whether requests go packed. What stands between us and the service may not be able to read that, and says so
/// in any way.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Packing {
    /// Nobody knows before the service has answered a packed one, and there is one try to find out.
    #[default]
    Untried,
    Works,
    /// It works, but the last request failed for some other reason. Until one is answered they go as they are,
    /// which leaves no doubt.
    Paused,
    /// For the rest of the session.
    Off,
}

fn how_to_start(provider: &str) -> Option<&'static str> {
    Some(match provider {
        "ollama" => "Start it with `ollama serve`, or open the app.",
        "lmstudio" => "Start it with `lms server start`, or in the app.",
        "llamacpp" => "Start it with `llama-server -m <model file>`.",
        "vllm" => "Start it with `vllm serve <model>`.",
        _ => return None,
    })
}

/// What a refusal says about a packed request.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Told {
    /// It is in the form the service has for errors, about something else. So the request was read.
    Read,
    /// It can't be read. While a new version of the service is put in place, an older one may say so later on.
    Unreadable,
    /// Anybody may have said it, for any reason.
    Nothing,
}

fn told(status: u16, said: &[u8]) -> Told {
    let text = String::from_utf8_lossy(said).to_lowercase();
    let is_about_reading =
        ["gzip", "encoding", "compress", "decode", "parse", "json"].iter().any(|word| text.contains(word));
    let has_its_form = || {
        serde_json::from_slice::<Value>(said)
            .is_ok_and(|said| said.get("error").is_some_and(Value::is_object))
    };
    match status {
        415 => Told::Unreadable,
        400 | 422 if is_about_reading => Told::Unreadable,
        _ if has_its_form() => Told::Read,
        _ => Told::Nothing,
    }
}

/// Those that a proxy gives for a request it can't read, and the ones for a fault of its own.
fn may_be_about_packing(status: u16) -> bool {
    !(400..500).contains(&status) || matches!(status, 400 | 403 | 411 | 413 | 415 | 422)
}

/// When a request began, and when its answer did.
#[derive(Clone, Copy)]
struct Begun {
    at: Instant,
    first_byte: Duration,
}

/// Up to this many bytes are packed at once, in a few milliseconds.
const QUICK_TO_PACK: usize = 100_000;

/// Megabytes take a good part of a second, and meanwhile nothing else may wait: not a key, and not what another
/// agent says.
async fn packed(body: Vec<u8>) -> std::io::Result<Vec<u8>> {
    if body.len() <= QUICK_TO_PACK {
        return gzip(&body);
    }
    tokio::task::spawn_blocking(move || gzip(&body)).await.map_err(std::io::Error::other)?
}

fn gzip(body: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut packed = GzEncoder::new(Vec::with_capacity(body.len() / 2), Compression::default());
    packed.write_all(body)?;
    packed.finish()
}

/// One request, ready to send.
struct Prepared {
    format: Format,
    url: String,
    body: Map<String, Value>,
    /// About how many bytes the body has when it is written.
    size: usize,
    names: Names,
    origin: Origin,
    profile: Profile,
    model: Arc<ModelInfo>,
}

impl Client {
    /// Does no work: no file is read and no connection is made before the first request.
    pub fn new(mut endpoint: Endpoint, net: Net, options: ClientOptions) -> Self {
        // Whoever doesn't want the server to be asked doesn't want its answer of last week either.
        let folder = options.cache_folder.clone().filter(|_| endpoint.list_url().is_some());
        let catalog = Catalog::new(&endpoint.id, folder);
        let places = endpoint.parallel.map(|most| Arc::new(Semaphore::new(most.max(1))));
        // Asked before the key moves to its place.
        let is_ones_own = endpoint.is_ones_own();
        let signed_in = match std::mem::take(&mut endpoint.key) {
            Key::Value(key) => {
                options.masker.add([key.clone()]);
                Some(SignedIn { key: Some(key), account: endpoint.account.take(), renews: None })
            }
            other => {
                endpoint.key = other;
                None
            }
        };
        Self(Arc::new(Inner {
            places,
            is_ones_own,
            endpoint,
            net,
            options,
            catalog,
            sizes: OnceLock::new(),
            learned: Mutex::default(),
            signed_in: Mutex::new(signed_in),
            is_signed_out: AtomicBool::default(),
            command_key: PrintedKey::new(),
            headers: Mutex::default(),
            headers_asked: tokio::sync::Mutex::default(),
        }))
    }

    /// The model servers that run on this machine right now, each with the models it has.
    /// Ollama, LM Studio, llama.cpp and vLLM are found at their usual addresses. Somebody who
    /// has none waits for nothing: a closed port answers at once.
    pub async fn find_local(net: &Net, options: &ClientOptions) -> Vec<Self> {
        Self::find_running(
            Endpoint::presets().iter().filter(|preset| preset.is_local()).cloned(),
            net,
            options,
            LOCAL_PATIENCE,
        )
        .await
    }

    /// Those of the given endpoints that answer in time and have a model.
    pub async fn find_running(
        endpoints: impl IntoIterator<Item = Endpoint>,
        net: &Net,
        options: &ClientOptions,
        patience: Duration,
    ) -> Vec<Self> {
        let asked: Vec<_> = endpoints
            .into_iter()
            .map(|endpoint| {
                let client = Self::new(endpoint, net.clone(), options.clone());
                tokio::spawn(async move {
                    let answer = tokio::time::timeout(patience, client.refresh_models()).await;
                    matches!(answer, Ok(Ok(count)) if count > 0).then_some(client)
                })
            })
            .collect();
        let mut found = Vec::new();
        for answer in asked {
            found.extend(answer.await.ok().flatten());
        }
        found
    }

    /// From now on this key pays, for every clone of this client. A call that is on its way ends
    /// with the key it has. `account` is who pays, when that is known.
    pub fn sign_in(&self, key: Secret, account: Option<String>) {
        self.0.options.masker.add([key.clone()]);
        self.signs_in(SignedIn { key: Some(key), account, renews: None });
    }

    /// The same with a key that comes from somewhere else each time it is too old or refused. Nobody is asked
    /// before the first request needs it.
    pub fn sign_in_by(&self, renews: Renews) {
        self.signs_in(SignedIn { key: None, account: None, renews: Some(renews) });
    }

    fn signs_in(&self, new: SignedIn) {
        *self.signed_in() = Some(new);
        self.0.is_signed_out.store(false, Ordering::SeqCst);
    }

    /// The key that the next request carries. `was_refused` is about the last one.
    pub async fn key_to_send(&self, was_refused: bool) -> Result<Option<Secret>, ModelError> {
        self.key(was_refused).await
    }

    pub fn is_signed_out(&self) -> bool {
        self.0.is_signed_out.load(Ordering::SeqCst)
    }

    /// From now on no request goes out, from no clone of this client, until somebody signs in.
    pub fn sign_out(&self) {
        self.0.is_signed_out.store(true, Ordering::SeqCst);
        *self.signed_in() = None;
    }

    /// The key of now without asking for a new one. To send it somewhere, take [`Self::key_to_send`].
    pub fn signed_in_key(&self) -> Option<Secret> {
        self.signed_in().as_ref().and_then(|now| now.key.clone())
    }

    fn signed_in(&self) -> MutexGuard<'_, Option<SignedIn>> {
        self.0.signed_in.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Without the key and the account, which [`Client::sign_in`] can change.
    pub fn endpoint(&self) -> &Endpoint {
        &self.0.endpoint
    }

    /// The models of this endpoint: window, output limit, prices, whether they see pictures.
    pub fn catalog(&self) -> &Catalog {
        &self.0.catalog
    }

    /// What is known about a model, with the person's own settings before all else.
    pub fn model(&self, id: &str) -> Arc<ModelInfo> {
        let mut known = self.0.catalog.get(self.name_there(id));
        if let Some(own) = self.own(id) {
            let model = Arc::make_mut(&mut known);
            model.context_window = own.context_window.or(model.context_window);
            model.max_output = own.max_output.or(model.max_output);
            model.images = own.images.or(model.images);
            model.pdfs = own.pdfs.or(model.pdfs);
            model.tools = own.tools.or(model.tools);
            model.efforts = own.efforts.clone().or_else(|| model.efforts.take());
            model.prices = own.prices.clone().or_else(|| model.prices.take());
        }
        if known.context_window.is_none() {
            let size = self.likely_window(self.name_there(id));
            Arc::make_mut(&mut known).likely_window = size;
        }
        if known.prices.is_none() && self.0.is_ones_own && !is_passed_on(self.name_there(id)) {
            Arc::make_mut(&mut known).prices = Some(Prices::default());
        }
        known
    }

    /// How much the model can read that Blink has by this name.
    pub fn size_at_blink(name: &str, cache_folder: Option<PathBuf>) -> Option<u64> {
        Sizes::read(cache_folder).of(name)
    }

    /// The same for a model of this client, as a guess. A server that somebody runs themselves often gives less room than
    /// the model could take, so nothing is guessed there.
    pub fn likely_window(&self, name: &str) -> Option<u64> {
        if self.0.is_ones_own || self.0.endpoint.id == "blink" {
            return None;
        }
        let sizes = self.0.sizes.get_or_init(|| Sizes::read(self.0.options.cache_folder.clone()));
        sizes.of(name)
    }

    /// The dearest price that can apply to a call with so many tokens: they may be written to the cache. `None` when
    /// nobody knows it.
    pub fn dearest(&self, model: &str, input: u64) -> Option<Price> {
        let known = self.model(model);
        let rates = known.prices.as_ref()?.for_input(input);
        Some(Price {
            input: rates.cache_write.map_or(rates.input, |write| write.max(rates.input)),
            cached_input: rates.cache_read.unwrap_or(rates.input),
            output: rates.output,
        })
    }

    /// It runs on this computer and wants no key, so nothing it does has a price.
    pub fn is_ones_own(&self) -> bool {
        self.0.is_ones_own
    }

    fn own(&self, model: &str) -> Option<&Own> {
        self.0.options.own.get(model)
    }

    /// What the provider calls this model. Rules about models are about this name, or anybody could
    /// get around them with a name of their own.
    pub fn name_there<'a>(&'a self, model: &'a str) -> &'a str {
        self.own(model).and_then(|own| own.name.as_deref()).unwrap_or(model)
    }

    /// A short name such as `kimi` in full. Only the Blink gateway has every maker.
    pub fn full_name(&self, named: &str) -> String {
        let full = full_name(named).filter(|_| self.0.endpoint.id == "blink");
        full.unwrap_or(named).to_owned()
    }

    /// The effort somebody wants: what they chose, or their settings.
    fn wanted_effort(&self, model: &str, chosen: Option<Effort>) -> Option<Effort> {
        let wanted = chosen.or_else(|| self.own(model)?.effort).or(self.0.options.effort);
        let Some(most) = self.0.options.max_effort else { return wanted };
        // Without a wish the maker's choice could be more than is allowed, and a level the model
        // doesn't have can stand for a higher one.
        let (profile, known) = (self.profile(model), self.model(model));
        let holds = |level: &Effort| {
            let real = profile.choose_effort(Some(*level), known.efforts.as_deref()).level();
            real.is_none_or(|real| real <= most)
        };
        let wanted = wanted.or(profile.effort.default).map_or(most, |wanted| wanted.min(most));
        let lower = [Effort::Xhigh, Effort::High, Effort::Medium, Effort::Low, Effort::Minimal];
        std::iter::once(wanted)
            .chain(lower.into_iter().filter(|level| *level < wanted))
            .find(holds)
            .or(Some(wanted))
    }

    /// The effort a model really works at when this one is chosen, or none.
    pub fn effort(&self, model: &str, chosen: Option<Effort>) -> ChosenEffort {
        let endpoint = &self.0.endpoint;
        let profile = self.profile(model);
        // A server we know nothing about isn't told, because it may refuse the word.
        let is_told = self.format_of(model, &profile) == Format::Messages
            || endpoint.dialect.reasoning != ReasoningStyle::None;
        if !is_told {
            return ChosenEffort::Unset;
        }
        profile.choose_effort(self.wanted_effort(model, chosen), self.model(model).efforts.as_deref())
    }

    fn format_of(&self, model: &str, profile: &Profile) -> Format {
        let own = self.own(model);
        let tries = own.and_then(|own| own.tries).filter(|_| self.learned().tried.get(model) != Some(&false));
        let wanted = own.and_then(|own| own.format).or(tries);
        wanted.unwrap_or_else(|| self.0.endpoint.format_for(&profile.formats))
    }

    /// The first request in a form that is only tried was refused, so the same one goes out in the usual one. Some
    /// proxies speak a form, and not for each of their models. Gives the line for the person.
    fn leave_form(&self, model: &str, format: Format, refused: &Refused) -> Option<String> {
        let own = self.own(model).filter(|own| own.format.is_none() && own.tries == Some(format))?;
        if !refused.may_be_the_form() || self.learned().tried.contains_key(model) {
            return None;
        }
        self.learned().tried.insert(model.to_owned(), false);
        let usual = self.format_of(model, &self.profile(model));
        if usual == format {
            return None;
        }
        let there = own.name.as_deref().unwrap_or(model);
        let word = |format| match format {
            Format::Chat => "chat",
            Format::Responses => "responses",
            Format::Messages => "messages",
        };
        Some(format!(
            "{} doesn't take requests for {there} as `{}`, so Blink Code sends `{}`. To stop trying, delete \
             `tryProtocol` of this model in your settings",
            self.0.endpoint.title(),
            word(format),
            word(usual),
        ))
    }

    pub fn profile(&self, model: &str) -> Profile {
        let info = self.model(model);
        Profile::of(info.alias_of.as_deref().unwrap_or(self.name_there(model)))
    }

    /// Fetches the model list and keeps it on disk. Returns how many models there are.
    pub async fn refresh_models(&self) -> Result<usize, ModelError> {
        let Some(url) = self.0.endpoint.list_url() else { return Ok(0) };
        let asked = self.0.catalog.ask();
        let answer = self.get_json(&url, false).await?;
        match self.0.catalog.accept(&asked, &answer) {
            Ok(count) => Ok(count),
            // The list is in use; the next start fetches it again.
            Err(CatalogError::NotSaved(_)) => Ok(self.0.catalog.list().len()),
            Err(error) => {
                let message = format!("{}: {error}.", self.0.endpoint.title());
                Err(ModelError::Unavailable { message, retry_after: None, status: None })
            }
        }
    }

    /// The server is one that somebody starts on this computer, and it isn't running. Says how to start it.
    pub async fn not_running(&self) -> Option<String> {
        if !self.0.endpoint.is_started_here() {
            return None;
        }
        match self.refresh_models().await {
            Err(ModelError::NotRunning { message }) => Some(message),
            _ => None,
        }
    }

    /// Opens the connection in the background, so that the next request finds it ready. For when a
    /// person comes, and needs a running Tokio runtime. No key is sent.
    pub fn open_early(&self) {
        let Ok(url) = self.resolve(&self.0.endpoint.base_url, "") else { return };
        let net = self.0.net.clone();
        tokio::spawn(async move { net.open_early(&url).await });
    }

    /// Refreshes the model list in the background when it is older than this. Needs a running
    /// Tokio runtime. If it fails, the old list stays.
    pub fn keep_models_fresh(&self, older_than: Duration) {
        let client = self.clone();
        tokio::spawn(async move {
            // The first look reads a file.
            let catalog = client.0.catalog.clone();
            let age = tokio::task::spawn_blocking(move || catalog.age()).await.ok().flatten();
            if age.is_none_or(|age| age > older_than) {
                client.refresh_models().await.ok();
            }
        });
    }

    /// What an earlier call cost, by the id of its `Start` event. For answers that were
    /// interrupted before their price came. `None` when the provider can't say, or not yet:
    /// it takes a second or two after the call.
    pub async fn price_of(&self, id: &str) -> Result<Option<Cost>, ModelError> {
        let Some(url) = &self.0.endpoint.generation_url else { return Ok(None) };
        // An id is made of these letters. Anything else would change the address.
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || "-_.:".contains(c)) {
            return Ok(None);
        }
        let answer = self.get_json(&url.replace("{id}", id), true).await?;
        let usd = ["data.total_cost", "data.cost", "data.usage.cost"]
            .iter()
            .find_map(|path| answer.at(path)?.as_f64())
            .filter(|usd| usd.is_finite() && *usd >= 0.0);
        Ok(usd.map(Cost::reported))
    }

    async fn get_json(&self, url: &str, needs_key: bool) -> Result<Value, ModelError> {
        let url = self.resolve(url, "")?;
        self.fetch_headers(false).await?;
        let key = match self.key(false).await {
            Ok(key) => key,
            Err(error) if needs_key => return Err(error),
            // Blink shows its model list to everybody.
            Err(_) => None,
        };
        let place = self.place(&url, "", key.as_ref());
        let http = self.0.net.client(&url).await.map_err(|error| place.unreachable(error))?;
        let request = self.with_headers(http.get(&url), key.as_ref(), Format::Chat)?;
        let request = request.timeout(Duration::from_secs(20));
        let response = self.ask(request, &url).await.map_err(|error| place.unreachable(error))?;
        if let Some(error) = self.0.net.redirected(&response) {
            return Err(place.unreachable(error));
        }
        let ok = response.status().is_success();
        let mut refusal = refusal(&response);
        refusal.body = read_all(response, LARGEST_BODY).await;
        match serde_json::from_slice(&refusal.body) {
            Ok(value) if ok => Ok(value),
            _ => Err(place.refused(&refusal)),
        }
    }

    /// Sends a question that has one short answer, not a stream.
    pub(crate) async fn post_json(&self, url: &str, model: &str, body: &Value) -> Result<Value, ModelError> {
        let url = self.resolve(url, model)?;
        let key = self.key(false).await?;
        let place = self.place(&url, model, key.as_ref());
        let http = self.0.net.client(&url).await.map_err(|error| place.unreachable(error))?;
        let request = http.post(&url).header("content-type", "application/json").body(body.to_string());
        let request = self.with_headers(request, key.as_ref(), Format::Chat)?;
        let response = self.ask(request, &url).await.map_err(|error| place.unreachable(error))?;
        if let Some(error) = self.0.net.redirected(&response) {
            return Err(place.unreachable(error));
        }
        let ok = response.status().is_success();
        let mut refusal = refusal(&response);
        refusal.body = read_all(response, LARGEST_REFUSAL).await;
        match serde_json::from_slice(&refusal.body) {
            Ok(value) if ok => Ok(value),
            _ => Err(place.refused(&refusal)),
        }
    }

    /// All requests here share the connection that was quicker to open.
    async fn ask(&self, request: RequestBuilder, url: &str) -> Result<Response, NetError> {
        let request = request.build().map_err(|error| self.0.net.explain(url, &error))?;
        self.0.net.send(request).await
    }

    fn resolve(&self, url: &str, model: &str) -> Result<String, ModelError> {
        let endpoint = &self.0.endpoint;
        endpoint.resolve(url, model, |name| (self.0.options.variables)(name)).map_err(|name| {
            let message = format!(
                "{} requires {name}. Set this environment variable and restart Blink Code.",
                endpoint.title()
            );
            ModelError::BadRequest { message }
        })
    }

    fn place(&self, url: &str, model: &str, key: Option<&Secret>) -> Place {
        Place {
            provider: self.0.endpoint.title().to_owned(),
            url: safe_address(url),
            model: model.to_owned(),
            sign_in: self.how_to_sign_in(key.is_some()),
            start: how_to_start(&self.0.endpoint.id),
            masker: Masker::new(
                key.cloned().into_iter().chain(self.fetched_headers().values().map(Secret::new)),
            ),
        }
    }

    fn how_to_sign_in(&self, has_key: bool) -> String {
        let id = &self.0.endpoint.id;
        if self.signed_in().as_ref().is_some_and(|now| now.renews.is_some()) {
            return "The key comes from `apiKeyHelper` in your settings. Run that command to check for errors.".into();
        }
        match &self.0.endpoint.key {
            // Never the command itself, which can hold a secret: these words end up in logs.
            Key::Command(_) => format!(
                "The key comes from `apiKeyHelper` of the provider `{id}`. Run that command to check for errors."
            ),
            _ if id == "blink" => "Sign in again with `blinkcode login`.".into(),
            _ if has_key => format!("Save another key with `blinkcode login {id}`."),
            _ => format!(
                "Set `apiKeyEnv` for `{id}` to the name of the environment variable that holds your key."
            ),
        }
    }

    fn learned(&self) -> MutexGuard<'_, Learned> {
        self.0.learned.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn key(&self, renew: bool) -> Result<Option<Secret>, ModelError> {
        loop {
            let Some(now) = self.signed_in().clone() else { break };
            let Some(renews) = &now.renews else { return Ok(now.key) };
            let key = renews(renew).await;
            let mut signed_in = self.signed_in();
            // While the program ran, somebody may have signed out, or in with another key.
            if let Some(held) = signed_in.as_mut().filter(|held| now.is_still(Some(held))) {
                let key = key.map_err(|message| ModelError::SignIn { message })?;
                self.0.options.masker.add([key.clone()]);
                held.key = Some(key.clone());
                return Ok(Some(key));
            }
        }
        let endpoint = &self.0.endpoint;
        if self.0.is_signed_out.load(Ordering::SeqCst) {
            return Err(ModelError::SignIn { message: format!("You signed out of {}.", endpoint.title()) });
        }
        match &endpoint.key {
            // A value is in `signed_in`.
            Key::None | Key::Value(_) => Ok(None),
            Key::Env(names) => {
                let set = names.iter().find_map(|name| {
                    (self.0.options.variables)(name).map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
                });
                match set.map(Secret::new) {
                    Some(key) => {
                        self.0.options.masker.add([key.clone()]);
                        Ok(Some(key))
                    }
                    None => Err(ModelError::SignIn {
                        message: format!(
                            "No key found for {}. Set {}.",
                            endpoint.title(),
                            names.join(" or ")
                        ),
                    }),
                }
            }
            Key::Command(command) => self.key_from(command, renew).await.map(Some),
        }
    }

    async fn key_from(&self, command: &[String], renew: bool) -> Result<Secret, ModelError> {
        let lasts = self.0.endpoint.key_lasts_ms;
        let print = self.printed_by(command, "key");
        let key = self.0.command_key.get("", lasts, renew, print).await;
        let key = key.map_err(|why| self.gave_none("key", &why))?;
        self.0.options.masker.add([key.clone()]);
        Ok(key)
    }

    fn gave_none(&self, what: &str, why: &str) -> ModelError {
        let setting = if what == "key" { "apiKeyHelper" } else { "headersHelper" };
        let message = format!("`{setting}` of `{}` returned no {what}: {why}.", self.0.endpoint.id);
        ModelError::SignIn { message }
    }

    /// What a program of the person prints, or why there is nothing.
    async fn printed_by(&self, command: &[String], what: &'static str) -> Result<String, String> {
        let too_long = "the command timed out after 30 s";
        if let (Some(prints), Some(line)) = (&self.0.options.prints, command.last()) {
            let printed = tokio::time::timeout(Duration::from_secs(30), prints(what, line.clone())).await;
            return printed.map_err(|_| too_long)?;
        }
        let mut run = program(command);
        run.stdin(std::process::Stdio::null()).kill_on_drop(true);
        for name in OUR_KEYS {
            run.env_remove(name);
        }
        let run = run.output();
        let output = tokio::time::timeout(Duration::from_secs(30), run)
            .await
            .map_err(|_| too_long)?
            .map_err(|error| error.to_string())?;
        if !output.status.success() {
            return Err(format!("the command exited with {}", output.status));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    /// Asks the program for headers where there is one, and keeps what it said.
    async fn fetch_headers(&self, renew: bool) -> Result<(), ModelError> {
        let command = &self.0.endpoint.headers_command;
        if command.is_empty() {
            return Ok(());
        }
        // Held while the program runs, so many agents ask it once.
        let mut asked = self.0.headers_asked.lock().await;
        let lasts = if renew { Duration::from_secs(5) } else { PRINTED_LASTS };
        if asked.is_some_and(|since| since.elapsed() < lasts) {
            return Ok(());
        }
        let printed = self.printed_by(command, "headers").await;
        let printed = printed.map_err(|why| self.gave_none("headers", &why))?;
        let headers: BTreeMap<String, String> = serde_json::from_str(&printed).map_err(|_| {
            self.gave_none(
                "headers",
                "it has to print a JSON object with texts, such as {\"X-Token\": \"…\"}",
            )
        })?;
        self.0.options.masker.add(headers.values().map(Secret::new));
        *self.fetched_headers() = headers;
        *asked = Some(Instant::now());
        Ok(())
    }

    fn fetched_headers(&self) -> MutexGuard<'_, BTreeMap<String, String>> {
        self.0.headers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn with_headers(
        &self,
        mut request: RequestBuilder,
        key: Option<&Secret>,
        format: Format,
    ) -> Result<RequestBuilder, ModelError> {
        let endpoint = &self.0.endpoint;
        let wrong = |name: &str| ModelError::BadRequest {
            message: format!("The header {name} for {} has letters a header can't have.", endpoint.title()),
        };
        request = request.header("accept-encoding", "identity");
        if format == Format::Messages && endpoint.dialect.version_in_body.is_none() {
            request = request.header("anthropic-version", "2023-06-01");
        }
        if let Some(key) = key {
            let (name, value) = match &endpoint.key_header {
                Some(header) => Endpoint::key_in(header, key),
                None => ("authorization", format!("Bearer {}", key.expose())),
            };
            let header = HeaderName::try_from(name).map_err(|_| wrong(name))?;
            let mut value = HeaderValue::try_from(value).map_err(|_| ModelError::SignIn {
                message: format!("The key for {} has letters a key can't have.", endpoint.title()),
            })?;
            value.set_sensitive(true);
            request = request.header(header, value);
        }
        for (name, value) in &endpoint.headers {
            let value = self.0.expand(value)?;
            let header = HeaderName::try_from(name.as_str()).map_err(|_| wrong(name))?;
            request = request.header(header, HeaderValue::try_from(value).map_err(|_| wrong(name))?);
        }
        for (name, value) in &*self.fetched_headers() {
            let header = HeaderName::try_from(name.as_str()).map_err(|_| wrong(name))?;
            let mut value = HeaderValue::try_from(value).map_err(|_| wrong(name))?;
            value.set_sensitive(true);
            request = request.header(header, value);
        }
        Ok(request)
    }

    fn prepare(&self, request: &ModelRequest) -> Result<Prepared, ModelError> {
        let endpoint = &self.0.endpoint;
        let profile = self.profile(&request.model);
        let format = self.format_of(&request.model, &profile);
        let origin = Origin {
            endpoint: endpoint.id.clone(),
            account: self
                .signed_in()
                .as_ref()
                .map_or_else(|| endpoint.account.clone(), |now| now.account.clone()),
            model: request.model.clone(),
            format,
        };
        let late = request.messages.iter().flat_map(|message| &message.parts).filter_map(|part| match part {
            Part::LateTools { tools, .. } => Some(tools),
            _ => None,
        });
        let tools = request.tools.iter().chain(late.flatten());
        let names = Names::new(tools.map(|tool| tool.name.as_str()));
        let model = self.model(&request.model);
        let (refused, reasoning_from) = {
            let learned = self.learned();
            let from = request.conversation.as_ref().and_then(|id| learned.reasoning_from.get(id)).copied();
            // After a compaction the history is shorter, and all of its reasoning is new.
            let from = from.filter(|from| *from <= request.messages.len()).unwrap_or(0);
            (learned.refused.get(&request.model).cloned().unwrap_or_default(), from)
        };
        let call = Call {
            request,
            endpoint,
            profile: &profile,
            model: &model,
            own: self.own(&request.model),
            origin: &origin,
            names: &names,
            refused: &refused,
            reasoning_from,
            cache_for_an_hour: self.0.options.cache_for_an_hour,
            zero_retention: self.wants_zero_retention(),
        };
        let mut body = call.body();
        let name = self.name_there(&request.model);
        if let Some(sent) = body.get_mut("model") {
            *sent = Value::from(name);
        }
        let url = self.resolve(&endpoint.url(format), name)?;
        let size = usize::try_from(rough_size(request)).unwrap_or(0);
        Ok(Prepared { format, url, body, size: size + size / 8 + 4_096, names, origin, profile, model })
    }

    /// A packed request failed. Says whether the same one has to go out at once as it is: when somebody says
    /// that it can't be read, or while nobody knows that packing works here. That is once for each request, for
    /// nothing goes packed after it.
    fn doubt_packing(&self, was_packed: bool, told: Told) -> bool {
        let mut learned = self.learned();
        // Another one that was on its way with this one may have found out already.
        let is_unknown = matches!(learned.packing, Packing::Untried | Packing::Off);
        let goes_again = was_packed && (told == Told::Unreadable || is_unknown);
        if goes_again {
            learned.packing = Packing::Off;
        } else if was_packed {
            learned.packing = Packing::Paused;
        }
        goes_again
    }

    /// The service has answered.
    fn trust_packing(&self, was_packed: bool) {
        let mut learned = self.learned();
        if learned.packing == Packing::Paused || (was_packed && learned.packing == Packing::Untried) {
            learned.packing = Packing::Works;
        }
    }

    /// Sends it and waits for the first sign of life.
    async fn send(
        &self,
        prepared: &Prepared,
        key: Option<&Secret>,
        place: &Place,
    ) -> Result<Response, Refused> {
        let endpoint = &self.0.endpoint;
        let http = self.0.net.client(&prepared.url).await.map_err(|error| place.unreachable(error))?;
        let started = Instant::now();
        // Room for all of it from the start; growing would copy megabytes again and again.
        let mut body = Vec::with_capacity(prepared.size);
        serde_json::to_writer(&mut body, &prepared.body).map_err(|error| ModelError::BadRequest {
            message: format!("The request can't be written: {error}."),
        })?;
        let bytes = body.len();
        // On a slow line the upload is a good part of the wait, and text gets to less than half.
        let is_packed =
            endpoint.dialect.gzip_up_to.is_some_and(|most| (SMALLEST_PACKED..=most).contains(&bytes))
                && matches!(self.learned().packing, Packing::Untried | Packing::Works)
                && !self.0.net.is_opened_on_the_way();
        if is_packed {
            body = packed(body).await.map_err(|error| ModelError::BadRequest {
                message: format!("Couldn't compress the request: {error}"),
            })?;
        }
        let patience = Duration::from_secs(endpoint.first_byte_seconds + body.len() as u64 / SLOWEST_UPLOAD);
        let request = http
            .post(&prepared.url)
            .header("content-type", "application/json")
            .header("accept", "text/event-stream");
        let request = if is_packed { request.header("content-encoding", "gzip") } else { request };
        let sent = body.len();
        let request = request.body(body);
        let request = self.with_headers(request, key, prepared.format)?;
        tracing::debug!(target: "model", url = place.url, model = place.model, bytes, sent, "asking");
        let mut response = match tokio::time::timeout(patience, self.ask(request, &prepared.url)).await {
            Ok(Ok(response)) => response,
            Ok(Err(error)) => {
                let was_unreadable = self.doubt_packing(is_packed, Told::Nothing);
                self.0.net.renew().await;
                let error = place.unreachable(error);
                tracing::debug!(target: "model", ms = started.elapsed().as_millis() as u64, %error, "no answer");
                return Err(Refused { was_unreadable, ..error.into() });
            }
            Err(_) => {
                let was_unreadable = self.doubt_packing(is_packed, Told::Nothing);
                self.0.net.renew().await;
                let message = format!(
                    "{} didn't start responding within {} s ({})",
                    endpoint.title(),
                    patience.as_secs(),
                    place.url
                );
                let error = ModelError::Unavailable {
                    message: place.clean(&message),
                    retry_after: None,
                    status: None,
                };
                return Err(Refused { was_unreadable, ..error.into() });
            }
        };
        let status = response.status().as_u16();
        tracing::debug!(target: "model", ms = started.elapsed().as_millis() as u64, status, "first sign of life");
        if let Some(error) = self.0.net.redirected(&response) {
            return Err(place.unreachable(error).into());
        }
        let is_page = header(&response, "content-type").is_some_and(|kind| kind.contains("text/html"));
        if response.status().is_success() && !is_page {
            self.trust_packing(is_packed);
            response.extensions_mut().insert(Begun { at: started, first_byte: started.elapsed() });
            return Ok(response);
        }
        let mut refusal = refusal(&response);
        refusal.body = read_all(response, LARGEST_REFUSAL).await;
        refusal.sent = bytes;
        let was_unreadable = match told(status, &refusal.body) {
            Told::Read if !is_page => {
                self.trust_packing(is_packed);
                false
            }
            told => may_be_about_packing(status) && self.doubt_packing(is_packed, told),
        };
        let mut error = place.refused(&refusal);
        if is_without_tools(&refusal) {
            error = self.needs_tools(&place.model);
        }
        Err(Refused {
            error,
            no_such_model: is_no_model(&refusal),
            unreadable_call: unreadable_call(&refusal),
            status: Some(status),
            body: String::from_utf8_lossy(&refusal.body).into_owned(),
            was_unreadable,
        })
    }

    /// Every step of the work is a tool call, so a model without them can't do anything here.
    fn needs_tools(&self, model: &str) -> ModelError {
        let instead = self.others("These can", |other| other.tools == Some(true));
        ModelError::BadRequest {
            message: format!("{model} can't use tools, and nothing works here without them. {instead}"),
        }
    }

    /// Up to three models that fit, the newest first.
    fn others(&self, title: &str, fits: impl Fn(&ModelInfo) -> bool) -> String {
        let mut others: Vec<_> = self.catalog().list().into_iter().filter(|other| fits(other)).collect();
        others.sort_by_key(|other| std::cmp::Reverse(other.released));
        let names: Vec<&str> = others.iter().take(3).map(|other| other.id.as_str()).collect();
        match names.is_empty() {
            true => "Choose another one with /model or --model.".to_owned(),
            false => format!("{title}: {}.", names.join(", ")),
        }
    }

    /// Each request asks for providers behind the gateway that keep nothing, see [`ASKS_BEHIND`].
    pub fn wants_zero_retention(&self) -> bool {
        self.0.options.zero_retention != ZeroRetention::Off && self.0.endpoint.dialect.zero_retention
    }

    /// Why nothing may be sent for this model while only providers count that keep nothing.
    pub fn retention_problem(&self, model: &str) -> Option<String> {
        // What counts is the model that gets the request, whatever the person calls it.
        let there = self.name_there(model);
        let behind = self.model(there).keeps_nothing;
        self.0.options.zero_retention.problem(&self.0.endpoint, (model, there), behind)
    }

    /// Something in the request this server doesn't take, and that we can do without. Returns
    /// a line for the person, or `None` when sending again can't help.
    fn learn(&self, request: &ModelRequest, prepared: &Prepared, refused: &Refused) -> Option<String> {
        let provider = self.0.endpoint.title();
        if let ModelError::ContextTooLong { .. } = &refused.error {
            if let Some(window) = window_in(&refused.body) {
                self.0.catalog.learn_window(&request.model, window);
            }
            return None;
        }
        let ModelError::BadRequest { .. } = &refused.error else { return None };
        let said = refused.body.to_lowercase();
        if is_about_old_reasoning(&said) {
            // Without a name there is nothing to remember it by.
            let conversation = request.conversation.clone()?;
            let mut learned = self.learned();
            let from = learned.reasoning_from.insert(conversation, request.messages.len());
            // It was left out already, so something else is wrong.
            return (from != Some(request.messages.len()))
                .then(|| format!("{provider} no longer accepts earlier reasoning, so Blink Code omits it"));
        }
        let own = self.own(&request.model);
        let field = refused_field(&said, &prepared.body)
            .filter(|field| !own.is_some_and(|own| own.fields.contains_key(field)))?;
        let added = self.learned().refused.entry(request.model.clone()).or_default().insert(field.clone());
        added.then(|| {
            format!("{provider} doesn't accept `{field}`, so Blink Code will omit it from future requests")
        })
    }

    pub(crate) async fn open(&self, mut request: ModelRequest) -> Result<ModelStream, Refused> {
        request.effort = self.wanted_effort(&request.model, request.effort);
        request.temperature =
            request.temperature.or_else(|| self.own(&request.model).and_then(|own| own.temperature));
        if !request.tools.is_empty() && self.model(&request.model).tools == Some(false) {
            return Err(self.needs_tools(&request.model).into());
        }
        if let Some(message) = self.retention_problem(&request.model) {
            return Err(ModelError::BadRequest { message }.into());
        }
        // Waiting here counts for no time limit: nothing was sent yet.
        let seat = match &self.0.places {
            Some(places) => Arc::clone(places).acquire_owned().await.ok(),
            None => None,
        };
        self.fetch_headers(false).await?;
        let mut key = self.key(false).await?;
        let mut notices = self.learned().untold.remove(&request.model).unwrap_or_default();
        let (mut renewed, mut has_left) = (false, false);
        for _ in 0..MOST_CORRECTIONS {
            let prepared = self.prepare(&request)?;
            let place = self.place(&prepared.url, &request.model, key.as_ref());
            match self.send(&prepared, key.as_ref(), &place).await {
                Ok(response) => {
                    self.learned().tried.entry(request.model.clone()).or_insert(true);
                    return Ok(self.read(&request, prepared, place, response, notices, seat));
                }
                Err(Refused { unreadable_call: Some(raw), .. }) => {
                    return Ok(written_as_text(raw, &request.model));
                }
                Err(refused) => {
                    // Somebody may have signed in while this call was on its way.
                    let has_another = self
                        .signed_in()
                        .as_ref()
                        .is_some_and(|now| now.renews.is_some() || now.key.as_ref() != key.as_ref())
                        || matches!(self.0.endpoint.key, Key::Command(_))
                        || !self.0.endpoint.headers_command.is_empty();
                    let expired = has_another && matches!(refused.error, ModelError::SignIn { .. });
                    if expired && !std::mem::replace(&mut renewed, true) {
                        self.fetch_headers(true).await?;
                        key = self.key(true).await?;
                    } else if let Some(notice) = self.learn(&request, &prepared, &refused) {
                        notices.push(notice);
                    } else if refused.was_unreadable {
                        tracing::debug!(target: "model", "once more, unpacked");
                    } else if let Some(notice) = self.leave_form(&request.model, prepared.format, &refused) {
                        has_left = true;
                        notices.push(notice);
                    } else {
                        if has_left && refused.may_be_the_form() {
                            // Nor was it the form, so nothing is known about it.
                            self.learned().tried.remove(&request.model);
                        } else if !notices.is_empty() {
                            // Some proxies let a model rest after a refusal, and then this one came too early.
                            self.learned().untold.insert(request.model.clone(), notices);
                        }
                        return Err(refused);
                    }
                }
            }
        }
        Err(ModelError::BadRequest {
            message: format!("{} refuses one part of the request after another.", self.0.endpoint.title()),
        }
        .into())
    }

    fn read(
        &self,
        request: &ModelRequest,
        prepared: Prepared,
        place: Place,
        response: Response,
        mut notices: Vec<String>,
        seat: Option<OwnedSemaphorePermit>,
    ) -> ModelStream {
        let Prepared { format, names, origin, profile, model, .. } = prepared;
        if request.temperature.is_some() && profile.temperature == Temperature::Fixed {
            notices
                .push(format!("The maker of {} fixed its temperature, so yours is not used.", request.model));
        }
        if let Some(asked) = request.effort {
            let chosen = self.effort(&request.model, Some(asked));
            notices.extend(other_effort(&request.model, asked, &chosen));
        }
        let own = self.own(&request.model);
        notices.extend(own.and_then(|own| own.complaint(&request.model)));
        let id = header(&response, "x-generation-id").or_else(|| header(&response, "request-id"));
        let mut to = Emitter::new(origin, names, model.prices.clone(), id);
        to.own_prices = own.is_some_and(|own| own.prices.is_some());
        notices.iter().for_each(|notice| to.notice(notice));
        let is_json = header(&response, "content-type").is_some_and(|kind| kind.contains("json"));
        let packed = header(&response, "content-encoding").filter(|how| how != "identity");
        // Only servers people run themselves cut a prompt without a word. Of all others the log tells.
        let may_cut = self.0.endpoint.is_started_here();
        let is_counted = may_cut || tracing::enabled!(target: "model", tracing::Level::DEBUG);
        let mut reading = Reading::new(format, &profile, to, place.clone());
        reading.ends_without_reason = self.0.endpoint.dialect.ends_without_reason;
        let live = Live {
            reading,
            response,
            place,
            idle: Duration::from_secs(self.0.endpoint.idle_seconds.max(1)),
            silent: Duration::ZERO,
            whole: is_json.then(Vec::new),
            packed,
            estimate: if is_counted { estimate_request(request) } else { 0 },
            may_cut,
            model: request.model.clone(),
            conversation: request.conversation.clone(),
            client: self.clone(),
            _seat: seat,
        };
        Box::pin(futures_util::stream::unfold(live, |mut live| async move {
            let item = live.next().await?;
            Some((item, live))
        }))
    }
}

impl Inner {
    fn expand(&self, value: &str) -> Result<String, ModelError> {
        self.endpoint.expand(value, |name| (self.options.variables)(name)).map_err(|name| {
            let message = format!("A header for {} needs {name}. Set this variable.", self.endpoint.title());
            ModelError::BadRequest { message }
        })
    }
}

#[async_trait::async_trait]
impl ModelClient for Client {
    /// The one thing done twice here is a request the server refused before it answered
    /// anything, sent again without the part it refused. Everything else is the engine's call.
    async fn stream(&self, request: ModelRequest) -> Result<ModelStream, ModelError> {
        self.open(request).await.map_err(|refused| refused.error)
    }

    fn waits_for(&self, _model: &str) -> Option<WaitsFor> {
        let provider = self.0.endpoint.title().to_owned();
        let net = &self.0.net;
        Some(WaitsFor {
            provider,
            is_connecting: net.is_opening(),
            connections: net.connections(),
            connected_ms: net.connected_in().as_millis() as u64,
        })
    }
}

pub(crate) struct Refused {
    pub error: ModelError,
    /// The provider doesn't have it, or not for this account.
    pub no_such_model: bool,
    /// The server failed on the call its own model wrote, which was this.
    unreadable_call: Option<String>,
    status: Option<u16>,
    /// As it came, for finding out what was refused. Never shown.
    body: String,
    /// It went packed, and somebody on the way may not have been able to read that.
    was_unreadable: bool,
}

impl Refused {
    /// The server may not take this form of requests, or not for this model.
    fn may_be_the_form(&self) -> bool {
        matches!(self.status, Some(400 | 404 | 405 | 501))
            && !matches!(self.error, ModelError::ContextTooLong { .. })
    }
}

impl From<ModelError> for Refused {
    fn from(error: ModelError) -> Self {
        Self {
            error,
            no_such_model: false,
            unreadable_call: None,
            status: None,
            body: String::new(),
            was_unreadable: false,
        }
    }
}

/// The call as the model wrote it, with a mark by which the engine knows it: it tells the model
/// that nothing was run, and how to do it right.
fn written_as_text(raw: String, model: &str) -> ModelStream {
    let events = [
        ModelEvent::Start { model: Some(model.to_owned()), id: None },
        ModelEvent::TextDelta { text: format!("<tool_call>\n{raw}") },
        ModelEvent::Finish { reason: FinishReason::Stop },
    ];
    Box::pin(futures_util::stream::iter(events.map(Ok)))
}

fn is_about_old_reasoning(said: &str) -> bool {
    ["invalid_encrypted_content", "encrypted content could not be verified", "invalid `signature`"]
        .iter()
        .any(|words| said.contains(words))
        || (said.contains("thinking") && said.contains("cannot be modified"))
        || (said.contains("thinking") && said.contains("prefix"))
}

/// The optional field an error is about. The words come from many servers, so both have to be
/// there: the name of a field we sent, and that it is not welcome.
///
/// Settings of the person, such as the temperature, are not on the list: a refusal of those is
/// told, and not worked around behind their back.
fn refused_field(said: &str, body: &Map<String, Value>) -> Option<String> {
    const OPTIONAL: &[&str] = &[
        "stream_options",
        "session_id",
        "prompt_cache_key",
        "parallel_tool_calls",
        "reasoning_details",
        "reasoning_content",
        "reasoning_effort",
        "eager_input_streaming",
        "cache_control",
        "defer_loading",
        "tool_reference",
        "additional_tools",
        "output_config",
        "thinking",
        "display",
        "include",
        "store",
        "usage",
        "reasoning",
    ];
    /// Those of them that also turn up in ordinary sentences.
    const WORDS: &[&str] = &["thinking", "display", "include", "store", "usage", "reasoning"];
    const UNWELCOME: &[&str] = &[
        "unknown",
        "unsupported",
        "not support",
        "n't support",
        "unrecognized",
        "unexpected",
        "extra",
        "not permitted",
        "not allowed",
        "additional propert",
        "no such field",
    ];
    // "reasoning_content must be passed back" asks for more of it, not for less.
    if ["must be passed", "missing", "is required"].iter().any(|words| said.contains(words))
        || !UNWELCOME.iter().any(|words| said.contains(words))
    {
        return None;
    }
    // "acme/reasoning-1 is not supported" is about the model.
    let model = body.get("model").and_then(Value::as_str).unwrap_or_default().to_lowercase();
    let said = without_name(said, &model);
    let sent = Value::Object(body.clone()).to_string();
    // The first one named is what the error is about; others come up in the advice behind it.
    paths(&said).find_map(|(path, before, after)| {
        // Some servers send back what they got. There it is the key of an object.
        let is_key = after.starts_with("\":") || after.starts_with("':");
        let is_echo = is_key && before.trim_end_matches(['"', '\'', ' ', '\n']).ends_with(['{', ',']);
        let is_model = before.trim_end_matches([' ', '`', '"', '\'']).ends_with("model");
        if is_echo || is_model || before.ends_with('/') || after.starts_with('/') {
            return None;
        }
        // In `thinking.adaptive.display` it is the last one that is refused.
        let field = path.rsplit('.').find_map(|part| OPTIONAL.iter().find(|field| **field == part))?;
        let is_meant = !WORDS.contains(field) || path.contains('.') || is_singled_out(before, after);
        (is_meant && sent.contains(&format!("\"{field}\""))).then(|| (*field).to_owned())
    })
}

/// The text without this name, where it stands by itself.
fn without_name(text: &str, name: &str) -> String {
    let is_part = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for (at, _) in text.match_indices(name).filter(|_| !name.is_empty()) {
        let end = at + name.len();
        if !text[..at].ends_with(is_part) && !text[end..].starts_with(is_part) {
            out.push_str(&text[done..at]);
            done = end;
        }
    }
    out.push_str(&text[done..]);
    out
}

/// Names and dotted paths in a text, each with what stands before and behind it.
fn paths(text: &str) -> impl Iterator<Item = (&str, &str, &str)> {
    let is_part = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '.';
    let mut at = 0;
    std::iter::from_fn(move || {
        let start = at + text[at..].find(is_part)?;
        let end = text[start..].find(|c| !is_part(c)).map_or(text.len(), |length| start + length);
        at = end;
        // The full stop of a sentence is no part of the name.
        let path = text[start..end].trim_end_matches('.');
        Some((path, &text[..start], &text[start + path.len()..]))
    })
}

/// Whether an ordinary word is meant as the name of a field: "temperature is not supported
/// with reasoning models" is not about `reasoning`.
fn is_singled_out(before: &str, after: &str) -> bool {
    let before = before.trim_end();
    before.ends_with([':', '`', '"', '\'', '['])
        || ["field", "parameter", "property", "argument", "name", "key", "support"]
            .iter()
            .any(|word| before.ends_with(word))
        || [":", " is not support", " is unsupported", " is not allowed", " is not permitted"]
            .iter()
            .any(|words| after.starts_with(words))
}

fn header(response: &Response, name: &str) -> Option<String> {
    response.headers().get(name)?.to_str().ok().map(str::to_owned)
}

fn refusal(response: &Response) -> Refusal {
    Refusal {
        status: Some(response.status().as_u16()),
        request_id: ["x-generation-id", "x-request-id", "request-id"]
            .iter()
            .find_map(|n| header(response, n)),
        retry_after: retry_after(|name| header(response, name)),
        body: Vec::new(),
        sent: 0,
    }
}

/// What can be read of a body, up to a size and for a while. An error message that is cut
/// still says more than none.
async fn read_all(mut response: Response, most: usize) -> Vec<u8> {
    let mut body = Vec::new();
    while let Ok(Ok(Some(piece))) = tokio::time::timeout(Duration::from_secs(15), response.chunk()).await {
        body.extend_from_slice(&piece[..piece.len().min(most - body.len())]);
        if body.len() == most {
            break;
        }
    }
    body
}

/// An answer that is coming in. Dropping it hangs up.
struct Live {
    reading: Reading,
    response: Response,
    place: Place,
    idle: Duration,
    /// For how long nothing came, not counting the time the computer slept.
    silent: Duration,
    /// Collects an answer that is not a stream.
    whole: Option<Vec<u8>>,
    packed: Option<String>,
    /// How many tokens we think we sent, or 0 when it doesn't matter.
    estimate: u64,
    /// See [`Endpoint::is_started_here`].
    may_cut: bool,
    model: String,
    conversation: Option<String>,
    client: Client,
    /// Whoever waits for a place gets it when this answer is over.
    _seat: Option<OwnedSemaphorePermit>,
}

impl Live {
    /// One line for `--debug` when the first word comes, thinking and calls included. Everything counts
    /// from the beginning of the request.
    fn tell_times(&mut self, item: &Result<ModelEvent, ModelError>) {
        let is_word = matches!(
            item,
            Ok(ModelEvent::TextDelta { .. }
                | ModelEvent::ReasoningDelta { .. }
                | ModelEvent::ToolCallStart { .. })
        );
        if !is_word {
            return;
        }
        let id = header(&self.response, "x-generation-id").unwrap_or_default();
        let sent = self.response.extensions().get::<Sent>().copied().unwrap_or_default();
        let Some(begun) = self.response.extensions_mut().remove::<Begun>() else { return };
        let ms = |time: Duration| time.as_millis() as u64;
        tracing::debug!(
            target: "model",
            model = self.model,
            connected_ms = ms(sent.connected),
            sent_ms = ms(sent.whole),
            first_byte_ms = ms(begun.first_byte),
            first_word_ms = ms(begun.at.elapsed()),
            id,
            "times"
        );
    }

    async fn next(&mut self) -> Option<Result<ModelEvent, ModelError>> {
        loop {
            if let Some(item) = self.reading.ready.pop_front() {
                let item = self.look_at(item);
                self.tell_times(&item);
                if self.was_told(&item) {
                    continue;
                }
                return Some(item);
            }
            if self.reading.over {
                return None;
            }
            if let Some(how) = self.packed.take() {
                let why = format!("it came packed with {how}, which was not asked for");
                self.reading.end(Some(self.place.interrupted(&why)));
                continue;
            }
            match self.piece().await {
                Ok(Some(bytes)) => self.take(&bytes),
                Ok(None) => match self.whole.take() {
                    Some(body) => self.reading.whole(&body),
                    None => self.reading.end(None),
                },
                Err(error) => self.reading.end(Some(error)),
            }
        }
    }

    fn take(&mut self, bytes: &[u8]) {
        match &mut self.whole {
            None => self.reading.feed(bytes),
            Some(body) if body.len() + bytes.len() <= LARGEST_BODY => body.extend_from_slice(bytes),
            Some(_) => self.reading.end(Some(self.place.interrupted("it is larger than 64 MB"))),
        }
    }

    fn was_told(&self, item: &Result<ModelEvent, ModelError>) -> bool {
        let Ok(ModelEvent::Notice { text }) = item else { return false };
        !self.client.learned().told.insert((self.conversation.clone(), text.clone()))
    }

    fn look_at(&mut self, item: Result<ModelEvent, ModelError>) -> Result<ModelEvent, ModelError> {
        match &item {
            // It is the one that was asked, under the name it has there.
            Ok(ModelEvent::Start { model: Some(name), id })
                if *name != self.model && name == self.client.name_there(&self.model) =>
            {
                return Ok(ModelEvent::Start { model: Some(self.model.clone()), id: id.clone() });
            }
            Ok(ModelEvent::Usage { usage, .. }) if !self.may_cut && was_cut(self.estimate, usage) => {
                tracing::debug!(target: "model", counted = usage.input, estimate = self.estimate, "fewer tokens than expected");
            }
            Ok(ModelEvent::Usage { usage, .. }) if was_cut(self.estimate, usage) => {
                let text = format!(
                    "{} read only {} of about {} tokens. It cut off the rest, which can hold your \
                     instructions. Start it with a larger context window.",
                    self.place.provider, usage.input, self.estimate
                );
                self.reading.ready.push_front(Ok(ModelEvent::Notice { text }));
            }
            Err(ModelError::ContextTooLong { message }) => {
                if let Some(window) = window_in(message) {
                    self.client.catalog().learn_window(&self.model, window);
                }
            }
            _ => {}
        }
        item
    }

    /// The next bytes, `None` at the end, or why there are none.
    async fn piece(&mut self) -> Result<Option<Vec<u8>>, ModelError> {
        loop {
            // After its last word the answer has little time left, before that it has plenty.
            let limit = match (self.reading.has_finished(), self.reading.has_price()) {
                (false, _) => self.idle,
                (true, false) if self.reading.has_usage() => WAIT_AFTER_USAGE.min(self.idle),
                (true, false) => WAIT_FOR_PRICE.min(self.idle),
                (true, true) => WAIT_FOR_END.min(self.idle),
            };
            let step = limit.saturating_sub(self.silent).min(Duration::from_secs(5));
            let (clock, wall) = (Instant::now(), SystemTime::now());
            match tokio::time::timeout(step, self.response.chunk()).await {
                Ok(Ok(piece)) => {
                    self.silent = Duration::ZERO;
                    return Ok(piece.map(|bytes| bytes.to_vec()));
                }
                Ok(Err(error)) => {
                    let why = blinkcode_net::describe(&error);
                    self.client.0.net.renew().await;
                    return Err(self.place.interrupted(&why));
                }
                Err(_) => {}
            }
            let passed = clock.elapsed().max(wall.elapsed().unwrap_or_default());
            self.silent = silent_after(self.silent, step, passed, limit);
            if self.silent >= limit {
                self.client.0.net.renew().await;
                let why = format!(
                    "nothing came for {} seconds. If this happens often, a proxy may hold the stream back; \
                     raise `idleTimeoutMs` of this provider in the settings",
                    limit.as_secs()
                );
                return Err(self.place.interrupted(&why));
            }
        }
    }
}

/// How long nothing came, after one more step without a word. `passed` is that step by the clock
/// that goes on while the computer sleeps: whoever just woke up has to notice a dead connection
/// soon, and not after the rest of a long limit.
fn silent_after(silent: Duration, step: Duration, passed: Duration, limit: Duration) -> Duration {
    let silent = silent + step;
    if passed > step + Duration::from_secs(20) {
        return silent.max(limit.saturating_sub(WAIT_AFTER_SLEEP));
    }
    silent
}

/// A program with its arguments. On Windows `cmd /C` has a line of the person's behind it.
fn program(command: &[String]) -> tokio::process::Command {
    let (name, args) = command.split_first().map_or(("", &[][..]), |(name, args)| (name.as_str(), args));
    if cfg!(windows)
        && let ("cmd", [_, line]) = (name, args)
    {
        return blinkcode_api::shell_line(line).into();
    }
    let mut program = tokio::process::Command::new(name);
    program.args(args);
    program
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// MODEL-053
    #[test]
    fn after_a_sleep_ten_seconds_are_left() {
        let s = Duration::from_secs;
        assert_eq!(silent_after(s(5), s(5), s(5), s(300)), s(10));
        assert_eq!(silent_after(s(5), s(5), s(600), s(300)), s(290));
        assert_eq!(silent_after(s(292), s(5), s(600), s(300)), s(297), "never more than there was");
    }

    /// MODEL-141, MODEL-176, MODEL-138
    #[test]
    fn a_refused_field_is_found_and_a_missing_one_is_not_taken_for_it() {
        let body = json!({"model": "m", "stream_options": {}, "reasoning_effort": "high",
            "messages": [{"role": "assistant", "reasoning_content": "x"}]});
        let body = body.as_object().unwrap();
        let find = |said: &str| refused_field(&said.to_lowercase(), body);
        assert_eq!(find("Unknown field: stream_options").as_deref(), Some("stream_options"));
        assert_eq!(
            find("extra_forbidden: messages.0.reasoning_content").as_deref(),
            Some("reasoning_content")
        );
        assert_eq!(
            find("`reasoning_effort` is not supported by this model").as_deref(),
            Some("reasoning_effort")
        );
        assert_eq!(find("reasoning_effort: unknown field").as_deref(), Some("reasoning_effort"));
        assert_eq!(
            find("reasoning_effort is not supported with this model").as_deref(),
            Some("reasoning_effort")
        );
        assert_eq!(find("The reasoning_content in the thinking mode must be passed back to the API."), None);
        assert_eq!(find("unknown field `session_id`"), None, "it was not sent");
        assert_eq!(find("Unsupported model"), None);
        assert_eq!(find("Unsupported model `zai/reasoning_effort`"), None);
        assert_eq!(find("Unsupported model foo.reasoning_effort"), None);
        assert_eq!(find("messages must not be empty"), None);
    }

    /// MODEL-141, MODEL-176: the shapes of refusals in public bug reports, and variants of them.
    #[test]
    fn the_refused_field_is_found_in_every_shape() {
        let body = json!({"model": "acme/reasoning-1", "stream_options": {}, "reasoning_effort": "max",
            "parallel_tool_calls": true, "store": false, "include": [], "reasoning": {},
            "thinking": {"type": "adaptive", "display": "summarized"}, "output_config": {"effort": "high"},
            "tools": [{"eager_input_streaming": true}],
            "messages": [{"reasoning_content": "x", "cache_control": {}}]});
        let body = body.as_object().unwrap();
        for (said, field) in [
            // A path without quotes, as Anthropic and Bedrock write it.
            (
                "tools.0.custom.eager_input_streaming: Extra inputs are not permitted",
                Some("eager_input_streaming"),
            ),
            ("messages.0.content.0.cache_control: Extra inputs are not permitted", Some("cache_control")),
            ("thinking.adaptive.display: Extra inputs are not permitted", Some("display")),
            ("adaptive thinking is not supported on this model", Some("thinking")),
            ("This model does not support the effort parameter.", None),
            // OpenAI's sentences.
            (
                "Unsupported parameter: 'reasoning.effort' is not supported with this model.",
                Some("reasoning"),
            ),
            ("Unrecognized request argument supplied: reasoning_effort", Some("reasoning_effort")),
            (
                "Unsupported value: 'reasoning_effort' does not support 'max' with this model.",
                Some("reasoning_effort"),
            ),
            // The person's own setting, and a word that is only a word.
            ("Unsupported parameter: 'temperature' is not supported with reasoning models.", None),
            ("Your request must not include unexpected keys", None),
            // Lists of a Python checker, as vLLM sends them.
            (
                "[{'type': 'extra_forbidden', 'loc': ('body', 'stream_options'), 'msg': 'Extra inputs are not permitted', 'input': {'include_usage': True}}]",
                Some("stream_options"),
            ),
            (
                r#"{"detail":[{"type":"extra_forbidden","loc":["body","messages",2,"assistant","reasoning_content"],"msg":"Extra inputs are not permitted"}]}"#,
                Some("reasoning_content"),
            ),
            // Other sentences around a quoted name.
            (
                r#"Invalid JSON payload received. Unknown name "stream_options": Cannot find field."#,
                Some("stream_options"),
            ),
            (r#"json: unknown field "store""#, Some("store")),
            (
                "'messages.2' : for 'role:assistant' the following must be satisfied: property 'reasoning_content' is unsupported",
                Some("reasoning_content"),
            ),
            (r#"parameter "messages[2].reasoning_content" is not supported"#, Some("reasoning_content")),
            // The advice behind it names another one.
            ("`thinking` is not supported. Use `reasoning_effort` instead.", Some("thinking")),
            // Our own request, sent back to us, and our model.
            (r#"unexpected role. Got {"reasoning_effort":"max","thinking":{"type":"adaptive"}}"#, None),
            ("The model acme/reasoning-1 is not supported", None),
        ] {
            assert_eq!(refused_field(&said.to_lowercase(), body).as_deref(), field, "{said}");
        }
    }
}
