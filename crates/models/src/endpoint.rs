//! Where models are, how to sign in there, and which words that place understands.

use std::{collections::BTreeMap, fmt, net::IpAddr, sync::OnceLock};

use blinkcode_net::reqwest::Url;
use blinkcode_protocol::Secret;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The three forms of request and answer that nearly every provider speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    /// OpenAI Chat Completions.
    Chat,
    /// OpenAI Responses.
    Responses,
    /// Anthropic Messages.
    Messages,
}

/// Where the key comes from. A key is tied to its endpoint and never sent anywhere else.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Key {
    /// A server that asks for none, such as one on this machine.
    #[default]
    None,
    /// The value itself. It can't come from a settings file, only from the program.
    #[serde(skip)]
    Value(Secret),
    /// The first of these environment variables that is set and not empty.
    Env(Vec<String>),
    /// What this program prints, for tokens that expire. It is asked again after a while and
    /// when the server refuses the token.
    Command(Vec<String>),
}

/// How a server wants to be told about reasoning, outside the Messages form.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningStyle {
    /// Nothing is sent: a server we know nothing about may refuse a field it doesn't know.
    #[default]
    None,
    /// `"reasoning": {"effort": "high"}`, in all three forms.
    Object,
    /// `"reasoning_effort": "high"`.
    Effort,
    /// `"thinking": {"type": "enabled"}` beside `"reasoning_effort": "high"`.
    Thinking,
}

/// Where a server takes marks for its prompt cache in Chat Completions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Marks {
    #[default]
    None,
    /// At tools and messages, as in Anthropic's own form.
    Everywhere,
    /// At messages only.
    Messages,
    /// At messages, for the models whose profile says that marks cache more than their maker does
    /// unasked.
    ByModel,
}

/// What a server understands beyond the common core. The default is the core alone.
///
/// All of it is data: see [`Dialect::change`] for what a person can write in their settings.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Dialect {
    pub reasoning: ReasoningStyle,
    /// The field in which an assistant message carries its reasoning when it came without one.
    pub reasoning_field: String,
    /// The field that names the conversation, if there is one.
    pub conversation_field: Option<String>,
    pub max_tokens_field: String,
    /// Whether token counts of a stream must be asked for.
    pub ask_for_usage: bool,
    pub parallel_tool_calls: bool,
    /// Whether an answer can be held to a JSON Schema.
    pub output_schema: bool,
    /// Whether `cache_control` marks are understood in the Messages form.
    pub cache_marks: bool,
    /// Whether they are understood in Chat Completions, and where.
    pub chat_cache_marks: Marks,
    /// A gateway that hands a request only to providers that keep nothing of it, when asked with
    /// `provider.zdr`. That is no promise about the gateway itself.
    pub zero_retention: bool,
    /// Every earlier answer has to carry the field for reasoning, also when it is empty. Absent,
    /// the model's profile knows.
    pub reasoning_required: Option<bool>,
    /// Whether thinking without a signature is refused when it goes back in the Messages form.
    pub signature_required: bool,
    /// The server refuses a message of the person right behind a result, so that one of the model
    /// has to stand between them.
    pub assistant_after_results: bool,
    /// The server never says why an answer ended. Then its end is enough, and an answer that was
    /// cut off can't be told from a whole one.
    pub ends_without_reason: bool,
    /// Fields of a request this server doesn't take. They are never sent.
    pub refuses: Vec<String>,
    /// Whether long tool arguments can be asked for as they are written, instead of whole.
    pub eager_tools: bool,
    /// The forms in which it takes tools in the middle of a conversation, the way the maker of the model wants
    /// them. **Only where somebody has seen that they arrive**: a tool that got lost on the way would be
    /// missing without a word. It costs the cache: with Claude and with GPT-6 the call after a new tool
    /// read nothing from it. docs/models.md has the numbers. So no endpoint of ours has one of the two.
    pub late_tools: Vec<Format>,
    /// Google and Amazon want the version of the Messages form in the body.
    pub version_in_body: Option<String>,
    /// The server unpacks requests that came with gzip, up to this many bytes when unpacked. A longer
    /// one goes as it is.
    pub gzip_up_to: Option<usize>,
    /// Added to every request as it is.
    pub body: Map<String, Value>,
}

impl fmt::Debug for Dialect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Dialect")
            .field("reasoning", &self.reasoning)
            .field("reasoning_field", &self.reasoning_field)
            .field("conversation_field", &self.conversation_field)
            .field("max_tokens_field", &self.max_tokens_field)
            .field("ask_for_usage", &self.ask_for_usage)
            .field("parallel_tool_calls", &self.parallel_tool_calls)
            .field("output_schema", &self.output_schema)
            .field("cache_marks", &self.cache_marks)
            .field("chat_cache_marks", &self.chat_cache_marks)
            .field("zero_retention", &self.zero_retention)
            .field("reasoning_required", &self.reasoning_required)
            .field("signature_required", &self.signature_required)
            .field("assistant_after_results", &self.assistant_after_results)
            .field("ends_without_reason", &self.ends_without_reason)
            .field("refuses", &self.refuses)
            .field("eager_tools", &self.eager_tools)
            .field("late_tools", &self.late_tools)
            .field("version_in_body", &self.version_in_body)
            .field("gzip_up_to", &self.gzip_up_to)
            .field("body_keys", &self.body.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl Default for Dialect {
    fn default() -> Self {
        Self {
            reasoning: ReasoningStyle::None,
            reasoning_field: "reasoning_content".into(),
            conversation_field: None,
            max_tokens_field: "max_tokens".into(),
            ask_for_usage: true,
            parallel_tool_calls: false,
            output_schema: true,
            cache_marks: true,
            chat_cache_marks: Marks::None,
            zero_retention: false,
            reasoning_required: None,
            signature_required: false,
            assistant_after_results: false,
            ends_without_reason: false,
            refuses: Vec::new(),
            eager_tools: false,
            late_tools: Vec::new(),
            version_in_body: None,
            gzip_up_to: None,
            body: Map::new(),
        }
    }
}

/// Names OpenCode has for the same things, so that its settings can be taken over as they are.
const ALSO_CALLED: &[(&str, &str)] = &[
    ("requireReasoning", "reasoningRequired"),
    ("requireSignature", "signatureRequired"),
    ("requireAssistantAfterTool", "assistantAfterResults"),
    ("streamUsage", "askForUsage"),
];

impl Dialect {
    /// Changes what somebody knows better, by the names of the fields here in the spelling of
    /// settings, such as `maxTokensField`. The names of OpenCode's `compatibility` are understood
    /// too. Returns a sentence for each that wasn't.
    pub fn change(&mut self, fields: &Map<String, Value>) -> Vec<String> {
        let mut complaints = Vec::new();
        for (name, value) in fields {
            let (known, value) = match (name.as_str(), value) {
                ("requireFinishReason", Value::Bool(wanted)) => ("endsWithoutReason", Value::Bool(!wanted)),
                ("supportsPromptCacheKey", Value::Bool(true)) => {
                    ("conversationField", Value::from("prompt_cache_key"))
                }
                ("supportsPromptCacheKey", Value::Bool(false)) => ("conversationField", Value::Null),
                ("cacheFormat", Value::String(format)) if format == "anthropic" => {
                    ("chatCacheMarks", Value::from("everywhere"))
                }
                ("cacheFormat", Value::String(format)) if format == "alibaba" => {
                    ("chatCacheMarks", Value::from("messages"))
                }
                // Each model has one form for it, so all of them are a yes.
                ("lateTools", Value::Bool(is_on)) => {
                    let all = [Format::Chat, Format::Responses, Format::Messages];
                    ("lateTools", if *is_on { serde_json::json!(all) } else { serde_json::json!([]) })
                }
                (name, value) => {
                    let known = ALSO_CALLED.iter().find(|(other, _)| *other == name);
                    (known.map_or(name, |(_, ours)| *ours), value.clone())
                }
            };
            // Which gateways follow this wish is a fact. Said of a server that reads over it, everything
            // would go there.
            if in_snake_case(known) == "zero_retention" {
                complaints
                    .push(format!("`{name}` can't be set here. `keepsNothing` says that of a provider."));
                continue;
            }
            // One field at a time, so that a mistake in one doesn't cost the others.
            let mut all = serde_json::to_value(&*self).unwrap_or_default();
            all[in_snake_case(known)] = value;
            match serde_json::from_value(all) {
                Ok(changed) => *self = changed,
                Err(_) => complaints.push(format!("`{name}` is not something a provider can have so.")),
            }
        }
        complaints
    }
}

fn in_snake_case(name: &str) -> String {
    let mut out = String::new();
    for letter in name.chars() {
        if letter.is_ascii_uppercase() {
            out.push('_');
        }
        out.push(letter.to_ascii_lowercase());
    }
    out
}

/// One place that runs models. Everything here can be written in a settings file.
///
/// `${NAME}` and `${NAME:-default}` in an address or a header are filled in from the
/// environment when the first request is made.
#[derive(Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Endpoint {
    /// Short and stable: it names the cache file and marks whose reasoning is whose.
    pub id: String,
    pub name: String,
    pub base_url: String,
    /// What it speaks. A model's profile chooses among these.
    pub formats: Vec<Format>,
    /// Whole addresses for forms that are not below `base_url`. `{model}` is filled in, and
    /// then the body doesn't name the model.
    pub urls: BTreeMap<Format, String>,
    /// Whole address of the model list, or empty when there is none.
    pub models_url: Option<String>,
    /// Tells about a key, free of charge. For providers that show their list of models to everybody,
    /// so that reading it says nothing about the key.
    pub key_url: Option<String>,
    /// The page where a person makes a key.
    pub keys_page: Option<String>,
    pub key: Key,
    /// How long a key a program printed is used before it is asked again. Absent, five minutes.
    pub key_lasts_ms: Option<u64>,
    /// The header for the key. Without one it is `Authorization: Bearer …`.
    pub key_header: Option<String>,
    pub headers: BTreeMap<String, String>,
    /// A program that prints more headers as a JSON object, for tokens that change. It is asked
    /// again after a while and when the server refuses.
    pub headers_command: Vec<String>,
    /// Which account pays, when that is known. Encrypted reasoning is bound to it.
    pub account: Option<String>,
    /// Added to every address, as `api-version` at Microsoft's cloud.
    pub query: BTreeMap<String, String>,
    /// The address that tells what one call cost, with `{id}` for the call.
    pub generation_url: Option<String>,
    /// Whoever set it up says that nothing of a request is kept here.
    pub keeps_nothing: bool,
    /// Whether it answers yes-or-no questions with probabilities, at `/decisions`.
    pub decisions: bool,
    /// How long to wait for the first sign of life. The time to send the request is added.
    pub first_byte_seconds: u64,
    /// How long a stream may be silent. A comment counts as life.
    pub idle_seconds: u64,
    /// How many requests run at the same time. The others wait before they are sent.
    pub parallel: Option<usize>,
    pub dialect: Dialect,
}

impl fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let urls: BTreeMap<Format, String> =
            self.urls.iter().map(|(format, url)| (*format, safe_address(url))).collect();
        let addresses: Vec<String> = self.addresses().map(safe_address).collect();
        let key_kind = match &self.key {
            Key::None => "none",
            Key::Value(_) => "value",
            Key::Env(_) => "environment",
            Key::Command(_) => "command",
        };
        f.debug_struct("Endpoint")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("addresses", &addresses)
            .field("formats", &self.formats)
            .field("urls", &urls)
            .field("key", &key_kind)
            .field("key_lasts_ms", &self.key_lasts_ms)
            .field("key_header", &self.key_header)
            .field("header_names", &self.headers.keys().collect::<Vec<_>>())
            .field("has_headers_command", &!self.headers_command.is_empty())
            .field("account", &self.account)
            .field("query_names", &self.query.keys().collect::<Vec<_>>())
            .field("generation_url", &self.generation_url.as_deref().map(safe_address))
            .field("decisions", &self.decisions)
            .field("first_byte_seconds", &self.first_byte_seconds)
            .field("idle_seconds", &self.idle_seconds)
            .field("parallel", &self.parallel)
            .field("dialect", &self.dialect)
            .finish()
    }
}

impl Default for Endpoint {
    fn default() -> Self {
        Self {
            id: "custom".into(),
            name: String::new(),
            base_url: String::new(),
            formats: vec![Format::Chat],
            urls: BTreeMap::new(),
            models_url: None,
            key_url: None,
            keeps_nothing: false,
            keys_page: None,
            key: Key::None,
            key_lasts_ms: None,
            key_header: None,
            headers: BTreeMap::new(),
            headers_command: Vec::new(),
            account: None,
            query: BTreeMap::new(),
            generation_url: None,
            decisions: false,
            first_byte_seconds: 300,
            idle_seconds: 90,
            parallel: None,
            dialect: Dialect::default(),
        }
    }
}

const PRESETS: &str = include_str!("endpoints.json");

impl Endpoint {
    /// The built-in endpoints, Blink's gateway first.
    pub fn presets() -> &'static [Endpoint] {
        static LIST: OnceLock<Vec<Endpoint>> = OnceLock::new();
        // The file is part of the program, and a test reads all of it.
        LIST.get_or_init(|| serde_json::from_str(PRESETS).unwrap_or_default())
    }

    /// A built-in endpoint by its id: `blink`, `anthropic`, `openai`, `ollama` and so on.
    pub fn preset(id: &str) -> Option<Self> {
        Self::presets().iter().find(|preset| preset.id == id).cloned()
    }

    /// Blink's gateway, which is the default.
    pub fn blink() -> Self {
        Self::preset("blink").unwrap_or_default()
    }

    /// Any server that speaks Chat Completions. Only the common core of the form is sent.
    pub fn openai_compatible(id: impl Into<String>, base_url: impl Into<String>) -> Self {
        Self { id: id.into(), base_url: base_url.into(), ..Self::default() }
    }

    /// Any server that speaks Anthropic Messages.
    pub fn anthropic_compatible(id: impl Into<String>, base_url: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            base_url: base_url.into(),
            formats: vec![Format::Messages],
            key_header: Some("x-api-key".into()),
            ..Self::default()
        }
    }

    /// The same provider at another address, such as a company's gateway in front of it. The
    /// addresses the preset knows by heart go too, or requests would still go to the maker.
    pub fn moved_to(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into();
        self.urls.clear();
        self.models_url = None;
        self.key_url = None;
        // Whatever stands there now may read over the wish.
        self.dialect.zero_retention = false;
        self.keys_page = None;
        self.generation_url = None;
        // Whatever stands there now may not unpack.
        self.dialect.gzip_up_to = None;
        self
    }

    pub fn with_key(mut self, key: Secret) -> Self {
        self.key = Key::Value(key);
        self
    }

    /// The header that carries the key, and its value. A word behind a colon goes before the key:
    /// `Authorization: Bearer`.
    pub(crate) fn key_in<'a>(header: &'a str, key: &Secret) -> (&'a str, String) {
        let key = key.expose().trim();
        match header.split_once(':') {
            Some((name, word)) => (name.trim(), format!("{} {key}", word.trim())),
            None => (header, key.to_owned()),
        }
    }

    /// The name for messages to a person.
    pub fn title(&self) -> &str {
        if self.name.is_empty() { &self.id } else { &self.name }
    }

    /// Every address this endpoint sends to. A project's settings must not add one before the
    /// project is trusted.
    pub fn addresses(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.base_url.as_str())
            .chain(self.urls.values().map(String::as_str))
            .chain(self.models_url.as_deref())
            .filter(|address| !address.is_empty())
    }

    /// Whether it runs on this machine, as far as its address says.
    pub fn is_local(&self) -> bool {
        self.addresses().any(|url| url.contains("127.0.0.1") || url.contains("localhost"))
    }

    /// Whether whoever sits here has started the server, and can start it with a larger window. Blink is
    /// never such a server, wherever its address leads.
    pub fn is_started_here(&self) -> bool {
        self.id != "blink" && self.is_local()
    }

    /// A server on this machine that wants no key belongs to whoever sits here. Nobody sends them a
    /// bill, so what it answers adds nothing to a total, and no price is missing.
    pub fn is_ones_own(&self) -> bool {
        self.stays_here() && matches!(self.key, Key::None)
    }

    /// Whether every address of it leads to this computer, with its variables filled in. The name
    /// `localhost.example.com` leads elsewhere.
    pub fn stays_here(&self) -> bool {
        let leads_here = |address: &str| {
            let address = self.resolve(address, "", |name| std::env::var(name).ok()).ok()?;
            let url = Url::parse(&address).ok()?;
            let host = url.host_str()?.trim_matches(['[', ']']);
            Some(host == "localhost" || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback()))
        };
        let mut addresses = self.addresses().peekable();
        addresses.peek().is_some() && addresses.all(|address| leads_here(address) == Some(true))
    }

    /// The first form of `preferred` that this endpoint speaks, else its own first.
    pub fn format_for(&self, preferred: &[Format]) -> Format {
        let speaks = |format: &&Format| self.formats.contains(format) || self.urls.contains_key(format);
        preferred
            .iter()
            .find(speaks)
            .or_else(|| self.formats.first())
            .or_else(|| self.urls.keys().next())
            .copied()
            .unwrap_or(Format::Chat)
    }

    /// Where a request of this form goes, before variables are filled in.
    pub fn url(&self, format: Format) -> String {
        if let Some(url) = self.urls.get(&format) {
            return url.clone();
        }
        let base = self.root();
        let path = match format {
            Format::Chat => "chat/completions",
            Format::Responses => "responses",
            // Anthropic's own base address has no version, everybody else's has one.
            Format::Messages if ends_with_version(&base) || self.id == "blink" => "messages",
            Format::Messages => "v1/messages",
        };
        match format {
            Format::Chat | Format::Responses if has_no_path(&base) => format!("{base}/v1/{path}"),
            _ => format!("{base}/{path}"),
        }
    }

    /// Where yes-or-no questions go, or `None` when it doesn't answer any.
    pub fn decisions_url(&self) -> Option<String> {
        let base = self.root();
        let version = if has_no_path(&base) { "/v1" } else { "" };
        self.decisions.then(|| format!("{base}{version}/decisions"))
    }

    /// The address to send to, with variables and the model filled in. The error is the name of
    /// a variable that is not set.
    pub fn resolve(
        &self,
        url: &str,
        model: &str,
        variables: impl Fn(&str) -> Option<String>,
    ) -> Result<String, String> {
        let mut url = self.expand(url, &variables)?.replace("{model}", model);
        // `OLLAMA_HOST` is usually written without a scheme.
        if !url.contains("://") {
            url.insert_str(0, "http://");
        }
        if !self.query.is_empty()
            && let Ok(mut parsed) = Url::parse(&url)
        {
            for (name, value) in &self.query {
                parsed.query_pairs_mut().append_pair(name, &self.expand(value, &variables)?);
            }
            url = parsed.into();
        }
        Ok(url)
    }

    /// Fills in `${NAME}` and `${NAME:-default}`, as in an address or a header.
    pub fn expand(&self, text: &str, variables: impl Fn(&str) -> Option<String>) -> Result<String, String> {
        expand(text, variables)
    }

    /// Where the model list is, or `None` when there is none.
    pub fn list_url(&self) -> Option<String> {
        match &self.models_url {
            Some(url) => (!url.is_empty()).then(|| url.clone()),
            None => {
                let base = self.root();
                let versioned = !has_no_path(&base) && self.formats.first() != Some(&Format::Messages);
                Some(if versioned || ends_with_version(&base) {
                    format!("{base}/models")
                } else {
                    format!("{base}/v1/models")
                })
            }
        }
    }

    /// The base address, also when somebody pasted the address of a route or left a slash.
    fn root(&self) -> String {
        let mut base = self.base_url.trim().trim_end_matches('/');
        for route in ["/chat/completions", "/responses", "/messages", "/models"] {
            base = base.strip_suffix(route).unwrap_or(base).trim_end_matches('/');
        }
        base.to_owned()
    }
}

fn after_host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.find('/').map_or("", |at| &rest[at..])
}

fn has_no_path(url: &str) -> bool {
    after_host(url).is_empty()
}

fn ends_with_version(url: &str) -> bool {
    let last = after_host(url).rsplit('/').next().unwrap_or_default();
    last.strip_prefix('v').is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
}

/// An address may contain credentials in its authority and secrets in its query or fragment.
pub(crate) fn safe_address(url: &str) -> String {
    let clean = url.split(['?', '#']).next().unwrap_or_default();
    let Some((scheme, rest)) = clean.split_once("://") else {
        return clean.chars().filter(|c| !c.is_control()).take(200).collect();
    };
    let slash = rest.find('/').unwrap_or(rest.len());
    let authority = rest[..slash].rsplit('@').next().unwrap_or(&rest[..slash]);
    let shown: String = authority.chars().filter(|c| !c.is_control()).take(200).collect();
    format!("{scheme}://{shown}{}", &rest[slash..])
}

/// Fills in `${NAME}` and `${NAME:-default}`. The error is the name of the missing variable.
fn expand(text: &str, lookup: impl Fn(&str) -> Option<String>) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        let Some(length) = rest[start..].find('}') else { break };
        out.push_str(&rest[..start]);
        let inside = &rest[start + 2..start + length];
        let (name, default) = inside.split_once(":-").map_or((inside, None), |(n, d)| (n, Some(d)));
        match lookup(name).filter(|value| !value.trim().is_empty()) {
            Some(value) => out.push_str(value.trim()),
            None => out.push_str(default.ok_or_else(|| name.to_owned())?),
        }
        rest = &rest[start + length + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// Ollama on this computer passes these on to computers of its maker, who sends a bill.
pub fn is_passed_on(model: &str) -> bool {
    model.ends_with("-cloud") || model.ends_with(":cloud")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is counted as free, and as safe where nothing may be kept, must really be here.
    #[test]
    fn only_a_real_address_of_this_computer_stays_here() {
        let at = |url: &str| Endpoint::openai_compatible("own", url).stays_here();
        for here in ["http://localhost:1/v1", "http://127.0.0.1:1/v1", "http://127.9.9.9", "http://[::1]:1"] {
            assert!(at(here), "{here}");
        }
        for elsewhere in [
            "http://localhost.example.com/v1",
            "https://example.com/v1?at=localhost",
            "https://localhost@example.com/v1",
            "http://10.0.0.1/v1",
            "${NOBODY_SET_THIS}",
        ] {
            assert!(!at(elsewhere), "{elsewhere}");
        }
        assert!(is_passed_on("a:120b-cloud") && is_passed_on("a:cloud") && !is_passed_on("cloudy:7b"));
    }

    #[test]
    fn every_preset_can_be_read_and_used() {
        let all: Vec<Endpoint> = serde_json::from_str(PRESETS).unwrap();
        assert_eq!(all[0].id, "blink");
        for id in [
            "anthropic",
            "openai",
            "openrouter",
            "deepseek",
            "moonshot",
            "zai",
            "google",
            "bedrock",
            "foundry",
            "vertex",
            "ollama",
            "lmstudio",
            "llamacpp",
            "vllm",
        ] {
            assert!(Endpoint::preset(id).is_some(), "{id}");
        }
        for preset in &all {
            assert!(!preset.name.is_empty() && !preset.formats.is_empty(), "{}", preset.id);
            for format in &preset.formats {
                let set = |_: &str| Some("x".to_owned());
                let url = preset.resolve(&preset.url(*format), "m", set).unwrap();
                assert!(url.starts_with("http") && !url.contains(['$', '{']), "{url}");
            }
            assert_eq!(all.iter().filter(|other| other.id == preset.id).count(), 1);
        }
    }

    /// MODEL-063
    #[test]
    fn a_base_address_works_in_every_form_people_write_it() {
        for base in [
            "https://host/v1",
            "https://host/v1/",
            "https://host/v1/chat/completions",
            "https://host",
            "https://host/v1 ",
        ] {
            let endpoint = Endpoint::openai_compatible("x", base);
            assert_eq!(endpoint.url(Format::Chat), "https://host/v1/chat/completions", "{base}");
            assert_eq!(endpoint.list_url().unwrap(), "https://host/v1/models", "{base}");
        }
        for base in ["https://host", "https://host/v1", "https://host/v1/messages"] {
            let endpoint = Endpoint::anthropic_compatible("x", base);
            assert_eq!(endpoint.url(Format::Messages), "https://host/v1/messages", "{base}");
            assert_eq!(endpoint.list_url().unwrap(), "https://host/v1/models", "{base}");
        }
        let deep = Endpoint::anthropic_compatible("x", "https://host/anthropic");
        assert_eq!(deep.url(Format::Messages), "https://host/anthropic/v1/messages");
    }

    #[test]
    fn the_gateway_speaks_all_three_forms() {
        let blink = Endpoint::blink();
        let base = "https://core.blink.new/api/v1/ai";
        assert_eq!(blink.url(Format::Chat), format!("{base}/chat/completions"));
        assert_eq!(blink.url(Format::Responses), format!("{base}/responses"));
        assert_eq!(blink.url(Format::Messages), format!("{base}/messages"));
        assert_eq!(blink.list_url().unwrap(), format!("{base}/models"));
        assert_eq!(blink.format_for(&[Format::Messages, Format::Chat]), Format::Messages);
        assert_eq!(Endpoint::preset("ollama").unwrap().format_for(&[Format::Messages]), Format::Chat);
    }

    #[test]
    fn a_local_address_may_come_without_a_scheme() {
        let ollama = Endpoint::preset("ollama").unwrap();
        let at = |host: Option<&str>| {
            ollama.resolve(&ollama.url(Format::Chat), "m", |_| host.map(str::to_owned)).unwrap()
        };
        assert_eq!(at(None), "http://127.0.0.1:11434/v1/chat/completions");
        assert_eq!(at(Some("10.0.0.5:11434")), "http://10.0.0.5:11434/v1/chat/completions");
    }

    /// MODEL-300: nothing goes to the maker's own address any more, the key least of all.
    #[test]
    fn a_provider_that_moved_has_no_old_address() {
        for preset in Endpoint::presets() {
            let moved = preset.clone().moved_to("https://gateway.corp/v1");
            let mut all: Vec<String> = moved.addresses().map(str::to_owned).collect();
            all.extend(moved.formats.iter().map(|format| moved.url(*format)));
            all.extend(moved.list_url());
            all.extend(moved.generation_url.clone());
            all.extend(moved.key_url.clone());
            assert!(all.iter().all(|url| url.starts_with("https://gateway.corp/v1")), "{all:?}");
        }
    }

    #[test]
    fn variables_are_filled_in_and_a_missing_one_is_named() {
        let lookup = |name: &str| (name == "REGION").then(|| " eu-west-1 ".to_owned());
        assert_eq!(
            expand("https://a.${REGION}.b/${X:-global}", lookup).unwrap(),
            "https://a.eu-west-1.b/global"
        );
        assert_eq!(expand("${PROJECT}", lookup).unwrap_err(), "PROJECT");
        assert_eq!(expand("a ${ b", lookup).unwrap(), "a ${ b");
    }

    /// MODEL-300: a key can't be written into a settings file, only where to find it.
    #[test]
    fn settings_say_where_a_key_is_and_never_hold_one() {
        let read = |json: &str| serde_json::from_str::<Endpoint>(json);
        let endpoint = read(r#"{"id":"corp","base_url":"https://llm.corp/v1","key":{"env":["CORP_KEY"]}}"#);
        assert_eq!(endpoint.unwrap().key, Key::Env(vec!["CORP_KEY".into()]));
        assert!(read(r#"{"id":"corp","key":{"value":"sk-1"}}"#).is_err());
        assert!(read(r#"{"id":"corp","bas_url":"x"}"#).unwrap_err().to_string().contains("bas_url"));
    }

    /// MODEL-052: endpoint diagnostics must not print literal header credentials.
    #[test]
    fn endpoint_debug_does_not_print_header_values() {
        let mut endpoint = Endpoint::default();
        endpoint.headers.insert("X-Provider-Key".into(), "sk-provider-secret".into());
        let printed = format!("{endpoint:?}");
        assert!(!printed.contains("sk-provider-secret"), "{printed}");
    }
}
