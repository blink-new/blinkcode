//! What the first screen says and which answers it takes. How that looks is not decided here.

use blinkcode_models::ModelInfo;
use blinkcode_tui::{Entry, ExampleHere, KeyHere, LineHere, ListHere, Way, count};

use super::whose;
use crate::connect::{curl::Shown, proxy::Proxy};

/// One question with its answers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    pub shown: blinkcode_tui::Page,
    /// What each of the ways means.
    pub answers: Vec<Answer>,
}

impl Page {
    fn new(question: impl Into<String>, ways: impl IntoIterator<Item = (Way, Answer)>) -> Self {
        let (ways, answers) = ways.into_iter().unzip();
        let shown = blinkcode_tui::Page { question: question.into(), ways, ..blinkcode_tui::Page::default() };
        Self { shown, answers }
    }

    pub fn with_trouble(mut self, trouble: Option<String>) -> Self {
        self.shown.trouble = trouble;
        self
    }

    /// A key can be pasted below the way with this number, or below all of them. One that is typed by hand
    /// begins like one of `begins`.
    fn takes_a_key(mut self, below: Option<usize>, hint: &str, begins: Vec<String>) -> Self {
        let said = hint.replace(DOTS, "What you type is not shown");
        self.shown.key = Some(KeyHere { below, hint: hint.into(), said, begins });
        self
    }

    /// To open in a browser.
    pub fn with(mut self, address: &str) -> Self {
        self.shown.address = Some(address.into());
        self
    }

    /// What is chosen here can't be taken back, so Enter alone chooses nothing, and says what does.
    fn that_starts_unmarked(mut self) -> Self {
        self.shown.starts_unmarked = true;
        self
    }

    /// The answer is typed. `missing` is said to somebody who has typed nothing.
    fn that_takes_a_line(question: impl Into<String>, hint: &str, starts_with: &str, missing: &str) -> Self {
        let mut page = Self::new(question, []).after_another([]);
        page.shown.line =
            Some(LineHere { hint: hint.into(), starts_with: starts_with.into(), ..LineHere::default() });
        page.shown.in_short = missing.into();
        page
    }

    /// Esc goes back to the page before.
    fn after_another(mut self, hints: impl IntoIterator<Item = String>) -> Self {
        self.shown.hints = hints.into_iter().collect();
        self.shown.has_a_page_before = true;
        self
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    SignIn,
    SeePlans,
    OwnKey,
    Local,
    Server,
    /// The key in this variable.
    Variable(Variable),
    Provider(String),
    OtherProvider,
    Model(String),
    Size(Size),
    /// One that is connected, by its name.
    OneServer(String),
    Change(Change),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Change {
    Use,
    Models,
    Key,
    Address,
    Remove,
}

/// How much a model can read at once.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Size {
    Known(u64),
    Other,
    Unknown,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Variable {
    pub name: String,
    pub provider: String,
    pub title: String,
}

/// What is on this computer already.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    pub variables: Vec<Variable>,
    /// A provider whose key is saved, for a script.
    pub saved: Option<String>,
    pub local: Vec<Local>,
    pub has_ollama: bool,
    pub proxy: Option<Proxy>,
    /// Who is signed in already and has no plan with models.
    pub free: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Local {
    pub provider: String,
    pub title: String,
    pub models: Vec<String>,
}

/// On the screen. For a screen reader nothing is shown at all.
const DOTS: &str = "It shows as dots";
/// Whoever has a key of somebody else can go on with one that they get in a minute.
pub const UNKNOWN: &str = "Blink Code doesn't know that provider yet. With one key of OpenRouter you can use the \
     models of most providers. Get one at https://openrouter.ai/settings/keys";
pub const START_OLLAMA: &str = "ollama run qwen3.5";

fn way(name: &str, about: impl Into<String>, answer: Answer) -> (Way, Answer) {
    (Way { name: name.into(), about: about.into() }, answer)
}

pub fn ways(found: &Found) -> Page {
    let (question, first) = match &found.free {
        None => (
            "How do you want to connect?".to_owned(),
            way("Sign in with Blink", "One balance for all models, on a paid plan", Answer::SignIn),
        ),
        Some(who) => (
            format!("{who} The Free plan has no models yet."),
            way("See the paid plans", "Opens blink.new, and this goes on by itself", Answer::SeePlans),
        ),
    };
    let own = match &found.variables[..] {
        [] => "OpenAI, Anthropic, OpenRouter and others".into(),
        [one] => format!("{} is set, for {}", one.name, one.title),
        [one, others @ ..] => format!("{} and {} more are set", one.name, others.len()),
    };
    let local = match &found.local[..] {
        [] if found.has_ollama => format!("Start one: {START_OLLAMA}"),
        [] => "Ollama or LM Studio, when one is running".into(),
        [one, ..] => match &one.models[..] {
            [] => format!("{} is running", one.title),
            [model] => format!("{} has {model}", one.title),
            [model, more @ ..] => format!("{} has {model} and {} more", one.title, more.len()),
        },
    };
    let server = match &found.proxy {
        Some(proxy) => format!("{} is running on this computer", proxy.title),
        None => "vLLM, LiteLLM, llama.cpp and others".into(),
    };
    let ways = [
        first,
        way("Use my own API key", own, Answer::OwnKey),
        way("Run a local model", local, Answer::Local),
        way("Use my own server", server, Answer::Server),
    ];
    let mut page = Page::new(question, ways);
    if found.free.is_none() {
        page.shown.aside = "/model changes it at any time".into();
    }
    page.takes_a_key(Some(1), "or paste a key right here. It shows as dots.", whose::begins())
}

/// The browser is open, and here one can paste instead.
pub fn sign_in(address: &str) -> Page {
    let mut page = Page::new("Waiting for you to sign in in the browser", []);
    page.shown.aside = "Then this goes on by itself".into();
    page = page.takes_a_key(None, "or paste a Blink key (blnk_ak_…)", vec![whose::BLINK.into()]);
    page.after_another(["No page in your browser? Open this address, or press c to copy it:".into()])
        .with(address)
}

/// Some keys are there already, or none is.
pub fn own_key(found: &Found) -> Page {
    let ready = found.variables.iter();
    let ways = ready.map(|one| way(&one.title, &one.name, Answer::Variable(one.clone())));
    let (question, hint, begins) = if found.variables.is_empty() {
        ("Paste your API key", "It shows as dots, and goes only to the provider it belongs to", Vec::new())
    } else {
        ("Which key?", "or paste another one. It shows as dots.", whose::begins())
    };
    let all = "Anthropic, OpenAI, OpenRouter, DeepSeek, Google, Moonshot, Z.ai and others";
    Page::new(question, ways).takes_a_key(None, hint, begins).after_another([all.into()])
}

/// `likely` are those whose keys begin like the pasted one. Without any, all are asked for. `first_is_it`: the shape
/// of the key speaks for the first of them.
pub fn whose_key(likely: &[&str], first_is_it: bool, length: usize) -> Page {
    let title = |id: &str| whose::all().find(|one| one.id == id).map(|one| one.title().to_owned());
    let provider = |id: &str| Some(way(&title(id)?, "", Answer::Provider(id.into())));
    let mut ways: Vec<_> = if likely.is_empty() {
        whose::all().filter_map(|one| provider(&one.id)).collect()
    } else {
        likely.iter().filter_map(|id| provider(id)).collect()
    };
    ways.push(way("Another one", "", Answer::OtherProvider));
    let why = match ways.first() {
        Some((first, _)) if first_is_it => format!("It looks like a key of {}. ", first.name),
        _ if likely.is_empty() => String::new(),
        _ => "Several begin like it. ".to_owned(),
    };
    let sent = "The key goes only to the provider you choose.";
    let question = format!("Whose key is this? {why}It has {length} characters.");
    let mut page = Page::new(question, ways).after_another([sent.into()]);
    page.shown.in_short = "whose key is it?".into();
    if first_is_it { page } else { page.that_starts_unmarked() }
}

pub fn which_model(title: &str, models: &[String]) -> Page {
    let ways = models.iter().map(|id| way(id, "", Answer::Model(id.clone())));
    Page::new(format!("Which model of {title}? /model changes it at any time."), ways).after_another([])
}

// ---- A server of one's own ----

pub const NO_NUMBER: &str = "That is no number of tokens. Write it like 32k, 1M or 32768.";

pub fn own_servers(all: &[(String, String)]) -> Page {
    let one = |(name, address): &(String, String)| way(name, address, Answer::OneServer(name.clone()));
    let another = way("Another server", "", Answer::Server);
    Page::new("Your servers", all.iter().map(one).chain([another])).after_another([])
}

pub fn one_server(name: &str, address: &str) -> Page {
    let ways = [
        ("Use it", Change::Use),
        ("Change its models", Change::Models),
        ("Change its key", Change::Key),
        ("Change its address", Change::Address),
        ("Remove it", Change::Remove),
    ];
    let ways = ways.map(|(name, change)| way(name, "", Answer::Change(change)));
    Page::new(name, ways).after_another([format!("It is at {address}.")])
}

pub fn remove(name: &str) -> Page {
    let keep = way("No", "", Answer::Change(Change::Use));
    let gone = way("Yes, remove it", "", Answer::Change(Change::Remove));
    Page::new(format!("Remove {name} and its key?"), [keep, gone]).after_another([])
}

pub fn model_of_server(name: &str, models: &[String]) -> Page {
    let entry = |id: &String| Entry { label: id.clone(), value: id.clone(), ..Entry::default() };
    let mut page = Page::new(format!("Which model of {name}?"), []).after_another([]);
    let entries = models.iter().map(entry).collect();
    page.shown.list = Some(ListHere { entries, takes_several: false, other: None });
    page
}

pub fn server_address(typed: &str) -> Page {
    let missing = "Type the address of your server first";
    let mut page =
        Page::that_takes_a_line("Where is your server?", "http://localhost:8000/v1", typed, missing);
    let what =
        "Any server that speaks like OpenAI or Anthropic: vLLM, LiteLLM, SGLang, llama.cpp and others.";
    page.shown.hints = vec![what.into()];
    page
}

/// Or an example of its documentation, which answers most of the other questions.
///
/// A proxy that runs here already stands in the line, and Enter is enough.
pub fn new_server(typed: &str, proxy: Option<&Proxy>) -> Page {
    let proxy = proxy.filter(|proxy| typed.is_empty() || typed == proxy.address);
    let mut page = server_address(proxy.map_or(typed, |proxy| &proxy.address));
    page.shown.hints = vec![
        "Or paste a curl example from its documentation.".into(),
        "Any server that speaks like OpenAI or Anthropic: vLLM, LiteLLM, SGLang, llama.cpp and others."
            .into(),
    ];
    if let Some(line) = &mut page.shown.line {
        line.takes_curl = true;
    }
    if let Some(proxy) = proxy {
        page.shown.hints.pop();
        page.shown.hints.insert(0, format!("{} is running there. Enter connects it.", proxy.title));
    }
    page
}

/// Before anything is sent one sees where it goes, and with which key.
pub fn example(shown: Shown) -> Page {
    let mut page = new_server("", None);
    page.shown.hints = vec!["Nothing was sent yet. Enter asks this server which models it has.".into()];
    let Shown { address, about, warnings } = shown;
    if let Some(line) = &mut page.shown.line {
        line.example = Some(ExampleHere { address, about, warnings });
    }
    page
}

pub fn server_key(host: &str) -> Page {
    let hint = "Paste it here. It shows as dots";
    let sent = "It goes only to this address and into your keychain.";
    Page::new(format!("{host} needs a key"), [])
        .takes_a_key(None, hint, Vec::new())
        .after_another([sent.to_owned()])
}

/// Under their makers, where there is more than one.
pub fn server_models(all: &[&ModelInfo], ticked: &[String]) -> Page {
    let makers: Vec<&str> = all.iter().map(|model| maker(&model.id)).collect();
    let has_several = makers.iter().any(|maker| *maker != makers[0]);
    let entry = |(model, maker): (&&ModelInfo, &&str)| Entry {
        group: if has_several { (*maker).to_owned() } else { String::new() },
        label: model.id.clone(),
        detail: model.context_window.map(count).unwrap_or_default(),
        value: model.id.clone(),
        is_marked: ticked.contains(&model.id),
    };
    let mut entries: Vec<Entry> = all.iter().zip(&makers).map(entry).collect();
    // What nobody knows the maker of stands below the others.
    entries.sort_by_key(|entry| (entry.group == OTHERS, entry.group.clone()));
    let mut page = Page::new("Which models do you want to use?", []).after_another([]);
    let other = Some("Another one, by its id".into());
    page.shown.list = Some(ListHere { entries, takes_several: true, other });
    page
}

const OTHERS: &str = "Others";

/// By the first part of its name, as makers and the people who serve their models write it.
fn maker(id: &str) -> &'static str {
    let small = id.to_lowercase();
    let name = small.rsplit('/').next().unwrap_or_default();
    let all: [(&str, &[&str]); 14] = [
        ("Anthropic", &["claude"]),
        ("OpenAI", &["gpt", "o1", "o3", "o4", "codex", "chatgpt"]),
        ("Google", &["gemini", "gemma"]),
        ("DeepSeek", &["deepseek"]),
        ("Qwen", &["qwen", "qwq"]),
        ("Moonshot", &["kimi", "moonshot"]),
        ("Z.ai", &["glm"]),
        ("MiniMax", &["minimax"]),
        ("Meta", &["llama", "meta-llama", "muse"]),
        ("Mistral", &["mistral", "mixtral", "devstral", "codestral", "magistral", "ministral"]),
        ("xAI", &["grok"]),
        ("Microsoft", &["phi"]),
        ("NVIDIA", &["nemotron"]),
        ("ByteDance", &["seed", "doubao"]),
    ];
    let is_of = |starts: &[&str]| starts.iter().any(|start| name.starts_with(start));
    all.iter().find(|(_, starts)| is_of(starts)).map_or(OTHERS, |(maker, _)| maker)
}

pub fn model_id(typed: &str) -> Page {
    let question = "What is the id of the model? Your server has it in its settings.";
    Page::that_takes_a_line(question, "qwen3-coder-480b", typed, "Type the id of the model first")
}

pub fn model_size(id: &str) -> Page {
    let known = [32_768, 131_072, 200_000, 1_000_000];
    let names = ["32k", "128k", "200k", "1M"];
    let known = names.iter().zip(known).map(|(name, size)| way(name, "", Answer::Size(Size::Known(size))));
    let other = way("Another number", "", Answer::Size(Size::Other));
    let unknown = way("I don't know", "", Answer::Size(Size::Unknown));
    let mut page = Page::new(format!("How much can {id} read at once?"), known.chain([other, unknown]));
    page = page.after_another([
        "In tokens: the context window of the model. If you don't know it, Blink Code assumes 128k."
            .to_owned(),
    ]);
    page
}

pub fn tokens(id: &str) -> Page {
    let question = format!("How many tokens can {id} read at once?");
    Page::that_takes_a_line(question, "32k", "", "Type a number such as 32k first")
}

pub fn server_name(typed: &str) -> Page {
    let mut page = Page::that_takes_a_line("What should it be called?", "", typed, "Type a name first");
    page.shown.hints = vec![format!("Its models are called {typed}:MODEL everywhere, such as in /model.")];
    page
}

/// Nothing to choose: it goes on by itself.
pub fn waiting(question: impl Into<String>, hints: &[&str]) -> Page {
    Page::new(question, []).after_another(hints.iter().map(|hint| (*hint).to_owned()))
}

/// The same three ways for a script, each with the line to type.
pub fn for_a_script(found: &Found) -> String {
    let own = match (&found.saved, found.variables.first()) {
        (Some(id), _) => format!("blinkcode -p \"…\" --model {id}:MODEL   (its key is saved)"),
        (None, Some(one)) => {
            format!("blinkcode -p \"…\" --model {}:MODEL   ({} is set)", one.provider, one.name)
        }
        (None, None) => {
            "OPENROUTER_API_KEY=… blinkcode -p \"…\" --model openrouter:deepseek/deepseek-v4.1-flash".into()
        }
    };
    let local = match found.local.first() {
        Some(one) => {
            let model = one.models.first().map_or("MODEL", String::as_str);
            format!("blinkcode -p \"…\" --model {}:{model}", one.provider)
        }
        None => format!("{START_OLLAMA}, then: blinkcode -p \"…\" --model ollama:qwen3.5"),
    };
    format!(
        "You are not signed in, and no other model is chosen. There are three ways:\n  \
         With Blink, on a paid plan:  blinkcode login\n  \
         With your own key:           {own}\n  \
         On this computer:            {local}"
    )
}
