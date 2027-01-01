//! Working out the state of a session from its events.

use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    path::PathBuf,
};

use blinkcode_protocol::{
    Cost, Event, EventBody, Goal, GoalEnd, Message, Part, PermissionMode, Role, Schedule, Swarm, ToolCall,
    ToolResult, Usage, event::Todo, model::Effort, report::UsageReport,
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
    /// Calls that had started when the program stopped, and may have partly run.
    pub interrupted: Vec<ToolCall>,
    /// Permission questions without an answer, from the last turn.
    pub open_permissions: Vec<EventBody>,
    /// The calls of the last answer, when the program stopped while one of them waited for the
    /// person. In `messages` they have results as if they never ran.
    pub waiting: Option<Waiting>,
    pub todos: Vec<Todo>,
    /// Where the shell was last. A new program begins in the folder of the session again.
    pub folder: Option<String>,
    /// The last plan the person said yes to.
    pub plan: Option<String>,
    /// A goal that was not reached yet.
    pub goal: Option<Goal>,
    /// Prompts that were still to come by themselves. A fork has only its own: the others come in
    /// the session they were planned in, and would come twice.
    pub schedules: Vec<Schedule>,
    /// The last one chosen. Going back in the conversation does not change it back.
    pub model: Option<String>,
    pub effort: Option<Effort>,
    pub permission_mode: Option<PermissionMode>,
    /// That mode was chosen while the session went on, and isn't just the one it began with.
    pub mode_was_chosen: bool,
    /// Whose model it is, when it isn't one of the Blink gateway.
    pub provider: Option<String>,
    pub cwd: Option<PathBuf>,
    /// The highest turn number so far.
    pub turn: u64,
    /// How many agents were started, also in turns that were rewound, so that new ones get
    /// names of their own.
    pub agents: u64,
    /// The same agents one by one, also those of rewound turns, in the order they began.
    pub crew: Vec<AgentLeft>,
    /// Background commands that were running when the program ended, and nobody has heard of that yet.
    pub commands: Vec<CommandLeft>,
    /// Commands the person ran before the first prompt, with what they printed. No message has them yet.
    pub own: Vec<(String, String)>,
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

/// Calls that can be made again, because nothing of them happened yet.
#[derive(Debug, Clone, PartialEq)]
pub struct Waiting {
    pub calls: Vec<ToolCall>,
    /// The ids of those whose permission was asked for.
    pub asked: Vec<String>,
    /// Those of the same answer that did run, or may have.
    pub results: Vec<ToolResult>,
}

/// An agent as the events leave it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentLeft {
    pub id: String,
    pub name: String,
    /// The name of its definition. Absent in sessions of older versions.
    pub kind: Option<String>,
    /// Where it worked, when that was a copy and not the project.
    pub folder: Option<PathBuf>,
    pub model: String,
    /// False for one that was at work when the session or the program ended.
    pub is_done: bool,
}

/// A background command that no program of this session watches any more.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandLeft {
    pub id: String,
    pub title: String,
    /// It may still run: it was left running on purpose, or belongs to the session this one is a copy of.
    /// Any other ended with the program.
    pub goes_on: bool,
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
    let is_state = |at: &usize| {
        use EventKind::{Goal, State, Swarm, Usage};
        matches!(reader.kind(*at), Some(State | Usage | Swarm | Goal))
    };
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
            if let Some(body) = record.known().filter(|_| ours) {
                state.follow_commands(body, is_own);
            }
            if is_own {
                state.follow_schedules(record.known());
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
    let mut open_questions = Vec::new();
    let mut messages = Vec::new();
    let (mut numbers, mut withheld) = (Vec::new(), Vec::new());
    for &at in &positions[start..] {
        let wanted = matches!(
            reader.kind(at),
            Some(
                EventKind::Prompt
                    | EventKind::Message
                    | EventKind::ToolStarted
                    | EventKind::ToolFinished
                    | EventKind::TurnFinished
                    | EventKind::State
            )
        );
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
                let record = reader.whole(&record).unwrap_or_else(|_| {
                    state.shortened += 1;
                    record
                });
                if let Some(EventBody::MessageAdded { message }) = record.known() {
                    let mut message = message.clone();
                    if record.seq < cleared_before {
                        message.clear_results(messages.last(), &mut |text| {
                            let path = reader.kept_text(text);
                            path.is_file().then(|| path.display().to_string())
                        });
                    }
                    numbers.push(record.seq);
                    answers += usize::from(message.role == Role::Assistant);
                    messages.push(message);
                }
            }
            Some(EventBody::ToolStarted { call, .. }) => started.push((answers, call.id.clone())),
            Some(EventBody::ToolFinished { call_id, .. }) => {
                finished.insert((answers, call_id.clone()), record);
            }
            Some(EventBody::Withheld { message }) => withheld.push(*message),
            Some(EventBody::TurnStarted { .. } | EventBody::TurnFinished { .. }) => {
                state.open_permissions.clear();
                open_questions.clear();
            }
            Some(
                EventBody::QuestionAsked { request_id, .. } | EventBody::PlanProposed { request_id, .. },
            ) => {
                open_questions.push(request_id.clone());
            }
            Some(
                EventBody::QuestionAnswered { request_id, .. } | EventBody::PlanAnswered { request_id, .. },
            ) => open_questions.retain(|open| open != request_id),
            Some(body @ EventBody::PermissionRequested { .. }) => state.open_permissions.push(body.clone()),
            Some(EventBody::PermissionResolved { request_id, .. }) => {
                let answered = |body: &EventBody| matches!(body, EventBody::PermissionRequested { request_id: id, .. } if id == request_id);
                state.open_permissions.retain(|body| !answered(body));
            }
            _ => {}
        }
    }
    if messages.is_empty() && state.summary.is_none() && agent_id.is_none() {
        state.own = own_commands(reader, &positions)?;
    }
    for (message, number) in messages.iter_mut().zip(&numbers) {
        if withheld.contains(number) {
            message.withhold();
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
        if started.contains(&(answer, call.id.clone())) && WAIT_FOR_THE_PERSON.contains(&call.name.as_str()) {
            ToolResult::error(&call.id, "The program stopped before the person answered. Nothing was run.")
        } else if started.contains(&(answer, call.id.clone())) {
            state.interrupted.push(call.clone());
            ToolResult::error(
                &call.id,
                "Interrupted: the program stopped while this ran. It may have partly run, so look before you try again.",
            )
        } else {
            ToolResult::error(&call.id, "Not run: the program stopped before this started.")
        }
    });
    let of_the_last = |(answer, id): &(usize, String)| (*answer == answers).then(|| id.clone());
    state.waiting = waiting(
        &state,
        &started.iter().filter_map(of_the_last).collect::<Vec<_>>(),
        &finished.keys().filter_map(of_the_last).collect(),
        !open_questions.is_empty(),
    );
    Ok(state)
}

/// These show something and wait, so they never have half done anything.
const WAIT_FOR_THE_PERSON: [&str; 2] = ["ExitPlanMode", "AskUserQuestion"];

/// What waited for the person at the end, if anything did.
fn waiting(
    state: &Replay,
    started: &[String],
    finished: &BTreeSet<String>,
    has_question: bool,
) -> Option<Waiting> {
    let [.., answer, results] = &state.messages[..] else { return None };
    let parts = results.parts.iter().filter_map(|part| match part {
        Part::ToolResult(result) => Some(result),
        _ => None,
    });
    let is_untouched = |call: &ToolCall| {
        !finished.contains(&call.id)
            && (!started.contains(&call.id) || WAIT_FOR_THE_PERSON.contains(&call.name.as_str()))
    };
    let calls: Vec<ToolCall> = answer.tool_calls().filter(|call| is_untouched(call)).cloned().collect();
    let needs_a_yes = |call: &&ToolCall| {
        let asks = |body: &EventBody| matches!(body, EventBody::PermissionRequested { call: asked, .. } if asked.id == call.id);
        state.open_permissions.iter().any(asks)
    };
    let asked: Vec<String> = calls.iter().filter(needs_a_yes).map(|call| call.id.clone()).collect();
    let asks_itself = has_question && calls.iter().any(|call| started.contains(&call.id));
    if results.role != Role::Tool || asked.is_empty() && !asks_itself {
        return None;
    }
    let is_again = |result: &&ToolResult| !calls.iter().any(|call| call.id == result.call_id);
    let results = parts.filter(is_again).cloned().collect();
    Some(Waiting { calls, asked, results })
}

/// What holds until something else takes its place, however long ago it was said.
fn stands(body: &EventBody) -> bool {
    matches!(
        body,
        EventBody::TodosChanged { .. } | EventBody::PlanProposed { .. } | EventBody::PlanAnswered { .. }
    )
}

fn own_commands(reader: &SessionReader, positions: &[usize]) -> Result<Vec<(String, String)>> {
    let (mut began, mut ended) = (BTreeMap::new(), Vec::new());
    for &at in positions {
        let Some(record) = reader.records(at..at + 1)?.pop() else { continue };
        let record = if record.long.is_empty() { record } else { reader.whole(&record)? };
        match record.known() {
            Some(EventBody::OwnStarted { id, command }) => drop(began.insert(id.clone(), command.clone())),
            Some(EventBody::OwnFinished { id, output, .. }) => {
                ended.extend(began.remove(id).map(|command| (command, output.clone())));
            }
            _ => {}
        }
    }
    Ok(ended)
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
    fn follow_schedules(&mut self, body: Option<&EventBody>) {
        match body {
            Some(EventBody::Scheduled { schedule }) => {
                self.schedules.retain(|known| known.id != schedule.id);
                self.schedules.push(schedule.clone());
            }
            Some(EventBody::Unscheduled { id, .. }) => self.schedules.retain(|known| known.id != *id),
            _ => {}
        }
    }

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
                EventBody::PlanAnswered { request_id, approved: true, plan, .. } => {
                    // What the person changed in it is what holds.
                    self.plan = plan.or(shown.remove(&request_id)).or(self.plan.take());
                }
                _ => {}
            }
        }
    }

    fn follow_commands(&mut self, body: &EventBody, is_own: bool) {
        match body {
            EventBody::BackgroundStarted { id, title, .. } => {
                self.commands.retain(|known| known.id != *id);
                self.commands.push(CommandLeft { id: id.clone(), title: title.clone(), goes_on: !is_own });
            }
            EventBody::BackgroundFinished { id, .. } => self.commands.retain(|known| known.id != *id),
            EventBody::BackgroundLeft { id } => {
                let of_it = self.commands.iter_mut().filter(|known| known.id == *id);
                of_it.for_each(|known| known.goes_on = true);
            }
            _ => {}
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
            Some(EventBody::SessionStarted { cwd, model, permission_mode, effort, provider, .. }) if ours => {
                (self.effort, self.provider) = (*effort, provider.clone());
                self.cwd = Some(cwd.into());
                self.model = Some(model.clone());
                // Said again when the session goes on with something else. Another mode is an event of its own.
                self.permission_mode.get_or_insert(*permission_mode);
            }
            Some(EventBody::AgentStarted { id, name, model, kind, folder, .. }) => {
                self.agents += 1;
                match self.crew.iter_mut().find(|agent| agent.id == *id) {
                    // It goes on, and stays what it was.
                    Some(agent) => agent.is_done = false,
                    None => self.crew.push(AgentLeft {
                        id: id.clone(),
                        name: name.clone(),
                        kind: kind.clone(),
                        folder: folder.as_ref().map(PathBuf::from),
                        model: model.clone(),
                        is_done: false,
                    }),
                }
            }
            Some(EventBody::AgentFinished { id, cut_off, .. }) => {
                let of_it = self.crew.iter_mut().filter(|agent| agent.id == *id);
                of_it.for_each(|agent| agent.is_done = !cut_off);
            }
            Some(EventBody::Goal { goal, .. }) => self.goal = Some(goal.clone()),
            Some(EventBody::GoalEnded { goal, end, .. }) => {
                let is_over = matches!(end, GoalEnd::Reached | GoalEnd::Impossible);
                self.goal = (!is_over).then(|| goal.clone());
            }
            Some(EventBody::FolderChanged { folder }) if ours => self.folder = Some(folder.clone()),
            Some(EventBody::TurnStarted { turn }) => self.turn = self.turn.max(*turn),
            Some(EventBody::ModelChanged { model }) if ours => self.model = Some(model.clone()),
            Some(EventBody::EffortChanged { effort }) if ours => self.effort = Some(*effort),
            Some(EventBody::PermissionModeChanged { mode }) if ours => {
                (self.permission_mode, self.mode_was_chosen) = (Some(*mode), true);
            }
            _ => {}
        }
    }
}
