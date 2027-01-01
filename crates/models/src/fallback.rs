use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use blinkcode_api::{ModelClient, ModelError, ModelStream};
use blinkcode_protocol::{ModelEvent, ModelRequest, Part, Role, ToolContent};
use futures_util::StreamExt;
use tokio::{sync::OnceCell, time::timeout};

use crate::{Client, Providers, client::Refused, estimate_request};

/// How often in a row a model fails before the next one is asked. The caller waits between two
/// tries, so a short hiccup is over by then.
const PATIENCE: u32 = 3;
/// A provider that asks for more than this has reached a limit, and three tries won't help.
const LONG_WAIT: Duration = Duration::from_secs(60);
/// So long a limit in dollars waits for the prices of a stand-in.
const LONGEST_LOOK: Duration = Duration::from_secs(10);

/// A model, and those that answer when it can't.
///
/// The next one of the list answers when a model isn't there, asks for a long wait, or failed
/// three times in a row. It keeps answering until the person says something new or chooses a
/// model, because changing back in the middle of the work would pay for the whole conversation
/// twice. Then the first one is asked again.
///
/// It says nothing itself: the `Start` event names the model that answers.
pub struct Fallback {
    main: Providers,
    /// Each with the name its provider knows it by.
    others: Vec<(Client, String)>,
    /// The lists of those without a known price were asked for once more.
    looked: OnceCell<()>,
    conversations: Conversations,
}

type Conversations = Arc<Mutex<HashMap<Option<String>, Place>>>;

#[derive(Debug, Clone, Default)]
struct Place {
    /// The one the person wants.
    model: String,
    /// 0 is the model that was asked for.
    at: usize,
    failures: u32,
    /// How many messages there were when the person last said something.
    prompt: usize,
}

impl Fallback {
    pub fn new(main: Providers, others: Vec<(Client, String)>) -> Self {
        Self { main, others, looked: OnceCell::new(), conversations: Conversations::default() }
    }

    fn place(&self, request: &ModelRequest) -> Place {
        let place = lock(&self.conversations).get(&request.conversation).cloned().unwrap_or_default();
        let prompt = request.messages.iter().rposition(|message| message.role == Role::User).unwrap_or(0);
        if prompt == place.prompt && request.model == place.model {
            return place;
        }
        Place { prompt, model: request.model.clone(), ..Place::default() }
    }

    /// The next model of the list that can take this request at all.
    fn next_after(&self, at: usize, request: &ModelRequest) -> Option<usize> {
        let size = estimate_request(request);
        let pictures = has_pictures(request);
        (at + 1..=self.others.len()).find(|at| {
            let (client, name) = &self.others[at - 1];
            let model = client.model(name);
            let (window, guessed) = model.window();
            let is_secret = request.needs_price && model.prices.is_none();
            !is_secret && (guessed || size < window) && !(pictures && model.images == Some(false))
        })
    }

    /// The one that answers from now on. A limit in dollars needs its price, and that may not have come yet.
    async fn next(&self, at: usize, request: &ModelRequest) -> Option<usize> {
        if request.needs_price {
            let look = || async {
                for (client, name) in &self.others {
                    if client.model(name).prices.is_none() {
                        timeout(LONGEST_LOOK, client.refresh_models()).await.ok();
                    }
                }
            };
            self.looked.get_or_init(look).await;
        }
        self.next_after(at, request)
    }

    /// Why nobody stands in, when it is for the price.
    fn without_price(&self, at: usize, request: &ModelRequest) -> Option<String> {
        let mut rest = self.others[at..].iter();
        let (client, name) =
            rest.find(|(client, name)| request.needs_price && client.model(name).prices.is_none())?;
        let provider = &client.endpoint().id;
        let name = if provider == "blink" { name.clone() } else { format!("{provider}:{name}") };
        Some(format!(
            "{name} can't stand in: it has no known price, so a limit in dollars can't be kept. Write its `price` in \
             the settings, under `models`."
        ))
    }

    async fn ask(&self, at: usize, request: &ModelRequest) -> Result<ModelStream, Refused> {
        match at.checked_sub(1).map(|other| &self.others[other]) {
            None => self.main.open(request.clone()).await,
            Some((client, name)) => {
                client.open(ModelRequest { model: name.clone(), ..request.clone() }).await
            }
        }
    }
}

#[async_trait::async_trait]
impl ModelClient for Fallback {
    async fn stream(&self, request: ModelRequest) -> Result<ModelStream, ModelError> {
        let mut place = self.place(&request);
        loop {
            if place.failures >= PATIENCE
                && let Some(at) = self.next(place.at, &request).await
            {
                (place.at, place.failures) = (at, 0);
            }
            let answer = self.ask(place.at, &request).await;
            if let Err(Refused { error, no_such_model, .. }) = &answer {
                let is_gone = *no_such_model || matches!(error, ModelError::NotRunning { .. });
                if is_gone || error.retry_after().is_some_and(|wait| wait > LONG_WAIT) {
                    place.failures = PATIENCE;
                } else if let ModelError::Offline { .. } = error {
                    // The next one is just as far away.
                } else if error.may_retry() {
                    place.failures += 1;
                } else {
                    // Another model would hear the same, or it is for the person to decide.
                    place.failures = 0;
                }
            }
            lock(&self.conversations).insert(request.conversation.clone(), place.clone());
            match answer {
                Ok(stream) => return Ok(self.watch(stream, request.conversation)),
                Err(Refused { error, .. }) if place.failures < PATIENCE => return Err(error),
                Err(Refused { error, .. }) => {
                    if self.next(place.at, &request).await.is_none() {
                        let why = self.without_price(place.at, &request);
                        return Err(why.map_or(error.clone(), |why| error.with(&why)));
                    }
                }
            }
        }
    }
}

impl Fallback {
    /// An answer can still break after it began well, which counts like a refusal.
    fn watch(&self, stream: ModelStream, conversation: Option<String>) -> ModelStream {
        let conversations = Arc::clone(&self.conversations);
        Box::pin(stream.inspect(move |item| {
            let mut all = lock(&conversations);
            let Some(place) = all.get_mut(&conversation) else { return };
            match item {
                Ok(ModelEvent::Finish { .. }) => place.failures = 0,
                Err(error) if error.may_retry() => place.failures += 1,
                _ => {}
            }
        }))
    }
}

fn lock(
    conversations: &Mutex<HashMap<Option<String>, Place>>,
) -> MutexGuard<'_, HashMap<Option<String>, Place>> {
    conversations.lock().unwrap_or_else(PoisonError::into_inner)
}

fn has_pictures(request: &ModelRequest) -> bool {
    request.messages.iter().flat_map(|message| &message.parts).any(|part| match part {
        Part::Image { .. } => true,
        Part::ToolResult(result) => {
            result.content.iter().any(|content| matches!(content, ToolContent::Image { .. }))
        }
        _ => false,
    })
}
