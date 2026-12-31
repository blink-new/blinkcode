//! In the mode `auto` a judge answers in place of the person. This is the way there and back:
//! what it is told, what it may cost, and what follows from its answer.

use std::{
    collections::VecDeque,
    sync::{Arc, Weak},
};

use blinkcode_api::Confinement;
use blinkcode_models::estimate_tokens;
use blinkcode_protocol::{
    Access, AnsweredBy, Decision, EventBody, JudgeRuling, Masker, Message, Part, PermissionMode, ToolCall,
    Usage, cut::is_cut,
};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::{
    CallToJudge, ModelInfo, Price, Ruling, Verdict,
    crew::TASK,
    host::{AgentHost, Input, PermissionQuestion},
    lock,
};

/// So many calls before this one are told whole. The others are counted.
const MOST_CALLS: usize = 40;
/// The questions and the rules the models read beside the call, in tokens.
const RULES: u64 = 5_000;

/// The calls of one agent that really ran.
#[derive(Debug, Default)]
pub(crate) struct Ran {
    last: VecDeque<(String, Value)>,
    in_all: u64,
}

impl Ran {
    pub fn add(&mut self, tool: &str, input: &Value) {
        self.in_all += 1;
        self.last.push_back((tool.to_owned(), input.clone()));
        if self.last.len() > MOST_CALLS {
            self.last.pop_front();
        }
    }

    /// Those of an earlier conversation. One with an error may have run or not, so it isn't told.
    pub fn take_from(&mut self, messages: &[Arc<Message>]) {
        *self = Self::default();
        let results = messages.iter().flat_map(|message| &message.parts).filter_map(|part| match part {
            Part::ToolResult(result) if !result.is_error => Some(result.call_id.as_str()),
            _ => None,
        });
        let good: std::collections::HashSet<&str> = results.collect();
        for call in messages.iter().flat_map(|message| message.tool_calls()) {
            if good.contains(call.id.as_str())
                && let Ok(input) = serde_json::from_str(&call.arguments)
            {
                self.add(&call.name, &input);
            }
        }
    }
}

/// What follows for a call.
pub(crate) enum Judged {
    Runs,
    /// Why, for the agent, and the number of the event that says so.
    Stopped(String, u64),
    /// Why the person is asked after all.
    Unsure(String),
    /// The same, because it said no again and again.
    TooOften(String),
}

/// So many stopped calls are kept for the person to look at.
const MOST_KEPT: usize = 50;
/// And so many different ones are in the list they choose from.
const MOST_LISTED: usize = 10;

/// A call that didn't run because the judge stopped it. What a rule, the company or the sandbox
/// refuses never gets to the judge, so it is none of these.
#[derive(Debug, Clone, PartialEq)]
pub struct StoppedCall {
    /// The number of the event that says so.
    pub event: u64,
    pub call: ToolCall,
    pub access: Access,
    /// What the judge had against it.
    pub why: String,
}

/// What the judge stopped in this session, and what the person lets run all the same.
#[derive(Default)]
pub(crate) struct Held {
    stopped: VecDeque<Kept>,
    may_run: Vec<(String, Verdict)>,
}

pub(crate) struct Kept {
    /// The number of the event that says so.
    pub event: u64,
    pub call: ToolCall,
    pub input: Value,
    pub access: Access,
    pub why: String,
    /// The tool and its arguments, letter by letter.
    pub same: String,
    /// The question it was. A yes is for exactly that: what was known, and what it would open.
    pub question: Verdict,
    pub agent: Weak<AgentHost>,
}

const NOT_THERE: &str = "That call is not in the list of what was stopped any more.";

impl Held {
    pub fn add(&mut self, kept: Kept) {
        self.stopped.push_back(kept);
        if self.stopped.len() > MOST_KEPT {
            self.stopped.pop_front();
        }
    }

    /// The newest first, and each call only once, however often it was stopped.
    pub fn latest(&self) -> Vec<StoppedCall> {
        let mut seen: Vec<&str> = Vec::new();
        let mut found = Vec::new();
        for kept in self.stopped.iter().rev() {
            if seen.contains(&&*kept.same) || found.len() == MOST_LISTED {
                continue;
            }
            seen.push(&kept.same);
            let (call, access, why) = (kept.call.clone(), kept.access.clone(), kept.why.clone());
            found.push(StoppedCall { event: kept.event, call, access, why });
        }
        found
    }

    /// Whether the person said yes to this call. It counts once.
    pub fn may_run(&mut self, same: &str, question: &Verdict) -> bool {
        let known = self.may_run.iter().position(|(call, yes)| call == same && yes.asks_the_same(question));
        known.map(|at| self.may_run.swap_remove(at)).is_some()
    }
}

/// What one call to each of them costs, as one model.
fn together(models: &[ModelInfo]) -> ModelInfo {
    let sum = |sum: Option<Price>, info: &ModelInfo| {
        let (sum, price) = (sum?, info.price?);
        Some(Price {
            input: sum.input + price.input,
            cached_input: sum.cached_input + price.cached_input,
            output: sum.output + price.output,
        })
    };
    let nothing = Some(Price { input: 0.0, cached_input: 0.0, output: 0.0 });
    ModelInfo { price: models.iter().fold(nothing, sum), ..models.first().cloned().unwrap_or_default() }
}

impl AgentHost {
    /// Asks the person about a call that the judge stopped, with all of it to see. Looking at it lets
    /// nothing run: only the yes to this question does.
    pub(crate) async fn ask_again(self: Arc<Self>, event: Option<u64>) {
        let found = {
            let held = lock(&self.shared.held);
            let is_it = |kept: &&Kept| event.is_none_or(|event| kept.event == event);
            held.stopped.iter().rev().find(is_it).map(|kept| {
                let destructive = matches!(kept.question, Verdict::Ask { destructive: true, .. });
                let of = (kept.call.clone(), kept.input.clone(), kept.access.clone());
                (kept.event, of, kept.why.clone(), destructive, kept.agent.upgrade())
            })
        };
        let Some((event, (call, input, access), why, destructive, agent)) = found else {
            let nothing = "The judge has stopped no call in this session.";
            let text = if event.is_some() { NOT_THERE } else { nothing };
            return self.emit(EventBody::Notice { text: text.into() });
        };
        let question = PermissionQuestion {
            call: &call,
            input: &input,
            access: &access,
            reason: format!("The judge stopped it: {why} A yes lets exactly this call run once."),
            // A rule for always would let other calls run too.
            suggested_rule: None,
            destructive,
        };
        let agent = agent.unwrap_or_else(|| Arc::clone(&self));
        let answered = self.shared.ask_permission(&agent, question, &CancellationToken::new()).await;
        if answered.is_some_and(|answered| !matches!(answered.decision, Decision::Deny { .. })) {
            self.let_run(event);
        }
    }

    /// The person lets a stopped call run once. Its agent has to make it again, because by now the
    /// work may be past it.
    pub(crate) fn let_run(&self, event: u64) {
        let mut held = lock(&self.shared.held);
        let at = held.stopped.iter().position(|kept| kept.event == event);
        let Some(Kept { call, same, question, agent, .. }) = at.and_then(|at| held.stopped.remove(at)) else {
            drop(held);
            self.emit(EventBody::Notice { text: NOT_THERE.into() });
            return;
        };
        held.may_run.push((same, question));
        drop(held);
        let note = format!(
            "The person lets this call run once, though it was stopped: {} {}. If you still need it, make exactly \
             the same call again.",
            call.name, call.arguments
        );
        // One whose agent is done goes to the main one, which can do it itself.
        let agent = agent.upgrade();
        agent.as_deref().unwrap_or(self).deliver(Input::Note(note));
    }

    /// The task of an agent is judged before it starts, though it needs no permission.
    pub(crate) fn judged_too(&self, call: &ToolCall, verdict: Verdict) -> Verdict {
        let is_task = call.name == TASK && self.mode() == PermissionMode::Auto;
        let can_judge = || self.shared.parts.judge.as_ref().is_some_and(|judge| !judge.models().is_empty());
        match verdict {
            Verdict::Allow { confinement, .. } if is_task && can_judge() => Verdict::Ask {
                reason: "It gives this task to another agent.".into(),
                suggested_rule: None,
                destructive: false,
                answered_by: AnsweredBy::Judge,
                facts: json!({"why": "It gives this task to another agent.", "does": []}),
                confinement,
            },
            verdict => verdict,
        }
    }

    /// Asks the judge. `None` when the turn was cancelled meanwhile.
    pub(crate) async fn judged(
        &self,
        question: &PermissionQuestion<'_>,
        (facts, confinement): (Value, Confinement),
        cancel: &CancellationToken,
    ) -> Option<Judged> {
        let Some(judge) = &self.shared.parts.judge else {
            return Some(Judged::Unsure("There is no judge in this session.".into()));
        };
        let case = match self.case(question, facts, confinement) {
            Ok(case) => case,
            Err(why) => return Some(self.unsure(question.call, why)),
        };
        let models = judge.models();
        let input = RULES + case.tokens();
        let infos: Vec<ModelInfo> =
            models.iter().map(|model| self.shared.parts.catalog.info(model)).collect();
        let all = together(&infos);
        // Every model is reckoned with, though the second one is seldom asked. And in one sum: who holds
        // the money for one and waits for that of the other can wait for ever.
        let reserved = tokio::select! {
            biased;
            () = cancel.cancelled() => return None,
            reserved = self.purses.reserve(&all, input, 0) => reserved,
        };
        let aside = match reserved {
            Ok(aside) => aside,
            Err(why) => return Some(self.unsure(question.call, why)),
        };
        let answer = tokio::select! {
            biased;
            () = cancel.cancelled() => None,
            answer = judge.judge(&case) => Some(answer),
        };
        // Nobody waits any longer, but the first one was asked and costs what it was sent.
        let paid = answer.as_ref().map_or_else(
            || {
                models
                    .first()
                    .map(|model| (model.clone(), Usage { input, ..Usage::default() }, None))
                    .into_iter()
                    .collect()
            },
            |answer| answer.paid.clone(),
        );
        // The settings can have named another one in this very moment, so each is looked up by its name.
        let infos: Vec<ModelInfo> =
            paid.iter().map(|(model, ..)| self.shared.parts.catalog.info(model)).collect();
        let calls: Vec<_> = paid
            .iter()
            .zip(&infos)
            .map(|((_, usage, reported), info)| (*usage, *reported, info.price))
            .collect();
        let (costs, news) = aside.settle_all(&calls);
        for (((model, usage, _), info), cost) in paid.into_iter().zip(infos).zip(costs) {
            let context_window = info.context_window;
            self.emit(EventBody::UsageUpdated { model, usage, cost, context_window, judges: true });
        }
        news.into_iter().for_each(|text| self.emit(EventBody::Notice { text }));
        Some(self.follows(question.call, answer?.ruling))
    }

    /// Everything the judge may know. The words of the agent and what tools returned aren't in it.
    fn case(
        &self,
        question: &PermissionQuestion<'_>,
        facts: Value,
        confinement: Confinement,
    ) -> Result<CallToJudge, String> {
        let masker = &self.shared.masker;
        let told = question.input.to_string();
        if masker.mask(&told) != told {
            return Err("A key of this session stands in it, and nobody else may see that.".into());
        }
        let masked = |text: &String| masker.mask(text).into_owned();
        let person: Vec<String> = lock(&self.main().words).iter().map(masked).collect();
        if person.iter().any(|text| is_cut(text)) {
            return Err("A part of what you wrote in this session is not at hand any more.".into());
        }
        let ran = lock(&self.ran);
        Ok(CallToJudge {
            tool: question.call.name.clone(),
            input: question.input.clone(),
            access: question.access.clone(),
            cwd: self.place.cwd.clone(),
            facts,
            confinement,
            person,
            task: self
                .id
                .is_some()
                .then(|| masked(&lock(&self.words).join("\n\n")))
                .filter(|task| !task.is_empty()),
            skipped: ran.in_all - ran.last.len() as u64,
            before: ran
                .last
                .iter()
                .map(|(tool, input)| (tool.clone(), without_keys(input, masker)))
                .collect(),
        })
    }

    /// Counts what was stopped, and says when it is time for a person to look.
    fn follows(&self, call: &ToolCall, ruling: Ruling) -> Judged {
        match ruling {
            Ruling::Run => {
                lock(&self.stops).ran();
                self.tell(call, JudgeRuling::Ran, String::new());
                Judged::Runs
            }
            Ruling::Ask { why } => self.unsure(call, why),
            Ruling::Stop { reason } if lock(&self.stops).stopped() => {
                let why = format!("The judge has said no several times now, this time because: {reason}");
                self.tell(call, JudgeRuling::Unsure, why.clone());
                Judged::TooOften(why)
            }
            Ruling::Stop { reason } => {
                let event = self.tell(call, JudgeRuling::Stopped, reason.clone());
                Judged::Stopped(reason, event)
            }
        }
    }

    fn unsure(&self, call: &ToolCall, why: String) -> Judged {
        self.tell(call, JudgeRuling::Unsure, why.clone());
        Judged::Unsure(why)
    }

    fn tell(&self, call: &ToolCall, ruling: JudgeRuling, reason: String) -> u64 {
        self.record(EventBody::Judged { call_id: call.id.clone(), ruling, reason })
    }
}

/// The same input without the keys of this session.
fn without_keys(input: &Value, masker: &Masker) -> Value {
    let text = input.to_string();
    let clean = masker.mask(&text);
    if clean == text { input.clone() } else { serde_json::from_str(&clean).unwrap_or(Value::Null) }
}

impl CallToJudge {
    /// About as many as its text will have.
    fn tokens(&self) -> u64 {
        let before = self.before.iter().map(|(_, input)| estimate_tokens(&input.to_string()).min(200));
        let person = self.person.iter().map(|text| estimate_tokens(text));
        let access = match &self.access {
            Access::Execute { command, .. } => estimate_tokens(command),
            _ => 0,
        };
        let own = estimate_tokens(&self.input.to_string()) + estimate_tokens(&self.facts.to_string());
        person.sum::<u64>() + before.sum::<u64>() + own + access
    }
}
