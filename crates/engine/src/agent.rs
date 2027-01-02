//! One agent and its loop: ask the model, run its calls, send the results back, until it
//! stops calling.

use std::{
    collections::{BTreeMap, VecDeque},
    pin::Pin,
    sync::{Arc, atomic::Ordering},
    task::{Context, Poll, Waker},
    time::{Duration, Instant, SystemTime},
};

use blinkcode_api::ModelError;
use blinkcode_models::{estimate_message, estimate_tokens};
use blinkcode_protocol::{
    ErrorKind, EventBody, FinishReason, GoalMark, Message, ModelRequest, Part, PermissionMode, Role, Todo,
    TodoStatus, ToolContent, ToolResult, ToolSpec, TurnOutcome, Usage, cut,
    report::{ContextKind, Review},
};
use serde_json::json;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::{
    EarlierCommand, Limits, ModelInfo, Resume, Unrecorded,
    answer::{Answer, Draft},
    asides::{Told, WITHIN},
    change::is_small,
    compaction::{Compaction, Room, Why},
    crew::{Order, PLAN, nobody_watches},
    envelope,
    fit::{fit_message, fit_specs},
    history::{History, Withheld},
    hooks::{Moment, Said},
    host::{AgentHost, Input, Wanted},
    listen::{Call, Heard},
    lock,
    loop_guard::LoopGuard,
    receipt::Mark,
    record::{rules_carried_in, server_of, words_in},
    retry::{Failures, Next, random, wait},
    review::{self, NoReview, REVIEW, ReviewWhen},
    unseen,
};

/// How often an answer without a word or a call is asked for again.
const EMPTY_AGAIN: u32 = 4;
const THOUGHT_AGAIN: u32 = 2;
/// How often an answer that ran into the output limit is continued.
const CONTINUE_AGAIN: u32 = 5;
/// How often the model is told that it wrote a call as text.
const TEXT_CALL_AGAIN: u32 = 2;
/// The strictest provider takes a hundred pictures in 32 MB of request. Text needs room too.
const PICTURES: usize = 80;
const PICTURE_BYTES: usize = 24 << 20;
/// For whoever writes a call where none was offered.
pub(crate) const NO_TOOLS: &str =
    "There are no tools here, so nothing was run. Answer in words, from what you know.";
/// An agent that ends in the middle of its work leaves nothing to whoever started it.
const LAST_STEP: &str = "This is your last step. Make no call any more: give your whole answer now, in the form you \
                         were asked for, with what you know.";
/// For an answer that the person cut short to be read. Its words stand before this.
const CUT_SHORT: &str = "The person did not wait for the end of your last answer, so it stops where it is. Read what they \
                         say, then go on with what is still to be done.";
/// Answers in a row in which no call could be read.
const UNREADABLE_AGAIN: u32 = 10;
/// How often a provider may say that a request is too long before that is the answer. Each time
/// the window is taken for a quarter smaller, so this reaches a third of what it was said to be.
const OVERFLOWS: u32 = 4;
/// Takes back what was said about commands in the mode before.
const ASKED_AGAIN: &str = "The mode is another one now. A command that gives an `unconfined_reason` is a question to the person, as in any session.";
const PLAN_MODE: &str = "Plan mode is on: look and think, and change nothing. When you know how to do the task, call ExitPlanMode with a plan the person can judge: the steps in order, the files of each, what could go wrong, and how you will check the result. A question that needs no change is simply answered.";
/// Where no tool shows a plan.
const PLAN_MODE_AS_ANSWER: &str = "Plan mode is on: look and think, and change nothing. When you know how to do the task, end with the whole plan as your answer: the steps in order, the files of each, what could go wrong, and how you will check the result. The person switches the mode when it is to be carried out. A question that needs no change is simply answered.";
const PLAN_MODE_OF_AGENT: &str = "Plan mode is on: look and think, and change nothing.";
/// How often in a row hooks may keep a turn from ending.
const HOLD_AGAIN: u32 = 8;
/// A conversation shorter than this costs next to nothing to read again.
const WORTH_A_LINE: u64 = 10_000;
/// How long showing a request waits for facts and hooks of the start.
const PATIENCE: Duration = Duration::from_secs(5);
/// Room for counting errors between our guess and the provider's count.
pub(crate) fn margin(window: u64) -> u64 {
    (window / 16).min(2_000)
}

/// How long providers keep at least what they have in their caches.
const STAYS_CACHED: Duration = Duration::from_secs(5 * 60);

/// As much as the model can write and the window has room for.
pub(crate) fn longest_answer(info: &ModelInfo, input: u64) -> u32 {
    let left = info.context_window.saturating_sub(input + margin(info.context_window));
    info.max_output_tokens.unwrap_or(u32::MAX).min(left.clamp(1_000, u32::MAX.into()) as u32)
}

pub(crate) struct Agent {
    pub host: Arc<AgentHost>,
    pub history: History,
    pub system: String,
    /// Facts that change from session to session, put in front of the first prompt.
    pub opening: Option<String>,
    /// The conversation doesn't hold it yet.
    pub opening_due: bool,
    /// What still has to be found out for it.
    pub opening_rest: Option<JoinHandle<Option<String>>>,
    pub conversation: Option<String>,
    pub limits: Limits,
    pub using: Wanted,
    pub turn: u64,
    specs: Vec<ToolSpec>,
    /// Tokens of the tools of each server.
    of_servers: BTreeMap<(ContextKind, String), u64>,
    /// Tokens of the prompt and the tools.
    pub fixed_tokens: u64,
    pub compaction: Compaction,
    pub room: Room,
    /// Everything the person wrote, for when the messages are replaced by a summary.
    pub words: Vec<String>,
    /// What they ruled in messages that a record had no room for.
    pub rules: Vec<String>,
    /// The hooks at the start of the session. The first turn waits for what they say.
    pub start_hooks: Option<JoinHandle<Said>>,
    /// How the session began, as hooks are told it.
    pub began_by: &'static str,
    guard: LoopGuard,
    answered_by: Option<String>,
    /// What the provider read from its cache for the last answer, and when that was.
    from_cache: Option<(u64, Instant)>,
    /// Why the last turn failed, for the one who started this agent.
    pub last_error: Option<String>,
    /// The end of the last turn, until it is told.
    end: Option<EventBody>,
    /// Told to the model with the next message.
    pub notes: Vec<String>,
    /// Commands of an earlier program that the model still counts on. Told in the same way.
    pub earlier: Vec<EarlierCommand>,
    pub told: Told,
    /// Whether the model was told that plan mode is on.
    pub is_planning: bool,
    /// What it was told about commands in the mode of that time.
    pub advised: Option<String>,
    /// Whether a turn has run since the program started.
    has_begun: bool,
    /// The next turn begins because something waits to be read, and not to go on where the last one stopped.
    pub has_words: bool,
    /// The person, or a prompt with a time, has said something in this turn.
    pub was_asked: bool,
    /// Where this turn began, and what a reviewer said about it at which moment.
    began: Option<Mark>,
    review: Option<(Review, u64)>,
    /// Or why a reviewer who was asked came to no end.
    not_reviewed: Option<String>,
    /// The answer of this turn that was asked for proof. What comes after it is only added to it.
    answered: Option<String>,
}

/// Why a turn ends before the model is done.
pub(crate) enum Stop {
    Interrupted,
    Budget(String),
    Failed {
        kind: ErrorKind,
        message: String,
        url: Option<String>,
    },
    /// A hook ended it, with these words for the person.
    Hook(String),
}

/// Two answers that begin with the same letters, so many of them, are the same one.
const OF_AN_ANSWER: usize = 40;

/// What has already been tried in this turn.
#[derive(Default)]
struct Tries {
    calls: u32,
    empty: u32,
    continued: u32,
    text_calls: u32,
    unreadable: u32,
    pushed: bool,
    /// Told that a claim has no proof.
    doubted: bool,
    reviewed: bool,
    /// How often in a row a hook did not let the turn end.
    held: u32,
}

enum Step {
    Again,
    Done,
    Stop(Stop),
}

impl Agent {
    pub fn new(host: Arc<AgentHost>, system: String, opening: Option<String>, limits: Limits) -> Self {
        let using = lock(&host.wanted).clone();
        Self {
            host,
            history: History::default(),
            system,
            opening,
            opening_due: true,
            opening_rest: None,
            conversation: None,
            compaction: Compaction::default(),
            room: Room::default(),
            words: Vec::new(),
            rules: Vec::new(),
            start_hooks: None,
            began_by: "startup",
            limits,
            using,
            turn: 0,
            specs: Vec::new(),
            of_servers: BTreeMap::new(),
            fixed_tokens: 0,
            guard: LoopGuard::default(),
            answered_by: None,
            from_cache: None,
            last_error: None,
            end: None,
            notes: Vec::new(),
            earlier: Vec::new(),
            told: Told::default(),
            is_planning: false,
            advised: None,
            has_begun: false,
            has_words: false,
            was_asked: false,
            began: None,
            review: None,
            not_reviewed: None,
            answered: None,
        }
    }

    /// Takes a conversation over as it was sent, so that the next request begins with the same
    /// bytes.
    pub fn go_on_from(&mut self, request: ModelRequest) {
        self.conversation = request.conversation;
        for message in request.messages {
            self.history.push(Message::clone(&message), None);
        }
    }

    /// Tools that came in are sent from the next call on.
    fn take_over_tools(&mut self) {
        let mut specs = self.host.tools.specs();
        let catalog = &self.host.shared.parts.catalog;
        specs.retain(|spec| catalog.fits(&self.using.model, &spec.name));
        // The list changes only with the model or its window, and then its cache is lost anyway.
        let specs = fit_specs(specs, self.info().context_window);
        if self.fixed_tokens > 0 && self.specs == specs {
            return;
        }
        self.specs = specs;
        let tools = self.specs.iter().map(blinkcode_models::estimate_tool);
        self.fixed_tokens = estimate_tokens(&self.system) + tools.sum::<u64>();
        self.of_servers.clear();
        for (spec, server) in self.specs.iter().filter_map(|spec| Some((spec, server_of(&spec.name)?))) {
            let key = (ContextKind::Server, server.to_owned());
            *self.of_servers.entry(key).or_default() += blinkcode_models::estimate_tool(spec);
        }
    }

    /// Takes over an earlier conversation.
    pub fn resume(&mut self, messages: Vec<Message>, turn: u64) {
        self.opening_due = messages.is_empty();
        for message in messages {
            if message.role == Role::User {
                self.words.extend(words_in(&message));
                self.rules.extend(rules_carried_in(&message));
            }
            self.history.push(message, None);
        }
        self.turn = turn;
    }

    /// Makes the conversation smaller between two turns, because the person asked for it.
    pub async fn compact(&mut self, cancel: CancellationToken) -> TurnOutcome {
        let wishes = self.host.take_wishes();
        self.take_over_tools();
        if self.history.is_only_the_person() {
            self.keep_for_later(wishes);
            return TurnOutcome::Done;
        }
        match self.shrink(Why::asked(wishes), &cancel).await {
            Ok(()) => {}
            Err(Stop::Interrupted) => return TurnOutcome::Interrupted,
            Err(Stop::Budget(text) | Stop::Hook(text)) => self.host.emit(EventBody::Notice { text }),
            Err(Stop::Failed { kind, message, url }) => {
                self.host.emit(EventBody::Error { kind, message, url });
            }
        }
        TurnOutcome::Done
    }

    /// Works on what is in the inbox until the model is done. With an empty inbox it goes on
    /// where it stopped. Its end is told with [`Self::say_end`].
    pub async fn turn(&mut self, cancel: CancellationToken) -> TurnOutcome {
        let started = Instant::now();
        self.turn += 1;
        let event = self.host.record(EventBody::TurnStarted { turn: self.turn });
        let shared = Arc::clone(&self.host.shared);
        let asked = shared.asking.so_far();
        let mark = shared.evidence.mark(event, shared.meter.read());
        (self.began, self.review, self.not_reviewed, self.answered) = (Some(mark), None, None, None);
        if self.host.id.is_none() && !shared.is_prepared.swap(true, Ordering::Relaxed) {
            let files = Arc::clone(&shared.parts.files);
            tokio::task::spawn_blocking(move || files.prepare());
        }
        let outcome = match self.work(&cancel).await {
            Ok(outcome) => outcome,
            Err(Stop::Hook(text)) => {
                self.host.emit(EventBody::Notice { text });
                TurnOutcome::Done
            }
            Err(Stop::Interrupted) => {
                if self.host.id.is_none() {
                    self.host.hooks_aside("Interrupt", vec!["user".into()], json!({"source": "user"}));
                }
                self.notes.push("The person interrupted your last answer or the calls in it.".into());
                TurnOutcome::Interrupted
            }
            Err(Stop::Budget(text)) => {
                self.last_error = Some(text.clone());
                self.host.emit(EventBody::Notice { text });
                TurnOutcome::BudgetLimit
            }
            Err(Stop::Failed { kind, message, url }) => {
                let message = self.host.shared.masker.mask(&message).into_owned();
                let name = json!(kind).as_str().unwrap_or_default().to_owned();
                let fields = json!({"error": name, "error_details": message});
                self.host.hooks_aside("StopFailure", vec![name], fields);
                self.last_error = Some(message.clone());
                self.host.emit(EventBody::Error { kind, message, url });
                TurnOutcome::Failed
            }
        };
        // Only what the person waited for: the model, and what it did. Not what waited for them.
        let took = started.elapsed().saturating_sub(shared.asking.so_far() - asked);
        if self.host.id.is_none() && outcome != TurnOutcome::Interrupted {
            self.give_receipt(mark).await;
        }
        // Said now, so that a session that goes on later begins with the person's own choice.
        if self.host.give_back() {
            self.take_over_settings();
        }
        self.host.is_ending.store(true, Ordering::Relaxed);
        self.end =
            Some(EventBody::TurnFinished { turn: self.turn, outcome, duration_ms: took.as_millis() as u64 });
        outcome
    }

    /// Tells everybody that the turn is over. Whoever reads it may send the next prompt at once,
    /// so it is said by the one who takes prompts, and not before they can.
    pub fn say_end(&mut self) {
        if let Some(end) = self.end.take() {
            self.host.emit(end);
        }
    }

    /// The answer that these words were added to. A model that gives all of it again, although it was asked not to,
    /// has added nothing: then the new one counts alone.
    fn added_to(&self, last: &str) -> Option<&str> {
        let begins = |text: &str| text.trim_start().chars().take(OF_AN_ANSWER).collect::<String>();
        self.answered.as_deref().filter(|first| {
            let first = begins(first);
            first.chars().count() < OF_AN_ANSWER || first != begins(last)
        })
    }

    /// What the agent answered in this turn: its last message, and before it the answer that was only added to. A mark
    /// for the goal stays in the last line.
    pub fn answer(&self) -> String {
        let last = self.history.last_answer();
        let Some(first) = self.added_to(&last) else { return last };
        let (mark, words) = GoalMark::split(first);
        let line =
            first.trim_end().lines().last().filter(|_| mark.is_some() && GoalMark::split(&last).0.is_none());
        let parts = [words, last.trim(), line.unwrap_or_default()];
        parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n\n")
    }

    /// Says what this turn proved, changed and cost. A turn that asked no model has none.
    async fn give_receipt(&self, from: Mark) {
        let shared = &self.host.shared;
        let reading = shared.meter.read();
        if reading.spent.calls == from.calls() {
            return;
        }
        let files = Arc::clone(&shared.parts.files);
        let count = tokio::task::spawn_blocking(move || files.changed_since(from.event)).await;
        let last = self.history.last_answer();
        let answer = match self.added_to(&last) {
            Some(first) => (first, Some(last.as_str())),
            None => (last.as_str(), None),
        };
        let review = self.review.clone().map(|(mut review, at)| {
            // Whether the repair was right, nobody but the checks can tell.
            if !review.passed && shared.evidence.changed_after(at) {
                review.summary.push_str(" Changed after that, and not reviewed again.");
            }
            review
        });
        let mut receipt = shared.evidence.receipt(from, answer, count.unwrap_or_default(), review, reading);
        receipt.not_reviewed.clone_from(&self.not_reviewed);
        let answer = self.added_to(&last).map(|_| shared.masker.mask(&self.answer()).into_owned());
        self.host.emit(EventBody::TurnReceipt { turn: self.turn, receipt, answer });
    }

    async fn work(&mut self, cancel: &CancellationToken) -> Result<TurnOutcome, Stop> {
        let mut tries = Tries::default();
        // False until a model was asked, also when that answer was cut short.
        let mut has_asked = false;
        self.get_ready(cancel).await?;
        self.host.hear_of_hooks().await;
        self.run_late_hooks(cancel).await?;
        self.notes.extend(self.host.tools.update());
        loop {
            if self.host.has_look() {
                self.show_filling();
            }
            let inbox = self.host.take_inbox(cancel).ok_or(Stop::Interrupted)?;
            if std::mem::take(&mut self.has_words) && !inbox.iter().any(Input::is_to_be_answered) {
                return self.end_unasked(inbox, cancel).await;
            }
            let came = inbox.len();
            let inbox = self.take_out_unseen(inbox);
            let inbox = self.ask_hooks_about_prompts(inbox, cancel).await?;
            let inbox = self.bring_skills(inbox, cancel).await?;
            let inbox = self.bring_mentions(inbox).await;
            if !has_asked {
                self.hear_changes().await;
            } else {
                // A server can bring tools because one of its tools was asked to.
                self.notes.extend(self.host.tools.update());
            }
            self.hear_of_plan_mode();
            if !has_asked && came > 0 && inbox.is_empty() {
                if self.host.has_work() {
                    // The person has said more meanwhile, and doesn't wait for the end of this turn to be heard.
                    continue;
                }
                return Ok(TurnOutcome::Done);
            }
            let wishes = self.add_inputs(inbox);
            if !wishes.is_empty() {
                self.shrink(Why::asked(wishes), cancel).await?;
            }
            self.make_room(cancel).await?;
            if self.limits.turns.is_some_and(|most| tries.calls >= most) {
                return Ok(TurnOutcome::TurnLimit);
            }
            has_asked = true;
            // Without an answer the person has something to say first.
            let Some(answer) = self.ask(cancel).await? else { continue };
            tries.calls += 1;
            match self.digest(answer, &mut tries, cancel).await {
                Step::Again => {}
                // Words that arrived during the last answer are read now, not lost.
                Step::Done if self.host.has_work() => {}
                // What comes after this is an answer of its own again.
                Step::Done if self.review_the_change(&mut tries, cancel).await? => self.answered = None,
                Step::Done => {
                    if !self.hooks_hold_the_turn(&mut tries, cancel).await? {
                        return Ok(TurnOutcome::Done);
                    }
                    self.answered = None;
                }
                Step::Stop(stop) => return Err(stop),
            }
        }
    }

    /// What the turn was begun for was taken back before anybody read it, so no model is asked.
    async fn end_unasked(
        &mut self,
        inbox: Vec<Input>,
        cancel: &CancellationToken,
    ) -> Result<TurnOutcome, Stop> {
        let mut wishes = Vec::new();
        for input in inbox {
            match input {
                Input::Compact(wish) => wishes.push(wish),
                other => self.host.deliver(other),
            }
        }
        if !wishes.is_empty() {
            self.shrink(Why::asked(wishes), cancel).await?;
        }
        Ok(TurnOutcome::Done)
    }

    /// Starts the hooks of a new, resumed or compacted conversation.
    pub fn session_start(host: &Arc<AgentHost>, source: &'static str) -> JoinHandle<Said> {
        let host = Arc::clone(host);
        // The session waits for them at its end, also when no prompt comes any more.
        Arc::clone(&host.shared.hooks).beside(async move {
            let moment = Moment::new("SessionStart", source, json!({"source": source}));
            host.hooks(moment, &CancellationToken::new()).await
        })
    }

    /// The person said yes to hooks of the start when that was over. An agent leaves them to the conversation
    /// with the person.
    async fn run_late_hooks(&mut self, cancel: &CancellationToken) -> Result<(), Stop> {
        if self.host.id.is_some() {
            return Ok(());
        }
        let late = self.host.shared.hooks.take_late();
        if late.is_empty() {
            return Ok(());
        }
        let (host, source) = (Arc::clone(&self.host), self.began_by);
        self.start_hooks = Some(self.host.shared.hooks.beside(async move {
            host.late_hooks(&late, Moment::new("SessionStart", source, json!({"source": source}))).await
        }));
        self.hear_start_hooks(cancel).await
    }

    /// Waits for what the first message needs: facts about the folder, and hooks.
    async fn get_ready(&mut self, cancel: &CancellationToken) -> Result<(), Stop> {
        let shared = Arc::clone(&self.host.shared);
        if let Some(servers) = shared.parts.servers.as_ref().filter(|_| !self.has_begun) {
            let told = tokio::select! {
                biased;
                () = cancel.cancelled() => return Err(Stop::Interrupted),
                told = servers.ready() => told,
            };
            for text in told.into_iter().filter(|_| self.host.id.is_none()) {
                self.host.note_on_set_up(text);
            }
        }
        self.has_begun = true;
        if let Some(rest) = &mut self.opening_rest {
            let rest = tokio::select! {
                biased;
                () = cancel.cancelled() => return Err(Stop::Interrupted),
                rest = rest => rest.ok().flatten(),
            };
            self.opening_rest = None;
            if let Some(rest) = rest {
                let opening = self.opening.take().map(|opening| opening + "\n\n").unwrap_or_default();
                self.opening = Some(opening + &rest);
            }
        }
        self.hear_start_hooks(cancel).await
    }

    /// What only comes in with the first prompt, as far as it is there by now: the tools of the servers, and the
    /// texts that go before the person's words. Looking changes nothing about the request that will be sent.
    pub fn still_to_come(&mut self) -> (Vec<ToolSpec>, Vec<String>) {
        if self.has_begun {
            return Default::default();
        }
        let mut texts: Vec<String> = look_at(&mut self.opening_rest).flatten().into_iter().collect();
        let hooks = look_at(&mut self.start_hooks).unwrap_or_default().context.into_iter().map(from_hook);
        // The toolset of the agent remembers what the model was told. This one is thrown away.
        let info = self.info();
        let servers = self.host.shared.parts.servers.as_ref();
        let servers = servers.map(|servers| servers.for_agent(&info, self.host.tools.allowed()));
        let told = servers.as_ref().and_then(|servers| servers.update());
        texts.extend(hooks.chain(told).map(|note| from_program(&note)));
        let Some(servers) = servers.filter(|servers| servers.has_any()) else { return (Vec::new(), texts) };
        let tools = servers.tools().into_iter().map(|tool| tool.spec().clone());
        (self.host.tools.way_to_servers().chain(tools).collect(), texts)
    }

    async fn hear_start_hooks(&mut self, cancel: &CancellationToken) -> Result<(), Stop> {
        let Some(hooks) = &mut self.start_hooks else { return Ok(()) };
        let said = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(Stop::Interrupted),
            said = hooks => said.unwrap_or_default(),
        };
        self.start_hooks = None;
        self.notes.extend(said.context.into_iter().map(from_hook));
        said.stop.map_or(Ok(()), |text| Err(Stop::Hook(text)))
    }

    /// The model reads what the person has read, and nothing that came along unseen.
    fn take_out_unseen(&self, mut inputs: Vec<Input>) -> Vec<Input> {
        let mut taken = 0;
        for input in &mut inputs {
            let Input::Prompt(parts) = input else { continue };
            for part in parts {
                if let Part::Text { text } = part {
                    let (clean, count) = unseen::take_out(text);
                    (*text, taken) = (clean, taken + count);
                }
            }
        }
        if taken > 0 && self.host.id.is_none() {
            let text = format!("{taken} characters that nobody can see were taken out of your prompt.");
            self.host.emit(EventBody::Notice { text });
        }
        inputs
    }

    /// A hook can refuse a prompt, which then goes back to the person, or add to it.
    async fn ask_hooks_about_prompts(
        &mut self,
        inputs: Vec<Input>,
        cancel: &CancellationToken,
    ) -> Result<Vec<Input>, Stop> {
        // An agent's task is written by a model, not by the person.
        if self.host.id.is_some() || !self.host.shared.hooks.has("UserPromptSubmit") {
            return Ok(inputs);
        }
        let mut allowed = Vec::with_capacity(inputs.len());
        let mut inputs = inputs.into_iter();
        while let Some(input) = inputs.next() {
            let Input::Prompt(parts) = input else {
                allowed.push(input);
                continue;
            };
            let text = Message { role: Role::User, parts: parts.clone() }.plain_text();
            let moment = Moment::new("UserPromptSubmit", "", json!({"prompt": text}));
            let said = self.host.hooks(moment, cancel).await;
            if cancel.is_cancelled() {
                // Nothing was sent, so all of it goes back, in the order it came.
                let unread = allowed.into_iter().chain([Input::Prompt(parts)]).chain(inputs);
                self.host.put_back(unread);
                return Err(Stop::Interrupted);
            }
            if let Some(reason) = said.block.or(said.stop) {
                let reason = Some(format!("A hook did not let this through: {reason}"));
                self.host.emit(EventBody::PromptsReturned { prompts: vec![parts], reason });
                continue;
            }
            allowed.push(Input::Prompt(parts));
            allowed.extend(said.context.into_iter().map(|text| Input::Note(from_hook(text))));
        }
        Ok(allowed)
    }

    /// Lets somebody who hasn't seen the work compare it with the task, once in a turn. True
    /// when there is something to look at.
    async fn review_the_change(
        &mut self,
        tries: &mut Tries,
        cancel: &CancellationToken,
    ) -> Result<bool, Stop> {
        let shared = Arc::clone(&self.host.shared);
        let (Some(options), Some(began)) = (&shared.review, self.began) else { return Ok(false) };
        let has_calls_left = self.limits.turns.is_none_or(|most| tries.calls < most);
        let is_ours = self.host.id.is_none() && !tries.reviewed && has_calls_left;
        if !is_ours || !shared.evidence.changed_after(began.now) {
            return Ok(false);
        }
        tries.reviewed = true;
        let files = Arc::clone(&shared.parts.files);
        let change = tokio::task::spawn_blocking(move || files.diff_since(began.event)).await;
        let change = change.unwrap_or_default();
        if change.is_empty() {
            return Ok(false);
        }
        if options.when == ReviewWhen::Large && is_small(&change) && shared.evidence.is_shown_good() {
            return Ok(false);
        }
        let task = self.words.last().cloned().unwrap_or_default();
        let reviewed = tokio::select! {
            biased;
            // It ends with the turn, and before it: nothing goes on after that.
            reviewed = self.host.review(&task, &change, options) => reviewed,
            // The answer is there already. Whoever goes on doesn't wait for a second opinion.
            () = self.host.until_prompt() => {
                self.not_reviewed = Some("you went on before it was done".into());
                return Ok(false);
            }
        };
        if cancel.is_cancelled() {
            return Err(Stop::Interrupted);
        }
        match reviewed {
            Ok(reviewed) => {
                self.review = Some((reviewed.review, shared.evidence.now()));
                let has_more = reviewed.note.is_some();
                self.notes.extend(reviewed.note);
                Ok(has_more)
            }
            Err(NoReview::OutOfSteps) => {
                self.not_reviewed = Some(review::nothing_found());
                Ok(false)
            }
            Err(NoReview::Failed(why)) => {
                let text =
                    format!("The review did not come to an end, so nobody else looked at this change. {why}");
                self.host.emit(EventBody::Notice { text });
                Ok(false)
            }
        }
    }

    /// `/name and more` starts a skill or a command of the person's own. Anything else that
    /// begins with a slash is just text.
    ///
    /// One that wants an agent of its own gets it, and its report is the answer. The words of
    /// the person never go to the model alone when what they named can't be done.
    async fn bring_skills(
        &mut self,
        inputs: Vec<Input>,
        cancel: &CancellationToken,
    ) -> Result<Vec<Input>, Stop> {
        let mut ready = Vec::with_capacity(inputs.len());
        for mut input in inputs {
            if let Input::Prompt(parts) = &mut input
                && let Some(Part::Text { text }) = parts.first()
                && let Some((name, arguments)) = skill_call(text)
                && let Some(skill) = self.host.shared.skill(name, arguments, true).await
            {
                let skill = skill.map_err(cant_be_done)?;
                if skill.fork.is_some() {
                    let order = self.host.order_for(name, skill).map_err(cant_be_done)?;
                    self.add(Message { role: Role::User, parts: std::mem::take(parts) });
                    self.answer_through(order, cancel).await?;
                    continue;
                }
                self.host.take_in(name, &skill, true);
                parts.insert(1, Part::Text { text: skill.text });
                parts.extend(self.host.attach_for_skill(&skill.files).await);
            }
            ready.push(input);
        }
        Ok(ready)
    }

    /// Lets an agent do what the person asked for, and makes its report our answer.
    async fn answer_through(&mut self, order: Order, cancel: &CancellationToken) -> Result<(), Stop> {
        let is_review = order.kind.name == REVIEW;
        let (about, stop) = (order.title.clone(), order.stop.clone());
        let (id, mut work) = self.host.start_order(order).map_err(cant_be_done)?;
        let answering = lock(&self.host.answering).clone();
        let done = tokio::select! {
            biased;
            done = &mut work => done,
            () = answering.cancelled() => {
                if !cancel.is_cancelled() {
                    self.host.leave_order(&id, &about, work);
                    let text = format!("Agent {id} goes on with this in the background.");
                    self.host.emit(EventBody::TextDelta { text: text.clone() });
                    self.add(Message::assistant(text));
                    return Ok(());
                }
                stop.cancel();
                work.await
            }
        };
        if cancel.is_cancelled() {
            return Err(Stop::Interrupted);
        }
        let mut words = done.words;
        if is_review && done.outcome == TurnOutcome::Done {
            let (review, _) = review::read(&words);
            self.review = Some((review, self.host.shared.evidence.now()));
            words = review::without_verdict(&words);
        }
        let text = match (done.outcome, done.error) {
            (TurnOutcome::Done, _) => words,
            (_, Some(error)) => return Err(cant_be_done(error)),
            (_, None) => {
                format!("{words}\n\nIt was stopped here, before it was done.").trim_start().to_owned()
            }
        };
        self.host.emit(EventBody::TextDelta { text: text.clone() });
        self.add(Message::assistant(text));
        Ok(())
    }

    /// What the model may do changed, and it has to know before it plans its next step.
    fn hear_of_plan_mode(&mut self) {
        let is_planning = self.host.mode() == PermissionMode::Plan;
        if is_planning && !self.is_planning {
            let note = match self.host.id {
                Some(_) => PLAN_MODE_OF_AGENT,
                None if self.host.tools.has(PLAN) => PLAN_MODE,
                None => PLAN_MODE_AS_ANSWER,
            };
            self.notes.push(note.into());
        } else if self.is_planning && !is_planning {
            self.notes.push("Plan mode is off. You may change files now.".into());
        }
        self.is_planning = is_planning;
        let advice = self.host.shared.parts.permissions.advice(self.host.mode());
        if advice != self.advised {
            self.notes.push(advice.clone().unwrap_or_else(|| ASKED_AGAIN.into()));
            self.advised = advice;
        }
        self.take_over_tools();
    }

    /// Adds the files and other things the person named with `@`, as they are now.
    async fn bring_mentions(&self, mut inputs: Vec<Input>) -> Vec<Input> {
        // The task of an agent is written by a model, which can read files itself.
        if self.host.id.is_none() {
            for input in &mut inputs {
                if let Input::Prompt(parts) = input {
                    let attached = self.host.attach_mentions(parts).await;
                    parts.extend(attached);
                }
            }
        }
        inputs
    }

    /// Instruction files that are different now. At the start of a turn, because one look
    /// costs little and one for each call would add up.
    async fn hear_changes(&mut self) {
        let around = Arc::clone(&self.host.shared.parts.surroundings);
        let id = self.host.id.clone();
        let news = tokio::task::spawn_blocking(move || around.changed(id.as_deref())).await;
        self.notes.extend(news.ok().flatten());
    }

    /// The session went back to an earlier state. The files may have too.
    pub fn go_back(&mut self, now: Resume) {
        self.history = History::default();
        self.room = Room::default();
        self.words.clear();
        self.rules.clear();
        self.notes.clear();
        self.guard = LoopGuard::default();
        *lock(&self.host.todos) = now.todos;
        *lock(&self.host.shared.plan) = now.plan;
        self.resume(now.messages, now.turn.max(self.turn));
        self.host.shared.parts.surroundings.forgotten(self.host.id.as_deref());
        self.host.tools.forgotten();
    }

    /// The model is done. A hook may see that it isn't.
    async fn hooks_hold_the_turn(
        &mut self,
        tries: &mut Tries,
        cancel: &CancellationToken,
    ) -> Result<bool, Stop> {
        let event = if self.host.id.is_none() { "Stop" } else { "SubagentStop" };
        if !self.host.shared.hooks.has(event) {
            return Ok(false);
        }
        let fields = json!({
            "stop_hook_active": tries.held > 0,
            "last_assistant_message": self.answer(),
            "background_tasks": lock(&self.host.background).keys().collect::<Vec<_>>(),
        });
        let said = self.host.hooks(Moment::new(event, "", fields), cancel).await;
        if cancel.is_cancelled() {
            return Err(Stop::Interrupted);
        }
        if let Some(text) = said.stop {
            return Err(Stop::Hook(text));
        }
        let Some(reason) = said.block else { return Ok(false) };
        tries.held += 1;
        if tries.held > HOLD_AGAIN {
            let text = format!(
                "A hook kept the turn from ending {HOLD_AGAIN} times in a row, so it ends now: {reason}"
            );
            self.host.emit(EventBody::Notice { text });
            return Ok(false);
        }
        self.notes.push(format!("A hook of the person says that you are not done: {reason}"));
        Ok(true)
    }

    /// Adds what arrived as one message of the person's side. Returns the requests to make the
    /// conversation smaller, each with its wishes.
    fn add_inputs(&mut self, inputs: Vec<Input>) -> Vec<Option<String>> {
        let mut compact = Vec::new();
        let mut parts = self.before_the_words();
        let still_due = self.opening_due && parts.is_empty();
        self.notes.clear();
        // Only now has the model read it. Until then the next start tells it again.
        for command in std::mem::take(&mut self.earlier) {
            let note = String::new();
            self.host.emit(EventBody::BackgroundFinished { id: command.id, note, code: None });
        }
        for input in inputs {
            match input {
                Input::Prompt(prompt) => parts.extend(prompt),
                Input::Compact(wishes) => compact.push(wishes),
                Input::Look => {}
                Input::Own(text) => parts.push(Part::Text { text }),
                Input::Note(note) | Input::Aside(note) => {
                    parts.push(Part::Text { text: from_program(&note) });
                }
            }
        }
        if !parts.is_empty() {
            let mut message = Message { role: Role::User, parts };
            let kept_back = self.fit_prompt(&mut message);
            self.opening_due = still_due;
            let before = self.words.len();
            self.words.extend(message.words_of_person().map(str::to_owned));
            self.was_asked |= self.words.len() > before;
            self.add(message);
            // Behind the message, which can be so long that nobody would see it above.
            if let Some(text) = kept_back {
                self.host.emit(EventBody::Notice { text });
            }
        }
        compact
    }

    /// What the program puts in front of what arrived.
    fn before_the_words(&self) -> Vec<Part> {
        let opening = self.opening.iter().filter(|_| self.opening_due).cloned();
        let earlier = nobody_watches(&self.earlier);
        let notes = self.notes.iter().chain(&earlier).map(|note| from_program(note));
        opening.chain(notes).map(|text| Part::Text { text }).collect()
    }

    /// The request that this prompt would send now. Nothing is sent, and nothing changes.
    pub async fn would_send(&mut self, prompt: Vec<Part>) -> Option<ModelRequest> {
        let enough = CancellationToken::new();
        // The session takes no orders meanwhile, and a hook can take minutes. What it says then
        // still waits for the first turn.
        let clock = enough.clone();
        let clock = tokio::spawn(async move {
            tokio::time::sleep(PATIENCE).await;
            clock.cancel();
        });
        let is_ready = self.get_ready(&enough).await.is_ok();
        clock.abort();
        if !is_ready {
            return None;
        }
        self.take_over_tools();
        let parts = self.before_the_words().into_iter().chain(prompt).collect();
        let mut message = Message { role: Role::User, parts };
        let begins_with_ours = self.opening_due && self.opening.is_some();
        // Nothing is saved for it either, so a text that is cut names no file.
        fit_message(&mut message, begins_with_ours.into(), self.room_for_prompt(), &Unrecorded::default());
        let info = self.info();
        let input = self.context_tokens() + estimate_message(&message);
        let mut request = self.request(&info, input);
        request.messages.push(Arc::new(message));
        Some(request)
    }

    /// A text or a picture can be larger than the window. The model gets the start and the end,
    /// and can open the file with all of it. Returns what the person should hear then.
    fn fit_prompt(&self, message: &mut Message) -> Option<String> {
        let begins_with_ours = self.opening_due && self.opening.is_some();
        let log = &*self.host.shared.parts.log;
        let texts = |message: &Message| message.words_of_person().map(str::len).sum::<usize>();
        let sent = texts(message);
        let lost = fit_message(message, usize::from(begins_with_ours), self.room_for_prompt(), log);
        (lost > 0 && self.host.id.is_none()).then(|| {
            format!(
                "What you sent is larger than {} can read at once. It gets the start and the end, {} of {}. Long \
                 texts are kept whole in a file that it can open.",
                self.using.model,
                cut::in_words(texts(message) as u64),
                cut::in_words(sent as u64),
            )
        })
    }

    pub fn add(&mut self, message: Message) {
        let number = self.host.record(EventBody::MessageAdded { message: message.clone() });
        self.history.push(message, Some(number));
    }

    /// A changed model or effort counts from here, so one call never has the settings of two.
    pub fn take_over_settings(&mut self) {
        let mut wanted = lock(&self.host.wanted).clone();
        if self.host.mode() == PermissionMode::Plan
            && let Some(model) = lock(&self.host.plan_model).clone()
        {
            wanted.model = model;
        }
        // What a skill asks for is the more exact wish.
        lock(&self.host.in_use).apply(&mut wanted);
        let is_new = wanted.model != self.using.model;
        if is_new {
            self.host.emit(EventBody::ModelChanged { model: wanted.model.clone() });
            self.room.other_model();
        }
        if let Some(effort) = wanted.effort.filter(|effort| Some(*effort) != self.using.effort) {
            self.host.emit(EventBody::EffortChanged { effort });
        }
        self.using = wanted;
        if is_new {
            self.take_over_tools();
            self.say_what_the_change_costs();
        }
    }

    /// Another model has read nothing yet, so the next request pays for all of the conversation.
    fn say_what_the_change_costs(&self) {
        let tokens = self.context_tokens();
        let was_sent = self.turn > 1 || self.history.was_counted();
        // A short talk costs next to nothing, and a line about it is only noise.
        if self.host.id.is_some() || !was_sent || tokens < WORTH_A_LINE {
            return;
        }
        let model = &self.using.model;
        let cost = match self.info().price {
            Some(price) if price.input > 0.0 => {
                let usd = tokens as f64 * price.input / 1e6;
                match self.host.shared.parts.catalog.credits_for_a_dollar(model).map(|credits| usd * credits)
                {
                    Some(credits) if credits < 0.01 => "That costs under 0.01 credits.".to_owned(),
                    Some(credits) => {
                        format!("That costs about {} credits.", (credits * 100.0).round() / 100.0)
                    }
                    None => format!("That costs about ${usd:.2}."),
                }
            }
            Some(_) => return,
            None => "Nobody knows what it costs.".to_owned(),
        };
        let text =
            format!("{model} reads the whole conversation anew, about {}k tokens. {cost}", tokens / 1_000);
        self.host.emit(EventBody::Notice { text });
    }

    /// Gets one whole answer, sending the call again when that can help. `None` when the person wants to be read
    /// before there is one.
    async fn ask(&mut self, cancel: &CancellationToken) -> Result<Option<Answer>, Stop> {
        let mut withheld = None;
        let asked = self.ask_until_answered(cancel, &mut withheld).await;
        // Without an answer nobody knows that it was them, so the history has them again, however this ended.
        withheld.into_iter().for_each(|withheld| self.history.give_back(withheld));
        asked
    }

    /// `withheld` is what was left out because the provider refused something, until an answer shows that it was that.
    async fn ask_until_answered(
        &mut self,
        cancel: &CancellationToken,
        withheld: &mut Option<Withheld>,
    ) -> Result<Option<Answer>, Stop> {
        self.host.is_ending.store(false, Ordering::Relaxed);
        // Every wait here ends with it. What makes room goes on to its end, because it would be paid again.
        let answering = lock(&self.host.answering).clone();
        // Esc wins, whatever else came at the same time.
        let cut = || if cancel.is_cancelled() { Err(Stop::Interrupted) } else { Ok(None) };
        let shared = Arc::clone(&self.host.shared);
        let mut failures = Failures::default();
        let mut overflows = 0;
        loop {
            // Also between two tries, because changing the model is what a person does when a
            // provider is down.
            let before = self.using.model.clone();
            self.take_over_settings();
            if self.using.model != before {
                // The new one may read less at once than the old one did.
                self.make_room(cancel).await?;
            }
            let mut info = self.info();
            if let Some(error) = shared.outbox.storage_error() {
                let message =
                    format!("The session can't be saved: {error}. Nothing more is sent until it can.");
                return Err(Stop::Failed { kind: ErrorKind::Storage, message, url: None });
            }
            if !self.wait_for_quiet(&answering).await {
                return cut();
            }
            if self.history.limit_pictures(PICTURES, PICTURE_BYTES) > 0 {
                let text =
                    "There are more pictures here than a provider reads, so the older ones were left out.";
                self.host.emit(EventBody::Notice { text: text.into() });
            }
            let input = self.context_tokens();
            if info.price.is_none() && self.host.purses.need_a_price() {
                tokio::select! {
                    biased;
                    () = answering.cancelled() => return cut(),
                    () = shared.parts.catalog.look_for_price(&self.using.model) => info = self.info(),
                }
            }
            let has_limit = self.host.purses.need_a_price();
            tokio::select! {
                biased;
                () = answering.cancelled() => return cut(),
                () = shared.parts.catalog.look_who_pays(&self.using.model, has_limit) => {}
            }
            let cached = self.surely_cached(input);
            let output = longest_answer(&info, input).into();
            let wish = self.host.wish(&self.using.model, (input, cached), output);
            let reservation = tokio::select! {
                biased;
                () = answering.cancelled() => return cut(),
                reserved = self.host.set_aside(&self.using.model, wish) => reserved.map_err(Stop::Budget)?,
            };
            let mut request = self.request(&info, input);
            // Nobody may write more than what is left pays for.
            request.max_output_tokens = reservation.most_output.or(request.max_output_tokens);
            let asked_for = input + request.max_output_tokens.map_or(0, u64::from);
            *lock(&self.host.last_request) = Some(request.clone());
            let call = Call { host: &self.host, info: &info, input, live: true, purpose: None };
            match call.make(request, reservation, &answering).await {
                Heard::Finished { draft, reason, usage, model } => {
                    self.say_who_answered(model);
                    self.see_where_the_window_ends(reason, usage);
                    self.room.read_by = Some(self.using.clone());
                    self.from_cache = usage.map(|usage| (usage.cache_read, Instant::now()));
                    if let Some(withheld) = withheld.take() {
                        self.say_what_was_withheld(withheld);
                    }
                    let answer = draft.finish(reason);
                    self.add_answer(&answer, usage);
                    return Ok(Some(answer));
                }
                Heard::Interrupted(draft) => {
                    let has_words = self.keep_partial(draft);
                    if !cancel.is_cancelled() {
                        self.host.emit(EventBody::AnswerCut);
                        self.notes.extend(has_words.then(|| CUT_SHORT.to_owned()));
                    }
                    return cut();
                }
                // What a tool read can be refused for ever, and with it every request from now on.
                Heard::Failed { error: ModelError::Refused { about_content: true, .. }, .. }
                    if withheld.is_none() && self.withhold_last(withheld) => {}
                Heard::Failed { error: error @ ModelError::ContextTooLong { .. }, .. }
                    if overflows < OVERFLOWS && self.compaction.auto =>
                {
                    overflows += 1;
                    let is_smaller = self.learn_from_refusal(&info, asked_for, overflows > 1);
                    if self.history.is_only_the_person() && !is_smaller {
                        // There is nothing to shorten, and the same would be refused again.
                        return Err(failed(error, None));
                    }
                    self.shrink(Why::Refused, cancel).await?;
                }
                Heard::Failed { error: ModelError::BadRequest { message }, .. }
                    if speaks_of_pictures(&message) && self.history.drop_new_pictures() =>
                {
                    let message = shared.masker.mask(&message);
                    let text = format!("The provider refused a picture, so it was left out: {message}");
                    self.host.emit(EventBody::Notice { text });
                }
                Heard::Failed { error, draft, lasted, lost_usd } => {
                    self.ask_for_quiet(&error);
                    failures.is_watched = self.host.id.is_none() && shared.is_watched();
                    match failures.next(&shared.retry, &error, lasted, lost_usd) {
                        Next::Wait(delay) => {
                            // Listening before the event: whoever reads it may answer at once.
                            let asked = shared.retry_now.notified();
                            self.host.emit(EventBody::Retrying {
                                attempt: failures.count.max(1),
                                max_attempts: match &error {
                                    ModelError::Offline { .. } => 0,
                                    ModelError::NotRunning { .. } => 1,
                                    _ => failures.most(&shared.retry),
                                },
                                delay_ms: delay.as_millis() as u64,
                                reason: shared.masker.mask(&error.to_string()).into_owned(),
                                status: error.status(),
                                offline: matches!(error, ModelError::Offline { .. }),
                            });
                            if !wait(delay, asked, &answering).await {
                                return cut();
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

    fn withhold_last(&mut self, withheld: &mut Option<Withheld>) -> bool {
        *withheld = self.history.withhold_last();
        withheld.is_some()
    }

    /// The provider answered without them, so it was them that it refused.
    fn say_what_was_withheld(&self, withheld: Withheld) {
        let tools = self.history.tools_of(&withheld).join(" and ");
        if let Some(message) = withheld.number {
            self.host.emit(EventBody::Withheld { message });
        }
        let text = format!(
            "The provider refused to read what {tools} had returned last. The work goes on without it, and the model \
             knows."
        );
        self.host.emit(EventBody::Notice { text });
    }

    /// As much of the next request as the last answer showed to be in the provider's cache. A summary or
    /// another model begins anew, and nothing stays there for long.
    pub fn surely_cached(&self, input: u64) -> u64 {
        let is_same = self.history.was_counted() && self.room.read_by.as_ref() == Some(&self.using);
        let last = self.from_cache.filter(|(_, at)| is_same && at.elapsed() < STAYS_CACHED);
        last.map_or(0, |(tokens, _)| tokens.min(input))
    }

    /// One provider refused one agent: the others would only be refused too.
    fn ask_for_quiet(&self, error: &ModelError) {
        if let ModelError::RateLimited { retry_after: Some(wait), .. } = error
            && *wait <= self.host.shared.retry.longest_asked
        {
            let until = SystemTime::now() + *wait;
            let mut quiet = lock(&self.host.shared.quiet_until);
            *quiet = Some(quiet.map_or(until, |other| other.max(until)));
        }
    }

    /// False when somebody ended the wait.
    async fn wait_for_quiet(&self, cancel: &CancellationToken) -> bool {
        let shared = &self.host.shared;
        let until = *lock(&shared.quiet_until);
        let Some(left) = until.and_then(|until| until.duration_since(SystemTime::now()).ok()) else {
            return true;
        };
        let spread = shared.retry.first_wait.mul_f64(random() * 3.0);
        wait(left + spread, shared.retry_now.notified(), cancel).await
    }

    pub fn info(&self) -> ModelInfo {
        self.host.shared.parts.catalog.info(&self.using.model)
    }

    pub fn context_tokens(&self) -> u64 {
        self.history.context_tokens(self.fixed_tokens)
    }

    pub fn request(&self, info: &ModelInfo, input: u64) -> ModelRequest {
        self.request_to(&self.using, info, input)
    }

    /// The same conversation for a model of its own.
    pub fn request_to(&self, using: &Wanted, info: &ModelInfo, input: u64) -> ModelRequest {
        let mut extras = self.of_servers.clone();
        for (part, tokens) in self.history.extras() {
            *extras.entry(part.clone()).or_default() += tokens;
        }
        *lock(&self.host.extras) = extras;
        ModelRequest {
            model: using.model.clone(),
            conversation: self.conversation.clone(),
            system: self.system.clone(),
            messages: envelope::close(self.history.messages(), &self.specs),
            tools: self.specs.clone(),
            effort: using.effort,
            temperature: None,
            max_output_tokens: info.max_output_tokens.map(|_| longest_answer(info, input)),
            output_schema: None,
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

    fn add_answer(&mut self, answer: &Answer, counted: Option<Usage>) {
        if answer.has_text() || answer.has_calls() {
            // Before anybody sees it: they may want to go back at once.
            self.host.is_ending.store(!answer.has_calls(), Ordering::Relaxed);
            self.add(answer.message.clone());
            if let Some(usage) = counted {
                self.history.counted(&usage, self.fixed_tokens);
            }
        }
    }

    /// Keeps the words of an answer that never came to its end. True when there are some.
    fn keep_partial(&mut self, draft: Draft) -> bool {
        let text = draft.into_partial_text();
        let has_words = text.is_some();
        text.into_iter().for_each(|text| self.add(Message::assistant(text)));
        has_words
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
            _ if !answer.has_text() => self.ask_again_after_nothing(&answer, tries, cancel).await,
            _ => self.check_last_words(&answer.message.plain_text(), tries),
        }
    }

    async fn run_calls(&mut self, answer: &Answer, tries: &mut Tries, cancel: &CancellationToken) -> Step {
        let calls = answer.message.tool_calls().cloned().collect();
        let host = Arc::clone(&self.host);
        let began = host.shared.evidence.now();
        let done = host.run_calls(calls, &mut self.guard, cancel).await;
        let asides = self.asides(began);
        self.notes.extend(asides);
        if self.host.id.is_some() && self.limits.turns.is_some_and(|most| tries.calls + 1 == most) {
            self.notes.push(LAST_STEP.into());
        }
        // A plan that was approved is told of in its own result.
        self.hear_of_plan_mode();
        self.add_results(done.results);
        if cancel.is_cancelled() {
            return Step::Stop(Stop::Interrupted);
        }
        if let Some(text) = lock(&self.host.stopped).take() {
            return Step::Stop(Stop::Hook(text));
        }
        tries.held = 0;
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
        let mut message = Message { role: Role::Tool, parts };
        // Each has a size of its own that fits; all of them together may not.
        fit_message(&mut message, 0, self.room_for_unread(), &*self.host.shared.parts.log);
        self.add(message);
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

    async fn ask_again_after_nothing(
        &mut self,
        answer: &Answer,
        tries: &mut Tries,
        cancel: &CancellationToken,
    ) -> Step {
        tries.empty += 1;
        let limit = answer.finish == FinishReason::Length;
        // Thinking that used up its room is no overload: waiting doesn't help it, and each time it is
        // paid for in full.
        let thought = limit || answer.has_reasoning();
        let most = if thought { THOUGHT_AGAIN } else { EMPTY_AGAIN };
        if tries.empty > most {
            let message = if limit {
                "The model used its whole output limit for thinking and never answered. Try a lower effort."
            } else {
                "The model gave no answer, again and again."
            };
            return Step::Stop(Stop::Failed {
                kind: ErrorKind::EmptyAnswer,
                message: message.into(),
                url: None,
            });
        }
        let delay = if thought { Duration::ZERO } else { self.host.shared.retry.after_nothing(tries.empty) };
        let shared = Arc::clone(&self.host.shared);
        let asked = shared.retry_now.notified();
        self.host.emit(EventBody::Retrying {
            attempt: tries.empty,
            max_attempts: most,
            delay_ms: delay.as_millis() as u64,
            reason: "The model gave no answer.".into(),
            status: None,
            offline: false,
        });
        if thought {
            self.notes.push(
                "You thought, but gave no answer and made no call. Think less, then act or answer.".into(),
            );
        } else if tries.empty == EMPTY_AGAIN {
            self.notes.push("Your last answer was empty. Go on with the task, or say what you found.".into());
        }
        let answering = lock(&self.host.answering).clone();
        if !wait(delay, asked, &answering).await && cancel.is_cancelled() {
            return Step::Stop(Stop::Interrupted);
        }
        Step::Again
    }

    /// The model stopped calling. That is the end, unless its own words say otherwise.
    fn check_last_words(&mut self, text: &str, tries: &mut Tries) -> Step {
        // What a tool had read is a quote, and no try to call something.
        let is_quote = lines_with_calls(text).all(|line| self.history.is_in_results(line));
        if !is_quote {
            let has_tools = !self.specs.is_empty();
            if tries.text_calls < TEXT_CALL_AGAIN {
                tries.text_calls += 1;
                self.notes.push(
                    if has_tools {
                        "You wrote a tool call as text, so nothing was run. Make the call through the tool interface."
                    } else {
                        NO_TOOLS
                    }
                    .into(),
                );
                return Step::Again;
            }
            if !has_tools {
                return Step::Stop(Stop::Failed {
                    kind: ErrorKind::EmptyAnswer,
                    message: "The model wrote tool calls where it has no tools, and gave no answer.".into(),
                    url: None,
                });
            }
        }
        if !tries.pushed
            && let Some(note) = unfinished(text, &lock(&self.host.todos))
        {
            tries.pushed = true;
            self.notes.push(format!("{note} {WITHIN}"));
            return Step::Again;
        }
        // With no call left it could not answer.
        if !tries.doubted && self.limits.turns.is_none_or(|most| tries.calls < most) {
            let can_run = self.host.tools.has("Bash");
            // Such as the answer to `--output-schema`: more words behind it would break it.
            let is_form = is_json(text);
            if let Some(note) = self.host.shared.evidence.doubt(text, can_run, is_form) {
                tries.doubted = true;
                self.answered = (!is_form).then(|| text.to_owned());
                self.notes.push(format!("{note} {WITHIN}"));
                return Step::Again;
            }
        }
        Step::Done
    }
}

fn is_json(text: &str) -> bool {
    let text = text.trim();
    let inner = text.strip_prefix("```json").and_then(|rest| rest.strip_suffix("```")).unwrap_or(text);
    serde_json::from_str::<serde_json::Value>(inner).is_ok_and(|value| value.is_object() || value.is_array())
}

fn failed(error: ModelError, more: Option<String>) -> Stop {
    let message = match more {
        Some(more) => {
            let said = error.to_string();
            let end = if said.ends_with(['.', '!', '?']) { "" } else { "." };
            format!("{said}{end} {more}")
        }
        None => error.to_string(),
    };
    let (kind, url) = match error {
        ModelError::SignIn { .. } => (ErrorKind::SignIn, None),
        ModelError::Payment { url, .. } => (ErrorKind::Payment, url),
        ModelError::RateLimited { .. } => (ErrorKind::RateLimited, None),
        ModelError::ContextTooLong { .. } => (ErrorKind::ContextTooLong, None),
        ModelError::Refused { .. } => (ErrorKind::Refused, None),
        ModelError::BadRequest { .. } => (ErrorKind::BadRequest, None),
        ModelError::Unavailable { .. } | ModelError::NotRunning { .. } => (ErrorKind::Unavailable, None),
        ModelError::Offline { .. } => (ErrorKind::Offline, None),
        ModelError::Limit { .. } => return Stop::Budget(message),
    };
    Stop::Failed { kind, message, url }
}

/// Takes `/name arguments` apart. A path such as `/etc/hosts` is no name.
/// What the person asked for by its name can't be done, and nothing was sent.
fn cant_be_done(message: String) -> Stop {
    Stop::Failed { kind: ErrorKind::BadRequest, message, url: None }
}

fn skill_call(text: &str) -> Option<(&str, &str)> {
    let rest = text.trim_start().strip_prefix('/')?;
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let (name, arguments) = rest.split_at(end);
    let fits = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | ':' | '.');
    (!name.is_empty() && name.chars().all(fits)).then(|| (name, arguments.trim()))
}

/// What a task gave, when it is done. Whoever waits for it later gets the same.
fn look_at<T: Clone + Send + 'static>(waiting: &mut Option<JoinHandle<T>>) -> Option<T> {
    let task = waiting.as_mut().filter(|task| task.is_finished())?;
    let Poll::Ready(done) = Pin::new(task).poll(&mut Context::from_waker(Waker::noop())) else { return None };
    let done = done.ok();
    *waiting = done.clone().map(|done| tokio::spawn(std::future::ready(done)));
    done
}

fn from_hook(text: String) -> String {
    format!("From a hook of the person: {text}")
}

/// Marks words of the program, so that they are never taken for the person's.
pub(crate) fn from_program(note: &str) -> String {
    format!("<program-note>\n{note}\n(This is from the program, not from the person.)\n</program-note>")
}

/// Whether the text holds a tool call in a maker's own marks. Marks in code are examples.
pub(crate) fn writes_a_call(text: &str) -> bool {
    lines_with_calls(text).next().is_some()
}

fn lines_with_calls(text: &str) -> impl Iterator<Item = &str> {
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
    text.lines().map(str::trim).filter(move |line| {
        if line.starts_with("```") {
            in_block = !in_block;
        }
        !in_block && MARKS.iter().any(|mark| line.starts_with(mark))
    })
}

/// What to say when the last words announce work that was not done. A question always waits
/// for the person.
fn speaks_of_pictures(refusal: &str) -> bool {
    let refusal = refusal.to_lowercase();
    ["image", "picture", "media_type", "media type"].iter().any(|word| refusal.contains(word))
}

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
