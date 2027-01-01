//! Finds out what is behind an address, for somebody who adds a provider.
//!
//! [`look_at`] costs nothing: it reads the list of models, and asks each of the three forms with an
//! empty request, which a server refuses before any model sees it. [`try_answer`] and
//! [`try_tool`] are real requests to a model. Make them only after a yes; [`price_of_a_try`] says
//! what one costs at most.

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use blinkcode_api::{ModelClient, ModelError};
use blinkcode_net::{
    FailureKind, Net,
    reqwest::{
        StatusCode, Url,
        header::{HeaderMap, HeaderName, HeaderValue},
    },
};
use blinkcode_protocol::{Cost, Masker, Message, ModelEvent, ModelRequest, Secret, ToolSpec, Usage};
use futures_util::StreamExt;
use serde_json::{Value, json};

use crate::{
    Client, Endpoint, Format, ModelInfo, catalog::models_in, endpoint::safe_address, failure::is_failure,
};

/// How long one question may take. A server that is slower is told apart from one that is gone.
const PATIENCE: Duration = Duration::from_secs(15);
const LARGEST_LIST: usize = 32 * 1024 * 1024;
/// What an answer to a try may be at most. Models that think need room for it.
const TRY_OUTPUT: u32 = 1_000;
/// More than a try sends, with the description of its tool.
const TRY_INPUT: u64 = 400;

/// What somebody gave us. [`read_address`] makes the address from what they typed.
#[derive(Debug, Clone)]
pub struct Asked {
    /// With or without `/v1`, or with the route of a request behind it.
    pub base_url: Url,
    /// It goes to the host of this address and nowhere else, and never unprotected over a network.
    pub key: Option<Secret>,
    /// The header for the key, when somebody knows it, such as Azure's `api-key`. Absent, it is
    /// found by trying.
    pub key_header: Option<String>,
    pub headers: BTreeMap<String, String>,
    /// For every request, such as Azure's `api-version`. What stands behind the address counts too.
    pub query: BTreeMap<String, String>,
    /// The form it is said to speak, if anybody said so.
    pub format: Option<Format>,
}

/// What is there.
#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    /// Ready for a [`Client`], but for its key and its id. Its `key_header` is the one that worked:
    /// `None` for `Authorization: Bearer`.
    pub endpoint: Endpoint,
    /// `/v1` was added, or a route taken off.
    pub address_changed: bool,
    /// One of the built-in endpoints, when the address is known.
    pub known: Option<String>,
    /// As the server lists them. Windows and prices are there when it says them.
    pub models: Vec<ModelInfo>,
    /// What was not as it was typed or said. All of it is dealt with in `endpoint`, as far as that
    /// goes, and worth a sentence.
    pub notes: Vec<Trouble>,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{message}")]
pub struct Trouble {
    pub kind: Kind,
    /// A sentence or two for a person, without any key.
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// What was typed is no address.
    NoAddress,
    WrongKey,
    /// It wants a key, and there was none.
    NeedsKey,
    /// The address of the provider is this one.
    WrongPath {
        right: String,
    },
    /// Nobody answers there.
    NobodyThere,
    /// There is no host of this name.
    UnknownName,
    /// Somebody is there and takes too long.
    Slow,
    /// This computer has no network.
    Offline,
    Certificate,
    /// The proxy, or a page that wants a sign-in, stands in between.
    InBetween,
    /// It works, but doesn't say which models it has.
    NoList,
    /// Something answers, but it is no server of models.
    NoModels,
    /// It speaks these, and not what was said.
    OtherForm {
        speaks: Vec<Format>,
    },
    /// The model answered and called no tool, or the server refuses tools.
    NoTools,
    /// The key is right and may not do this, or there is no money.
    NotAllowed,
    /// The server failed on its own.
    ServerFailed,
}

impl Trouble {
    fn is_about_the_key(&self) -> bool {
        matches!(self.kind, Kind::WrongKey | Kind::NeedsKey)
    }

    fn new(kind: Kind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into() }
    }
}

/// Looks at an address. Free of charge, and nothing is saved.
pub async fn look_at(asked: &Asked, net: &Net) -> Result<Seen, Trouble> {
    let visitor = Visitor { net, asked, masker: Masker::new(asked.key.clone()) };
    let typed = without_route(&asked.base_url);
    if typed.scheme() == "http" && !is_near(&typed) && asked.key.is_some() {
        return Err(Trouble::new(
            Kind::NoAddress,
            format!(
                "{} uses an unencrypted connection, so anyone along the way could read your key. Use https://.",
                shown(&typed)
            ),
        ));
    }
    if let Some(found) = visitor.known(&typed).await? {
        return Ok(found);
    }
    let mut last = None;
    for base in candidates(&typed) {
        match visitor.visit(&base).await? {
            // With a refusal behind us, only a list is a proof. Whatever else answers there may be a
            // gateway that has something to say about every address.
            Visit::Here { models: None, .. } if last.is_some() => {}
            Visit::Here { endpoint, models } => return Ok(visitor.found(&typed, *endpoint, models)),
            // This is the address they meant, and the key is what's wrong with it.
            Visit::Refused(problem) if problem.is_about_the_key() && has_version(&base) && base == typed => {
                return Err(problem);
            }
            Visit::Refused(problem) => last = last.or(Some(problem)),
            Visit::Nothing => {}
        }
    }
    Err(last.unwrap_or_else(|| {
        Trouble::new(
            Kind::NoModels,
            format!("{} responded but isn't a model server. Check the server URL.", shown(&typed)),
        )
    }))
}

enum Visit {
    Here {
        endpoint: Box<Endpoint>,
        models: Option<Vec<ModelInfo>>,
    },
    /// Nothing can be said about this place without the right key, or while it fails.
    Refused(Trouble),
    Nothing,
}

/// What an empty request to one form brings.
#[derive(PartialEq)]
enum Knock {
    Here,
    /// It took the empty request. That proves something only together with a list of models.
    Anything,
    NotWithThisKey(Trouble),
    Nothing,
}

/// How the key goes along. Servers that speak Messages want their own header.
#[derive(Clone, Copy, PartialEq)]
enum KeyIn {
    /// Where the caller said.
    Named,
    Bearer,
    Header,
}

struct Heard {
    status: StatusCode,
    /// `None` for a page or anything else that isn't JSON.
    body: Option<Value>,
}

/// An address as somebody typed it: with or without a scheme, with the route of a request or not.
/// Nothing is sent.
pub fn read_address(text: &str) -> Result<Url, Trouble> {
    let text = text.trim().trim_matches(['"', '\'', '`']);
    let no_address = || {
        Trouble::new(
            Kind::NoAddress,
            "Invalid server address. Use a URL like https://llm.example.com/v1 or localhost:8000.",
        )
    };
    let with_scheme = if text.contains("://") {
        text.to_owned()
    } else {
        // Without a scheme a server on this machine has none of the protection others need.
        let guess = Url::parse(&format!("http://{text}")).map_err(|_| no_address())?;
        format!("{}://{text}", if is_near(&guess) { "http" } else { "https" })
    };
    let url = Url::parse(&with_scheme).map_err(|_| no_address())?;
    let is_host = url
        .host_str()
        .is_some_and(|host| host == "localhost" || host.contains(['.', ':']) || url.port().is_some());
    if !matches!(url.scheme(), "http" | "https") || !is_host || text.contains(char::is_whitespace) {
        return Err(no_address());
    }
    // A password in an address would end up in the settings.
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Trouble::new(
            Kind::NoAddress,
            "This address contains a password. Enter it as the key instead.",
        ));
    }
    Ok(url)
}

fn as_given(url: &Url) -> &str {
    url.as_str().trim_end_matches('/')
}

/// Without the route of a request, a slash at the end, or a part of a page.
fn without_route(url: &Url) -> Url {
    let mut url = url.clone();
    let path = url.path().trim_end_matches('/').to_owned();
    let routes = ["/chat/completions", "/responses", "/messages", "/models", "/completions"];
    let path = routes.iter().find_map(|route| path.strip_suffix(route)).unwrap_or(&path).to_owned();
    url.set_path(&path);
    url.set_fragment(None);
    url.set_query(None);
    url
}

struct Visitor<'a> {
    net: &'a Net,
    asked: &'a Asked,
    masker: Masker,
}

impl Visitor<'_> {
    /// The maker of an address we know by heart. Only the key is left to check.
    async fn known(&self, typed: &Url) -> Result<Option<Seen>, Trouble> {
        let host = |url: &str| {
            Url::parse(url)
                .ok()
                .and_then(|url| Some((url.host_str()?.to_owned(), url.port_or_known_default())))
        };
        let here = (typed.host_str().unwrap_or_default().to_owned(), typed.port_or_known_default());
        let matching =
            Endpoint::presets().iter().filter(|preset| host(&preset.base_url).as_ref() == Some(&here));
        // Two plans of one maker can share a host.
        let Some(preset) = matching.max_by_key(|preset| {
            let path = Url::parse(&preset.base_url).map(|url| url.path().to_owned()).unwrap_or_default();
            typed.path().starts_with(path.trim_end_matches('/')).then_some(path.len())
        }) else {
            return Ok(None);
        };
        if preset.is_local() {
            // A usual port says what might be there, and only looking says what is.
            return Ok(None);
        }
        let mut endpoint = preset.clone();
        endpoint.headers.extend(self.asked.headers.clone());
        endpoint.query.extend(self.query());
        if self.asked.key_header.is_some() {
            endpoint.key_header.clone_from(&self.asked.key_header);
        }
        self.ask_known(typed, endpoint).await.map(Some)
    }

    async fn ask_known(&self, typed: &Url, endpoint: Endpoint) -> Result<Seen, Trouble> {
        let key_in = match (&self.asked.key_header, &endpoint.key_header) {
            (Some(_), _) => KeyIn::Named,
            (None, Some(_)) => KeyIn::Header,
            (None, None) => KeyIn::Bearer,
        };
        if let Some(url) = &endpoint.key_url
            && let Some(problem) = self.judge(&self.get(url, key_in).await?)
        {
            return Err(problem);
        }
        let mut notes = Vec::new();
        let models = match endpoint.list_url() {
            None => None,
            Some(url) => {
                let heard = self.get(&url, key_in).await?;
                match self.judge(&heard) {
                    Some(problem) => return Err(problem),
                    None => heard.body.as_ref().and_then(models_in),
                }
            }
        };
        if models.is_none() {
            notes.push(no_list(typed));
        }
        notes.extend(self.other_form(&endpoint));
        Ok(Seen {
            known: Some(endpoint.id.clone()),
            address_changed: endpoint.base_url != as_given(&self.asked.base_url),
            endpoint,
            models: models.unwrap_or_default(),
            notes,
        })
    }

    /// Looks for models and forms below one base address.
    async fn visit(&self, base: &Url) -> Result<Visit, Trouble> {
        let base = base.as_str().trim_end_matches('/').to_owned();
        let is_named = self.asked.key_header.is_some();
        let mut key_in = if is_named { KeyIn::Named } else { KeyIn::Bearer };
        let mut heard = self.get(&format!("{base}/models"), key_in).await?;
        if self.asked.key.is_some() && !is_named && is_about_the_key(heard.status) {
            let other = self.get(&format!("{base}/models"), KeyIn::Header).await?;
            if !is_about_the_key(other.status) {
                (heard, key_in) = (other, KeyIn::Header);
            }
        }
        let models = heard.body.as_ref().filter(|_| heard.status.is_success()).and_then(models_in);
        let refusal = self.judge(&heard);
        if models.is_none() && refusal.as_ref().is_some_and(Trouble::is_about_the_key) {
            // The forms would only say the same.
            return Ok(Visit::Refused(refusal.unwrap_or_else(|| no_list_at(&base))));
        }
        let mut endpoint = Endpoint { base_url: base.clone(), formats: Vec::new(), ..Endpoint::default() };
        let origin = Url::parse(&base).map(|url| url.origin().ascii_serialization()).unwrap_or_default();
        let form_of = |format: Format| {
            let mut alone = endpoint.clone();
            alone.formats = vec![format];
            alone.url(format)
        };
        let mut places = vec![
            (Format::Chat, form_of(Format::Chat)),
            (Format::Responses, form_of(Format::Responses)),
            (Format::Messages, form_of(Format::Messages)),
        ];
        // Several makers keep Anthropic's form in a place of its own.
        places.push((Format::Messages, format!("{origin}/anthropic/v1/messages")));
        let mut answers = self.knock_at(&places, key_in).await?;
        // Whoever shows the list to everybody says only here what they think of the key.
        let wants_another = |answers: &[Knock]| {
            !answers.contains(&Knock::Here)
                && answers.iter().any(|answer| matches!(answer, Knock::NotWithThisKey(_)))
        };
        if models.is_some() && self.asked.key.is_some() && key_in == KeyIn::Bearer && wants_another(&answers)
        {
            let others = self.knock_at(&places, KeyIn::Header).await?;
            if !wants_another(&others) {
                (answers, key_in) = (others, KeyIn::Header);
            }
        }
        if models.is_some() && !answers.contains(&Knock::Here) {
            // Nobody has refused an empty request. Nearly all speak Chat Completions.
            let said = self.asked.format.unwrap_or(Format::Chat);
            let taken = places
                .iter()
                .zip(&mut answers)
                .find(|((format, _), answer)| *format == said && **answer == Knock::Anything);
            taken.into_iter().for_each(|(_, answer)| *answer = Knock::Here);
        }
        let mut about_the_key = None;
        for ((format, url), answer) in places.into_iter().zip(answers) {
            match answer {
                Knock::Here => {}
                Knock::Nothing | Knock::Anything => continue,
                Knock::NotWithThisKey(problem) => {
                    about_the_key = about_the_key.or(Some(problem));
                    continue;
                }
            }
            if endpoint.formats.contains(&format) || endpoint.urls.contains_key(&format) {
                continue;
            }
            let mut alone = endpoint.clone();
            alone.formats = vec![format];
            if alone.url(format) == url {
                endpoint.formats.push(format)
            } else {
                drop(endpoint.urls.insert(format, url))
            }
        }
        if endpoint.formats.is_empty() && endpoint.urls.is_empty() {
            // Without a list a gateway may say the same about every address.
            let refusal = refusal.or(about_the_key.filter(|_| models.is_some()));
            return Ok(refusal.map_or(Visit::Nothing, Visit::Refused));
        }
        endpoint.key_header = match key_in {
            KeyIn::Bearer => None,
            KeyIn::Header => Some("x-api-key".into()),
            KeyIn::Named => self.asked.key_header.clone(),
        };
        endpoint.query = self.query();
        endpoint.headers.clone_from(&self.asked.headers);
        let mut models = models;
        if models.as_ref().is_some_and(|all| {
            all.iter().all(|model| model.context_window.is_none() && model.prices.is_none())
        }) {
            models = self.told_more(&base, key_in).await.or(models);
        }
        Ok(Visit::Here { endpoint: Box::new(endpoint), models })
    }

    /// LiteLLM keeps windows and prices in a list of its own beside the usual one.
    async fn told_more(&self, base: &str, key_in: KeyIn) -> Option<Vec<ModelInfo>> {
        let root = base.strip_suffix("/v1").unwrap_or(base);
        let heard = self.get(&format!("{root}/model/info"), key_in).await.ok()?;
        let models = models_in(&heard.body.filter(|_| heard.status.is_success())?)?;
        (!models.is_empty()).then_some(models)
    }

    fn found(&self, typed: &Url, endpoint: Endpoint, models: Option<Vec<ModelInfo>>) -> Seen {
        let mut notes = Vec::new();
        let right = &endpoint.base_url;
        if right != typed.as_str().trim_end_matches('/') {
            let message = format!("Use {} instead of {}", safe_address(right), shown(typed));
            notes.push(Trouble::new(Kind::WrongPath { right: right.clone() }, message));
        }
        if models.is_none() {
            notes.push(no_list(typed));
        }
        notes.extend(self.other_form(&endpoint));
        let address_changed = endpoint.base_url != as_given(&self.asked.base_url);
        Seen { endpoint, address_changed, known: None, models: models.unwrap_or_default(), notes }
    }

    fn other_form(&self, endpoint: &Endpoint) -> Option<Trouble> {
        let said = self.asked.format?;
        let speaks: Vec<Format> = endpoint.formats.iter().chain(endpoint.urls.keys()).copied().collect();
        if speaks.contains(&said) {
            return None;
        }
        let names: Vec<&str> = speaks.iter().map(|format| title(*format)).collect();
        let message = format!("This server supports {} instead of {}", names.join(" and "), title(said));
        Some(Trouble::new(Kind::OtherForm { speaks }, message))
    }

    async fn get(&self, url: &str, key_in: KeyIn) -> Result<Heard, Trouble> {
        self.ask(url, key_in, None).await
    }

    async fn knock_at(&self, places: &[(Format, String)], key_in: KeyIn) -> Result<Vec<Knock>, Trouble> {
        futures_util::future::try_join_all(places.iter().map(|(_, url)| self.knock(url, key_in))).await
    }

    /// Whether somebody takes requests of this form there. An empty one has no model and no words,
    /// so there is nothing to pay for: the server says what is missing, or that there is no such
    /// place.
    async fn knock(&self, url: &str, key_in: KeyIn) -> Result<Knock, Trouble> {
        let heard = self.ask(url, key_in, Some("{}")).await?;
        if heard.status == StatusCode::UNAUTHORIZED {
            return Ok(self.judge(&heard).map_or(Knock::Nothing, Knock::NotWithThisKey));
        }
        let is_taken = heard.status.is_success();
        let Some(body) = heard.body else {
            // A stream, or a page for people.
            return Ok(if is_taken { Knock::Anything } else { Knock::Nothing });
        };
        let says = body.to_string().to_lowercase();
        // LM Studio answers everything with 200, and says so in its words.
        let no_such_place =
            ["unexpected endpoint", "no route", "not found", "unknown url", "invalid url", "cannot post"];
        let is_told = match heard.status.as_u16() {
            403 | 404 | 405 | 429 => false,
            400..500 => true,
            // A gateway fails like this for every address. Older llama.cpp does it for a request
            // without messages, and names them.
            500.. => ["messages", "`input`", "'input'"].iter().any(|field| says.contains(field)),
            _ => is_failure("", &body),
        };
        if no_such_place.iter().any(|words| says.contains(words)) {
            return Ok(Knock::Nothing);
        }
        Ok(match (is_told, is_taken) {
            (true, _) => Knock::Here,
            (false, true) => Knock::Anything,
            (false, false) => Knock::Nothing,
        })
    }

    async fn ask(&self, url: &str, key_in: KeyIn, body: Option<&'static str>) -> Result<Heard, Trouble> {
        let place = safe_address(url);
        let told = |error: blinkcode_net::NetError| {
            let kind = match error.kind {
                FailureKind::Offline => Kind::Offline,
                FailureKind::Certificate => Kind::Certificate,
                FailureKind::Proxy | FailureKind::Redirect => Kind::InBetween,
                FailureKind::Settings => Kind::NoAddress,
                FailureKind::UnknownName => Kind::UnknownName,
                FailureKind::Network | FailureKind::Unreachable | FailureKind::NotRunning => {
                    Kind::NobodyThere
                }
            };
            Trouble::new(kind, self.masker.mask(&error.message))
        };
        let http = self.net.client(url).await.map_err(told)?;
        let query = self.query();
        let mut full =
            Url::parse(url).map_err(|_| Trouble::new(Kind::NoAddress, "Invalid server address"))?;
        if !query.is_empty() {
            full.query_pairs_mut().extend_pairs(&query);
        }
        let request = match body {
            Some(body) => http.post(full).header("content-type", "application/json").body(body),
            None => http.get(full),
        };
        let slow =
            || Trouble::new(Kind::Slow, format!("{place} didn't respond within {} s", PATIENCE.as_secs()));
        let answered = async {
            let response = request.headers(self.headers(key_in)?).send().await;
            let response = response.map_err(|error| told(self.net.explain(url, &error)))?;
            if let Some(error) = self.net.redirected(&response) {
                return Err(told(error));
            }
            let status = response.status();
            Ok(Heard { status, body: serde_json::from_slice(&read(response).await).ok() })
        };
        tokio::time::timeout(PATIENCE, answered).await.map_err(|_| slow())?
    }

    /// What was said and what stands behind the address.
    fn query(&self) -> BTreeMap<String, String> {
        let behind = self.asked.base_url.query_pairs().into_owned();
        behind.chain(self.asked.query.clone()).collect()
    }

    fn headers(&self, key_in: KeyIn) -> Result<HeaderMap, Trouble> {
        let mut headers = HeaderMap::new();
        let bad = |name: &str| {
            Trouble::new(Kind::NoAddress, format!("Invalid header. Check the name and value of {name}."))
        };
        if let Some(key) = &self.asked.key {
            let (name, value) = match key_in {
                KeyIn::Bearer => ("authorization", format!("Bearer {}", key.expose().trim())),
                KeyIn::Header => ("x-api-key", key.expose().trim().to_owned()),
                KeyIn::Named => {
                    (self.asked.key_header.as_deref().unwrap_or_default(), key.expose().trim().to_owned())
                }
            };
            let mut value = HeaderValue::try_from(value).map_err(|_| {
                Trouble::new(Kind::WrongKey, "The key contains invalid characters. Copy it again.")
            })?;
            value.set_sensitive(true);
            headers.insert(HeaderName::try_from(name).map_err(|_| bad(name))?, value);
        }
        if key_in == KeyIn::Header {
            headers.insert("anthropic-version", HeaderValue::from_static("2023-06-01"));
        }
        for (name, value) in &self.asked.headers {
            let known = HeaderName::try_from(name.as_str()).map_err(|_| bad(name))?;
            headers.insert(known, HeaderValue::try_from(value.as_str()).map_err(|_| bad(name))?);
        }
        Ok(headers)
    }

    /// What an answer other than a list means. `None` when it says nothing against the place.
    fn judge(&self, heard: &Heard) -> Option<Trouble> {
        let words = heard.body.as_ref().and_then(|body| {
            let error = body.get("error").unwrap_or(body);
            error.as_str().or_else(|| error.get("message")?.as_str())
        });
        // Google answers a wrong key with 400.
        let is_about_the_key = words.is_some_and(|words| words.to_lowercase().contains("api key"));
        let words = words.map(|words| self.masker.mask(words).chars().take(200).collect::<String>());
        let says = words.map(|words| format!(": {words}")).unwrap_or_default();
        match heard.status.as_u16() {
            401 if self.asked.key.is_none() => {
                Some(Trouble::new(Kind::NeedsKey, format!("The server requires a key{says}")))
            }
            401 => Some(Trouble::new(Kind::WrongKey, format!("The server rejected this key{says}"))),
            400 if is_about_the_key && self.asked.key.is_some() => {
                Some(Trouble::new(Kind::WrongKey, format!("The server rejected this key{says}")))
            }
            402 | 403 => Some(Trouble::new(Kind::NotAllowed, format!("This key doesn't allow that{says}"))),
            407 => Some(Trouble::new(Kind::InBetween, "The proxy requires a username and password")),
            429 | 500..=599 => Some(Trouble::new(
                Kind::ServerFailed,
                format!("The server returned an error ({}){says}", heard.status.as_u16()),
            )),
            _ => None,
        }
    }
}

async fn read(mut response: blinkcode_net::reqwest::Response) -> Vec<u8> {
    let mut body = Vec::new();
    // What broke off is no JSON, and that is what counts here.
    while let Ok(Some(piece)) = response.chunk().await {
        if body.len() + piece.len() > LARGEST_LIST {
            break;
        }
        body.extend_from_slice(&piece);
    }
    body
}

fn is_about_the_key(status: StatusCode) -> bool {
    matches!(status.as_u16(), 401 | 403)
}

fn no_list(typed: &Url) -> Trouble {
    no_list_at(&shown(typed))
}

fn no_list_at(place: &str) -> Trouble {
    Trouble::new(
        Kind::NoList,
        format!("{place} doesn't list its models. Check the server documentation for a model name."),
    )
}

fn has_version(url: &Url) -> bool {
    let last = url.path().trim_end_matches('/').rsplit('/').next().unwrap_or_default();
    last.strip_prefix('v').is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
}

/// Where the base address can be, likeliest first. All of them are on the host that was named.
fn candidates(typed: &Url) -> Vec<Url> {
    let path = typed.path().trim_end_matches('/').to_owned();
    let paths: Vec<String> = if path.is_empty() {
        ["/v1", "", "/api/v1", "/openai/v1"].map(str::to_owned).to_vec()
    } else if has_version(typed) {
        vec![path, "/v1".into(), "/api/v1".into()]
    } else {
        vec![path.clone(), format!("{path}/v1"), "/v1".into()]
    };
    let mut all: Vec<Url> = Vec::new();
    for path in paths {
        let mut url = typed.clone();
        url.set_path(&path);
        if !all.contains(&url) {
            all.push(url);
        }
    }
    all
}

/// On this machine or in the network around it, where servers seldom have a certificate.
fn is_near(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']);
    host == "localhost"
        || [".localhost", ".local", ".internal", ".lan"].iter().any(|end| host.ends_with(end))
        || host.parse::<std::net::IpAddr>().is_ok_and(|ip| !blinkcode_net::is_public(ip))
}

fn shown(url: &Url) -> String {
    safe_address(url.as_str()).trim_end_matches('/').to_owned()
}

fn title(format: Format) -> &'static str {
    match format {
        Format::Chat => "Chat Completions",
        Format::Responses => "Responses",
        Format::Messages => "Messages",
    }
}

/// What came of a real request.
#[derive(Debug, Clone, PartialEq)]
pub struct Tried {
    /// What the model said, or the arguments of its call.
    pub answer: String,
    pub usage: Option<Usage>,
    /// `None` when nobody knows the price.
    pub cost: Option<Cost>,
}

/// The most one try can cost, for the button that starts it. `None` when nobody knows.
pub fn price_of_a_try(model: &ModelInfo) -> Option<f64> {
    let usage = Usage { input: TRY_INPUT, output: TRY_OUTPUT.into(), ..Usage::default() };
    Some(model.prices.as_ref()?.cost(&usage).usd)
}

/// One short real request. It costs money: ask first.
pub async fn try_answer(client: &Client, model: &str) -> Result<Tried, Trouble> {
    let (events, tried) =
        one_try(client, model, "Answer with the word ready and nothing else.", false).await?;
    if tried.answer.trim().is_empty()
        && !events.iter().any(|event| matches!(event, ModelEvent::ReasoningDelta { .. }))
    {
        return Err(Trouble::new(Kind::ServerFailed, format!("{model} returned an empty answer")));
    }
    Ok(tried)
}

/// One short real request that asks for a call of a tool, without which no work gets done here.
/// It costs money: ask first.
pub async fn try_tool(client: &Client, model: &str) -> Result<Tried, Trouble> {
    let task = "Call the tool `note` once with the word heron. Don't answer in words.";
    let (events, mut tried) = one_try(client, model, task, true).await?;
    let mut arguments = String::new();
    let mut is_whole = false;
    for event in &events {
        match event {
            ModelEvent::ToolCallDelta { index: 0, arguments: piece } => arguments.push_str(piece),
            ModelEvent::ToolCallEnd { index: 0 } => is_whole = true,
            _ => {}
        }
    }
    let word = serde_json::from_str::<Value>(&arguments)
        .ok()
        .and_then(|all| Some(all.get("word")?.as_str()?.to_lowercase()));
    if !is_whole || word.is_none_or(|word| !word.contains("heron")) {
        let message =
            format!("{model} didn't call the tool as requested. Choose a model that supports tool calls.");
        return Err(Trouble::new(Kind::NoTools, message));
    }
    tried.answer = arguments;
    Ok(tried)
}

async fn one_try(
    client: &Client,
    model: &str,
    task: &str,
    tool: bool,
) -> Result<(Vec<ModelEvent>, Tried), Trouble> {
    let note = ToolSpec {
        name: "note".into(),
        description: "Writes down one word.".into(),
        input_schema: json!({"type": "object", "properties": {"word": {"type": "string"}}, "required": ["word"]}),
    };
    let request = ModelRequest {
        model: model.to_owned(),
        conversation: None,
        system: String::new(),
        messages: vec![Arc::new(Message::user(task))],
        tools: if tool { vec![note] } else { Vec::new() },
        effort: None,
        temperature: None,
        max_output_tokens: Some(TRY_OUTPUT),
        output_schema: None,
    };
    let mut stream = client.stream(request).await.map_err(|error| of_a_try(error, tool))?;
    let mut events = Vec::new();
    let mut tried = Tried { answer: String::new(), usage: None, cost: None };
    while let Some(event) = stream.next().await {
        let event = event.map_err(|error| of_a_try(error, tool))?;
        match &event {
            ModelEvent::TextDelta { text } => tried.answer.push_str(text),
            ModelEvent::Usage { usage, cost } => (tried.usage, tried.cost) = (Some(*usage), *cost),
            _ => {}
        }
        events.push(event);
    }
    Ok((events, tried))
}

fn of_a_try(error: ModelError, tool: bool) -> Trouble {
    let message = error.to_string();
    let kind = match error {
        ModelError::SignIn { .. } => Kind::WrongKey,
        ModelError::Payment { .. } | ModelError::Refused { .. } => Kind::NotAllowed,
        ModelError::BadRequest { .. } if tool && message.to_lowercase().contains("tool") => Kind::NoTools,
        ModelError::Offline { .. } => Kind::Offline,
        _ => Kind::ServerFailed,
    };
    Trouble::new(kind, message)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use blinkcode_net::Settings;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    use super::*;

    /// OpenRouter and Blink show their models to everybody (seen on 30 December 2026), so only their
    /// address for keys can say that one is wrong.
    #[tokio::test]
    async fn an_open_list_proves_no_key() {
        for id in ["openrouter", "blink"] {
            let preset = Endpoint::presets().iter().find(|preset| preset.id == id).unwrap();
            assert_eq!(preset.key_url.as_deref(), Some(format!("{}/key", preset.base_url).as_str()));
        }
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut request = vec![0; 8_192];
                let size = stream.read(&mut request).await.unwrap_or(0);
                let text = String::from_utf8_lossy(&request[..size]).to_lowercase();
                let is_right = text.contains("bearer sk-right");
                let (status, body) = match text.split(' ').nth(1) {
                    Some("/v1/models") => (200, r#"{"data":[{"id":"small"}]}"#),
                    Some("/v1/key") if is_right => (200, r#"{"data":{"label":"mine"}}"#),
                    _ => (401, r#"{"error":{"message":"No such key"}}"#),
                };
                let head = format!(
                    "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all((head + body).as_bytes()).await.ok();
            }
        });
        let net = Net::new(Settings::default());
        let endpoint =
            Endpoint { key_url: Some(format!("{base}/key")), ..Endpoint::openai_compatible("open", &base) };
        for (key, expected) in [
            (Some("sk-right"), None),
            (Some("sk-wrong"), Some((Kind::WrongKey, "The server rejected this key: No such key"))),
            (None, Some((Kind::NeedsKey, "The server requires a key: No such key"))),
        ] {
            let asked = Asked {
                base_url: Url::parse(&base).unwrap(),
                key: key.map(Secret::new),
                key_header: None,
                headers: BTreeMap::new(),
                query: BTreeMap::new(),
                format: None,
            };
            let visitor = Visitor { net: &net, asked: &asked, masker: Masker::new(asked.key.clone()) };
            let seen = visitor.ask_known(&asked.base_url, endpoint.clone()).await;
            let trouble = seen.as_ref().err().map(|trouble| (trouble.kind.clone(), trouble.message.as_str()));
            assert_eq!(trouble, expected);
        }
    }
}
