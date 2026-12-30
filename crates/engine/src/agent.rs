//! One agent and its loop: ask the model, run its calls, send the results back, until it
//! stops calling.

use std::{
    collections::VecDeque,
    future::poll_fn,
    pin::Pin,
    sync::Arc,
    time::{Duration, Instant},
};

use blinkcode_api::{ModelError, ModelStream};
use blinkcode_protocol::{
    Cost, ErrorKind, EventBody, FinishReason, Message, ModelEvent, ModelRequest, Part, Role, Todo,
    TodoStatus, ToolContent, ToolResult, ToolSpec, TurnOutcome, Usage,
};
use tokio_util::sync::CancellationToken;

use crate::{
    Limits, ModelInfo,
    answer::{Answer, Draft},
    estimate_tokens,
    history::History,
    host::{AgentHost, Input, Wanted},
    lock,
    loop_guard::LoopGuard,
    meter::Reservation,
    retry::{Failures, Next, wait},
};

/// How often an answer without a word or a call is asked for again.
const EMPTY_AGAIN: u32 = 2;
/// How often an answer that ran into the output limit is continued.
const CONTINUE_AGAIN: u32 = 5;
/// How often the model is told that it wrote a call as text.
const TEXT_CALL_AGAIN: u32 = 2;
/// Answers in a row in which no call could be read.
const UNREADABLE_AGAIN: u32 = 10;
/// How long to wait for the price once an answer has ended.
const AFTER_FINISH: Duration = Duration::from_secs(5);
/// Room for counting errors between our guess and the provider's count.
const MARGIN: u64 = 2_000;

pub(crate) struct Agent {
    pub host: Arc<AgentHost>,
    pub history: History,
    pub system: String,
    /// Facts that change from session to session, put in front of the first prompt.
    pub opening: Option<String>,
    pub conversation: Option<String>,
    pub limits: Limits,
    pub using: Wanted,
    pub turn: u64,
    specs: Vec<ToolSpec>,
    /// Tokens of the prompt and the tools.
    fixed_tokens: u64,
    guard: LoopGuard,
    answered_by: Option<String>,
    /// Told to the model with the next message.
    notes: Vec<String>,
}

/// Why a turn ends before the model is done.
enum Stop {
    Interrupted,
    Budget(String),
    Failed { kind: ErrorKind, message: String, url: Option<String> },
}

/// How one attempt to get an answer ended.
enum Heard {
    Answer(Answer),
    Interrupted(Draft),
    Failed { error: ModelError, draft: Option<Draft>, lasted: Option<Duration>, lost_usd: f64 },
}

/// What has already been tried in this turn.
#[derive(Default)]
struct Tries {
    calls: u32,
    empty: u32,
    continued: u32,
    text_calls: u32,
    unreadable: u32,
    pushed: bool,
}

enum Step {
    Again,
    Done,
    Stop(Stop),
}

impl Agent {
    pub fn new(host: Arc<AgentHost>, system: String, opening: Option<String>, limits: Limits) -> Self {
        let specs: Vec<ToolSpec> = host.tools.iter().map(|tool| tool.spec().clone()).collect();
        let tools: u64 = specs
            .iter()
            .map(|spec| estimate_tokens(&spec.description) + estimate_tokens(&spec.input_schema.to_string()))
            .sum();
        let using = lock(&host.wanted).clone();
        Self {
            fixed_tokens: estimate_tokens(&system) + tools,
            host,
            history: History::default(),
            system,
            opening,
            conversation: None,
            limits,
            using,
            turn: 0,
            specs,
            guard: LoopGuard::default(),
            answered_by: None,
            notes: Vec::new(),
        }
    }

    /// Takes over an earlier conversation. Its answers were written by `model`.
    pub fn resume(&mut self, messages: Vec<Message>, model: Option<&str>, turn: u64) {
        for message in messages {
            let author = model.filter(|_| message.role == Role::Assistant);
            self.history.push(message, author);
        }
        self.turn = turn;
    }

    /// Works on what is in the inbox until the model is done. With an empty inbox it goes on
    /// where it stopped.
    pub async fn turn(&mut self, cancel: CancellationToken) -> TurnOutcome {
        let started = Instant::now();
        self.turn += 1;
        self.host.emit(EventBody::TurnStarted { turn: self.turn });
        let outcome = match self.work(&cancel).await {
            Ok(outcome) => outcome,
            Err(Stop::Interrupted) => {
                self.notes.push("The person interrupted your last answer or the calls in it.".into());
                TurnOutcome::Interrupted
            }
            Err(Stop::Budget(text)) => {
                self.host.emit(EventBody::Notice { text });
                TurnOutcome::BudgetLimit
            }
            Err(Stop::Failed { kind, message, url }) => {
                let message = self.host.shared.masker.mask(&message).into_owned();
                self.host.emit(EventBody::Error { kind, message, url });
                TurnOutcome::Failed
            }
        };
        self.host.emit(EventBody::TurnFinished {
            turn: self.turn,
            outcome,
            duration_ms: started.elapsed().as_millis() as u64,
        });
        outcome
    }

    async fn work(&mut self, cancel: &CancellationToken) -> Result<TurnOutcome, Stop> {
        let mut tries = Tries::default();
        loop {
            let inbox = self.host.take_inbox(cancel).ok_or(Stop::Interrupted)?;
            self.add_inputs(inbox);
            if self.limits.turns.is_some_and(|most| tries.calls >= most) {
                return Ok(TurnOutcome::TurnLimit);
            }
            let answer = self.ask(cancel).await?;
            tries.calls += 1;
            match self.digest(answer, &mut tries, cancel).await {
                Step::Again => {}
                // Words that arrived during the last answer are read now, not lost.
                Step::Done if !lock(&self.host.inbox).is_empty() => {}
                Step::Done => return Ok(TurnOutcome::Done),
                Step::Stop(stop) => return Err(stop),
            }
        }
    }

    /// Adds what arrived as one message of the person's side.
    fn add_inputs(&mut self, inputs: Vec<Input>) {
        let mut parts: Vec<Part> = Vec::new();
        if self.history.is_empty()
            && let Some(opening) = self.opening.take()
        {
            parts.push(Part::Text { text: opening });
        }
        let notes = std::mem::take(&mut self.notes);
        parts.extend(notes.iter().map(|note| Part::Text { text: from_program(note) }));
        for input in inputs {
            match input {
                Input::Prompt(prompt) => parts.extend(prompt),
                Input::Note(note) => parts.push(Part::Text { text: from_program(&note) }),
            }
        }
        if !parts.is_empty() {
            self.add(Message { role: Role::User, parts });
        }
    }

    fn add(&mut self, message: Message) {
        self.host.emit(EventBody::MessageAdded { message: message.clone() });
        let model = (message.role == Role::Assistant).then_some(self.using.model.as_str());
        self.history.push(message, model);
    }

    /// A changed model or effort counts from here, so one call never has the settings of two.
    pub fn take_over_settings(&mut self) {
        let wanted = lock(&self.host.wanted).clone();
        if wanted.model != self.using.model {
            self.host.emit(EventBody::ModelChanged { model: wanted.model.clone() });
        }
        if let Some(effort) = wanted.effort.filter(|effort| Some(*effort) != self.using.effort) {
            self.host.emit(EventBody::EffortChanged { effort });
        }
        self.using = wanted;
    }

    /// Gets one whole answer, sending the call again when that can help.
    async fn ask(&mut self, cancel: &CancellationToken) -> Result<Answer, Stop> {
        let shared = Arc::clone(&self.host.shared);
        let mut failures = Failures::default();
        loop {
            // Also between two tries, because changing the model is what a person does when a
            // provider is down.
            self.take_over_settings();
            let info = shared.parts.catalog.info(&self.using.model);
            if let Some(error) = shared.outbox.storage_error() {
                let message =
                    format!("The session can't be saved: {error}. Nothing more is sent until it can.");
                return Err(Stop::Failed { kind: ErrorKind::Storage, message, url: None });
            }
            let input = self.history.context_tokens(self.fixed_tokens);
            let cached = if self.history_was_sent() { input * 9 / 10 } else { 0 };
            let reservation = tokio::select! {
                biased;
                () = cancel.cancelled() => return Err(Stop::Interrupted),
                reserved = shared.meter.reserve(&info, input, cached) => reserved.map_err(Stop::Budget)?,
            };
            let request = self.request(&info, input);
            match self.listen(request, &info, input, reservation, cancel).await {
                Heard::Answer(answer) => return Ok(answer),
                Heard::Interrupted(draft) => {
                    self.keep_partial(draft);
                    return Err(Stop::Interrupted);
                }
                Heard::Failed { error, draft, lasted, lost_usd } => {
                    match failures.next(&shared.retry, &error, lasted, lost_usd) {
                        Next::Wait(delay) => {
                            self.host.emit(EventBody::Retrying {
                                attempt: failures.count,
                                max_attempts: shared.retry.attempts,
                                delay_ms: delay.as_millis() as u64,
                                reason: shared.masker.mask(&error.to_string()).into_owned(),
                            });
                            if !wait(delay, &shared.retry_now, cancel).await {
                                return Err(Stop::Interrupted);
                            }
                        }
                        Next::GiveUp(more) => {
                            if let Some(draft) = draft {
                                self.keep_partial(draft);
                            }
                            return Err(failed(error, more));
                        }
                    }
                }
            }
        }
    }

    fn history_was_sent(&self) -> bool {
        self.turn > 1 || self.history.was_counted()
    }

    fn request(&self, info: &ModelInfo, input: u64) -> ModelRequest {
        let left = info.context_window.saturating_sub(input + MARGIN).clamp(1_000, u32::MAX.into()) as u32;
        ModelRequest {
            model: self.using.model.clone(),
            conversation: self.conversation.clone(),
            system: self.system.clone(),
            messages: self.history.messages_for(&self.using.model, info.accepts_images),
            tools: self.specs.clone(),
            effort: self.using.effort,
            temperature: None,
            max_output_tokens: info.max_output_tokens.map(|most| most.min(left)),
            output_schema: None,
        }
    }

    /// Makes the call and reads the stream to its end.
    async fn listen(
        &mut self,
        request: ModelRequest,
        info: &ModelInfo,
        input: u64,
        reservation: Reservation,
        cancel: &CancellationToken,
    ) -> Heard {
        let shared = Arc::clone(&self.host.shared);
        let mut draft = Draft::new(shared.masker.clone());
        let mut stream = tokio::select! {
            biased;
            () = cancel.cancelled() => return Heard::Interrupted(draft),
            opened = shared.parts.model.stream(request) => match opened {
                Ok(stream) => stream,
                Err(error) => return Heard::Failed { error, draft: None, lasted: None, lost_usd: 0.0 },
            },
        };
        let began = Instant::now();
        let mut bill = Bill::default();
        let end = self.read(&mut stream, &mut draft, &mut bill, cancel).await;
        drop(stream);
        for body in draft.end_of_words() {
            self.host.emit(body);
        }
        let counted = bill.usage;
        let bill_model = bill.model.take();
        let written = draft.written_tokens();
        // An error instead of an answer costs nothing.
        let nothing_came = matches!(end, End::Failed(_)) && written == 0 && counted.is_none();
        let usd = if nothing_came { 0.0 } else { self.pay(bill, info, input, written, reservation) };
        match end {
            End::Interrupted => Heard::Interrupted(draft),
            End::Failed(error) => {
                Heard::Failed { error, draft: Some(draft), lasted: Some(began.elapsed()), lost_usd: usd }
            }
            End::Finished(reason) => {
                self.say_who_answered(bill_model);
                let answer = draft.finish(reason, &mut self.history.used_ids);
                self.add_answer(&answer, counted);
                Heard::Answer(answer)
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
                        for body in draft.push(piece) {
                            self.host.emit(body);
                        }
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

    /// Tells the person once when another model answers than the one they chose.
    fn say_who_answered(&mut self, model: Option<String>) {
        let Some(model) = model else { return };
        if model != self.using.model && self.answered_by.as_ref() != Some(&model) {
            let text = format!("{} was asked, and {model} answered.", self.using.model);
            self.host.emit(EventBody::Notice { text });
        }
        self.answered_by = Some(model);
    }

    /// Counts a call that was made, however it ended. A count that never came is guessed, so
    /// an interrupted call is never shown as free.
    fn pay(&self, bill: Bill, info: &ModelInfo, input: u64, written: u64, reservation: Reservation) -> f64 {
        let guess = Usage { input, output: written, ..Usage::default() };
        let mut usage = bill.usage.unwrap_or(guess);
        if usage.input == 0 {
            usage.input = input;
        }
        let cost = reservation.settle(usage, bill.cost, info.price);
        self.host.emit(EventBody::UsageUpdated {
            model: self.using.model.clone(),
            usage,
            cost,
            context_window: info.context_window,
        });
        cost.map_or(0.0, |cost| cost.usd)
    }

    fn add_answer(&mut self, answer: &Answer, counted: Option<Usage>) {
        if answer.has_text() || answer.has_calls() {
            self.add(answer.message.clone());
            if let Some(usage) = counted {
                self.history.counted(&usage);
            }
        }
    }

    /// Keeps the words of an answer that never came to its end.
    fn keep_partial(&mut self, draft: Draft) {
        if let Some(text) = draft.into_partial_text() {
            self.add(Message::assistant(text));
        }
    }

    /// Does what an answer asks for and says how the turn goes on.
    async fn digest(&mut self, answer: Answer, tries: &mut Tries, cancel: &CancellationToken) -> Step {
        if let Some(call) = answer.cut_calls.first() {
            self.notes.push(format!(
                "Your answer was cut in the middle of a call to {}, so that call was not run. Do it in smaller \
                 parts.",
                call.name
            ));
        }
        if answer.has_calls() {
            return self.run_calls(&answer, tries, cancel).await;
        }
        tries.unreadable = 0;
        match answer.finish {
            FinishReason::ContentFilter => Step::Stop(Stop::Failed {
                kind: ErrorKind::Refused,
                message:
                    "The provider's content rules stopped this answer. Change your last message, or go back \
                          to an earlier one."
                        .into(),
                url: None,
            }),
            FinishReason::Length if answer.has_text() => self.go_on_after_limit(&answer, tries),
            _ if !answer.cut_calls.is_empty() => self.go_on_after_limit(&answer, tries),
            _ if !answer.has_text() => self.ask_again_after_nothing(&answer, tries),
            _ => self.check_last_words(&answer.message.plain_text(), tries),
        }
    }

    async fn run_calls(&mut self, answer: &Answer, tries: &mut Tries, cancel: &CancellationToken) -> Step {
        let calls = answer.message.tool_calls().cloned().collect();
        let host = Arc::clone(&self.host);
        let done = host.run_calls(calls, &mut self.guard, cancel).await;
        self.add_results(done.results);
        if cancel.is_cancelled() {
            return Step::Stop(Stop::Interrupted);
        }
        tries.unreadable = if done.all_unreadable { tries.unreadable + 1 } else { 0 };
        if tries.unreadable >= UNREADABLE_AGAIN {
            return Step::Stop(Stop::Failed {
                kind: ErrorKind::BadRequest,
                message: format!(
                    "The model made {UNREADABLE_AGAIN} calls in a row that could not be read. Another model or a \
                     lower effort may work better here."
                ),
                url: None,
            });
        }
        Step::Again
    }

    /// Notes go inside the last result: text of its own behind the results makes some models
    /// stop.
    fn add_results(&mut self, mut results: Vec<ToolResult>) {
        if let Some(last) = results.last_mut() {
            let notes = std::mem::take(&mut self.notes);
            last.content.extend(notes.iter().map(|note| ToolContent::Text { text: from_program(note) }));
        }
        let parts = results.into_iter().map(Part::ToolResult).collect();
        self.add(Message { role: Role::Tool, parts });
    }

    fn go_on_after_limit(&mut self, answer: &Answer, tries: &mut Tries) -> Step {
        tries.continued += 1;
        if tries.continued > CONTINUE_AGAIN {
            return Step::Stop(Stop::Failed {
                kind: ErrorKind::BadRequest,
                message: "The answer was cut off again and again and is not complete.".into(),
                url: None,
            });
        }
        if answer.cut_calls.is_empty() {
            self.notes.push(
                "Your answer reached the output limit. Go on exactly where it stopped, without repeating anything."
                    .into(),
            );
        }
        Step::Again
    }

    fn ask_again_after_nothing(&mut self, answer: &Answer, tries: &mut Tries) -> Step {
        tries.empty += 1;
        let limit = answer.finish == FinishReason::Length;
        if tries.empty > EMPTY_AGAIN {
            let message = if limit {
                "The model used its whole output limit for thinking and never answered. Try a lower effort."
            } else {
                "The model gave no answer, three times in a row."
            };
            return Step::Stop(Stop::Failed {
                kind: ErrorKind::EmptyAnswer,
                message: message.into(),
                url: None,
            });
        }
        self.host.emit(EventBody::Retrying {
            attempt: tries.empty,
            max_attempts: EMPTY_AGAIN,
            delay_ms: 0,
            reason: "The model gave no answer.".into(),
        });
        if limit || answer.has_reasoning() {
            self.notes.push(
                "You thought, but gave no answer and made no call. Think less, then act or answer.".into(),
            );
        } else if tries.empty == EMPTY_AGAIN {
            self.notes.push("Your last answer was empty. Go on with the task, or say what you found.".into());
        }
        Step::Again
    }

    /// The model stopped calling. That is the end, unless its own words say otherwise.
    fn check_last_words(&mut self, text: &str, tries: &mut Tries) -> Step {
        if tries.text_calls < TEXT_CALL_AGAIN && !self.specs.is_empty() && writes_a_call(text) {
            tries.text_calls += 1;
            self.notes.push(
                "You wrote a tool call as text, so nothing was run. Make the call through the tool interface.".into(),
            );
            return Step::Again;
        }
        if !tries.pushed
            && let Some(note) = unfinished(text, &lock(&self.host.todos))
        {
            tries.pushed = true;
            self.notes.push(note);
            return Step::Again;
        }
        Step::Done
    }
}

/// What the provider says about a call beside its answer.
#[derive(Default)]
struct Bill {
    /// The model that really answers.
    model: Option<String>,
    usage: Option<Usage>,
    cost: Option<Cost>,
}

enum End {
    Finished(FinishReason),
    Interrupted,
    Failed(ModelError),
}

async fn next(stream: &mut ModelStream) -> Option<Result<ModelEvent, ModelError>> {
    poll_fn(|context| Pin::as_mut(stream).poll_next(context)).await
}

fn cut(message: &str) -> ModelError {
    ModelError::Unavailable { message: message.into(), retry_after: None }
}

fn failed(error: ModelError, more: Option<String>) -> Stop {
    let message = match more {
        Some(more) => format!("{error} {more}"),
        None => error.to_string(),
    };
    let (kind, url) = match error {
        ModelError::SignIn { .. } => (ErrorKind::SignIn, None),
        ModelError::Payment { url, .. } => (ErrorKind::Payment, url),
        ModelError::RateLimited { .. } => (ErrorKind::RateLimited, None),
        ModelError::ContextTooLong { .. } => (ErrorKind::ContextTooLong, None),
        ModelError::Refused { .. } => (ErrorKind::Refused, None),
        ModelError::BadRequest { .. } => (ErrorKind::BadRequest, None),
        ModelError::Unavailable { .. } => (ErrorKind::Unavailable, None),
    };
    Stop::Failed { kind, message, url }
}

/// Marks words of the program, so that they are never taken for the person's.
fn from_program(note: &str) -> String {
    format!("<program-note>\n{note}\n(This is from the program, not from the person.)\n</program-note>")
}

/// Whether the text holds a tool call in a maker's own marks. Marks in code are examples.
fn writes_a_call(text: &str) -> bool {
    const MARKS: [&str; 7] = [
        "<tool_call>",
        "<invoke name=",
        "<function=",
        "<minimax:tool_call>",
        "<|tool_calls_section_begin|>",
        "<|tool_call_begin|>",
        "<｜DSML｜",
    ];
    let mut in_block = false;
    text.lines().any(|line| {
        if line.trim_start().starts_with("```") {
            in_block = !in_block;
        }
        !in_block && MARKS.iter().any(|mark| line.trim_start().starts_with(mark))
    })
}

/// What to say when the last words announce work that was not done. A question always waits
/// for the person.
fn unfinished(text: &str, todos: &[Todo]) -> Option<String> {
    let last = text.trim_end().lines().last().unwrap_or_default().trim();
    if last.contains('?') {
        return None;
    }
    const ANNOUNCES: [&str; 6] =
        ["Let me ", "Now let me ", "I'll now ", "Now I'll ", "Now I will ", "I will now "];
    if last.ends_with(':') || ANNOUNCES.iter().any(|start| last.starts_with(start)) {
        return Some(
            "You announced a next step but made no call. Take that step now, or say that you are done."
                .into(),
        );
    }
    let open: VecDeque<&str> =
        todos.iter().filter(|todo| todo.status != TodoStatus::Done).map(|todo| todo.text.as_str()).collect();
    let started = todos.iter().any(|todo| todo.status != TodoStatus::Pending);
    (started && !open.is_empty()).then(|| {
        format!(
            "Your to-do list still has open items: {}. Finish them, or update the list and say why they stay open.",
            open.iter().take(5).copied().collect::<Vec<_>>().join("; ")
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn todo(text: &str, status: TodoStatus) -> Todo {
        Todo { text: text.into(), status }
    }

    /// MODEL-161, MODEL-162
    #[test]
    fn only_announced_work_is_pushed() {
        assert!(unfinished("Found it.\nNow I will edit the file:", &[]).is_some());
        assert!(unfinished("Let me run the tests.", &[]).is_some());
        assert!(unfinished("All done.", &[]).is_none());
        let todos = [todo("a", TodoStatus::Done), todo("b", TodoStatus::Pending)];
        assert!(unfinished("All done.", &todos).unwrap().contains(": b."));
        assert!(unfinished("Should I also delete the branch?", &todos).is_none());
        assert!(
            unfinished("Here is the plan.", &[todo("a", TodoStatus::Pending)]).is_none(),
            "not begun yet"
        );
    }

    /// MODEL-118, MODEL-119, MODEL-121, MODEL-125
    #[test]
    fn a_call_in_text_is_seen_and_an_example_is_not() {
        assert!(writes_a_call("Sure.\n<tool_call>{\"name\":\"Bash\"}</tool_call>"));
        assert!(writes_a_call("<｜DSML｜tool_calls>"));
        assert!(!writes_a_call("The format is:\n```\n<tool_call>{}</tool_call>\n```\nThat's all."));
        assert!(!writes_a_call("A `<tool_call>` tag starts a call."));
    }
}
