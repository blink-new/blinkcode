//! The pages for the servers that are connected already: use one, change it, or take it out.

use blinkcode_account::usual_variable;
use blinkcode_config::{Edit, Level, Provider};
use blinkcode_models::{
    Endpoint, Format, ModelInfo,
    look::{Asked, Kind, Seen, Trouble},
};
use blinkcode_protocol::Secret;
use url::Url;

use super::{
    Asking, Went,
    page::{self, Answer, Change},
    server::{checked, host_of},
    window::Did,
};
use crate::{
    account::Failure,
    connect::{self, own::Own},
    exit::Exit,
    provider_key,
    session::other_provider,
};

/// What came of one of the changes.
enum Changed {
    Done(String),
    /// The person went back, or has to hear first what is wrong.
    Not(Option<String>),
}

impl Asking<'_> {
    /// `given` is the address of a new one, or the name of one that is there.
    pub async fn servers(&mut self, given: Option<String>) -> Result<Went, Failure> {
        let own = self.own_servers();
        if let Some(text) = &given
            && own.iter().any(|(name, _)| name == text.trim())
        {
            return self.one_server(text.trim()).await;
        }
        if given.is_some() || own.is_empty() {
            return self.new_server(given).await;
        }
        loop {
            let went = match self.ask(&page::own_servers(&own)).await? {
                Did::Chose(Answer::OneServer(name)) => self.one_server(&name).await?,
                Did::Chose(Answer::Server) => self.new_server(None).await?,
                _ => return Ok(Went::Nowhere),
            };
            if !matches!(went, Went::Nowhere) {
                return Ok(went);
            }
        }
    }

    /// Those that can be changed here, each with its address. What a company or a project has set is not among them.
    fn own_servers(&self) -> Vec<(String, String)> {
        let config = &self.here.config;
        let all = config.settings().providers.iter();
        let own = all.filter(|(name, _)| {
            let origin = config.origin_at(&["providers", name.as_str(), "baseUrl"]);
            Endpoint::preset(name).is_none() && origin.is_some_and(|origin| origin.level == Level::User)
        });
        own.filter_map(|(name, own)| Some((name.clone(), own.base_url.clone()?))).collect()
    }

    async fn one_server(&mut self, name: &str) -> Result<Went, Failure> {
        let own = self.here.config.settings().providers.get(name).cloned().unwrap_or_default();
        self.here.config.policy().provider(name)?;
        let address = own.base_url.clone().unwrap_or_default();
        let mut trouble = None;
        loop {
            let page = page::one_server(name, &address).with_trouble(trouble.take());
            let changed = match self.ask(&page).await? {
                Did::Chose(Answer::Change(Change::Use)) => match self.model_to_use(name, &own).await? {
                    Some(model) => return Ok(Went::To(model)),
                    None => Changed::Not(None),
                },
                Did::Chose(Answer::Change(Change::Models)) => self.change_models(name, &own).await?,
                Did::Chose(Answer::Change(Change::Key)) => self.change_key(name, &own).await?,
                Did::Chose(Answer::Change(Change::Address)) => self.change_address(name, &own).await?,
                Did::Chose(Answer::Change(Change::Remove)) => match self.ask(&page::remove(name)).await? {
                    Did::Chose(Answer::Change(Change::Remove)) => {
                        Changed::Done(connect::take_out(self.here, name).await?.join(" "))
                    }
                    _ => Changed::Not(None),
                },
                _ => return Ok(Went::Nowhere),
            };
            match changed {
                Changed::Done(words) => return Ok(Went::Said(words)),
                Changed::Not(why) => trouble = why,
            }
        }
    }

    async fn model_to_use(&mut self, name: &str, own: &Provider) -> Result<Option<String>, Failure> {
        let models: Vec<String> = own.models.keys().cloned().collect();
        let chosen = match &models[..] {
            [] => match self.change_models(name, own).await? {
                Changed::Done(_) => return Ok(self.named_first.take().map(|id| format!("{name}:{id}"))),
                Changed::Not(_) => return Ok(None),
            },
            [one] => one.clone(),
            all => match self.ask(&page::model_of_server(name, all)).await? {
                Did::Listed(ids) => ids.into_iter().next().unwrap_or_default(),
                _ => return Ok(None),
            },
        };
        Ok(Some(format!("{name}:{chosen}")))
    }

    async fn change_models(&mut self, name: &str, own: &Provider) -> Result<Changed, Failure> {
        let endpoint = self.server_endpoint(name)?;
        let key = match provider_key::of(&self.here.config, &self.here.environment, &endpoint).await {
            Ok(found) => found.key,
            Err(failure) => return Ok(Changed::Not(Some(failure.words))),
        };
        let seen = match self.seen_at(&asked_as(&endpoint, key)?).await? {
            None => return Ok(Changed::Not(None)),
            Some(Err(trouble)) => return Ok(Changed::Not(Some(trouble.message))),
            Some(Ok(seen)) => seen,
        };
        // Those of the settings count as well, whether the server lists them or not.
        let mut all = seen.models.clone();
        for id in own.models.keys().filter(|id| !all.iter().any(|model| model.id == **id)).collect::<Vec<_>>()
        {
            all.push(ModelInfo { id: id.clone(), ..ModelInfo::default() });
        }
        let before: Vec<String> = own.models.keys().cloned().collect();
        let Some(mut chosen) = self.models(&all, before, None).await? else { return Ok(Changed::Not(None)) };
        let usual = endpoint.formats.first().copied().unwrap_or(Format::Chat);
        chosen.iter_mut().for_each(|model| model.take_its_makers_form(&seen.endpoint, usual));
        let path = |id: &str| vec!["providers".into(), name.to_owned(), "models".into(), id.to_owned()];
        let is_chosen = |id: &String| chosen.iter().any(|model| model.id == *id);
        let gone = own.models.keys().filter(|id| !is_chosen(id)).map(|id| Edit::Remove(path(id)));
        // What somebody wrote about one of them stays.
        let new = chosen.iter().filter(|model| !own.models.contains_key(&model.id));
        let new = new.map(|model| Edit::Set(path(&model.id), model.known()));
        self.write(&gone.chain(new).collect::<Vec<_>>())?;
        self.named_first = chosen.first().map(|model| model.id.clone());
        let models = blinkcode_tui::plural(chosen.len(), "model", "models");
        Ok(Changed::Done(format!("{name} has {models} now. /model shows them.")))
    }

    async fn change_key(&mut self, name: &str, own: &Provider) -> Result<Changed, Failure> {
        let endpoint = self.server_endpoint(name)?;
        let address: Url = endpoint.base_url.parse()?;
        let Some((key, _)) = self.key_for(&address, &endpoint, None).await? else {
            return Ok(Changed::Not(None));
        };
        self.write(&without_other_keys(name, own))?;
        let kept = provider_key::keep_for(self.here, name, &key, false).await?;
        Ok(Changed::Done(format!("{name} has a new key{}", connect::place_of(kept, name))))
    }

    /// Asks for a key until the server takes one.
    async fn key_for(
        &mut self,
        address: &Url,
        endpoint: &Endpoint,
        mut trouble: Option<String>,
    ) -> Result<Option<(Secret, Seen)>, Failure> {
        let host = host_of(address);
        loop {
            let key = match self.ask(&page::server_key(&host).with_trouble(trouble.take())).await? {
                Did::Pasted(key) => key,
                _ => return Ok(None),
            };
            match checked(&host, &key) {
                Err(words) => trouble = Some(words),
                Ok(key) => match self.seen_at(&asked_as(endpoint, Some(key.clone()))?).await? {
                    None => {}
                    Some(Err(wrong)) => trouble = Some(wrong.message),
                    Some(Ok(seen)) => return Ok(Some((key, seen))),
                },
            }
        }
    }

    /// A key goes only to the address it was given for. At another one it is asked for anew, and the old one is
    /// forgotten before the new address is saved.
    async fn change_address(&mut self, name: &str, own: &Provider) -> Result<Changed, Failure> {
        let before = self.server_endpoint(name)?;
        let at_home = before.base_url.parse::<Url>().ok().map(|url| url.origin());
        let (mut typed, mut trouble) = (before.base_url.clone(), None);
        loop {
            match self.ask(&page::server_address(&typed).with_trouble(trouble.take())).await? {
                Did::Typed(text) => typed = text,
                _ => return Ok(Changed::Not(None)),
            }
            let address = match self.allowed(&typed) {
                Ok(address) => address,
                Err(refused) => {
                    (typed, trouble) = (refused.typed, Some(refused.words));
                    continue;
                }
            };
            let is_same = at_home.as_ref() == Some(&address.origin());
            if !is_same && (!own.headers.is_empty() || own.headers_helper.is_some()) {
                trouble = Some(format!(
                    "{name} has headers of its own, which may hold a secret for the old address. Change `baseUrl` in \
                     your settings file instead."
                ));
                continue;
            }
            let variable = usual_variable(name);
            if !is_same && self.here.environment.get(&variable).is_some() {
                trouble = Some(format!(
                    "{variable} holds the key for the old address, and it would go to the new one. Unset it first."
                ));
                continue;
            }
            let endpoint = Endpoint { base_url: address.to_string(), ..before.clone() };
            let old = match provider_key::of(&self.here.config, &self.here.environment, &before).await {
                Ok(found) if is_same => found.key,
                _ => None,
            };
            let (key, seen) = match self.seen_at(&asked_as(&endpoint, old)?).await? {
                None => continue,
                Some(Ok(seen)) => (None, seen),
                Some(Err(Trouble { kind: Kind::NeedsKey | Kind::WrongKey, .. })) => {
                    match self.key_for(&address, &endpoint, None).await? {
                        Some((key, seen)) => (Some(key), seen),
                        None => continue,
                    }
                }
                Some(Err(wrong)) => {
                    trouble = Some(wrong.message);
                    continue;
                }
            };
            return self.move_to(name, own, &seen, key, is_same).await.map(Changed::Done);
        }
    }

    async fn move_to(
        &self,
        name: &str,
        own: &Provider,
        seen: &Seen,
        key: Option<Secret>,
        is_same: bool,
    ) -> Result<String, Failure> {
        let mut edits = Vec::new();
        if !is_same || key.is_some() {
            edits.extend(without_other_keys(name, own));
        }
        if !is_same {
            provider_key::drop_kept(self.here, name).await?;
        }
        let mut moved = Own::default();
        moved.learn(seen, key.is_some() || is_same, None);
        let entry = moved.entry();
        for field in ["baseUrl", "protocol", "keyHeader", "query"] {
            let path = vec!["providers".to_owned(), name.to_owned(), field.to_owned()];
            edits.push(
                entry.get(field).map_or_else(
                    || Edit::Remove(path.clone()),
                    |value| Edit::Set(path.clone(), value.clone()),
                ),
            );
        }
        self.write(&edits)?;
        let place = match key {
            Some(key) => connect::place_of(provider_key::keep_for(self.here, name, &key, false).await?, name),
            None => ".".into(),
        };
        Ok(format!("{name} is at {} now{place}", moved.address))
    }

    fn server_endpoint(&self, name: &str) -> Result<Endpoint, Failure> {
        other_provider(&self.here.config, name)
            .ok_or_else(|| Failure::new(format!("{name} has no address."), Exit::Usage))
    }

    fn write(&self, edits: &[Edit]) -> Result<(), Failure> {
        self.here.config.write(Level::User, edits)?;
        Ok(())
    }
}

/// A key that is pasted takes the place of a variable or a command, which would go before it.
fn without_other_keys(name: &str, own: &Provider) -> Vec<Edit> {
    let others = [("apiKeyEnv", own.api_key_env.is_some()), ("apiKeyHelper", own.api_key_helper.is_some())];
    let there = others.into_iter().filter(|(_, is_there)| *is_there);
    there.map(|(field, _)| Edit::Remove(vec!["providers".into(), name.into(), field.into()])).collect()
}

/// As its settings say. A header for the key that is one of the usual two is found by trying.
fn asked_as(endpoint: &Endpoint, key: Option<Secret>) -> Result<Asked, Failure> {
    let is_usual = |header: &String| {
        let name = header.split(':').next().unwrap_or_default().trim().to_lowercase();
        ["authorization", "x-api-key"].contains(&name.as_str())
    };
    Ok(Asked {
        base_url: endpoint.base_url.parse()?,
        key,
        key_header: endpoint.key_header.clone().filter(|name| !is_usual(name)),
        headers: endpoint.headers.clone(),
        query: endpoint.query.clone(),
        format: endpoint.formats.first().copied(),
    })
}
