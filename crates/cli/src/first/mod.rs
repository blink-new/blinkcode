//! Three ways to a model: with Blink, with a key of one's own, or on this computer. The first start
//! asks for one of them, and so does a session that gets no answer any more.

mod own_servers;
mod page;
mod server;
mod whose;
mod window;

use std::{
    io::{IsTerminal, stderr, stdin},
    time::Duration,
};

use blinkcode_account::{
    Environment, Place, ProviderKeyError, SignInKind, SignedIn, WaitFor, clean_pasted_key, open_browser,
};
use blinkcode_config::{Config, Edit, Level};
use blinkcode_models::{Client, ClientOptions, Endpoint, Key};
use blinkcode_net::Net;
use blinkcode_protocol::Secret;
use blinkcode_tui::{Entrance, OtherWay};
use serde_json::json;
use url::Url;

use crate::{
    account::{self, Failure, Here},
    blink_key,
    connect::{curl::Example, proxy},
    exit::Exit,
    headless::args::RunArgs,
    login, out,
    provider_check::{models_with, to_begin},
    provider_key,
    session::{DEFAULT_MODEL, other_provider},
};
use page::{Answer, Found, Local, Page, Variable};
use whose::{Whose, whose};
use window::{Did, Window};

pub use whose::{all as providers, is_a_key};

/// How often a page that waits looks again.
const LOOK_AGAIN: Duration = Duration::from_secs(1);
const PATIENCE: Duration = Duration::from_secs(600);

/// What Blink's gateway answers with when nobody chose.
pub fn blinks_own_model() -> String {
    DEFAULT_MODEL.into()
}

/// Asks for one of the three ways when nobody is signed in and no other model is chosen. Gives the
/// exit code when that came to nothing.
pub fn at_the_start(args: &mut RunArgs, config: &Config, entrance: &Entrance) -> Option<Exit> {
    let can_type = stdin().is_terminal() && stderr().is_terminal();
    if !can_type || !needs_blink(args, config) || !is_signed_out(args, config) {
        return None;
    }
    // A model of Blink that somebody has chosen is not exchanged for another one without a word.
    let is_open = args.model.is_none() && config.settings().model.is_none();
    let mut chosen = None;
    let exit = account::run(async |here| {
        let mut asking = Asking::new(&here, entrance).await?;
        chosen = asking.all_ways(is_open).await?;
        Ok(if chosen.is_some() { Exit::Done } else { Exit::SignIn })
    });
    match chosen {
        Some(Chosen::Blink) => None,
        Some(Chosen::Model(model)) => {
            args.model = Some(model);
            None
        }
        None => {
            out::note("Nothing was changed. `blinkcode` asks again.");
            Some(exit)
        }
    }
}

/// The same from inside a session that gives its terminal back meanwhile. `None` when the person
/// went back.
pub fn other_model(way: &OtherWay, entrance: &Entrance) -> Result<Went, String> {
    let here = Here::find().map_err(|failure| failure.words)?;
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build();
    let runtime = runtime.map_err(|error| error.to_string())?;
    let result = runtime.block_on(async {
        let mut asking = Asking::new(&here, entrance).await?;
        let model = match way {
            OtherWay::OwnKey => asking.own_key(None).await,
            OtherWay::Local => asking.local().await,
            OtherWay::Server(address) => return asking.servers(address.clone()).await,
        };
        model.map(|model| model.map_or(Went::Nowhere, Went::To))
    });
    runtime.shutdown_background();
    result.map_err(|failure| failure.words)
}

/// The pages for a server of one's own, in a shell.
pub async fn connect_server(
    here: &Here,
    entrance: &Entrance,
    address: Option<String>,
) -> Result<Went, Failure> {
    Asking::new(here, entrance).await?.servers(address).await
}

/// The same with a `curl` example, which answers most of the questions.
pub async fn connect_example(
    here: &Here,
    entrance: &Entrance,
    example: Result<Example, String>,
) -> Result<Went, Failure> {
    Asking::new(here, entrance).await?.with_example(example).await
}

/// What came of the pages for servers of one's own.
pub enum Went {
    /// `name:model`, to go on with.
    To(String),
    /// Something was changed, in these words.
    Said(String),
    Nowhere,
}

/// The three ways in words, for a run that nobody can be asked in.
pub async fn for_a_script(config: &Config) -> String {
    let mut found = look_around(&Environment::of_this_process(), config).await;
    found.saved = provider_key::all_saved(config).await.into_iter().next().map(|(endpoint, _)| endpoint.id);
    page::for_a_script(&found)
}

/// `provider:model` brings a key of its own. Names at the Blink gateway have a slash before any
/// colon.
fn needs_blink(args: &RunArgs, config: &Config) -> bool {
    let model = args.model.as_ref().or(config.settings().model.as_ref());
    !model.and_then(|model| model.split_once(':')).is_some_and(|(provider, _)| !provider.contains('/'))
}

fn is_signed_out(args: &RunArgs, config: &Config) -> bool {
    // Anything else that is wrong is said with the session, in words that fit it.
    blink_key::is_signed_out(config, args.profile.as_deref())
}

enum Chosen {
    Blink,
    /// `provider:model`
    Model(String),
}

/// What is on this computer already. Asks nobody outside of it.
async fn look_around(environment: &Environment, config: &Config) -> Found {
    let may = |provider: &str| config.policy().provider(provider).is_ok();
    let is_set = |name: &&String| environment.get(name).is_some_and(|key| !key.trim().is_empty());
    let variables = whose::all().filter(|one| may(&one.id)).filter_map(|one| {
        let Key::Env(names) = &one.key else { return None };
        let name = names.iter().find(is_set)?.clone();
        Some(Variable { name, provider: one.id.clone(), title: one.title().into() })
    });
    let path = environment.get("PATH").unwrap_or_default();
    let ollama = if cfg!(windows) { "ollama.exe" } else { "ollama" };
    Found {
        variables: variables.collect(),
        saved: None,
        local: local_models(config).await,
        has_ollama: std::env::split_paths(path).any(|folder| folder.join(ollama).is_file()),
        proxy: None,
        free: None,
    }
}

/// `localhost` and `127.0.0.1` are two names of this computer.
fn is_same_server(one: &Url, other: &Url) -> bool {
    let is_here = |url: &Url| matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "0.0.0.0" | "[::1]"));
    one.port_or_known_default() == other.port_or_known_default()
        && (one.host_str() == other.host_str() || is_here(one) && is_here(other))
}

async fn local_models(config: &Config) -> Vec<Local> {
    let net = Net::new(blinkcode_net::Settings::from_env());
    let running = Client::find_local(&net, &ClientOptions::default()).await;
    let named = running.iter().map(|client| Local {
        provider: client.endpoint().id.clone(),
        title: client.endpoint().title().into(),
        models: client
            .catalog()
            .list()
            .iter()
            .filter(|model| model.tools != Some(false) && !model.id.contains("embed"))
            .map(|model| model.id.clone())
            .collect(),
    });
    named.filter(|one| !one.models.is_empty() && config.policy().provider(&one.provider).is_ok()).collect()
}

struct Asking<'a> {
    here: &'a Here,
    entrance: &'a Entrance,
    found: Found,
    /// For a proxy at the usual ports.
    has_looked: bool,
    /// Closed while somebody else has the terminal.
    window: Option<Window>,
    /// The first of the models that were chosen last.
    named_first: Option<String>,
}

impl<'a> Asking<'a> {
    async fn new(here: &'a Here, entrance: &'a Entrance) -> Result<Self, Failure> {
        let found = look_around(&here.environment, &here.config).await;
        Ok(Self { here, entrance, found, has_looked: false, window: None, named_first: None })
    }

    /// Only a page that asks for a server looks for one at the usual ports, once. No session does so at its start.
    async fn look_for_proxy(&mut self) {
        if std::mem::replace(&mut self.has_looked, true) {
            return;
        }
        let net = Net::new(blinkcode_net::Settings::from_env());
        let providers = self.here.config.settings().providers.values();
        let connected: Vec<Url> = providers.filter_map(|own| own.base_url.as_deref()?.parse().ok()).collect();
        let is_connected = |address: &Url| connected.iter().any(|known| is_same_server(known, address));
        self.found.proxy = proxy::running(&net, is_connected).await;
    }

    async fn ask(&mut self, page: &Page) -> Result<Did, Failure> {
        Ok(self.window()?.ask(page).await)
    }

    fn window(&mut self) -> Result<&mut Window, Failure> {
        Self::opened(&mut self.window, self.entrance)
    }

    fn opened<'w>(window: &'w mut Option<Window>, entrance: &Entrance) -> Result<&'w mut Window, Failure> {
        Ok(match window {
            Some(window) => window,
            None => window.insert(Window::open(entrance)?),
        })
    }

    async fn all_ways(&mut self, is_open: bool) -> Result<Option<Chosen>, Failure> {
        let mut trouble = match if is_open { self.saved().await } else { Ok(None) } {
            Ok(Some(model)) => return Ok(Some(Chosen::Model(model))),
            Ok(None) => None,
            Err(failure) => Some(failure.words),
        };
        let mut signed_in: Option<SignedIn> = None;
        self.look_for_proxy().await;
        loop {
            let page = page::ways(&self.found).with_trouble(trouble.take());
            let model = match self.ask(&page).await? {
                Did::WentBack => return Ok(None),
                Did::Chose(Answer::SignIn) => {
                    match self.sign_in().await {
                        Ok(Some(done)) if !is_free(&done) => return Ok(Some(Chosen::Blink)),
                        Ok(Some(done)) => {
                            let who = done.email.clone().unwrap_or_else(|| "Your account".into());
                            self.found.free = Some(format!("{who} is signed in."));
                            signed_in = Some(done);
                        }
                        Ok(None) => {}
                        Err(failure) => trouble = Some(failure.words),
                    }
                    continue;
                }
                Did::Chose(Answer::SeePlans) => match &signed_in {
                    Some(done) if self.plan(&done.key.clone()).await? => return Ok(Some(Chosen::Blink)),
                    _ => continue,
                },
                Did::Chose(Answer::Local) => self.local().await,
                Did::Chose(Answer::Server) => match self.servers(None).await {
                    // Nobody has chosen another one before, or this page wasn't there.
                    Ok(Went::To(model)) if is_open => self.remember_whole(&model).map(Some),
                    Ok(Went::To(model)) => Ok(Some(model)),
                    Ok(Went::Said(words)) => {
                        // What was read at the start is old now.
                        out::note(&words);
                        return Ok(None);
                    }
                    Ok(Went::Nowhere) => Ok(None),
                    Err(failure) => Err(failure),
                },
                Did::Chose(Answer::OwnKey) => self.own_key(None).await,
                Did::Pasted(key) if whose(key.expose().trim()) == Whose::Blink => {
                    match self.blink_key(key.expose()).await {
                        Ok(()) => return Ok(Some(Chosen::Blink)),
                        Err(failure) => trouble = Some(failure.words),
                    }
                    continue;
                }
                Did::Pasted(key) => match self.pasted(key.expose()).await {
                    // One stays where the next key goes.
                    Err(failure) => self.own_key(Some(failure.words)).await,
                    model => model,
                },
                _ => continue,
            };
            match model {
                Ok(Some(model)) => return Ok(Some(Chosen::Model(model))),
                Ok(None) => {}
                Err(failure) => trouble = Some(failure.words),
            }
        }
    }

    /// Whoever has saved a key of their own is set up: a model of that provider is chosen for them.
    async fn saved(&mut self) -> Result<Option<String>, Failure> {
        let mut trouble = Ok(None);
        for (endpoint, found) in provider_key::all_saved(&self.here.config).await {
            let Some(key) = &found.key else { continue };
            match self.model_of(&endpoint, key).await {
                Ok(Some(model)) => return self.remember(&endpoint.id, &model).map(Some),
                Ok(None) => return Ok(None),
                Err(failure) if trouble.is_ok() => {
                    trouble = Err(Failure::new(format!("Your saved key: {}", failure.words), failure.exit));
                }
                Err(_) => {}
            }
        }
        trouble
    }

    /// In the browser, with this page beside it. `None` when the person went back.
    async fn sign_in(&mut self) -> Result<Option<SignedIn>, Failure> {
        let here = self.here;
        self.window()?.show(&page::waiting("Opening your browser …", &[]));
        // Without a network the browser would show an empty page, and we would wait for nothing.
        here.account.reach().await?;
        let place = Place::detect(&here.environment);
        let sign_in = here.account.sign_in(SignInKind::Workspace, place.patience()).await?;
        if place != Place::Here || !open_browser(sign_in.address(), &here.environment) {
            // The address has to be copied to another computer, in one piece, and that only the bare
            // terminal gives.
            self.window = None;
            return login::at_the_start(here).await;
        }
        let (address, paste) = (sign_in.address().to_string(), sign_in.paste());
        let finish = sign_in.finish();
        tokio::pin!(finish);
        let mut trouble = None;
        loop {
            let page = page::sign_in(&address).with_trouble(trouble.take());
            let window = Self::opened(&mut self.window, self.entrance)?;
            let did = tokio::select! {
                biased;
                done = &mut finish => {
                    let done = done?;
                    login::keep(here, &done)?;
                    return Ok(Some(done));
                }
                did = window.ask(&page) => did,
            };
            match did {
                Did::WentBack => return Ok(None),
                Did::Pasted(text) => {
                    window.show(&page::waiting("Asking Blink whether this key works …", &[]));
                    trouble = paste.submit(text.expose()).await.err().map(|problem| problem.to_string());
                }
                _ => {}
            }
        }
    }

    async fn blink_key(&mut self, text: &str) -> Result<(), Failure> {
        let key = clean_pasted_key(text)?;
        self.window()?.show(&page::waiting("Asking Blink whether this key works …", &[]));
        let done = self.here.account.sign_in_with_key(&key).await?;
        login::keep(self.here, &done)
    }

    /// Opens the page with the plans, and goes on when there is one.
    async fn plan(&mut self, key: &Secret) -> Result<bool, Failure> {
        let address = self.here.account.hosts().plans_page();
        let is_here = Place::detect(&self.here.environment) == Place::Here;
        let opened = is_here && open_browser(&address, &self.here.environment);
        let words =
            if opened { "Choose a plan on the page that opened." } else { "Choose a plan on this page:" };
        let page =
            page::waiting(format!("{words} This goes on by itself after that."), &[]).with(address.as_str());
        let account = &self.here.account;
        let bought = account.wait_for(key, WaitFor::Plan, Duration::from_secs(3), PATIENCE);
        let window = Self::opened(&mut self.window, self.entrance)?;
        tokio::select! {
            bought = bought => Ok(bought.is_ok()),
            _ = window.ask(&page) => Ok(false),
        }
    }

    // ---- A key of one's own ----

    /// `trouble` is what was wrong with the last one.
    async fn own_key(&mut self, mut trouble: Option<String>) -> Result<Option<String>, Failure> {
        // One that is set is taken at once: whoever wants another pastes it on the first page.
        if trouble.is_none()
            && let [one] = &self.found.variables[..]
        {
            let one = one.clone();
            match self.variable(&one).await {
                Err(failure) => trouble = Some(failure.words),
                model => return model,
            }
        }
        loop {
            let page = page::own_key(&self.found).with_trouble(trouble.take());
            let model = match self.ask(&page).await? {
                Did::WentBack => return Ok(None),
                Did::Chose(Answer::Variable(one)) => self.variable(&one).await,
                Did::Pasted(key) => self.pasted(key.expose()).await,
                _ => continue,
            };
            match model {
                Ok(Some(model)) => return Ok(Some(model)),
                Ok(None) => {}
                Err(failure) => trouble = Some(failure.words),
            }
        }
    }

    async fn variable(&mut self, one: &Variable) -> Result<Option<String>, Failure> {
        let key = Secret::new(self.here.environment.get(&one.name).unwrap_or_default().trim());
        let endpoint = self.endpoint(&one.provider)?;
        let model = self.model_of(&endpoint, &key).await.map_err(|failure| {
            Failure::new(format!("The key in {}: {}", one.name, failure.words), failure.exit)
        })?;
        model.map(|model| self.remember(&one.provider, &model)).transpose()
    }

    async fn pasted(&mut self, text: &str) -> Result<Option<String>, Failure> {
        let key = provider_key::one_word(text)
            .ok_or_else(|| Failure::new(provider_key::NOT_A_KEY, Exit::Failed))?;
        let provider = match whose(key.expose()) {
            Whose::Blink => {
                return Err(Failure::new("That is a Blink key. Paste it on the first page.", Exit::Usage));
            }
            Whose::One(provider) => provider.to_owned(),
            several => match self.whose_is_it(several, key.expose().len()).await? {
                Some(provider) => provider,
                None => return Ok(None),
            },
        };
        let endpoint = self.endpoint(&provider)?;
        let Some(model) = self.model_of(&endpoint, &key).await? else { return Ok(None) };
        match provider_key::keep(self.here, &provider, &key).await {
            Ok(()) => self.remember(&provider, &model).map(Some),
            Err(ProviderKeyError::Keychain(_) | ProviderKeyError::NotKept) => {
                // It never goes into a file by itself. Without the entry in the settings the next
                // start asks again.
                provider_key::use_in_this_run(&provider, key);
                self.window = None;
                out::note(&format!(
                    "This computer has no keychain, so the key counts until you leave. To keep it, set {}.",
                    blinkcode_account::usual_variable(&provider)
                ));
                Ok(Some(format!("{provider}:{model}")))
            }
            Err(error) => Err(error.into()),
        }
    }

    /// Never tries one after the other: a key that works would be in the hands of somebody it doesn't belong to.
    async fn whose_is_it(&mut self, whose: Whose, length: usize) -> Result<Option<String>, Failure> {
        let (mut likely, mut first_is_it): (&[&str], _) = match whose {
            Whose::Likely(all) => (all, true),
            Whose::Several(all) => (all, false),
            _ => (&[], false),
        };
        loop {
            match self.ask(&page::whose_key(likely, first_is_it, length)).await? {
                Did::Chose(Answer::Provider(provider)) => return Ok(Some(provider)),
                Did::Chose(Answer::OtherProvider) if likely.is_empty() => {
                    return Err(Failure::new(page::UNKNOWN, Exit::Usage));
                }
                Did::Chose(Answer::OtherProvider) => (likely, first_is_it) = (&[], false),
                Did::WentBack => return Ok(None),
                _ => {}
            }
        }
    }

    fn endpoint(&self, provider: &str) -> Result<Endpoint, Failure> {
        self.here.config.policy().provider(provider)?;
        other_provider(&self.here.config, provider)
            .ok_or_else(|| Failure::new(format!("{provider} has no address."), Exit::Usage))
    }

    /// Asks the provider whether the key works, which costs nothing, and takes a model to begin with.
    async fn model_of(&mut self, endpoint: &Endpoint, key: &Secret) -> Result<Option<String>, Failure> {
        let title = endpoint.title().to_owned();
        let asking = page::waiting(format!("Asking {title} whether this key works …"), &[]);
        self.window()?.show(&asking);
        let names = models_with(endpoint, key).await;
        let mut names = names.map_err(|problem| Failure::new(problem.words, Exit::SignIn))?;
        if let Some(model) = to_begin(&endpoint.id, &names) {
            return Ok(Some(model));
        }
        names.truncate(9);
        if names.is_empty() {
            let words = format!(
                "{title} doesn't say which models it has. Name one: blinkcode --model {}:MODEL",
                endpoint.id
            );
            return Err(Failure::new(words, Exit::Usage));
        }
        match self.ask(&page::which_model(&title, &names)).await? {
            Did::Chose(Answer::Model(model)) => Ok(Some(model)),
            _ => Ok(None),
        }
    }

    /// New sessions begin with it. Without this the next start would ask again.
    fn remember(&self, provider: &str, model: &str) -> Result<String, Failure> {
        self.remember_whole(&format!("{provider}:{model}"))
    }

    fn remember_whole(&self, named: &str) -> Result<String, Failure> {
        self.here.config.write(Level::User, &[Edit::Set(vec!["model".into()], json!(named))])?;
        Ok(named.to_owned())
    }

    // ---- On this computer ----

    async fn local(&mut self) -> Result<Option<String>, Failure> {
        self.found.local = local_models(&self.here.config).await;
        if self.found.local.is_empty() {
            let how = if self.found.has_ollama {
                format!("In another window: {}", page::START_OLLAMA)
            } else {
                "Ollama is at https://ollama.com and LM Studio at https://lmstudio.ai.".into()
            };
            let page =
                page::waiting("Start Ollama or LM Studio. This goes on by itself after that.", &[&how]);
            let config = &self.here.config;
            let started = async {
                loop {
                    tokio::time::sleep(LOOK_AGAIN).await;
                    let found = local_models(config).await;
                    if !found.is_empty() {
                        return found;
                    }
                }
            };
            let window = Self::opened(&mut self.window, self.entrance)?;
            tokio::select! {
                found = started => self.found.local = found,
                _ = window.ask(&page) => return Ok(None),
            }
        }
        // The first one is the one that was used or loaded last. `/model` has the others.
        let Some(one) = self.found.local.first() else { return Ok(None) };
        let Some(model) = one.models.first() else { return Ok(None) };
        self.remember(&one.provider, model).map(Some)
    }
}

fn is_free(done: &SignedIn) -> bool {
    done.standing.as_ref().is_ok_and(|standing| standing.key.is_free)
}
