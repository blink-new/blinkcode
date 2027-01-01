//! The pages for a server of one's own: where it is, its key, its models and its name.

use blinkcode_account::ProviderKeyError;
use blinkcode_models::{
    Endpoint, ModelInfo,
    look::{Asked, Kind, Seen, Trouble, look_at},
};
use blinkcode_net::Net;
use blinkcode_protocol::Secret;
use url::Url;

use super::{
    Asking, Went,
    page::{self, Answer, Size},
    window::Did,
};
use crate::{
    account::Failure,
    connect::{
        self, Keep,
        address::{self, Wrong},
        own::{Chosen, Own, name_for, read_tokens},
    },
    out, provider_key,
};

/// Where somebody is. Esc leads to the page before.
enum Step {
    Address { typed: String, trouble: Option<String> },
    Look { address: Url, typed: String, key: Option<Secret> },
    Key { address: Url, typed: String, trouble: Option<String> },
    Models(Box<Found>),
    Name(Box<Found>, Vec<Chosen>),
}

/// Why an address isn't taken, and what to offer in its place.
pub struct Refused {
    pub typed: String,
    pub words: String,
}

/// A server that answers as one.
struct Found {
    typed: String,
    address: Url,
    key: Option<Secret>,
    seen: Seen,
}

impl Asking<'_> {
    /// `given` is an address that is known already.
    pub async fn new_server(&mut self, given: Option<String>) -> Result<Went, Failure> {
        let typed = given.clone().unwrap_or_default();
        let mut step = match given.map(|text| self.allowed(&text)) {
            Some(Ok(address)) => Step::Look { address, typed, key: None },
            Some(Err(Refused { typed, words })) => Step::Address { typed, trouble: Some(words) },
            None => Step::Address { typed, trouble: None },
        };
        loop {
            step = match step {
                Step::Address { typed, trouble } => {
                    match self.ask(&page::server_address(&typed).with_trouble(trouble)).await? {
                        Did::Typed(typed) => match self.allowed(&typed) {
                            Ok(address) => Step::Look { address, typed, key: None },
                            Err(Refused { typed, words }) => Step::Address { typed, trouble: Some(words) },
                        },
                        _ => return Ok(Went::Nowhere),
                    }
                }
                Step::Look { address, typed, key } => self.look(address, typed, key).await?,
                Step::Key { address, typed, trouble } => {
                    let host = host_of(&address);
                    match self.ask(&page::server_key(&host).with_trouble(trouble)).await? {
                        Did::Pasted(key) => match checked(&host, &key) {
                            Ok(key) => Step::Look { address, typed, key: Some(key) },
                            Err(words) => Step::Key { address, typed, trouble: Some(words) },
                        },
                        _ => Step::Address { typed, trouble: None },
                    }
                }
                Step::Models(found) => match self.models(&found.seen.models, Vec::new()).await? {
                    Some(chosen) => Step::Name(found, chosen),
                    None => Step::Address { typed: found.typed, trouble: None },
                },
                Step::Name(found, chosen) => match self.name(&found.address).await? {
                    Some(name) => return self.save(*found, name, chosen).await.map(Went::To),
                    None => Step::Models(found),
                },
            };
        }
    }

    /// What may be asked at all. Nothing has been sent yet.
    pub fn allowed(&self, typed: &str) -> Result<Url, Refused> {
        let refused = |words: String| Refused { typed: typed.to_owned(), words };
        if super::is_a_key(typed.trim()) {
            let words = "That looks like a key. First comes the address of your server.";
            return Err(Refused { typed: String::new(), words: words.into() });
        }
        let address = address::read(typed).map_err(|wrong| match wrong {
            Wrong::NoAddress(words) => refused(words),
            Wrong::HasKey { rest, place } => Refused {
                typed: rest,
                words: format!(
                    "This address had a key in {place}. It was taken out, because your settings are plain text. Enter \
                     goes on, and a server that needs a key asks for it."
                ),
            },
        })?;
        let at_home = |one: &&Endpoint| {
            let own = Url::parse(&one.base_url).ok();
            !one.is_local() && own.is_some_and(|own| own.host_str() == address.host_str())
        };
        if let Some(known) = Endpoint::presets().iter().find(at_home) {
            return Err(refused(if known.id == "blink" {
                "That is Blink itself. Go back and choose Sign in with Blink.".into()
            } else {
                format!("That is {}. Go back and paste its key: it needs no address.", known.title())
            }));
        }
        // Under which name it will be there nobody has said yet.
        let name = name_for(&address, &self.here.config);
        match self.here.config.policy().provider(&name) {
            Ok(()) => Ok(address),
            Err(why) => Err(refused(format!(
                "{why}. If it allows this server by another name: blinkcode connect {address} --name NAME"
            ))),
        }
    }

    async fn look(&mut self, address: Url, typed: String, key: Option<Secret>) -> Result<Step, Failure> {
        let asked = Asked {
            base_url: address.clone(),
            key: key.clone(),
            key_header: None,
            headers: Default::default(),
            query: address.query_pairs().into_owned().collect(),
            format: None,
        };
        let Some(seen) = self.seen_at(&asked).await? else {
            return Ok(Step::Address { typed, trouble: None });
        };
        Ok(match seen {
            Ok(seen) => Step::Models(Box::new(Found { typed, address, key, seen })),
            Err(Trouble { kind: Kind::NeedsKey, .. }) => Step::Key { address, typed, trouble: None },
            Err(Trouble { kind: Kind::WrongKey, message }) => {
                Step::Key { address, typed, trouble: Some(message) }
            }
            Err(trouble) => Step::Address { typed, trouble: Some(trouble.message) },
        })
    }

    /// `None` when the person went back meanwhile.
    pub async fn seen_at(&mut self, asked: &Asked) -> Result<Option<Result<Seen, Trouble>>, Failure> {
        let waiting = page::waiting(format!("Looking at {} …", host_of(&asked.base_url)), &[]);
        let net = Net::new(blinkcode_net::Settings::from_env());
        let window = Self::opened(&mut self.window, self.entrance)?;
        Ok(tokio::select! {
            seen = look_at(asked, &net) => Some(seen),
            _ = window.ask(&waiting) => None,
        })
    }

    /// Those the person wants, with some ticked already. `None` when they went back.
    pub async fn models(
        &mut self,
        all: &[ModelInfo],
        mut ticked: Vec<String>,
    ) -> Result<Option<Vec<Chosen>>, Failure> {
        // One whose name can't be read as it is stays out of the settings.
        let is_plain = |id: &str| blinkcode_tui::exact(id) == id && !id.contains(char::is_whitespace);
        let can_work =
            |model: &&ModelInfo| model.tools != Some(false) && !model.decides && is_plain(&model.id);
        let all: Vec<&ModelInfo> = all.iter().filter(can_work).collect();
        let named = |id: String| Chosen { id, window: None };
        let mut looked_for = String::new();
        loop {
            if !all.is_empty() {
                match self.ask(&page::server_models(&all, &ticked)).await? {
                    Did::Listed(ids) => return Ok(Some(ids.into_iter().map(named).collect())),
                    Did::WantsAnother { ticked: before, typed } => (ticked, looked_for) = (before, typed),
                    _ => return Ok(None),
                }
            }
            match self.model_by_id(&looked_for).await? {
                Some(other) => {
                    let all = ticked.into_iter().filter(|id| *id != other.id).map(named);
                    return Ok(Some(std::iter::once(other.clone()).chain(all).collect()));
                }
                None if all.is_empty() => return Ok(None),
                None => {}
            }
        }
    }

    async fn model_by_id(&mut self, looked_for: &str) -> Result<Option<Chosen>, Failure> {
        let mut id = looked_for.to_owned();
        loop {
            match self.ask(&page::model_id(&id)).await? {
                Did::Typed(typed) => id = typed,
                _ => return Ok(None),
            }
            let mut trouble = None;
            loop {
                let window = match self.ask(&page::model_size(&id)).await? {
                    Did::Chose(Answer::Size(Size::Known(window))) => Some(window),
                    Did::Chose(Answer::Size(Size::Unknown)) => None,
                    Did::Chose(Answer::Size(Size::Other)) => {
                        match self.ask(&page::tokens(&id).with_trouble(trouble.take())).await? {
                            Did::Typed(text) => match read_tokens(&text) {
                                Some(window) => Some(window),
                                None => {
                                    trouble = Some(page::NO_NUMBER.to_owned());
                                    continue;
                                }
                            },
                            _ => continue,
                        }
                    }
                    _ => break,
                };
                return Ok(Some(Chosen { id, window }));
            }
        }
    }

    async fn name(&mut self, address: &Url) -> Result<Option<String>, Failure> {
        let mut typed = name_for(address, &self.here.config);
        let mut trouble = None;
        loop {
            match self.ask(&page::server_name(&typed).with_trouble(trouble.take())).await? {
                Did::Typed(name) => match connect::may_be_called(self.here, &name) {
                    Ok(()) => return Ok(Some(name)),
                    Err(words) => (typed, trouble) = (name, Some(words)),
                },
                _ => return Ok(None),
            }
        }
    }

    async fn save(&mut self, found: Found, name: String, models: Vec<Chosen>) -> Result<String, Failure> {
        let Found { key, seen, .. } = found;
        let mut own = Own { name, models, ..Own::default() };
        own.learn(&seen, key.is_some());
        let kept = connect::save(self.here, &own, key, Keep::OrTell).await?;
        self.window = None;
        out::note(&connect::connected(&own, kept));
        let first = own.models.first().map_or("", |model| &model.id);
        Ok(format!("{}:{first}", own.name))
    }
}

pub fn host_of(address: &Url) -> String {
    let host = address.host_str().unwrap_or_default();
    address.port().map_or_else(|| host.to_owned(), |port| format!("{host}:{port}"))
}

/// A key of Blink opens a whole workspace, and goes nowhere else.
pub fn checked(host: &str, key: &Secret) -> Result<Secret, String> {
    let key = provider_key::one_word(key.expose()).ok_or(provider_key::NOT_A_KEY)?;
    if key.expose().starts_with("blnk_") {
        return Err(ProviderKeyError::BlinkKey(host.to_owned()).to_string());
    }
    Ok(key)
}
