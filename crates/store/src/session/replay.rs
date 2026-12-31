//! Working out the state of a session from its events.

use std::{collections::BTreeMap, ops::Range, path::PathBuf};

use blinkcode_protocol::{
    Cost, Event, EventBody, Goal, GoalEnd, Message, Part, PermissionMode, Role, Schedule, Swarm, ToolCall,
    ToolResult, Usage,
    cut::gap,
    event::Todo,
    message::{as_brought, brought},
    model::Effort,
    report::UsageReport,
};

use super::{EventKind, Record, SessionReader};
use crate::Result;

/// The state of a session, worked out from its events.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Replay {
    /// What the next request to the model holds after `summary`: what the last compaction
    /// kept and what came since, with every rewound part left out. Every tool call has a result; one that
    /// was cut off says so.
    pub messages: Vec<Message>,
    /// Messages of which only the beginning is left, because the file with their long texts is
    /// gone or damaged.
    pub shortened: usize,
    /// The text that stands in place of everything before `messages`, as one message of the
    /// person, when there was a compaction.
    pub summary: Option<String>,
    /// Everything the person said, in order, also what a summary stands for by now. For an agent it
    /// is what the one that started it said.
    pub words: Vec<String>,
    /// Calls that had started when the program stopped, and may have partly run.
    pub interrupted: Vec<ToolCall>,
    /// Permission questions without an answer, from the last turn.
    pub open_permissions: Vec<EventBody>,
    pub todos: Vec<Todo>,
    /// Where the shell was last. A new program begins in the folder of the session again.
    pub folder: Option<String>,
    /// The last plan the person said yes to.
    pub plan: Option<String>,
    /// A goal that was not reached yet.
    pub goal: Option<Goal>,
    /// Prompts that were still to come by themselves.
    pub schedules: Vec<Schedule>,
    /// The last one chosen. Going back in the conversation does not change it back.
    pub model: Option<String>,
    pub effort: Option<Effort>,
    pub permission_mode: Option<PermissionMode>,
    pub cwd: Option<PathBuf>,
    /// The highest turn number so far.
    pub turn: u64,
    /// How many agents were started, also in turns that were rewound, so that new ones get
    /// names of their own.
    pub agents: u64,
    /// Everything that was spent in this session, rewound turns and subagents included, by
    /// model. A budget goes on counting from here. What a fork copied was paid for in the
    /// session it comes from, and is not in it.
    pub spent: BTreeMap<String, Spent>,
    /// The same by agent, skill and server.
    pub usage: UsageReport,
    /// The last swarm of the session, whoever's conversation this is. A fork has none: its copies of
    /// the project belong to the session it comes from.
    pub swarm: Option<Swarm>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Spent {
    pub usage: Usage,
    pub usd: f64,
    /// Every cost was reported by the provider, and none is missing.
    pub reported: bool,
}

/// The positions that make up the conversation just before `upto`, in order.
///
/// A rewind to event N goes back to the state just before N. When N is itself a rewind, that
/// is the state before it: this is how redo works, and why no branch is ever lost.
pub(crate) fn visible(reader: &SessionReader, upto: usize) -> Result<Vec<Range<usize>>> {
    /// A stretch without rewinds, and where in an earlier one it goes on from.
    struct Stretch {
        start: usize,
        from: Option<(usize, usize)>,
    }
    let mut stretches = vec![Stretch { start: 0, from: None }];
    for at in (0..upto).filter(|&p| reader.kind(p) == Some(EventKind::Rewound)) {
        for record in reader.records(at..at + 1)? {
            let Some(EventBody::Rewound { to_event, conversation: true, .. }) = record.known() else {
                continue;
            };
            // With damage in the file the event may be gone; go on from the next one.
            let target = reader
                .position(*to_event)
                .or_else(|| (0..at).find(|&p| reader.seq(p).is_some_and(|seq| seq >= *to_event)))
                .map_or(at, |p| p.min(at));
            let owner = stretches.partition_point(|s| s.start <= target).saturating_sub(1);
            stretches.push(Stretch { start: at + 1, from: Some((owner, target)) });
        }
    }
    let mut ranges = Vec::new();
    let mut end = upto;
    let mut at = stretches.last();
    while let Some(stretch) = at {
        if stretch.start < end {
            ranges.push(stretch.start..end);
        }
        at = stretch.from.map(|(owner, target)| {
            end = target;
            &stretches[owner]
        });
    }
    ranges.reverse();
    Ok(ranges)
}

pub(crate) fn replay(reader: &SessionReader, upto: usize, agent_id: Option<&str>) -> Result<Replay> {
    let mut state = Replay::default();
    let mut standing = Vec::new();
    let is_state =
        |at: &usize| matches!(reader.kind(*at), Some(EventKind::State | EventKind::Usage | EventKind::Swarm));
    for at in (0..upto).filter(is_state) {
        for record in reader.records(at..at + 1)? {
            let ours = record.agent_id.as_deref() == agent_id;
            let is_own = record.seq > reader.header().copied();
            if is_own || reader.kind(at) != Some(EventKind::Usage) {
                state.settle(record.known(), ours);
                if let Some(body) = record.known() {
                    state.usage.take(record.agent_id.as_deref(), body);
                }
            }
            if let Some(body) = record.known().filter(|body| ours && stands(body)) {
                standing.push((at, body.clone()));
            }
            if is_own {
                state.follow_swarm(reader, record);
            }
        }
    }

    let ranges = visible(reader, upto)?;
    let positions: Vec<usize> = ranges.into_iter().flatten().collect();
    // Also from before a summary, but not what was rewound.
    state.stand(standing.into_iter().filter(|(at, _)| positions.binary_search(at).is_ok()));
    // Only what the last compaction kept, and what follows it, goes to the model.
    let mut start = 0;
    let mut cleared_before = 0;
    let mut begun = false;
    for (i, &at) in positions.iter().enumerate().rev() {
        if reader.kind(at) != Some(EventKind::Compacted) {
            continue;
        }
        let record = reader.records(at..at + 1)?.pop();
        let Some(record) = record.filter(|r| r.agent_id.as_deref() == agent_id) else { continue };
        let record = reader.whole(&record)?;
        let Some(EventBody::Compacted { summary, start: text, kept_from, cleared_before: cleared, .. }) =
            record.known()
        else {
            continue;
        };
        // Once cleared, a result stays cleared, whatever was compacted since.
        cleared_before = cleared_before.max(cleared.unwrap_or(0));
        // Clearing alone is no new beginning.
        if begun || (text.is_none() && cleared.is_some()) {
            continue;
        }
        begun = true;
        // An old file has only the summary.
        state.summary = Some(text.as_ref().unwrap_or(summary).clone());
        start = match kept_from {
            Some(event) => {
                positions[..i].iter().position(|&p| reader.seq(p) >= Some(*event)).unwrap_or(i + 1)
            }
            None => i + 1,
        };
    }

    // Some models count the ids of their calls from the start in every answer. So a call is known by its
    // answer too, by how many came before.
    let mut answers = 0;
    let mut started = Vec::new();
    let mut finished = BTreeMap::new();
    let mut messages = Vec::new();
    // Also when the person went back to a place before the end of it.
    let brought_in = (0..upto).rfind(|&at| reader.kind(at) == Some(EventKind::BroughtIn));
    for (i, &at) in positions.iter().enumerate() {
        let is_theirs = Some(at) > brought_in;
        let is_summarised = i < start;
        let wanted = match reader.kind(at) {
            Some(EventKind::Prompt | EventKind::Heard) => true,
            // The prompts of an agent have no kind of their own.
            Some(EventKind::Message) => !is_summarised || agent_id.is_some(),
            Some(EventKind::ToolStarted | EventKind::ToolFinished | EventKind::State) => !is_summarised,
            _ => false,
        };
        // The main agent's events are most of them; a subagent's are skipped unread.
        if !wanted || reader.of_agent(at) != agent_id.is_some() {
            continue;
        }
        let Some(record) = reader.records(at..at + 1)?.pop() else { continue };
        if record.agent_id.as_deref() != agent_id {
            continue;
        }
        match record.known() {
            Some(EventBody::MessageAdded { .. }) => {
                // The beginning of a long text is better than no conversation at all.
                let whole = reader.whole(&record);
                let is_whole = whole.is_ok();
                let record = whole.unwrap_or(record);
                if let Some(EventBody::MessageAdded { message }) = record.known() {
                    if message.role == Role::User {
                        state
                            .words
                            .extend(message.words_of_person().map(|text| said(text, is_whole, is_theirs)));
                    }
                    if is_summarised {
                        continue;
                    }
                    state.shortened += usize::from(!is_whole);
                    let mut message = message.clone();
                    if record.seq < cleared_before {
                        message.clear_results(messages.last(), &mut |text| {
                            let path = reader.kept_text(text);
                            path.is_file().then(|| path.display().to_string())
                        });
                    }
                    answers += usize::from(message.role == Role::Assistant);
                    messages.push(message);
                }
            }
            Some(EventBody::Heard { .. }) => {
                let whole = reader.whole(&record);
                let is_whole = whole.is_ok();
                if let Some(EventBody::Heard { text }) = whole.unwrap_or(record).known() {
                    state.words.push(said(text, is_whole, is_theirs));
                }
            }
            Some(EventBody::ToolStarted { call, .. }) => started.push((answers, call.id.clone())),
            Some(EventBody::ToolFinished { call_id, .. }) => {
                finished.insert((answers, call_id.clone()), record);
            }
            Some(EventBody::TurnStarted { .. }) => state.open_permissions.clear(),
            Some(body @ EventBody::PermissionRequested { .. }) => state.open_permissions.push(body.clone()),
            Some(EventBody::PermissionResolved { request_id, .. }) => {
                let answered = |body: &EventBody| matches!(body, EventBody::PermissionRequested { request_id: id, .. } if id == request_id);
                state.open_permissions.retain(|body| !answered(body));
            }
            _ => {}
        }
    }
    let result_of = |answer: usize, call: &ToolCall| {
        // It ran to its end, and only the message that carries the result was cut off.
        let record = finished.get(&(answer, call.id.clone()))?;
        let record = reader.whole(record).unwrap_or_else(|_| record.clone());
        match record.known() {
            Some(EventBody::ToolFinished { result, .. }) => Some(result.clone()),
            _ => None,
        }
    };
    state.messages = answer_every_call(messages, |answer, call| {
        if let Some(result) = result_of(answer, call) {
            return result;
        }
        if started.contains(&(answer, call.id.clone())) {
            state.interrupted.push(call.clone());
            ToolResult::error(
                &call.id,
                "Interrupted: the program stopped while this ran. It may have partly run, so look before you try again.",
            )
        } else {
            ToolResult::error(&call.id, "Not run: the program stopped before this started.")
        }
    });
    Ok(state)
}

/// What the person said, as their words count later: with a sign where something is missing, because
/// they may have ruled something there, and with the marks of a paste when it can be somebody else's.
fn said(text: &str, is_whole: bool, is_theirs: bool) -> String {
    let text =
        if is_whole { text.to_owned() } else { format!("{text}\n{}", gap(0, 0, "The rest is lost.", "")) };
    if is_theirs || as_brought(&text).is_some() { text } else { brought(&text) }
}

/// What holds until something else takes its place, however long ago it was said.
fn stands(body: &EventBody) -> bool {
    matches!(
        body,
        EventBody::TodosChanged { .. } | EventBody::PlanProposed { .. } | EventBody::PlanAnswered { .. }
    )
}

/// Every model API wants a result for each call, right after the message that makes them,
/// and no result without its call. `missing` hears which answer the call is from, counted from 1.
fn answer_every_call(
    messages: Vec<Message>,
    mut missing: impl FnMut(usize, &ToolCall) -> ToolResult,
) -> Vec<Message> {
    let mut out: Vec<Message> = Vec::with_capacity(messages.len());
    let mut open: Vec<ToolCall> = Vec::new();
    let mut answers = 0;
    let mut close = |answer: usize, open: &mut Vec<ToolCall>, out: &mut Vec<Message>| {
        if !open.is_empty() {
            let parts = open.drain(..).map(|call| Part::ToolResult(missing(answer, &call))).collect();
            out.push(Message { role: Role::Tool, parts });
        }
    };
    for mut message in messages {
        if message.role == Role::Tool {
            message.parts.retain(|part| match part {
                Part::ToolResult(result) => {
                    let call = open.iter().position(|call| call.id == result.call_id);
                    call.map(|i| open.remove(i)).is_some()
                }
                _ => true,
            });
            if message.parts.is_empty() {
                continue;
            }
        } else {
            close(answers, &mut open, &mut out);
            answers += usize::from(message.role == Role::Assistant);
            open = message.tool_calls().cloned().collect();
        }
        out.push(message);
    }
    close(answers, &mut open, &mut out);
    out
}

impl Replay {
    /// A swarm is state and not conversation: going back in the conversation doesn't undo it.
    fn follow_swarm(&mut self, reader: &SessionReader, record: Record) {
        let is_step = matches!(record.known(), Some(EventBody::Swarm(_)));
        if !is_step && self.swarm.is_none() {
            return;
        }
        // The beginning of a long text is better than no step at all.
        let whole = if is_step { reader.whole(&record).ok() } else { None };
        let record = whole.unwrap_or(record);
        if let Some(body) = record.known().cloned() {
            let event = Event { seq: record.seq, at: record.at, agent_id: record.agent_id.clone(), body };
            Swarm::follow(&mut self.swarm, &event);
        }
    }

    fn stand(&mut self, bodies: impl Iterator<Item = (usize, EventBody)>) {
        let mut shown = BTreeMap::new();
        for (_, body) in bodies {
            match body {
                EventBody::TodosChanged { todos } => self.todos = todos,
                EventBody::PlanProposed { request_id, plan } => drop(shown.insert(request_id, plan)),
                EventBody::PlanAnswered { request_id, approved: true, plan } => {
                    // What the person changed in it is what holds.
                    self.plan = plan.or(shown.remove(&request_id)).or(self.plan.take());
                }
                _ => {}
            }
        }
    }

    /// What holds for the whole session, rewound or not.
    fn settle(&mut self, body: Option<&EventBody>, ours: bool) {
        match body {
            Some(EventBody::UsageUpdated { model, usage, cost, .. }) => {
                let all_known = !self.spent.contains_key(model);
                let spent = self.spent.entry(model.clone()).or_default();
                spent.reported = (all_known || spent.reported) && cost.is_some_and(|c| c.reported);
                spent.usage += *usage;
                spent.usd += cost.map_or(0.0, |c: Cost| c.usd);
            }
            Some(EventBody::SessionStarted { cwd, model, permission_mode, .. }) if ours => {
                self.cwd = Some(cwd.into());
                self.model = Some(model.clone());
                self.permission_mode = Some(*permission_mode);
            }
            Some(EventBody::AgentStarted { .. }) => self.agents += 1,
            Some(EventBody::Scheduled { schedule }) => {
                self.schedules.retain(|known| known.id != schedule.id);
                self.schedules.push(schedule.clone());
            }
            Some(EventBody::Goal { goal }) => self.goal = Some(goal.clone()),
            Some(EventBody::GoalEnded { goal, end, .. }) => {
                let is_over = matches!(end, GoalEnd::Reached | GoalEnd::Impossible);
                self.goal = (!is_over).then(|| goal.clone());
            }
            Some(EventBody::Unscheduled { id, .. }) => self.schedules.retain(|known| known.id != *id),
            Some(EventBody::FolderChanged { folder }) if ours => self.folder = Some(folder.clone()),
            Some(EventBody::TurnStarted { turn }) => self.turn = self.turn.max(*turn),
            Some(EventBody::ModelChanged { model }) if ours => self.model = Some(model.clone()),
            Some(EventBody::EffortChanged { effort }) if ours => self.effort = Some(*effort),
            Some(EventBody::PermissionModeChanged { mode }) if ours => self.permission_mode = Some(*mode),
            _ => {}
        }
    }
}
