//! Makes room when a conversation gets too long for its model.
//!
//! First old tool results are cleared, which costs nothing. When that isn't enough the model
//! writes a summary, which takes the place of everything before it. The summary is asked for
//! early, while the work goes on, so nobody waits for it. The person's own words are kept as
//! they are, and the session file keeps everything.

use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use blinkcode_api::ModelError;
use blinkcode_models::{estimate_message, estimate_tokens};
use blinkcode_protocol::{ErrorKind, EventBody, FinishReason, Message, ModelRequest, Part, Role, Usage};
use serde_json::json;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::{
    ModelInfo, RetryPolicy,
    agent::{Agent, NO_TOOLS, Stop, from_program, margin, writes_a_call},
    fit::within,
    hooks::Moment,
    host::{AgentHost, Wanted},
    listen::{Call, Heard},
    lock,
    loop_guard::LoopGuard,
    record::{StartText, skills_in},
    retry::{Failures, Next},
    steps,
    words::carry,
};

const INSTRUCTION: &str = include_str!("summary.md");
/// Results in the newest part of the conversation are never cleared: this share of the limit.
const FRESH_PERCENT: u64 = 20;
/// Clearing is enough when it brings the conversation below this share of the limit.
const ENOUGH_PERCENT: u64 = 60;
/// So far before the limit the summary is asked for, and at most a third of it. Writing one takes
/// a model up to a minute, and one large result must not overtake it.
const AHEAD: u64 = 60_000;
/// The newest part stays beside a summary, so that the model doesn't read again what it was
/// just working on. A small window gives a tenth.
const NEWEST: u64 = 15_000;
/// The room the person's own words may take, as a share of the limit.
const WORDS_PERCENT: u64 = 25;
/// The same for the summary. A model can write a longer one than it was asked for.
const SUMMARY_PERCENT: u64 = 20;
/// The same for the plan, and for the texts of skills.
const PLAN_PERCENT: u64 = 10;
const SKILLS_PERCENT: u64 = 12;
/// An answer shorter than this is of no use, so with less room it can't wait for a summary.
const LEAST_ANSWER: u64 = 8_000;
/// What came in since the model last answered may take this share of what the instructions and
/// tools leave free. The rest is for the record of what was before.
const UNREAD_PERCENT: u64 = 50;
/// How often a summary is asked for again when a provider fails, and how many may fail in a row.
const SUMMARY_TRIES: u32 = 3;
/// When it is full again with the very next call, this often in a row, something fills it each
/// time and nothing gets done. Every few calls is normal for a small window.
const OFTEN: usize = 3;
const AT_ONCE: u64 = 1;

/// When and how a conversation is made smaller.
#[derive(Debug, Clone, PartialEq)]
pub struct Compaction {
    /// Without it, only the person starts it.
    pub auto: bool,
    /// Begin when this much of the context is used. 90 when absent.
    pub at_percent: Option<u64>,
    /// What a summary must keep, in the person's words.
    pub instructions: Option<String>,
}

impl Default for Compaction {
    fn default() -> Self {
        Self { auto: true, at_percent: None, instructions: None }
    }
}

impl Compaction {
    /// The size at which it begins.
    pub(crate) fn limit(&self, info: &ModelInfo) -> u64 {
        let share = info.context_window * self.at_percent.unwrap_or(90).clamp(10, 95) / 100;
        share.min(info.compact_at.unwrap_or(u64::MAX)).min(most(info))
    }
}

/// The most a request may hold, so that an answer still has room.
fn most(info: &ModelInfo) -> u64 {
    let window = info.context_window;
    let answer = info.max_output_tokens.map_or(8_000, u64::from).min(20_000).min(window / 4);
    window.saturating_sub(answer + margin(window)).max(1)
}

/// How much of what comes in at once stays, in tokens as we guess them.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Fit {
    /// Up to here nothing is lost.
    pub whole: u64,
    /// What loses something is made this long. That is less, so that the window isn't full at
    /// once and the next step has room.
    pub shortened: u64,
}

/// What an agent remembers about making room.
#[derive(Default)]
pub(crate) struct Room {
    job: Option<Job>,
    /// How many summaries in a row could not be had. After a few, none is paid for any more.
    failures: u32,
    /// The size at which it last failed. It is not tried again before the size has grown.
    failed_at: Option<u64>,
    /// At which model calls it happened.
    at_calls: Vec<u64>,
    pub calls: u64,
    last_summary: String,
    /// Who has read the conversation as it is, and has it in the cache.
    pub read_by: Option<Wanted>,
    /// How much the last answer had when it was cut, with everything before it.
    cut_at: Option<u64>,
    /// What the person wanted in a summary when there was nothing to summarise.
    wishes: Vec<String>,
}

impl Room {
    /// What did not work with one model may work with another.
    pub fn other_model(&mut self) {
        (self.failures, self.failed_at) = (0, None);
    }

    /// How often it was made with hardly a call in between, up to now.
    fn in_a_row(&self) -> usize {
        1 + self.at_calls.windows(2).rev().take_while(|pair| pair[1] - pair[0] <= AT_ONCE).count()
    }
}

/// Why the conversation has to get smaller.
pub(crate) enum Why {
    /// It reached the limit.
    Full,
    /// The provider refused it, so it is longer than we think.
    Refused,
    /// The person wants a summary, with these wishes.
    Asked(Option<String>),
}

impl Why {
    /// Wishes that wait together get one summary. Each would cost as much as all.
    pub fn asked(wishes: Vec<Option<String>>) -> Self {
        let words: Vec<String> = wishes.into_iter().flatten().collect();
        Self::Asked((!words.is_empty()).then(|| words.join("\n")))
    }
}

/// A summary that is being written.
struct Job {
    /// It covers this many messages from the start.
    upto: usize,
    task: JoinHandle<Result<String, String>>,
}

impl Job {
    async fn end(&mut self, cancel: &CancellationToken) -> Result<Result<String, String>, Stop> {
        tokio::select! {
            biased;
            () = cancel.cancelled() => Err(Stop::Interrupted),
            written = &mut self.task => Ok(written.unwrap_or_else(|_| Err("it stopped by itself".into()))),
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Agent {
    /// There is nothing to summarise, because nothing was said or because it has just been done.
    /// What the person wants kept counts for the next summary.
    pub(crate) fn keep_for_later(&mut self, wishes: Vec<Option<String>>) {
        let words: Vec<String> = wishes.into_iter().flatten().collect();
        let mut text = String::from("There is nothing to summarise yet.");
        if !words.is_empty() {
            text.push_str(&format!(" The next summary will keep this in mind: {}", words.join("; ")));
        }
        self.room.wishes.extend(words);
        self.host.emit(EventBody::Notice { text });
    }

    /// Called before every model call.
    pub(crate) async fn make_room(&mut self, cancel: &CancellationToken) -> Result<(), Stop> {
        self.room.calls += 1;
        let info = self.info();
        let mut used = self.context_tokens();
        if self.history.is_only_the_person() && used + margin(info.context_window) > info.context_window {
            // It fitted another model, or it comes from an older session.
            self.fit_what_is_unread(&info);
            used = self.context_tokens();
        }
        if self.history.is_only_the_person() && used + margin(info.context_window) > info.context_window {
            return Err(too_long(format!(
                "Your message is about {used} tokens long, and this model can read {} at once. Save the text as a \
                 file and name the file in your message.",
                info.context_window
            )));
        }
        let limit = self.compaction.limit(&info);
        let nothing_to_do = self.history.is_only_the_person() || used < limit - AHEAD.min(limit / 3);
        if !self.compaction.auto || nothing_to_do {
            return Ok(());
        }
        let has_past = !self.history.is_only_the_person_upto(self.history.unread_from());
        let is_tight = self.history.tokens_at_most(self.fixed_tokens, info.tokens_at_most) > most(&info);
        if !has_past && used <= most(&info) {
            // All of it is new to the model, and it fits.
            return Ok(());
        }
        if used < limit && !is_tight {
            let may_work = self.room.failures < SUMMARY_TRIES;
            if self.room.job.is_none() && may_work && !self.clearing_is_enough(limit, used) {
                self.room.job = Some(self.start_summary(&info, &Why::Full));
            }
            return Ok(());
        }
        if self.room.failed_at.is_some_and(|size| used < size + size / 20)
            && used + margin(info.context_window) < info.context_window
        {
            return Ok(());
        }
        self.shrink(Why::Full, cancel).await
    }

    /// Makes the conversation smaller now. On an error it is as it was.
    pub(crate) async fn shrink(&mut self, mut why: Why, cancel: &CancellationToken) -> Result<(), Stop> {
        let trigger = if matches!(why, Why::Asked(_)) { "manual" } else { "auto" };
        let wishes = if let Why::Asked(wishes) = &why { wishes.clone() } else { None };
        let fields = json!({"trigger": trigger, "custom_instructions": wishes});
        let said = self.host.hooks(Moment::new("PreCompact", trigger, fields), cancel).await;
        if let Some(reason) = said.block {
            self.host.emit(EventBody::CompactionFailed { reason: format!("a hook said no: {reason}") });
            self.room.failed_at = Some(self.context_tokens());
            return Ok(());
        }
        if !said.context.is_empty() {
            let all = wishes.into_iter().chain(said.context).collect::<Vec<_>>().join("\n");
            why = Why::Asked(Some(all));
        }
        let info = self.info();
        let limit = self.compaction.limit(&info);
        let before = self.context_tokens();
        self.host.emit(EventBody::CompactionStarted);
        if matches!(why, Why::Full)
            && self.larger_reader(&info).is_none()
            // One that is written is paid for, and says more than what clearing leaves.
            && self.room.job.is_none()
            && self.clearing_is_enough(limit, before)
        {
            self.clear(limit, before);
        } else if !matches!(why, Why::Asked(_)) && self.history.is_only_the_person_upto(self.upto(&why)) {
            // Nothing before it could be summarised, so what has not been read is what is too long.
            self.begin_anew(&info, 0, String::new(), before).await;
        } else if let Err(reason) = self.summarise(&info, &why, before, cancel).await? {
            let answer = LEAST_ANSWER.min(info.context_window / 8);
            let has_room = before + answer + margin(info.context_window) < info.context_window;
            if has_room && !matches!(why, Why::Refused) {
                // It may work later, and a summary of the model is worth more than our list.
                self.host.emit(EventBody::CompactionFailed { reason });
                self.room.failed_at = Some(before);
                return Ok(());
            }
            self.write_it_down_ourselves(&info, &reason, before).await;
        }
        self.room.failed_at = None;
        let fields = json!({"trigger": trigger, "compact_summary": self.room.last_summary});
        self.host.hooks_aside("PostCompact", trigger.into(), fields);
        if self.host.shared.hooks.has("SessionStart") {
            self.start_hooks = Some(Self::session_start(&self.host, "compact"));
        }
        self.check_that_it_helped()
    }

    fn check_that_it_helped(&mut self) -> Result<(), Stop> {
        let used = self.context_tokens();
        self.room.at_calls.push(self.room.calls);
        let in_a_row = self.room.in_a_row();
        let limit = most(&self.info());
        if used <= limit && in_a_row < OFTEN {
            return Ok(());
        }
        self.room.at_calls.clear();
        let what = self.history.largest().unwrap_or_else(|| "the instructions and tools".into());
        Err(too_long(if used > limit {
            format!(
                "Even in its shortest form the conversation takes {used} of {limit} tokens. The largest part is {what}."
            )
        } else {
            format!(
                "The context was full again right after making room, {in_a_row} times in a row. The largest part is {what}. Ask for a smaller piece of it."
            )
        }))
    }

    fn clearing_is_enough(&self, limit: u64, used: u64) -> bool {
        let upto = self.history.older_than(limit * FRESH_PERCENT / 100);
        used.saturating_sub(self.history.clearable_tokens(upto)) <= limit * ENOUGH_PERCENT / 100
    }

    fn clear(&mut self, limit: u64, before: u64) {
        let upto = self.history.older_than(limit * FRESH_PERCENT / 100);
        self.history.clear_before(upto, &*self.host.shared.parts.log);
        self.guard = LoopGuard::default();
        self.host.emit(EventBody::Compacted {
            before_tokens: before,
            after_tokens: self.context_tokens(),
            summary: String::new(),
            start: None,
            kept_from: None,
            // Messages of an earlier run have no number here; what follows them does.
            cleared_before: self.history.number_from(upto).or(Some(u64::MAX)),
        });
    }

    /// The outer error is a stop of the turn, the inner one a summary that did not work out.
    async fn summarise(
        &mut self,
        info: &ModelInfo,
        why: &Why,
        before: u64,
        cancel: &CancellationToken,
    ) -> Result<Result<(), String>, Stop> {
        // One that was begun early covers what was there then. A lot can have come since.
        let frees_enough = |job: &Job| {
            matches!(why, Why::Full)
                && self.history.tokens_from(job.upto) <= self.compaction.limit(info) * ENOUGH_PERCENT / 100
        };
        let ready = self.room.job.take().filter(frees_enough);
        if self.room.failures >= SUMMARY_TRIES && !matches!(why, Why::Asked(_)) {
            return Ok(Err(format!("it failed {} times in a row", self.room.failures)));
        }
        let mut job = ready.unwrap_or_else(|| self.start_summary(info, why));
        let mut written = job.end(cancel).await?;
        if written.is_err() && self.larger_reader(info).is_some() {
            // Its provider may be the reason for the change. The new model reads what it can.
            self.room.read_by = None;
            job = self.start_summary(info, why);
            written = job.end(cancel).await?;
        }
        let summary = match written {
            Ok(summary) => summary,
            Err(reason) => {
                self.room.failures += 1;
                return Ok(Err(reason));
            }
        };
        self.room.failures = 0;
        self.begin_anew(info, job.upto, summary, before).await;
        Ok(Ok(()))
    }

    /// No summary can be had, and there is no room to go on without one. A session never ends
    /// for that: the program lists what was done, and everything it carries itself is there.
    async fn write_it_down_ourselves(&mut self, info: &ModelInfo, reason: &str, before: u64) {
        let room = self.compaction.limit(info) * SUMMARY_PERCENT / 100;
        let earlier = self.history.earlier_summary();
        let summary = steps::written_down(&self.history.messages(), earlier.as_deref(), room);
        let text = format!(
            "No summary could be written: {reason}. The window is full, so the program listed the last steps instead. \
             Your words, the plan, the to-do list and the changed files are kept, and the session file has everything."
        );
        self.host.emit(EventBody::Notice { text });
        self.begin_anew(info, self.history.unread_from(), summary, before).await;
    }

    /// The model that read the conversation last, when the present one is too small for it.
    fn larger_reader(&self, info: &ModelInfo) -> Option<(Wanted, ModelInfo)> {
        let reader = self.room.read_by.as_ref().filter(|reader| reader.model != self.using.model)?;
        let its = self.host.shared.parts.catalog.info(&reader.model);
        (its.context_window > info.context_window && self.context_tokens() > most(info))
            .then(|| (reader.clone(), its))
    }

    /// How much of the conversation a summary replaces. The newest part stays, and in any case
    /// what the model has not read yet: it asked for these results, and would only ask again.
    fn upto(&self, why: &Why) -> usize {
        let newest = NEWEST.min(self.compaction.limit(&self.info()) / 10);
        let (newest, most) = match why {
            // Somebody who asks for it early wants to see it shrink.
            Why::Asked(_) => (newest.min(self.context_tokens() / 4), self.history.len()),
            Why::Full | Why::Refused => (newest, self.history.unread_from()),
        };
        let upto = self.history.newest_from(newest).min(most);
        // Their words alone are no work that could be summarised.
        if self.history.is_only_the_person_upto(upto) { most } else { upto }
    }

    /// A provider refused a length without saying what it takes, or named a window that others
    /// (a setting, a gateway in between) say is larger. One real step down is better than many
    /// small ones that are all refused. What is far below the window may be refused for another
    /// reason, so that counts only when it happens `again`.
    ///
    /// Says whether the window is smaller now, so that a shorter request can do what this one
    /// could not.
    pub(crate) fn learn_from_refusal(&self, before: &ModelInfo, asked_for: u64, again: bool) -> bool {
        let is_near = asked_for * 3 >= before.context_window;
        if self.info().context_window == before.context_window && (is_near || again) {
            let window = before.context_window.min(asked_for) * 3 / 4;
            self.host.shared.parts.catalog.learn_window(&self.using.model, window);
        }
        self.info().context_window < before.context_window
    }

    /// Some servers refuse nothing and stop where their window ends. Two answers in a row that
    /// were cut at the same total size show where that is. With a limit for the answer alone the
    /// second one would have come further.
    pub(crate) fn see_where_the_window_ends(&mut self, reason: FinishReason, usage: Option<Usage>) {
        let cut_at = usage.filter(|_| reason == FinishReason::Length).map(|usage| usage.context());
        if let (Some(first), Some(second)) = (self.room.cut_at, cut_at)
            && first.abs_diff(second) <= second / 50
            && (self.info().context_window / 4..self.info().context_window).contains(&second)
        {
            self.host.shared.parts.catalog.learn_window(&self.using.model, second);
        }
        self.room.cut_at = cut_at;
    }

    /// The bytes one result may have. In a large window the tools' own limits are lower.
    pub(crate) fn set_room_for_results(&self) {
        let most = most(&self.info());
        let opening = self.opening.as_deref().map_or(0, estimate_tokens);
        let free = most.saturating_sub(self.fixed_tokens + opening).max(most / 4);
        // Six of them fit beside each other, and a token has three bytes or more.
        let bytes = usize::try_from(free / 6 * 3).unwrap_or(usize::MAX / 2);
        self.host.room_for_result.store(bytes, Ordering::Relaxed);
    }

    /// The room for everything that comes in at once.
    pub(crate) fn room_for_unread(&self) -> Fit {
        let most = most(&self.info());
        let opening = self.opening.as_deref().map_or(0, estimate_tokens);
        let free = most.saturating_sub(self.fixed_tokens + opening).max(most / 4);
        let used = self.context_tokens() + if self.history.is_empty() { opening } else { 0 };
        self.room_beside(used, free)
    }

    fn room_beside(&self, used: u64, free: u64) -> Fit {
        let left = most(&self.info()).saturating_sub(used);
        let share = free * UNREAD_PERCENT / 100;
        Fit {
            whole: self.history.in_our_count(left.max(share)),
            shortened: self.history.in_our_count(share.min(left.max(share / 2))),
        }
    }

    /// Puts the record in place of the first `upto` messages.
    async fn begin_anew(&mut self, info: &ModelInfo, upto: usize, summary: String, before: u64) {
        let (mut upto, mut part) = (upto, 1);
        while upto > 0 {
            self.replace(info, upto, &summary, before, part).await;
            if self.context_tokens() <= most(info) || part >= 4 {
                break;
            }
            // Only in a tiny window: once more without the newest part, and with half of the room.
            (upto, part) = (self.history.unread_from().max(1), part * 2);
        }
        self.fit_what_is_unread(info);
    }

    fn fit_what_is_unread(&mut self, info: &ModelInfo) {
        let unread = self.history.tokens_from(self.history.unread_from());
        let others = self.context_tokens().saturating_sub(unread);
        let left = most(info).saturating_sub(others);
        if unread > left {
            // It loses something anyway, so it leaves room for the next steps too.
            let room = left.min((most(info) * UNREAD_PERCENT / 100).max(left / 2));
            self.history.fit_unread(room, self.opening.as_deref(), &*self.host.shared.parts.log);
        }
    }

    /// The record gets one `part` of the room that is planned for it.
    async fn replace(&mut self, info: &ModelInfo, upto: usize, summary: &str, before: u64, part: u64) {
        let in_the_middle = !self.history.ends_with_answer();
        let limit = self.compaction.limit(info) / part;
        let summary = within(summary, limit * SUMMARY_PERCENT / 100);
        // Those in the messages that stay are there anyway.
        let before_upto = self.words.len().saturating_sub(self.history.words_from(upto));
        let words = &self.words[..before_upto];
        let carried = carry(words, &self.rules, limit * WORDS_PERCENT / 100, &*self.host.shared.parts.log);
        if carried.rules_left_out > 0 {
            let text = format!(
                "{} of your rules have no room in the window of this model. It is told to read them in a file.",
                carried.rules_left_out
            );
            self.host.emit(EventBody::Notice { text });
        }
        let background = lock(&self.host.background).clone();
        self.renew_opening().await;
        let plan = lock(&self.host.shared.plan).clone().filter(|_| self.host.id.is_none());
        let start = StartText {
            opening: self.opening.as_deref().unwrap_or_default(),
            skills: skills_in(&self.history.messages()[..upto], limit * SKILLS_PERCENT / 100),
            files: self.changed_files().await,
            carried: &carried,
            summary: &summary,
            plan: plan.map(|plan| within(&plan, limit * PLAN_PERCENT / 100)),
            todos: &lock(&self.host.todos).clone(),
            background: background.iter().map(|(id, title)| format!("{id}: {title}")).collect(),
            in_the_middle,
        }
        .write();
        let kept_from = self.history.number_from(upto);
        self.history.replace_start(upto, Message::user(start.clone()));
        self.rules = carried.rules;
        // What it would call a repetition may be gone.
        self.guard = LoopGuard::default();
        self.room.last_summary.clone_from(&summary);
        self.room.wishes.clear();
        // What was said about plan mode is gone with the rest, so it is said again.
        self.is_planning = false;
        self.host.emit(EventBody::Compacted {
            before_tokens: before,
            after_tokens: self.context_tokens(),
            summary,
            start: Some(start),
            kept_from,
            cleared_before: None,
        });
    }

    /// Asks for a summary of everything so far. The request begins like the last one, so most
    /// of it comes from the provider's cache.
    ///
    /// A conversation that is too long for a new model is summarised by the one that has read it:
    /// it still can, nothing is lost unread, and most of it is in its cache.
    fn start_summary(&self, info: &ModelInfo, why: &Why) -> Job {
        let (using, info) = &self.larger_reader(info).unwrap_or_else(|| (self.using.clone(), info.clone()));
        let mut request = self.request_to(using, info, self.context_tokens());
        let asked = if let Why::Asked(wishes) = why { wishes.as_deref() } else { None };
        // What the settings want kept holds beside what is asked for just now.
        let all =
            self.compaction.instructions.iter().chain(&self.room.wishes).map(String::as_str).chain(asked);
        let wishes = all.map(str::trim).filter(|wish| !wish.is_empty()).collect::<Vec<_>>().join("\n");
        let mut text = INSTRUCTION.trim().to_owned();
        if !wishes.is_empty() {
            text.push_str(&format!("\n\nThe person asks for this in the summary: {wishes}"));
        }
        // What was refused at one size is not sent again at the same size.
        let window = match why {
            Why::Refused => self.context_tokens().min(info.context_window) * 3 / 4,
            Why::Full | Why::Asked(_) => info.context_window,
        };
        let room = window.saturating_sub(self.fixed_tokens + estimate_tokens(&text) + 2 * margin(window));
        fit(&mut request.messages, room);
        request.messages.push(Arc::new(Message::user(text)));
        let host = Arc::clone(&self.host);
        let (info, input) = (info.clone(), self.context_tokens().min(info.context_window));
        let task = tokio::spawn(async move { ask_beside(&host, &info, request, input).await });
        Job { upto: self.upto(why), task }
    }
}

fn too_long(message: String) -> Stop {
    Stop::Failed { kind: ErrorKind::ContextTooLong, message, url: None }
}

/// One answer in words, for something that is not part of the conversation.
pub(crate) async fn ask_beside(
    host: &AgentHost,
    info: &ModelInfo,
    mut request: ModelRequest,
    input: u64,
) -> Result<String, String> {
    let attempts = host.shared.retry.attempts.min(SUMMARY_TRIES);
    // The work goes on without a summary, so nobody waits long for one.
    let policy = RetryPolicy { attempts, at_least: Duration::ZERO, ..host.shared.retry };
    // It ends when the job is dropped.
    let never = CancellationToken::new();
    let mut failures = Failures::default();
    let mut without_text = 0;
    loop {
        let reservation = host.purses.reserve(info, input, input * 9 / 10).await?;
        let call = Call { host, info, input, live: false };
        let error = match call.make(request.clone(), reservation, &never).await {
            Heard::Finished { draft, reason, .. } => {
                let answer = draft.finish(reason);
                // A call in it is never run, also one written as text, and half a summary would lose
                // the other half.
                let words = answer.message.plain_text();
                let is_call = answer.has_calls() || writes_a_call(&words);
                if answer.has_text() && !is_call && reason == FinishReason::Stop {
                    return Ok(words.trim().to_owned());
                }
                if is_call && let Some(last) = request.messages.last_mut() {
                    Arc::make_mut(last).parts.push(Part::Text { text: from_program(NO_TOOLS) });
                }
                without_text += 1;
                if without_text == 2 {
                    return Err("the model gave no answer in words".into());
                }
                continue;
            }
            Heard::Interrupted(_) => return Err("it was interrupted".into()),
            Heard::Failed { error, lasted, lost_usd, .. } => {
                match failures.next(&policy, &error, lasted, lost_usd) {
                    Next::Wait(delay) => {
                        tokio::time::sleep(delay).await;
                        continue;
                    }
                    Next::GiveUp(_) => error,
                }
            }
        };
        return Err(match error {
            ModelError::ContextTooLong { .. } => "it doesn't fit into one request any more".into(),
            error => error.to_string(),
        });
    }
}

/// Shortens a copy of the conversation until a model with a small window can read it: first
/// the results go, then the oldest messages.
fn fit(messages: &mut Vec<Arc<Message>>, room: u64) {
    // Each message is counted once: a session can have ten thousand of them.
    let mut sizes: Vec<u64> = messages.iter().map(|message| estimate_message(message)).collect();
    let mut left: u64 = sizes.iter().sum();
    if left <= room {
        return;
    }
    let results = messages.iter_mut().zip(&mut sizes).filter(|(message, _)| message.role == Role::Tool);
    for (message, size) in results {
        // Only the one who writes the summary reads this copy.
        Arc::make_mut(message).clear_results(None, &mut |_| None);
        left -= *size;
        *size = estimate_message(message);
        left += *size;
    }
    let mut cut = 0;
    while cut + 1 < messages.len() && left > room {
        left -= sizes[cut];
        cut += 1;
        // A result must not stand without its call.
        while messages.get(cut).is_some_and(|message| message.role == Role::Tool) {
            left -= sizes[cut];
            cut += 1;
        }
    }
    messages.drain(..cut);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(window: u64, output: u32) -> ModelInfo {
        ModelInfo { context_window: window, max_output_tokens: Some(output), ..ModelInfo::default() }
    }

    /// MODEL-191, MODEL-209
    #[test]
    fn it_begins_with_room_for_an_answer() {
        let normal = Compaction::default();
        assert_eq!(normal.limit(&info(1_000_000, 128_000)), 900_000);
        assert_eq!(normal.limit(&info(200_000, 32_000)), 178_000);
        assert_eq!(normal.limit(&info(32_000, 8_000)), 22_000);
        let model = ModelInfo { compact_at: Some(786_432), ..info(1_048_576, 131_072) };
        assert_eq!(normal.limit(&model), 786_432);
        assert_eq!(Compaction { at_percent: Some(50), ..normal }.limit(&model), 524_288);
    }

    /// MODEL-196
    #[test]
    fn a_conversation_is_cut_to_what_a_small_model_can_read() {
        let result = |id: &str| {
            let result = blinkcode_protocol::ToolResult::ok(id, "word ".repeat(4_000));
            Arc::new(Message { role: Role::Tool, parts: vec![Part::ToolResult(result)] })
        };
        let mut messages = vec![Arc::new(Message::user("task")), result("a"), result("b")];
        fit(&mut messages, 1_000);
        assert_eq!(messages.len(), 3, "clearing results was enough");
        let mut messages: Vec<_> =
            (0..20).flat_map(|_| [Arc::new(Message::assistant("word ".repeat(200))), result("a")]).collect();
        fit(&mut messages, 1_000);
        assert!(messages.len() < 12 && messages[0].role != Role::Tool);
    }
}
