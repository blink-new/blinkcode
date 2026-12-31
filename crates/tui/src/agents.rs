//! The agents that work beside the main one, up to hundreds of them.

use crate::{
    beside::{Beside, Who},
    composer::Composer,
    format,
    meter::Meter,
    search,
    style::{ACCENT, BAD, GOOD, SOFT, Style, TEXT, WARN},
    tasks::Task,
    text::{self, Line},
    transcript::{Doing, Transcript},
};

/// How it stands with an agent or a session. In this order they are listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    NeedsYou,
    Working,
    Failed,
    Done,
    /// A session from another time.
    Earlier,
}

impl Group {
    fn name(self) -> &'static str {
        match self {
            Self::NeedsYou => "Needs you",
            Self::Working => "Working",
            Self::Failed => "Failed",
            Self::Done => "Done",
            Self::Earlier => "Earlier",
        }
    }

    fn mark(self) -> (&'static str, Style) {
        match self {
            Self::NeedsYou => ("!", WARN),
            Self::Working => ("▸", ACCENT),
            Self::Failed => ("✗", BAD),
            Self::Done => ("✓", GOOD),
            Self::Earlier => ("·", SOFT),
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
    /// The mark is on an agent or a session, not on a row: those that come and go don't move it.
    pub marked: Option<Who>,
    /// Whose stop has to be confirmed.
    pub stopping: Option<Who>,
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
            // It was seen before it was introduced.
            Some(known) => {
                (known.name, known.model, known.task) = (agent.name, agent.model, agent.task);
                known.called = agent.called;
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

    /// Who looks at the change while the main agent waits. The engine gives it this name.
    pub fn reviewer(&self) -> Option<&Agent> {
        self.all.iter().rev().find(|agent| agent.ended.is_none() && agent.called == "review")
    }

    pub fn running(&self) -> usize {
        self.all.iter().filter(|agent| agent.ended.is_none()).count()
    }

    fn group(agent: &Agent, waiting: &[String]) -> Group {
        match &agent.ended {
            _ if waiting.contains(&agent.id) => Group::NeedsYou,
            None => Group::Working,
            Some((_, false, _)) => Group::Failed,
            Some((_, true, _)) => Group::Done,
        }
    }

    /// Those that fit the filter: who needs the person first, then by when they started.
    fn listed<'a>(&'a self, list: &AgentList, others: &Others<'a>, now: u64) -> Vec<(Group, Listed<'a>)> {
        let wanted = search::query(&list.filter.full_text());
        let fits =
            |texts: &[&str]| wanted.is_empty() || texts.iter().any(|text| search::contains(text, &wanted));
        let agent_fits = |agent: &&Agent| {
            let silence = agent.silence(others.waiting, now).unwrap_or_default();
            fits(&[&agent.name, &agent.task, &agent.model, &silence])
        };
        let sessions = others.beside.iter().filter(|beside| fits(&beside.texts()));
        let tasks = others.tasks.iter().filter(|task| fits(&[&task.title]));
        let agents = self.all.iter().filter(agent_fits);
        let mut listed: Vec<_> = sessions
            .map(|beside| (beside.state, Listed::Session(beside)))
            .chain(tasks.map(|task| (task.group(), Listed::Task(task))))
            .chain(agents.map(|agent| (Self::group(agent, others.waiting), Listed::Agent(agent))))
            .collect();
        listed.sort_by_key(|(group, _)| *group);
        listed
    }

    /// Move the mark by rows, or put it on the first one when it has none.
    pub fn step(&self, list: &mut AgentList, others: &Others<'_>, by: isize, now: u64) {
        let mut all: Vec<Who> = self.listed(list, others, now).iter().map(|(_, row)| row.who()).collect();
        all.push(Who::New);
        let at = list.marked.as_ref().and_then(|who| all.iter().position(|other| other == who));
        let at = at.map_or(0, |at| at.saturating_add_signed(by).min(all.len() - 1));
        list.marked = Some(all.swap_remove(at));
    }

    pub fn rows(&self, list: &AgentList, others: &Others<'_>, width: usize, height: usize, now: u64) -> Rows {
        let listed = self.listed(list, others, now);
        let groups = || {
            let agents = self.all.iter().map(|agent| Self::group(agent, others.waiting));
            let tasks = others.tasks.iter().map(Task::group);
            agents.chain(tasks).chain(others.beside.iter().map(|beside| beside.state))
        };
        let sessions = others.beside.iter().filter(|beside| beside.state != Group::Earlier).count();
        let running = others.tasks.iter().filter(|task| task.ended.is_none()).count();
        let counts = [
            (self.all.len(), "agent", "agents"),
            (running, "command", "commands"),
            (sessions, "other session", "other sessions"),
        ];
        let words = counts.iter().filter(|(count, ..)| *count > 0);
        let words: Vec<_> = words.map(|(count, one, many)| format::plural(*count, one, many)).collect();
        let words =
            if words.is_empty() { "Nothing runs, and no agents were here".into() } else { words.join("   ") };
        let mut title = Line::new(&text::shorten(&words, width), TEXT.bold());
        for group in [Group::NeedsYou, Group::Working, Group::Failed, Group::Done] {
            let count = groups().filter(|other| *other == group).count();
            if count > 0 {
                let name = group.name().to_lowercase();
                let name = if count > 1 { name.replace("needs", "need") } else { name };
                let words = format!("   {count} {name}");
                // Half a number is a wrong number.
                if title.width() + words.len() <= width {
                    title.push(&words, if group == Group::NeedsYou { WARN } else { SOFT });
                }
            }
        }
        let mut rows = vec![title, Line::default()];
        // A row, who is on it, and the mark of how it stands.
        type Row = (Line, Option<Who>, Option<(&'static str, Style)>);
        let mut body: Vec<Row> = Vec::new();
        let mut last = None;
        let name = if others.beside.is_empty() { NAME } else { NAME_WITH_SESSIONS }.min(width / 3);
        for (group, row) in &listed {
            if last != Some(*group) {
                if last.is_some() {
                    body.push((Line::default(), None, None));
                }
                body.push((Line::new(group.name(), SOFT), None, None));
                last = Some(*group);
            }
            let line = match row {
                Listed::Agent(agent) => agent.line(others.waiting, name, width, now),
                Listed::Session(beside) => beside.row(name, width, now),
                Listed::Task(task) => task.row(width, now),
            };
            body.push((line, Some(row.who()), Some(group.mark())));
        }
        if listed.is_empty() && !list.filter.is_empty() {
            body.push((Line::new("Nobody fits", SOFT), None, None));
        }
        if !body.is_empty() {
            body.push((Line::default(), None, None));
        }
        body.push((Line::new("New session", TEXT), Some(Who::New), Some(("+", SOFT))));
        let marked = body.iter().position(|(_, who, _)| who.is_some() && *who == list.marked);
        let room = height.saturating_sub(rows.len()).max(1);
        // The mark stays in the middle third, so that what comes next can be seen.
        let last_start = body.len().saturating_sub(room);
        let skipped = marked.map_or(0, |at| at.saturating_sub(room / 2)).min(last_start);
        let above = rows.len();
        let (mut marks, mut places) = (Vec::new(), Vec::new());
        for (at, (line, who, mark)) in body.into_iter().enumerate().skip(skipped).take(room) {
            if let Some(mark) = mark {
                marks.push((above + at - skipped, mark));
            }
            if let Some(who) = who {
                places.push((above + at - skipped, who));
            }
            rows.push(line);
        }
        Rows { rows, marks, places, marked: marked.and_then(|at| Some(at.checked_sub(skipped)? + above)) }
    }
}

/// The name of an agent, with the space behind it.
const NAME: usize = 18;
/// Sessions are called by their first prompt, which is longer.
const NAME_WITH_SESSIONS: usize = 30;

/// Who else belongs into the list.
pub struct Others<'a> {
    /// The agents that wait for an answer.
    pub waiting: &'a [String],
    pub beside: &'a [Beside],
    pub tasks: &'a [Task],
}

enum Listed<'a> {
    Agent(&'a Agent),
    Session(&'a Beside),
    Task(&'a Task),
}

impl Listed<'_> {
    fn who(&self) -> Who {
        match self {
            Self::Agent(agent) => Who::Agent(agent.id.clone()),
            Self::Session(beside) => beside.who.clone(),
            Self::Task(task) => Who::Task(task.id.clone()),
        }
    }
}

#[derive(Debug, Default)]
pub struct Rows {
    pub rows: Vec<Line>,
    /// How it stands with who is on a row.
    pub marks: Vec<(usize, (&'static str, Style))>,
    pub marked: Option<usize>,
    /// Who is on a row.
    pub places: Vec<(usize, Who)>,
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

    /// `no answer for 4m 00s`, when the model that works for it says nothing. A command that runs
    /// for long, or a question that waits for the person, is something else.
    fn silence(&self, waiting: &[String], now: u64) -> Option<String> {
        let silent = now.saturating_sub(self.heard);
        let waits_for_model =
            self.ended.is_none() && !waiting.contains(&self.id) && self.transcript.doing() != Doing::Working;
        (waits_for_model && silent >= SILENT_MS).then(|| format!("no answer for {}", format::elapsed(silent)))
    }

    /// Name, what it does or did, how long, what it cost.
    fn line(&self, waiting: &[String], column: usize, width: usize, now: u64) -> Line {
        let took = self.ended.as_ref().map_or(now, |(at, ..)| *at).saturating_sub(self.started);
        let right = if width < 40 {
            format!(" {}", format::elapsed(took))
        } else {
            format!("{:>8}{:>9}", format::elapsed(took), format::dollars(self.meter.dollars))
        };
        let name = if width < 40 { width.saturating_sub(right.len()) } else { column.saturating_sub(2) };
        let mut line = Line::new(&text::shorten(&text::exact(&self.name).replace('\n', " "), name), TEXT);
        if width < 40 {
            line.push(&" ".repeat(width.saturating_sub(line.width() + right.len())), TEXT);
            line.push(&right, SOFT);
            return line;
        }
        line.push(&" ".repeat(column.saturating_sub(line.width()).max(1)), TEXT);
        let silence = self.silence(waiting, now);
        let style = if silence.is_some() { WARN } else { SOFT };
        let what = match (&self.ended, silence) {
            (_, Some(silence)) => silence,
            (Some((_, _, said)), _) if !said.trim().is_empty() => said.clone(),
            // Its name alone doesn't say which one it is, and its task does.
            (None, _) if self.name == self.called => {
                self.transcript.last_line().unwrap_or_else(|| self.task.clone())
            }
            _ => self.task.clone(),
        };
        let room = width.saturating_sub(line.width() + right.len() + 1);
        line.push(&text::shorten(&text::prose(what.trim()).replace('\n', " "), room), style);
        line.push(&" ".repeat(width.saturating_sub(line.width() + right.len())), TEXT);
        line.push(&right, SOFT);
        line
    }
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

    fn waits(waiting: &[String]) -> Others<'_> {
        Others { waiting, beside: &[], tasks: &[] }
    }

    fn nobody() -> Others<'static> {
        waits(&[])
    }

    /// TUI-321, TUI-322
    #[test]
    fn the_mark_stays_on_its_agent() {
        let mut agents = agents(5);
        let mut list = AgentList::default();
        agents.step(&mut list, &nobody(), 0, 0);
        agents.step(&mut list, &nobody(), 1, 0);
        assert_eq!(list.marked, Some(Who::Agent("a2".into())));
        agents.add(Agent::new("new".into(), "new".into(), "m".into(), "t".into(), 5));
        let waiting = ["new".to_owned()];
        assert_eq!(list.marked, Some(Who::Agent("a2".into())));
        let rows = agents.rows(&list, &waits(&waiting), 80, 20, 60_000);
        assert!(rows.rows[3].text.starts_with("new"), "who needs the person comes first");
        assert!(rows.rows[rows.marked.unwrap()].text.starts_with("agent 2"));
        list.filter.type_text("zzz");
        agents.step(&mut list, &waits(&waiting), 1, 0);
        assert_eq!(list.marked, Some(Who::New));
        assert_eq!(agents.rows(&list, &waits(&waiting), 80, 20, 0).rows.len(), 5);
    }

    #[test]
    fn two_hundred_agents_fit_any_screen() {
        let agents = agents(200);
        for (width, height) in [(100, 40), (40, 10), (20, 5)] {
            let mut list = AgentList::default();
            agents.step(&mut list, &nobody(), 0, 0);
            for _ in 0..199 {
                let rows = agents.rows(&list, &nobody(), width, height, 60_000);
                assert!(rows.rows.len() <= height && rows.marked.is_some());
                assert!(rows.rows.iter().skip(1).all(|row| row.width() <= width), "{width}x{height}");
                agents.step(&mut list, &nobody(), 1, 0);
            }
            assert_eq!(list.marked, Some(Who::Agent("a198".into())));
        }
    }
}
