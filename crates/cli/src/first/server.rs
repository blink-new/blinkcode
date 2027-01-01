//! The pages for a server of one's own: where it is, its key, its models and its name.

use std::path::PathBuf;

use blinkcode_account::ProviderKeyError;
use blinkcode_models::{
    Client, ModelInfo,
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
        curl::{Example, Key},
        own::{Chosen, Own, name_for, name_of, read_tokens},
    },
    out, provider_key,
};

/// What is known about the server before anybody has asked it.
struct Place {
    /// Stands in the line when the person comes back to it.
    typed: String,
    example: Example,
    key: Option<Secret>,
    /// The variable it came from, which then stands in the settings.
    variable: Option<String>,
}

/// Where somebody is. Esc leads to the page before.
enum Step {
    Address {
        typed: String,
        trouble: Option<String>,
    },
    /// What was in an example, before anything of it is used.
    Shown(Box<Place>),
    Look(Place),
    Key(Place, Option<String>),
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
    place: Place,
    seen: Seen,
}

impl Asking<'_> {
    /// `given` is an address that is known already.
    pub async fn new_server(&mut self, given: Option<String>) -> Result<Went, Failure> {
        let step = match given {
            // Behind `/connect` in a session.
            Some(text) if text.trim_start().starts_with("curl ") => {
                self.of(Example::read(&text, &self.here.environment))
            }
            Some(text) => self.at(&text),
            None => {
                self.look_for_proxy().await;
                Step::Address { typed: String::new(), trouble: None }
            }
        };
        self.go_on(step).await
    }

    /// An example answers what it can, and the rest is asked.
    pub async fn with_example(&mut self, example: Result<Example, String>) -> Result<Went, Failure> {
        let step = self.of(example);
        self.go_on(step).await
    }

    fn at(&self, text: &str) -> Step {
        match self.allowed(text) {
            Ok(address) => Step::Look(Place {
                typed: text.to_owned(),
                example: Example::at(address),
                key: None,
                variable: None,
            }),
            Err(Refused { typed, words }) => Step::Address { typed, trouble: Some(words) },
        }
    }

    fn of(&self, example: Result<Example, String>) -> Step {
        let refused = |words: String| Step::Address { typed: String::new(), trouble: Some(words) };
        let example = match example {
            Ok(example) => example,
            Err(words) => return refused(words),
        };
        let typed = example.address.to_string();
        if let Err(Refused { words, .. }) = self.allowed(&typed) {
            return refused(words);
        }
        let (key, variable) = match &example.key {
            Key::Unknown => (None, None),
            Key::Given(key) => (Some(key.clone()), None),
            // One that isn't set is asked for like any other.
            Key::Variable(name) => match self.here.environment.get(name).map(Secret::new) {
                Some(key) => (Some(key), Some(name.clone())),
                None => (None, None),
            },
        };
        match key.as_ref().map(|key| checked(&host_of(&example.address), key)) {
            Some(Err(words)) => refused(words),
            _ => Step::Shown(Box::new(Place { typed: String::new(), example, key, variable })),
        }
    }

    async fn go_on(&mut self, mut step: Step) -> Result<Went, Failure> {
        loop {
            step = match step {
                Step::Address { typed, trouble } => {
                    match self
                        .ask(&page::new_server(&typed, self.found.proxy.as_ref()).with_trouble(trouble))
                        .await?
                    {
                        Did::Typed(typed) => self.at(&typed),
                        Did::Curl(text) => self.of(Example::read(text.expose(), &self.here.environment)),
                        _ => return Ok(Went::Nowhere),
                    }
                }
                Step::Shown(place) => {
                    let shown = place.example.shown(&self.here.environment);
                    match self.ask(&page::example(shown)).await? {
                        Did::TookExample => Step::Look(*place),
                        Did::Typed(typed) => self.at(&typed),
                        Did::Curl(text) => self.of(Example::read(text.expose(), &self.here.environment)),
                        _ => Step::Address { typed: String::new(), trouble: None },
                    }
                }
                Step::Look(place) => self.look(place).await?,
                Step::Key(place, trouble) => {
                    let host = host_of(&place.example.address);
                    match self.ask(&page::server_key(&host).with_trouble(trouble)).await? {
                        Did::Pasted(key) => match checked(&host, &key) {
                            Ok(key) => Step::Look(Place { key: Some(key), variable: None, ..place }),
                            Err(words) => Step::Key(place, Some(words)),
                        },
                        _ => Step::Address { typed: place.typed, trouble: None },
                    }
                }
                Step::Models(found) => {
                    let wanted = found.place.example.model.clone();
                    match self.models(&found.seen.models, Vec::new(), wanted).await? {
                        Some(chosen) => Step::Name(found, chosen),
                        None => Step::Address { typed: found.place.typed, trouble: None },
                    }
                }
                Step::Name(found, chosen) => match self.name(&found.place.example.address).await? {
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
        if let Some(known) = connect::known(&address) {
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

    async fn look(&mut self, place: Place) -> Result<Step, Failure> {
        let Some(seen) =
            self.seen_at(&place.example.asked(place.key.clone(), &self.here.environment)).await?
        else {
            return Ok(Step::Address { typed: place.typed, trouble: None });
        };
        Ok(match seen {
            Ok(seen) => Step::Models(Box::new(Found { place, seen })),
            Err(Trouble { kind: Kind::NeedsKey, .. }) => Step::Key(place, None),
            Err(Trouble { kind: Kind::WrongKey, message }) => Step::Key(place, Some(message)),
            Err(trouble) => Step::Address { typed: place.typed, trouble: Some(trouble.message) },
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

    /// Those the person wants, with some ticked already. `wanted` is the one of an example. `None` when they went back.
    pub async fn models(
        &mut self,
        all: &[ModelInfo],
        mut ticked: Vec<String>,
        wanted: Option<String>,
    ) -> Result<Option<Vec<Chosen>>, Failure> {
        // One whose name can't be read as it is stays out of the settings.
        let is_plain = |id: &str| blinkcode_tui::exact(id) == id && !id.contains(char::is_whitespace);
        let can_work =
            |model: &&ModelInfo| model.tools != Some(false) && !model.decides && is_plain(&model.id);
        let all: Vec<&ModelInfo> = all.iter().filter(can_work).collect();
        let named = |id: String| Chosen::named(id, None);
        if let Some(id) = wanted.iter().find(|id| all.iter().any(|model| model.id == **id)) {
            ticked.push(id.clone());
        }
        let mut looked_for = wanted.filter(|_| all.is_empty()).unwrap_or_default();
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
            // Blink has one by this name, so nobody has to know its size.
            if Client::size_at_blink(&id, self.cache_folder()).is_some() {
                return Ok(Some(Chosen::named(id, None)));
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
                return Ok(Some(Chosen::named(id, window)));
            }
        }
    }

    fn cache_folder(&self) -> Option<PathBuf> {
        Some(self.here.config.paths().data.join("cache"))
    }

    async fn name(&mut self, address: &Url) -> Result<Option<String>, Failure> {
        let config = &self.here.config;
        let proxy = self.found.proxy.as_ref().filter(|proxy| {
            proxy.address.parse().is_ok_and(|known: Url| super::is_same_server(&known, address))
        });
        let mut typed = match proxy {
            Some(proxy) => name_of(&proxy.title, config),
            None => name_for(address, config),
        };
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
        let Found { place: Place { example, key, variable, .. }, seen } = found;
        let mut own =
            Own { name, models, headers: example.headers, key_env: variable.clone(), ..Own::default() };
        own.learn(&seen, key.is_some(), example.format);
        let key = key.filter(|_| variable.is_none());
        let kept = connect::save(self.here, &own, key, Keep::OrTell).await?;
        self.window = None;
        out::note(&connect::connected(&own, kept));
        example.notes.iter().for_each(|note| out::note(note));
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
