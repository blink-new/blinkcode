use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use blinkcode_api::{ModelClient, ModelError, ModelStream, Price, Purse, WaitsFor};
use blinkcode_protocol::{ModelEvent, ModelRequest, Part, Role, ToolContent};
use futures_util::{StreamExt, future::join_all};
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

    /// Whether the model at this place can take the request at all.
    fn fits(&self, at: usize, request: &ModelRequest) -> bool {
        let (client, name) = &self.others[at - 1];
        let model = client.model(name);
        let (window, guessed) = model.window();
        (guessed || estimate_request(request) < window)
            && !(has_pictures(request) && model.images == Some(false))
    }

    /// The next one that can take the request and that the limits pay for. It answers from now on. `call` hears of
    /// each one that they don't pay for.
    async fn next(&self, at: usize, call: &mut Paid<'_>) -> Option<usize> {
        if call.purse.is_limited() {
            // Its price may not have come yet.
            let look = || async {
                let secret = self.others.iter().filter(|(client, name)| client.model(name).prices.is_none());
                join_all(secret.map(|(client, _)| timeout(LONGEST_LOOK, client.refresh_models()))).await;
            };
            self.looked.get_or_init(look).await;
        }
        for at in at + 1..=self.others.len() {
            if self.fits(at, &call.request) && self.is_paid(at, call).await {
                return Some(at);
            }
        }
        None
    }

    /// Money is set aside for the model at this place, at its own price. Without a limit it is told all the same who
    /// answers, because the cost is theirs.
    async fn is_paid(&self, at: usize, call: &mut Paid<'_>) -> bool {
        if call.at == Some(at) {
            return true;
        }
        let input = call.purse.input();
        let (model, price) = match at.checked_sub(1).map(|other| &self.others[other]) {
            None => {
                let (_, client, model) = self.main.of(&call.request.model);
                (call.request.model.clone(), client.dearest(model, input))
            }
            Some((client, name)) => (self.whole_name(at), client.dearest(name, input)),
        };
        match call.purse.change_price(&model, price).await {
            Ok(most) => (call.at, call.most) = (Some(at), most),
            Err(why) => {
                call.at = None;
                call.refusals.push((at, why));
            }
        }
        call.at.is_some()
    }

    /// The name it is paid under, with its provider, also where that is Blink.
    fn whole_name(&self, at: usize) -> String {
        let (client, name) = &self.others[at - 1];
        format!("{}:{name}", client.endpoint().id)
    }

    /// What the person calls the model at this place.
    fn name(&self, at: usize) -> String {
        let (client, name) = &self.others[at - 1];
        let provider = &client.endpoint().id;
        if provider == "blink" { name.clone() } else { format!("{provider}:{name}") }
    }

    async fn ask(&self, at: usize, call: &Paid<'_>) -> Result<ModelStream, Refused> {
        let mut request = call.request.clone();
        request.max_output_tokens = match (request.max_output_tokens, call.most) {
            (Some(wanted), Some(most)) => Some(wanted.min(most)),
            (wanted, most) => wanted.or(most),
        };
        match at.checked_sub(1).map(|other| &self.others[other]) {
            None => self.main.open(request).await,
            Some((client, name)) => client.open(ModelRequest { model: name.clone(), ..request }).await,
        }
    }
}

/// A request and the money for it.
struct Paid<'a> {
    request: ModelRequest,
    purse: &'a dyn Purse,
    /// For which place money is set aside, and how long an answer it pays for there.
    at: Option<usize>,
    most: Option<u32>,
    /// Those the limits don't pay for, and why.
    refusals: Vec<(usize, String)>,
}

/// For whoever counts nothing.
struct NoLimit;

#[async_trait::async_trait]
impl Purse for NoLimit {
    fn is_limited(&self) -> bool {
        false
    }

    fn input(&self) -> u64 {
        0
    }

    async fn change_price(&self, _model: &str, _price: Option<Price>) -> Result<Option<u32>, String> {
        Ok(None)
    }
}

#[async_trait::async_trait]
impl ModelClient for Fallback {
    async fn stream(&self, request: ModelRequest) -> Result<ModelStream, ModelError> {
        self.stream_within(request, &NoLimit).await
    }

    async fn stream_within(
        &self,
        request: ModelRequest,
        purse: &dyn Purse,
    ) -> Result<ModelStream, ModelError> {
        let mut place = self.place(&request);
        let mut call = Paid { request, purse, at: Some(0), most: None, refusals: Vec::new() };
        loop {
            if place.failures >= PATIENCE
                && let Some(at) = self.next(place.at, &mut call).await
            {
                (place.at, place.failures) = (at, 0);
            }
            if !self.is_paid(place.at, &mut call).await {
                if place.at == 0 {
                    let message = call.refusals.pop().map(|(_, why)| why).unwrap_or_default();
                    return Err(ModelError::Limit { message });
                }
                // It stood in until now. The limits may still pay for the one that was asked for.
                (place.at, place.failures) = (0, 0);
                continue;
            }
            let answer = self.ask(place.at, &call).await;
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
            let conversation = call.request.conversation.clone();
            lock(&self.conversations).insert(conversation.clone(), place.clone());
            match answer {
                Ok(stream) => return Ok(self.watch(stream, conversation)),
                Err(Refused { error, .. }) if place.failures < PATIENCE => return Err(error),
                Err(Refused { error, .. }) => {
                    let Some(at) = self.next(place.at, &mut call).await else {
                        let stands_in = call.refusals.iter().find(|(at, _)| *at > 0);
                        let more =
                            stands_in.map(|(at, why)| format!("{} can't stand in. {why}", self.name(*at)));
                        return Err(match more {
                            Some(more) => error.with(&more),
                            None => error,
                        });
                    };
                    (place.at, place.failures) = (at, 0);
                }
            }
        }
    }

    /// A stand-in goes by the name it is paid under.
    fn provider_of(&self, model: &str) -> Option<String> {
        let stand_in = (1..=self.others.len()).find(|at| self.whole_name(*at) == model);
        match stand_in {
            Some(at) => Some(self.others[at - 1].0.endpoint().id.clone()),
            None => self.main.provider_of(model),
        }
    }

    /// The provider of the model that was asked for: a stand-in is rarely waited for, and the line is
    /// the same.
    fn waits_for(&self, model: &str) -> Option<WaitsFor> {
        self.main.waits_for(model)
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
