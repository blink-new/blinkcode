//! One call to a model: the request, its stream, and what it cost.

use std::{
    convert::Infallible,
    future::poll_fn,
    pin::Pin,
    time::{Duration, Instant},
};

use blinkcode_api::{ModelError, ModelStream, WaitsFor};
use blinkcode_protocol::{
    Cost, EventBody, FinishReason, ModelEvent, ModelRequest, Purpose, Usage,
    report::{CarriedPart, ContextKind},
};
use tokio_util::sync::CancellationToken;

use crate::{
    ModelInfo,
    answer::Draft,
    host::AgentHost,
    lock,
    meter::{SetAside, StandIn, Wallet, at_price, share_of_reading},
};

/// How long to wait for the price once an answer has ended.
const AFTER_FINISH: Duration = Duration::from_secs(5);
/// Nobody wonders before.
const QUIET: Duration = Duration::from_secs(3);

/// A call an agent makes. It is made once: sending it again is up to the caller.
pub(crate) struct Call<'a> {
    pub host: &'a AgentHost,
    pub info: &'a ModelInfo,
    /// About how many tokens the request holds, for when nobody counts them.
    pub input: u64,
    /// Show the answer while it arrives. Helper calls, such as a summary, are not shown.
    pub live: bool,
    /// For what it is, when that is not the work. Then only the model that was asked may answer, or nobody.
    pub purpose: Option<Purpose>,
}

/// How a call ended.
pub(crate) enum Heard {
    Finished {
        draft: Draft,
        reason: FinishReason,
        /// The provider's own count, if it sent one.
        usage: Option<Usage>,
        /// The model that really answered.
        model: Option<String>,
    },
    Interrupted(Draft),
    Failed {
        error: ModelError,
        draft: Option<Draft>,
        /// How long the answer had been running, if it had begun.
        lasted: Option<Duration>,
        lost_usd: f64,
    },
}

/// What the provider says about a call beside its answer.
#[derive(Default)]
struct Bill {
    model: Option<String>,
    usage: Option<Usage>,
    cost: Option<Cost>,
    id: Option<String>,
    first_token: Option<Instant>,
}

/// How things were when a call began.
struct Asked {
    at: Instant,
    connections: u64,
}

enum End {
    Finished(FinishReason),
    Interrupted,
    Failed(ModelError),
}

impl Call<'_> {
    pub async fn make(
        self,
        request: ModelRequest,
        reservation: SetAside,
        cancel: &CancellationToken,
    ) -> Heard {
        let shared = &self.host.shared;
        let mut draft = Draft::new(shared.masker.clone());
        let model = request.model.clone();
        let wallet = Wallet::new(self.host, &model, reservation, self.purpose.is_none());
        let asked = Asked { at: Instant::now(), connections: self.line(&model).0 };
        let mut stream = tokio::select! {
            biased;
            () = cancel.cancelled() => {
                self.tell_times(&model, &asked, None, &Bill::default());
                return Heard::Interrupted(draft);
            }
            opened = shared.parts.model.stream_within(request, &wallet) => match opened {
                Ok(stream) => stream,
                Err(error) => {
                    self.tell_times(&model, &asked, None, &Bill::default());
                    return Heard::Failed { error, draft: None, lasted: None, lost_usd: 0.0 };
                }
            },
            never = self.say_what_it_waits_for(&model) => match never {},
        };
        let Some((reservation, stand_in)) = wallet.into_aside() else {
            let message = "Nothing is set aside for this answer, so it was not read.".into();
            return Heard::Failed {
                error: ModelError::Limit { message },
                draft: None,
                lasted: None,
                lost_usd: 0.0,
            };
        };
        let began = Instant::now();
        let mut bill = Bill::default();
        let end = self.read(&mut stream, &mut draft, &mut bill, cancel).await;
        drop(stream);
        self.show(draft.end_of_words());
        self.tell_times(&model, &asked, Some(began), &bill);
        // An error instead of an answer costs nothing.
        let nothing_came =
            matches!(end, End::Failed(_)) && draft.written_tokens() == 0 && bill.usage.is_none();
        let usd = if nothing_came { 0.0 } else { self.pay(&bill, &model, stand_in, &draft, reservation) };
        match end {
            End::Interrupted => Heard::Interrupted(draft),
            End::Failed(error) => {
                Heard::Failed { error, draft: Some(draft), lasted: Some(began.elapsed()), lost_usd: usd }
            }
            End::Finished(reason) => {
                // A server that counts nothing gives no measure of how full the context is.
                let usage = bill.usage.filter(|usage| usage.input > 0);
                Heard::Finished { draft, reason, usage, model: bill.model }
            }
        }
    }

    /// How many connections were opened so far, and how long the last one took.
    fn line(&self, model: &str) -> (u64, u64) {
        let now = self.host.shared.parts.model.waits_for(model);
        now.map_or((0, 0), |now| (now.connections, now.connected_ms))
    }

    fn tell_times(&self, model: &str, asked: &Asked, first_byte: Option<Instant>, bill: &Bill) {
        let until = |moment: Instant| moment.duration_since(asked.at).as_millis() as u64;
        let (connections, connected_ms) = self.line(model);
        let connections = connections.saturating_sub(asked.connections);
        self.host.emit(EventBody::CallTimed {
            model: model.to_owned(),
            id: bill.id.clone(),
            first_byte_ms: first_byte.map(until),
            first_token_ms: bill.first_token.map(until),
            duration_ms: until(Instant::now()),
            connections,
            connected_ms: (connections > 0 && first_byte.is_some()).then_some(connected_ms),
        });
    }

    /// Whoever waits should know whether it is the line or the model.
    async fn say_what_it_waits_for(&self, model: &str) -> Infallible {
        let mut said = None;
        tokio::time::sleep(QUIET).await;
        loop {
            let now = self.host.shared.parts.model.waits_for(model);
            let now = now.map(|now| WaitsFor { connections: 0, connected_ms: 0, ..now });
            if self.live
                && now != said
                && let Some(WaitsFor { provider, is_connecting, .. }) = now.clone()
            {
                self.host.emit(EventBody::Waiting { provider, is_connecting });
            }
            said = now;
            tokio::time::sleep(QUIET / 6).await;
        }
    }

    async fn read(
        &self,
        stream: &mut ModelStream,
        draft: &mut Draft,
        bill: &mut Bill,
        cancel: &CancellationToken,
    ) -> End {
        let mut finish: Option<FinishReason> = None;
        let price_time = tokio::time::sleep(AFTER_FINISH);
        tokio::pin!(price_time);
        loop {
            let event = tokio::select! {
                biased;
                () = cancel.cancelled() => return End::Interrupted,
                () = &mut price_time, if finish.is_some() => None,
                event = next(stream) => event,
            };
            if matches!(event, Some(Ok(_))) {
                self.host.was_heard();
            }
            match (event, finish) {
                (None, Some(reason)) | (Some(Err(_)), Some(reason)) => return End::Finished(reason),
                (None, None) => return End::Failed(cut("The answer ended in the middle.")),
                (Some(Err(error)), None) => return End::Failed(error),
                (Some(Ok(event)), _) => match event {
                    ModelEvent::Start { model, id } => (bill.model, bill.id) = (model, id),
                    ModelEvent::Usage { usage, cost } => {
                        bill.usage = Some(usage);
                        bill.cost = cost.or(bill.cost);
                    }
                    ModelEvent::Notice { .. } if self.purpose.is_some() => {}
                    ModelEvent::Notice { text } => self.host.emit(EventBody::Notice { text }),
                    ModelEvent::Finish { reason: FinishReason::Unknown } if finish.is_none() => {
                        return End::Failed(cut("The answer ended without a reason."));
                    }
                    ModelEvent::Finish { reason } => {
                        finish.get_or_insert(reason);
                        price_time.as_mut().reset(tokio::time::Instant::now() + AFTER_FINISH);
                    }
                    piece => {
                        bill.first_token.get_or_insert_with(Instant::now);
                        self.show(draft.push(piece));
                        if draft.is_runaway() {
                            return End::Failed(cut("The model repeated the same words without end."));
                        }
                        tokio::select! {
                            biased;
                            () = cancel.cancelled() => return End::Interrupted,
                            () = self.host.shared.outbox.ready() => {}
                        }
                    }
                },
            }
        }
    }

    fn show(&self, pieces: Vec<EventBody>) {
        if self.live {
            pieces.into_iter().for_each(|piece| self.host.emit(piece));
        }
    }

    /// Counts a call that was made, however it ended. A count that never came is guessed, so
    /// an interrupted call is never shown as free.
    fn pay(
        &self,
        bill: &Bill,
        model: &str,
        stand_in: Option<StandIn>,
        draft: &Draft,
        reservation: SetAside,
    ) -> f64 {
        let (answered, price) =
            stand_in.map_or_else(|| (model.to_owned(), self.info.price), |one| (one.model, one.price));
        let guess = || Usage { input: self.input, output: draft.written_tokens(), ..Usage::default() };
        let mut usage = bill.usage.unwrap_or_else(guess);
        if usage.input == 0 {
            usage.input = self.input;
        }
        let at_price = at_price(price, &usage);
        if let Some(cost) = bill.cost.or(at_price.map(Cost::estimated)) {
            self.host.shared.parts.catalog.learn_cost(&answered, &cost, at_price);
        }
        let (cost, news) = reservation.settle(usage, bill.cost, price);
        self.host.emit(EventBody::UsageUpdated {
            model: model.to_owned(),
            provider: self.host.shared.parts.model.provider_of(&answered),
            usage,
            cost,
            context_window: self.info.context_window,
            purpose: self.purpose,
        });
        news.into_iter().for_each(|text| self.host.emit(EventBody::Notice { text }));
        let usd = cost.map_or(0.0, |cost| cost.usd);
        if self.purpose.is_none() {
            self.tell_carried(&usage, usd * share_of_reading(price, &usage));
        }
        usd
    }

    /// Says what skills and servers added to what was read.
    fn tell_carried(&self, usage: &Usage, usd: f64) {
        let all = usage.input.max(1) as f64;
        // Our count of the parts, made to fit the provider's count of the whole.
        let scale = all / self.input.max(1) as f64;
        let part = |((kind, name), tokens): (&(ContextKind, String), &u64)| {
            let tokens = (*tokens as f64 * scale).min(all);
            CarriedPart { kind: *kind, name: name.clone(), tokens: tokens as u64, usd: usd * tokens / all }
        };
        let parts: Vec<CarriedPart> = lock(&self.host.extras).iter().map(part).collect();
        if !parts.is_empty() {
            self.host.emit(EventBody::Carried { parts });
        }
    }
}

async fn next(stream: &mut ModelStream) -> Option<Result<ModelEvent, ModelError>> {
    poll_fn(|context| Pin::as_mut(stream).poll_next(context)).await
}

fn cut(message: &str) -> ModelError {
    ModelError::Unavailable { message: message.into(), retry_after: None, status: None }
}
