//! The agents that work beside the main one, up to hundreds of them.

use blinkcode_protocol::Swarm;

use crate::{
    composer::Composer,
    format,
    meter::Meter,
    search,
    style::{ACCENT, BAD, GOOD, SOFT, Style, TEXT, WARN},
    swarm::{self, Standing},
    text::{self, Line},
    transcript::{Doing, Transcript},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    NeedsYou,
    Working,
    /// Parts of a swarm that nobody works on now.
    Waiting,
    Failed,
    Done,
}

impl Group {
    fn name(self) -> &'static str {
        match self {
            Self::NeedsYou => "Needs you",
            Self::Working => "Working",
            Self::Waiting => "Waiting",
            Self::Failed => "Failed",
            Self::Done => "Done",
        }
    }

    fn mark(self) -> (&'static str, Style) {
        match self {
            Self::NeedsYou => ("!", WARN),
            Self::Working => ("▸", ACCENT),
            Self::Waiting => swarm::WAITS,
            Self::Failed => ("✗", BAD),
            Self::Done => ("✓", GOOD),
        }
    }
}

/// A model that says nothing for this long may be stuck.
const SILENT_MS: u64 = 60_000;

#[derive(Debug)]
pub struct Agent {
    pub id: String,
    pub name: String,
    pub model: String,
    pub task: String,
    pub started: u64,
    /// When it ended, whether it went well, and what it said.
    pub ended: Option<(u64, bool, String)>,
    /// What it used, and how full its own conversation is.
    pub meter: Meter,
    /// When it last sent something.
    pub heard: u64,
    /// The name it was given. With a number behind it when another one had it before, it is `name`.
    called: String,
    pub transcript: Transcript,
    /// What was typed for it and not sent.
    pub draft: Composer,
}

#[derive(Debug, Default)]
pub struct Agents {
    all: Vec<Agent>,
}

/// The list while it is on screen.
#[derive(Debug, Default)]
pub struct AgentList {
    pub filter: Composer,
    /// The mark is on an agent, not on a row: agents that come and go don't move it.
    pub marked: Option<String>,
    /// The agent whose stop has to be confirmed.
    pub stopping: Option<String>,
}

impl Agents {
    pub fn add(&mut self, mut agent: Agent) {
        // Fifty agents called Explore need more than their name.
        let has_its_name = |other: &&Agent| other.id != agent.id && other.called == agent.called;
        let same = self.all.iter().filter(has_its_name).count();
        if same > 0 {
            agent.name = format!("{} {}", agent.called, same + 1);
        }
        match self.get(&agent.id) {
            // It was seen before it was introduced, or it goes on after it had ended.
            Some(known) => {
                (known.name, known.model, known.task) = (agent.name, agent.model, agent.task);
                (known.called, known.ended, known.heard) = (agent.called, None, agent.heard);
            }
            None => self.all.push(agent),
        }
    }

    pub fn get(&mut self, id: &str) -> Option<&mut Agent> {
        // The newest agents say the most.
        self.all.iter_mut().rev().find(|agent| agent.id == id)
    }

    pub fn find(&self, id: &str) -> Option<&Agent> {
        self.all.iter().rev().find(|agent| agent.id == id)
    }

    pub fn running(&self) -> usize {
        self.all.iter().filter(|agent| agent.ended.is_none()).count()
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    fn group(agent: &Agent, waiting: &[String], swarm: Option<&Swarm>) -> Group {
        let standing = swarm.and_then(|swarm| swarm::standing(swarm, &agent.id, agent.ended.is_some()));
        match (&agent.ended, standing) {
            _ if waiting.contains(&agent.id) => Group::NeedsYou,
            (_, Some(Standing::Working)) | (None, None) => Group::Working,
            (_, Some(Standing::Waiting)) => Group::Waiting,
            (_, Some(Standing::Failed)) | (Some((_, false, _)), None) => Group::Failed,
            (_, Some(Standing::Done)) | (Some(_), None) => Group::Done,
        }
    }

    /// Everybody, and the parts of a swarm that nobody works on yet.
    fn entries<'a>(
        &'a self,
        waiting: &'a [String],
        swarm: Option<&'a Swarm>,
    ) -> impl Iterator<Item = (Group, Entry<'a>)> {
        let agents =
            self.all.iter().map(move |agent| (Self::group(agent, waiting, swarm), Entry::Agent(agent)));
        let parts = swarm.into_iter().flat_map(swarm::waiting);
        agents.chain(parts.map(|(name, waits)| (Group::Waiting, Entry::Part { name, waits })))
    }

    /// Those that fit the filter: who needs the person first, then by when they started.
    fn listed<'a>(
        &'a self,
        list: &AgentList,
        waiting: &'a [String],
        swarm: Option<&'a Swarm>,
        now: u64,
    ) -> Vec<(Group, Entry<'a>)> {
        let wanted = search::query(&list.filter.full_text());
        let contains = |texts: &[&str]| texts.iter().any(|text| search::contains(text, &wanted));
        let fits = |entry: &Entry<'_>| match entry {
            _ if wanted.is_empty() => true,
            Entry::Agent(agent) => {
                let silence = agent.silence(waiting, now).unwrap_or_default();
                contains(&[&agent.name, &agent.task, &agent.model, &silence])
            }
            Entry::Part { name, waits } => contains(&[name, waits]),
        };
        let mut listed: Vec<_> = self.entries(waiting, swarm).filter(|(_, entry)| fits(entry)).collect();
        listed.sort_by_key(|(group, _)| *group);
        listed
    }

    /// Move the mark by rows, or put it on the first agent when it has none.
    pub fn step(&self, list: &mut AgentList, waiting: &[String], swarm: Option<&Swarm>, by: isize, now: u64) {
        let listed = self.listed(list, waiting, swarm, now);
        let at = list.marked.as_ref().and_then(|id| listed.iter().position(|(_, entry)| entry.id() == *id));
        let at = at.map_or(0, |at| at.saturating_add_signed(by).min(listed.len().saturating_sub(1)));
        list.marked = listed.get(at).map(|(_, entry)| entry.id());
    }

    pub fn rows(
        &self,
        list: &AgentList,
        waiting: &[String],
        swarm: Option<&Swarm>,
        width: usize,
        height: usize,
        now: u64,
    ) -> Rows {
        let listed = self.listed(list, waiting, swarm, now);
        let mut counts = [0; 5];
        self.entries(waiting, swarm).for_each(|(group, _)| counts[group as usize] += 1);
        // A part of a swarm that waits has no agent yet, so a count of all agents wouldn't add up.
        // How many parts there are stands above.
        let all = format::plural(self.all.len(), "agent", "agents");
        let mut title = if swarm.is_some() { Line::default() } else { Line::new(&all, TEXT.bold()) };
        for group in [Group::NeedsYou, Group::Working, Group::Waiting, Group::Failed, Group::Done] {
            let count = counts[group as usize];
            if count > 0 {
                let name = group.name().to_lowercase();
                let name = if count > 1 { name.replace("needs", "need") } else { name };
                let gap = if title.width() > 0 { "   " } else { "" };
                let style = if group == Group::NeedsYou { WARN } else { SOFT };
                title.push(&format!("{gap}{count} {name}"), style);
            }
        }
        let mut rows: Vec<Line> = swarm.into_iter().flat_map(|swarm| swarm::head(swarm, width)).collect();
        rows.extend([title, Line::default()]);
        // A row, who stands on it, and the mark of its state.
        type Row = (Line, Option<String>, Option<(&'static str, Style)>);
        let mut body: Vec<Row> = Vec::new();
        let mut last = None;
        for (group, entry) in &listed {
            if last != Some(*group) {
                if last.is_some() {
                    body.push((Line::default(), None, None));
                }
                body.push((Line::new(group.name(), SOFT), None, None));
                last = Some(*group);
            }
            let line = match entry {
                Entry::Agent(agent) => {
                    let state = swarm.and_then(|swarm| swarm::state_of(swarm, &agent.id, &agent.name));
                    agent.line(waiting, state, width, now)
                }
                Entry::Part { name, waits } => row(name, waits, SOFT, "", width),
            };
            body.push((line, Some(entry.id()), Some(group.mark())));
        }
        if listed.is_empty() {
            body.push((Line::new("No agent fits", SOFT), None, None));
        }
        let marked = body.iter().position(|(_, id, _)| id.is_some() && *id == list.marked);
        let room = height.saturating_sub(rows.len()).max(1);
        // The mark stays in the middle third, so that what comes next can be seen.
        let last_start = body.len().saturating_sub(room);
        let skipped = marked.map_or(0, |at| at.saturating_sub(room / 2)).min(last_start);
        let above = rows.len();
        let (mut marks, mut agents) = (Vec::new(), Vec::new());
        for (at, (line, id, mark)) in body.into_iter().enumerate().skip(skipped).take(room) {
            if let Some(mark) = mark {
                marks.push((above + at - skipped, mark));
            }
            if let Some(id) = id {
                agents.push((above + at - skipped, id));
            }
            rows.push(line);
        }
        Rows { rows, marks, agents, marked: marked.and_then(|at| Some(at.checked_sub(skipped)? + above)) }
    }
}

/// One row of the list.
enum Entry<'a> {
    Agent(&'a Agent),
    /// A part of a swarm without an agent, and what it waits for.
    Part {
        name: &'a str,
        waits: String,
    },
}

/// Stands before the name of a part where the id of an agent would be.
const PART: &str = "part:";

impl Entry<'_> {
    fn id(&self) -> String {
        match self {
            Self::Agent(agent) => agent.id.clone(),
            Self::Part { name, .. } => format!("{PART}{name}"),
        }
    }
}

/// The part of a swarm that this mark in the list stands for, when it has no agent.
pub fn part_of(id: &str) -> Option<&str> {
    id.strip_prefix(PART)
}

#[derive(Debug, Default)]
pub struct Rows {
    pub rows: Vec<Line>,
    /// The state of the agent on a row.
    pub marks: Vec<(usize, (&'static str, Style))>,
    pub marked: Option<usize>,
    /// The agent on a row, or the part of a swarm that has none.
    pub agents: Vec<(usize, String)>,
}

impl Agent {
    pub fn new(id: String, name: String, model: String, task: String, now: u64) -> Self {
        Self {
            id,
            called: name.clone(),
            name,
            model,
            task,
            started: now,
            ended: None,
            meter: Meter::default(),
            heard: now,
            transcript: Transcript::default(),
            draft: Composer::default(),
        }
    }

    /// It works on a part of a swarm, and the name of that says more than its own.
    pub fn works_on(&mut self, part: &str, goal: String) {
        self.called = part.to_owned();
        (self.name, self.task) = (self.called.clone(), goal);
    }

    /// `no answer for 4m 00s`, when the model that works for it says nothing. A command that runs
    /// for long, or a question that waits for the person, is something else.
    fn silence(&self, waiting: &[String], now: u64) -> Option<String> {
        let silent = now.saturating_sub(self.heard);
        let waits_for_model =
            self.ended.is_none() && !waiting.contains(&self.id) && self.transcript.doing() != Doing::Working;
        (waits_for_model && silent >= SILENT_MS).then(|| format!("no answer for {}", format::elapsed(silent)))
    }

    /// Name, what it does or did, how long, what it cost. `state` is that of its part of a swarm.
    fn line(&self, waiting: &[String], state: Option<String>, width: usize, now: u64) -> Line {
        let took = self.ended.as_ref().map_or(now, |(at, ..)| *at).saturating_sub(self.started);
        let right = if width < NARROW {
            format!(" {}", format::elapsed(took))
        } else {
            format!("{:>8}{:>9}", format::elapsed(took), format::dollars(self.meter.dollars))
        };
        let silence = self.silence(waiting, now);
        let style = if silence.is_some() { WARN } else { SOFT };
        let what = match (&self.ended, silence.or(state)) {
            (_, Some(words)) => words,
            (Some((_, _, said)), _) if !said.trim().is_empty() => said.clone(),
            // Its name alone doesn't say which one it is, and its task does.
            (None, _) if self.name == self.called => {
                self.transcript.last_line().unwrap_or_else(|| self.task.clone())
            }
            _ => self.task.clone(),
        };
        row(&self.name, &what, style, &right, width)
    }
}

/// Below this there is only room for a name.
const NARROW: usize = 40;

/// A name, words that take the room there is, and what stands at the right edge.
fn row(name: &str, what: &str, style: Style, right: &str, width: usize) -> Line {
    const NAME: usize = 18;
    let is_narrow = width < NARROW;
    let room = if is_narrow { width.saturating_sub(right.len()) } else { NAME - 2 };
    let mut line = Line::new(&text::shorten(&text::exact(name).replace('\n', " "), room), TEXT);
    if !is_narrow {
        line.push(&" ".repeat(NAME.min(width / 3).saturating_sub(line.width()).max(1)), TEXT);
        let room = width.saturating_sub(line.width() + right.len() + 1);
        line.push(&text::shorten(&text::prose(what.trim()).replace('\n', " "), room), style);
    }
    line.push(&" ".repeat(width.saturating_sub(line.width() + right.len())), TEXT);
    line.push(right, SOFT);
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agents(count: usize) -> Agents {
        let mut agents = Agents::default();
        for n in 0..count {
            let mut agent =
                Agent::new(format!("a{n}"), format!("agent {n}"), "m".into(), format!("task {n}"), 0);
            if n % 3 == 0 {
                agent.ended = Some((60_000, n % 2 == 0, "said so".into()));
            }
            agents.add(agent);
        }
        agents
    }

    /// TUI-321, TUI-322
    #[test]
    fn the_mark_stays_on_its_agent() {
        let mut agents = agents(5);
        let mut list = AgentList::default();
        agents.step(&mut list, &[], None, 0, 0);
        agents.step(&mut list, &[], None, 1, 0);
        assert_eq!(list.marked.as_deref(), Some("a2"));
        agents.add(Agent::new("new".into(), "new".into(), "m".into(), "t".into(), 5));
        let waiting = ["new".to_owned()];
        assert_eq!(list.marked.as_deref(), Some("a2"));
        let rows = agents.rows(&list, &waiting, None, 80, 20, 60_000);
        assert!(rows.rows[3].text.starts_with("new"), "who needs the person comes first");
        assert!(rows.rows[rows.marked.unwrap()].text.starts_with("agent 2"));
        list.filter.type_text("zzz");
        agents.step(&mut list, &waiting, None, 1, 0);
        assert_eq!(list.marked, None);
        assert_eq!(agents.rows(&list, &waiting, None, 80, 20, 0).rows.len(), 3);
    }

    #[test]
    fn two_hundred_agents_fit_any_screen() {
        let agents = agents(200);
        for (width, height) in [(100, 40), (40, 10), (20, 5)] {
            let mut list = AgentList::default();
            agents.step(&mut list, &[], None, 0, 0);
            for _ in 0..199 {
                let rows = agents.rows(&list, &[], None, width, height, 60_000);
                assert!(rows.rows.len() <= height && rows.marked.is_some());
                assert!(rows.rows.iter().skip(1).all(|row| row.width() <= width), "{width}x{height}");
                agents.step(&mut list, &[], None, 1, 0);
            }
            assert_eq!(list.marked.as_deref(), Some("a198"));
        }
    }
}
