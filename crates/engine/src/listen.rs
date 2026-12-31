//! One call to a model: the request, its stream, and what it cost.

use std::{
    future::poll_fn,
    pin::Pin,
    time::{Duration, Instant},
};

use blinkcode_api::{ModelError, ModelStream};
use blinkcode_protocol::{
    Cost, EventBody, FinishReason, ModelEvent, ModelRequest, Usage,
    report::{CarriedPart, ContextKind},
};
use tokio_util::sync::CancellationToken;

use crate::{
    ModelInfo,
    answer::Draft,
    host::AgentHost,
    lock,
    meter::{SetAside, Wallet, share_of_reading},
};

/// How long to wait for the price once an answer has ended.
const AFTER_FINISH: Duration = Duration::from_secs(5);

/// A call an agent makes. It is made once: sending it again is up to the caller.
pub(crate) struct Call<'a> {
    pub host: &'a AgentHost,
    pub info: &'a ModelInfo,
    /// About how many tokens the request holds, for when nobody counts them.
    pub input: u64,
    /// Show the answer while it arrives. Helper calls, such as a summary, are not shown.
    pub live: bool,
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
        let wallet = Wallet::new(&self.host.purses, reservation);
        let mut stream = tokio::select! {
            biased;
            () = cancel.cancelled() => return Heard::Interrupted(draft),
            opened = shared.parts.model.stream_within(request, &wallet) => match opened {
                Ok(stream) => stream,
                Err(error) => return Heard::Failed { error, draft: None, lasted: None, lost_usd: 0.0 },
            },
        };
        let Some(reservation) = wallet.into_aside() else {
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
        // An error instead of an answer costs nothing.
        let nothing_came =
            matches!(end, End::Failed(_)) && draft.written_tokens() == 0 && bill.usage.is_none();
        let usd = if nothing_came { 0.0 } else { self.pay(&bill, &model, &draft, reservation) };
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
                    ModelEvent::Start { model, .. } => bill.model = model,
                    ModelEvent::Usage { usage, cost } => {
                        bill.usage = Some(usage);
                        bill.cost = cost.or(bill.cost);
                    }
                    ModelEvent::Notice { text } => self.host.emit(EventBody::Notice { text }),
                    ModelEvent::Finish { reason: FinishReason::Unknown } if finish.is_none() => {
                        return End::Failed(cut("The answer ended without a reason."));
                    }
                    ModelEvent::Finish { reason } => {
                        finish.get_or_insert(reason);
                        price_time.as_mut().reset(tokio::time::Instant::now() + AFTER_FINISH);
                    }
                    piece => {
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
    fn pay(&self, bill: &Bill, model: &str, draft: &Draft, reservation: SetAside) -> f64 {
        let guess = || Usage { input: self.input, output: draft.written_tokens(), ..Usage::default() };
        let mut usage = bill.usage.unwrap_or_else(guess);
        if usage.input == 0 {
            usage.input = self.input;
        }
        let (cost, news) = reservation.settle(usage, bill.cost, self.info.price);
        self.host.emit(EventBody::UsageUpdated {
            model: model.to_owned(),
            usage,
            cost,
            context_window: self.info.context_window,
        });
        news.into_iter().for_each(|text| self.host.emit(EventBody::Notice { text }));
        let usd = cost.map_or(0.0, |cost| cost.usd);
        self.tell_carried(&usage, usd * share_of_reading(self.info.price, &usage));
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
