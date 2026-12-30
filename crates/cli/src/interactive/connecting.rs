//! What stands behind the pages of `/connect`: the same steps as `blinkcode connect`.

use std::sync::{
    Arc, Mutex, MutexGuard, PoisonError,
    atomic::{AtomicBool, Ordering},
};

use blinkcode_account::{ChosenKey, KeyRequest, choose_key};
use blinkcode_config::{Edit, Level};
use blinkcode_models::{Endpoint, look::Kind};
use blinkcode_net::Net;
use blinkcode_protocol::Secret;
use blinkcode_tui::{Entry, Page, Step};

use super::blink_page;
use crate::{
    account::{Failure, Here},
    connect::{attempt::Attempt, found, look, plan::Plan, read},
    models,
};

const TITLE: &str = "Connect a provider";

#[derive(Default)]
pub struct Connecting {
    /// What is being connected, between two pages. Another visit begins with a new one, so it
    /// waits for nothing that is left of the last.
    now: Mutex<Arc<Visit>>,
}

#[derive(Default)]
struct Visit {
    state: Mutex<State>,
    /// The person has left. A look that ends after that saves nothing.
    is_over: AtomicBool,
}

#[derive(Default)]
struct State {
    here: Option<Arc<Here>>,
    attempt: Option<Attempt>,
    /// More than one was in what was pasted.
    several: Vec<Plan>,
}

/// A page, or why there is none.
type Next = Result<Page, Failure>;

impl Connecting {
    pub fn step(&self, step: Step) -> Page {
        if step == Step::Close {
            std::mem::take(&mut *lock(&self.now)).is_over.store(true, Ordering::SeqCst);
            return Page::Done { words: String::new(), model: None };
        }
        let visit = Arc::clone(&*lock(&self.now));
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
        let next = runtime.map_err(Failure::from).and_then(|runtime| {
            let mut state = lock(&visit.state);
            let next = runtime.block_on(async {
                let stays = || !visit.is_over.load(Ordering::SeqCst);
                state.take(step, &stays).await
            });
            runtime.shutdown_background();
            next
        });
        next.unwrap_or_else(|failure| Page::List {
            title: TITLE.into(),
            words: failure.words,
            entries: vec![entry("", "Back to all providers", "", "open")],
            takes_text: true,
        })
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl State {
    async fn take(&mut self, step: Step, stays: &dyn Fn() -> bool) -> Next {
        match step {
            Step::Open | Step::Close => self.open().await,
            Step::Read(text) => self.read(&text, stays).await,
            Step::Key(secret) => {
                let Some(attempt) = &mut self.attempt else { return self.open().await };
                attempt.take_key(secret)?;
                self.look(stays).await
            }
            Step::Take(value) => {
                let (what, rest) = value.split_once(' ').unwrap_or((&value, ""));
                match what {
                    "blink" => self.blink().await,
                    "blink-model" => self.choose_at_blink(rest),
                    "page" => self.missing().await,
                    "again" => Ok(Page::SignIn),
                    "to" => self.known(rest, stays).await,
                    "several" => {
                        match rest.parse().ok().and_then(|at: usize| self.several.get(at).cloned()) {
                            Some(plan) => self.begin(plan, stays).await,
                            None => self.open().await,
                        }
                    }
                    "model" => self.choose(rest).await,
                    "key" => Ok(self.ask_for_key("The new key takes the place of the one from before.")),
                    "file" => self.save(true).await,
                    "remove" => self.remove().await,
                    _ => self.open().await,
                }
            }
        }
    }

    /// The settings as they are now.
    fn here(&mut self) -> Result<Arc<Here>, Failure> {
        let here = Arc::new(Here::find()?);
        self.here = Some(Arc::clone(&here));
        Ok(here)
    }

    async fn open(&mut self) -> Next {
        *self = Self::default();
        let here = self.here()?;
        let policy = here.config.policy();
        let mut entries = Vec::new();
        if policy.provider("blink").is_ok() {
            let detail = match chosen(&here) {
                Some(chosen) => format!("signed in with {}", chosen.source),
                None => "every model with one balance, on a paid plan".into(),
            };
            entries.push(entry("", "Blink", &detail, "blink"));
        }
        let own = &here.config.settings().providers;
        for name in own.keys() {
            let detail = own[name].base_url.clone().unwrap_or_default();
            entries.push(entry("Connected", &title(&here, name), &detail, &format!("to {name}")));
        }
        let net = Net::new(blinkcode_net::Settings::from_env());
        let found = found::find(&here.environment, &here.config, &net).await;
        let home = here.config.paths().home.clone();
        for one in found.iter().filter(|one| !own.contains_key(&one.id)) {
            let detail = one.place.words(home.as_deref());
            entries.push(entry("Found on this computer", &one.title, &detail, &format!("to {}", one.id)));
        }
        for preset in Endpoint::presets() {
            let is_there = own.contains_key(&preset.id) || found.iter().any(|one| one.id == preset.id);
            if preset.id == "blink" || is_there || preset.is_local() || policy.provider(&preset.id).is_err() {
                continue;
            }
            entries.push(entry("All others", preset.title(), &needs(preset), &format!("to {}", preset.id)));
        }
        Ok(Page::List {
            title: TITLE.into(),
            words: "Choose one, or paste an address or a curl example from its documentation.".into(),
            entries,
            takes_text: true,
        })
    }

    /// Signing in, or what this account has now.
    async fn blink(&mut self) -> Next {
        let here = self.here()?;
        let Some(chosen) = chosen(&here) else { return Ok(Page::SignIn) };
        Ok(blink_page::page(&here, &chosen).await)
    }

    async fn missing(&mut self) -> Next {
        let here = self.here()?;
        let Some(chosen) = chosen(&here) else { return Ok(Page::SignIn) };
        Ok(blink_page::open_page(&here, &chosen).await)
    }

    fn choose_at_blink(&mut self, model: &str) -> Next {
        let here = self.here()?;
        here.config.policy().model("blink", model)?;
        let edit = Edit::Set(vec!["model".into()], serde_json::json!(model));
        here.config.write(Level::User, &[edit])?;
        Ok(Page::Done {
            words: format!("New sessions start with {model}, too"),
            model: Some(format!("blink:{model}")),
        })
    }

    async fn read(&mut self, text: &Secret, stays: &dyn Fn() -> bool) -> Next {
        let here = self.here()?;
        let given = text.expose().trim();
        if let Some(plan) = Plan::own(given, &here.config).or_else(|| Plan::known(given)) {
            return if plan.id == "blink" { self.blink().await } else { self.begin(plan, stays).await };
        }
        let plans = read::read(given).and_then(|wishes| {
            wishes.into_iter().map(|wish| Plan::from_wish(wish, None, &here.config)).collect::<Result<_, _>>()
        });
        let mut plans: Vec<Plan> = match plans {
            Ok(plans) => plans,
            Err(words) => return Ok(address_again(given, words)),
        };
        if plans.len() == 1 {
            return self.begin(plans.remove(0), stays).await;
        }
        let rows = plans.iter().enumerate().map(|(at, plan)| {
            let address = plan.entry.get("baseUrl").and_then(|url| url.as_str()).unwrap_or_default();
            entry("", &plan.title, address, &format!("several {at}"))
        });
        let entries = rows.collect();
        self.several = plans;
        Ok(Page::List {
            title: TITLE.into(),
            words: "There is more than one provider in this text. Which one?".into(),
            entries,
            takes_text: false,
        })
    }

    async fn known(&mut self, id: &str, stays: &dyn Fn() -> bool) -> Next {
        let here = self.here()?;
        let elsewhere = || {
            let all = found::in_other_tools(&here.environment, &here.config);
            all.into_iter().find(|(found, _)| found.id == id).map(|(_, plan)| plan)
        };
        // A gateway in a variable goes before the maker whose name it has.
        match Plan::own(id, &here.config).or_else(elsewhere).or_else(|| Plan::known(id)) {
            Some(plan) => self.begin(plan, stays).await,
            None => self.open().await,
        }
    }

    async fn begin(&mut self, plan: Plan, stays: &dyn Fn() -> bool) -> Next {
        let here = self.here()?;
        let mut attempt = Attempt::new(&here, plan)?;
        let wants_key = attempt.wants_key().await?;
        self.attempt = Some(attempt);
        if wants_key { Ok(self.ask_for_key("")) } else { self.look(stays).await }
    }

    fn ask_for_key(&self, before: &str) -> Page {
        let title = self.attempt.as_ref().map(|attempt| attempt.plan.title.clone()).unwrap_or_default();
        let words = "It goes to the system keychain, and from there to this provider alone.";
        let words = if before.is_empty() { words.to_owned() } else { format!("{before} {words}") };
        Page::Key { title: format!("The key for {title}"), words }
    }

    /// Asks the address, and saves everything when it answers as it should.
    async fn look(&mut self, stays: &dyn Fn() -> bool) -> Next {
        let Some(attempt) = &mut self.attempt else { return self.open().await };
        if let Err(trouble) = attempt.look().await {
            let (title, words) = (attempt.plan.title.clone(), trouble.to_string());
            return Ok(match trouble.kind {
                Kind::WrongKey | Kind::NeedsKey | Kind::NotAllowed => self.ask_for_key(&words),
                _ => {
                    let way_on = look::way_on(&trouble.kind, &attempt.plan.id, attempt.endpoint.is_local());
                    let words = [Some(words), way_on].into_iter().flatten().collect::<Vec<_>>().join(" ");
                    let is_own = attempt.plan.entry.contains_key("baseUrl");
                    if is_own {
                        Page::Address { title, words, text: attempt.endpoint.base_url.clone() }
                    } else {
                        let entries = vec![entry("", "Back to all providers", "", "open")];
                        Page::List { title, words, entries, takes_text: false }
                    }
                }
            });
        }
        if !stays() {
            return Ok(Page::Done { words: String::new(), model: None });
        }
        self.save(false).await
    }

    async fn save(&mut self, in_file: bool) -> Next {
        let Some(attempt) = &mut self.attempt else { return self.open().await };
        if let Err(failure) = attempt.save(None, in_file).await {
            if in_file || !attempt.has_new_key() {
                return Err(failure);
            }
            return Ok(Page::List {
                title: attempt.plan.title.clone(),
                // The rest is advice for the command.
                words: failure.words.lines().next().unwrap_or_default().to_owned(),
                entries: vec![
                    entry("", "Keep the key in a file only you can read", "", "file"),
                    entry("", "Save nothing", "", "open"),
                ],
                takes_text: false,
            });
        }
        Ok(self.models())
    }

    fn models(&self) -> Page {
        let Some(Attempt { plan, models: listed, .. }) = &self.attempt else {
            return Page::Done { words: String::new(), model: None };
        };
        let said = if plan.models.is_empty() {
            format!(
                "Connected. It gives no list of its models. Write /model {}: and the name of one.",
                plan.id
            )
        } else {
            "Connected. Which model should this session go on with?".into()
        };
        let words = std::iter::once(said).chain(plan.notes.iter().cloned()).collect::<Vec<_>>().join(" ");
        let mut entries: Vec<Entry> = listed
            .iter()
            .map(|model| {
                let facts = [models::window(model), models::price(model)];
                let detail = facts.into_iter().flatten().collect::<Vec<_>>().join("   ");
                entry("Models", &model.id, &detail, &format!("model {}", model.id))
            })
            .collect();
        if listed.is_empty() {
            entries.extend(plan.models.iter().map(|id| entry("Models", id, "", &format!("model {id}"))));
        }
        entries.push(entry("This provider", "Use another key", "", "key"));
        entries.push(entry("This provider", "Take it out, and forget its key", "", "remove"));
        Page::List { title: plan.title.clone(), words, entries, takes_text: false }
    }

    async fn choose(&mut self, model: &str) -> Next {
        let Some(attempt) = &mut self.attempt else { return self.open().await };
        attempt.choose(model)?;
        attempt.save(Some(model), false).await?;
        let name = format!("{}:{model}", attempt.plan.id);
        Ok(Page::Done { words: format!("New sessions start with {name}, too"), model: Some(name) })
    }

    async fn remove(&mut self) -> Next {
        let Some(attempt) = &self.attempt else { return self.open().await };
        let id = attempt.plan.id.clone();
        let said = crate::connect::take_out(&*self.here()?, &id).await?;
        Ok(Page::Done { words: [said.done, said.notes].concat().join(" "), model: None })
    }
}

/// An address is put back to correct it. An example isn't: it may have a key in it.
fn address_again(given: &str, words: String) -> Page {
    let is_one_word = !given.contains(char::is_whitespace) && !read::looks_like_a_key(given);
    let has_password = given.contains('@');
    let text = if is_one_word && !has_password { given.to_owned() } else { String::new() };
    Page::Address { title: "The address".into(), words, text }
}

fn chosen(here: &Here) -> Option<ChosenKey> {
    let request = KeyRequest { key: None, profile: None, active: here.active.get().ok()? };
    choose_key(&request, &here.environment, &here.profiles).ok()
}

fn title(here: &Here, name: &str) -> String {
    crate::session::other_provider(&here.config, name)
        .map_or_else(|| name.to_owned(), |endpoint| endpoint.title().to_owned())
}

/// What a person must have for it.
fn needs(preset: &Endpoint) -> String {
    match &preset.key {
        blinkcode_models::Key::Env(_) => "needs a key".into(),
        blinkcode_models::Key::Command(command) => {
            format!("needs {}", command.first().map(String::as_str).unwrap_or("a program"))
        }
        _ => String::new(),
    }
}

pub fn entry(group: &str, label: &str, detail: &str, value: &str) -> Entry {
    Entry {
        group: group.into(),
        label: label.into(),
        detail: detail.into(),
        value: value.into(),
        is_marked: false,
    }
}
