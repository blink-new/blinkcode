//! What an agent waits for when it isn't the model, for the row above the prompt.
//!
//! All of it is read from the events here and nowhere else. A question isn't among them: it takes the place of
//! that row.

use blinkcode_protocol::{Event, EventBody};

use crate::{format, text, transcript::one_line};

/// Less than this is nothing to speak of. Most hooks are done by then.
const SHORT_MS: u64 = 1_000;
/// So much of a hook's command line says which one it is, and so much of its own words fits beside the clock.
const NAME: usize = 32;
const WORDS: usize = 48;
/// The kind of agent that looks at a change when its turn is almost over.
const REVIEW: &str = "review";

#[derive(Debug, PartialEq)]
enum What {
    Summary,
    /// Another call holds the rest of what may be spent.
    Money,
    Hook {
        event: String,
        name: String,
        status: Option<String>,
    },
    Agent {
        id: String,
        is_review: bool,
    },
}

pub const SUMMARISING: &str = "Summarising the conversation";

#[derive(Debug)]
struct Wait {
    /// The agent that waits. Absent for the main one.
    who: Option<String>,
    what: What,
    since: u64,
}

#[derive(Debug, Default)]
pub struct Waits(Vec<Wait>);

impl Waits {
    /// There is no catch-all, so that nobody adds an event without saying whether something waits for it.
    pub fn hear(&mut self, event: &Event, now: u64) {
        let who = &event.agent_id;
        let mut begin = |what| self.0.push(Wait { who: who.clone(), what, since: now });
        match &event.body {
            EventBody::CompactionStarted => begin(What::Summary),
            EventBody::WaitsForMoney { reason: Some(_) } => begin(What::Money),
            EventBody::WaitsForMoney { reason: None } => self.end(who, |what| *what == What::Money),
            EventBody::HookStarted { event, name, status } => {
                begin(What::Hook { event: event.clone(), name: name.clone(), status: status.clone() });
            }
            EventBody::AgentStarted { id, kind, .. } => {
                let is_review = kind.as_deref() == Some(REVIEW);
                begin(What::Agent { id: id.clone(), is_review });
            }
            EventBody::Compacted { .. } | EventBody::CompactionFailed { .. } => {
                self.end(who, |what| *what == What::Summary);
            }
            EventBody::HookFinished { event: of, name: called, .. } => {
                let is_it = |what: &What| matches!(what, What::Hook { event, name, .. } if event == of && name == called);
                if let Some(at) = self.0.iter().position(|wait| wait.who == *who && is_it(&wait.what)) {
                    self.0.remove(at);
                }
            }
            EventBody::AgentFinished { id: of, .. } => {
                self.0.retain(|wait| wait.who.as_ref() != Some(of));
                self.end(who, |what| matches!(what, What::Agent { id, .. } if id == of));
            }
            // It goes on. What still runs then runs in the background, and nobody waits for it.
            EventBody::TextDelta { .. }
            | EventBody::ReasoningDelta { .. }
            | EventBody::ToolCallDelta { .. }
            | EventBody::MessageAdded { .. } => self.end(who, |what| *what != What::Summary),
            EventBody::ToolStarted { .. } => self.end(who, |what| matches!(what, What::Hook { .. })),
            EventBody::TurnStarted { .. }
            | EventBody::TurnFinished { .. }
            | EventBody::Rewound { .. }
            | EventBody::SessionStarted { .. } => self.end(who, |_| true),
            // A tool that runs and a call that is tried again have words of their own.
            EventBody::ToolOutputDelta { .. }
            | EventBody::ToolFinished { .. }
            | EventBody::Retrying { .. }
            | EventBody::OwnStarted { .. }
            | EventBody::OwnFinished { .. }
            | EventBody::Swarm(_)
            // Here it is the person who is asked.
            | EventBody::PermissionRequested { .. }
            | EventBody::PermissionResolved { .. }
            | EventBody::PermissionDenied { .. }
            | EventBody::QuestionAsked { .. }
            | EventBody::QuestionAnswered { .. }
            | EventBody::PlanProposed { .. }
            | EventBody::PlanAnswered { .. }
            // Nobody waits for these.
            | EventBody::PromptsReturned { .. }
            | EventBody::AnswerCut
            | EventBody::Unread { .. }
            | EventBody::Suggested { .. }
            | EventBody::Scheduled { .. }
            | EventBody::Unscheduled { .. }
            | EventBody::Schedules { .. }
            | EventBody::Goal { .. }
            | EventBody::GoalEnded { .. }
            | EventBody::Beside { .. }
            | EventBody::Context { .. }
            | EventBody::TodosChanged { .. }
            | EventBody::UsageUpdated { .. }
            | EventBody::Withheld { .. }
            | EventBody::FolderChanged { .. }
            | EventBody::Carried { .. }
            | EventBody::Usage { .. }
            | EventBody::ModelChanged { .. }
            | EventBody::EffortChanged { .. }
            | EventBody::PermissionModeChanged { .. }
            | EventBody::TakeoverFound { .. }
            | EventBody::TakeoverShown { .. }
            | EventBody::RewindPlanned { .. }
            | EventBody::RewindCounted { .. }
            | EventBody::TurnDiffed { .. }
            | EventBody::BackgroundStarted { .. }
            | EventBody::BackgroundFinished { .. }
            | EventBody::BackgroundLeft { .. }
            | EventBody::Notice { .. }
            | EventBody::Error { .. }
            | EventBody::CallTimed { .. }
            // The row of the turn says it itself.
            | EventBody::Waiting { .. }
            | EventBody::TurnReceipt { .. } => {}
        }
    }

    fn end(&mut self, who: &Option<String>, is_over: impl Fn(&What) -> bool) {
        self.0.retain(|wait| wait.who != *who || !is_over(&wait.what));
    }

    /// Since when the main conversation is being summarised.
    pub fn summarises_since(&self) -> Option<u64> {
        let is_it = |wait: &&Wait| wait.who.is_none() && wait.what == What::Summary;
        self.0.iter().find(is_it).map(|wait| wait.since)
    }

    /// Somebody stopped that, and no event tells its end.
    pub fn end_summary(&mut self) {
        self.end(&None, |what| *what == What::Summary);
    }

    /// The time in which somebody was asked is theirs.
    pub fn rest(&mut self, waited: u64) {
        self.0.iter_mut().for_each(|wait| wait.since += waited);
    }

    /// In words, and since when. `None` when it is the model's turn.
    pub fn of(&self, who: Option<&str>, now: u64) -> Option<(String, u64)> {
        let is_long = |wait: &&Wait| wait.who.as_deref() == who && now.saturating_sub(wait.since) >= SHORT_MS;
        let mut waits = self.0.iter().filter(is_long);
        let first = waits.next()?;
        let agents = 1 + waits.filter(|wait| matches!(wait.what, What::Agent { .. })).count();
        let words = match &first.what {
            What::Summary => SUMMARISING.to_owned(),
            What::Money => "Waiting for another call".to_owned(),
            What::Hook { status: Some(status), .. } => text::shorten(&one_line(status), WORDS).into_owned(),
            What::Hook { name, .. } => {
                format!("Waiting for the hook {}", text::shorten(&one_line(name), NAME))
            }
            What::Agent { is_review: true, .. } => "Waiting for the review".to_owned(),
            // Its row in the conversation has its name.
            What::Agent { .. } => format!("Waiting for {}", format::plural(agents, "agent", "agents")),
        };
        Some((words, first.since))
    }
}
