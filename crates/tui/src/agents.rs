//! The agents that work beside the main one, up to hundreds of them.

use crate::{
    app::Prompt,
    format,
    look::signs::{self, Mark},
    meter::Meter,
    search,
    style::{SOFT, Style, TEXT, WARN},
    text::{self, Line},
    transcript::{Doing, Transcript},
    work_list::{Row, WorkList},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    NeedsYou,
    Working,
    Failed,
    Stopped,
    Done,
}

impl Group {
    fn name(self) -> &'static str {
        match self {
            Self::NeedsYou => "Needs you",
            Self::Working => "Working",
            Self::Failed => "Failed",
            Self::Stopped => "Stopped",
            Self::Done => "Done",
        }
    }

    fn mark(self) -> Mark {
        match self {
            Self::NeedsYou => signs::NEEDS_YOU,
            Self::Working => signs::DOING,
            Self::Failed => signs::FAILED,
            Self::Stopped => signs::TO_DO,
            Self::Done => signs::DONE,
        }
    }
}

/// Which kind of agent does the work, and with which model.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Worker {
    /// Such as `explore`. Empty in sessions of earlier versions.
    pub kind: String,
    /// What requests call the model.
    pub model: String,
    /// What people call it, as far as that is known by now.
    pub title: String,
}

impl Worker {
    /// `explore · DeepSeek V4.1 Flash`
    pub fn in_words(&self) -> String {
        let parts = [&*text::exact(&self.kind), &*self.title];
        parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
    }
}

/// A model that says nothing for this long may be stuck.
const SILENT_MS: u64 = 60_000;

#[derive(Debug)]
pub struct Agent {
    pub id: String,
    pub name: String,
    pub model: String,
    /// Its definition, such as `explore`. Not known in sessions of earlier versions.
    pub kind: Option<String>,
    pub task: String,
    pub started: u64,
    /// The number of the event in which somebody asked for it, as far as that is known.
    pub called_at: Option<u64>,
    /// When it ended, whether it went well, and what it said.
    pub ended: Option<(u64, bool, String)>,
    pub was_stopped: bool,
    /// What it used, and how full its own conversation is.
    pub meter: Meter,
    /// When it last sent something.
    pub heard: u64,
    /// When it asked the person, while they haven't answered.
    pub needs_you_since: u64,
    /// The name it was given. With a number behind it when another one had it before, it is `name`.
    called: String,
    pub transcript: Transcript,
    /// What was typed for it and not sent.
    pub prompt: Prompt,
}

#[derive(Debug, Default)]
pub struct Agents {
    all: Vec<Agent>,
    /// What each has cost, for those who want to see it all the time.
    pub has_cost: bool,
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
                // Whoever goes on with it doesn't say it again.
                known.kind = agent.kind.or(known.kind.take());
                // Or it had ended, and somebody goes on with it.
                if known.ended.take().is_some() {
                    (known.started, known.heard, known.was_stopped) = (agent.started, agent.heard, false);
                }
            }
            // Agents that are asked for together start in any order. Here they stand as in the conversation.
            None => {
                let is_later = |other: &Agent| agent.called_at.is_some() && other.called_at > agent.called_at;
                let at = self.all.iter().position(is_later).unwrap_or(self.all.len());
                self.all.insert(at, agent);
            }
        }
    }

    pub fn get(&mut self, id: &str) -> Option<&mut Agent> {
        // The newest agents say the most.
        self.all.iter_mut().rev().find(|agent| agent.id == id)
    }

    pub fn transcripts(&mut self) -> impl Iterator<Item = &mut Transcript> {
        self.all.iter_mut().map(|agent| &mut agent.transcript)
    }

    pub fn find(&self, id: &str) -> Option<&Agent> {
        self.all.iter().rev().find(|agent| agent.id == id)
    }

    /// Those that are at work.
    pub fn at_work(&self) -> impl Iterator<Item = &str> {
        self.all.iter().filter(|agent| agent.ended.is_none()).map(|agent| agent.id.as_str())
    }

    pub fn running(&self) -> usize {
        self.all.iter().filter(|agent| agent.ended.is_none()).count()
    }

    pub fn count(&self) -> usize {
        self.all.len()
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// All of them, by when somebody asked for them, so that none moves when another ends.
    pub fn in_order(&self) -> &[Agent] {
        &self.all
    }

    /// The next one beside the marked one.
    pub fn step_aside(&self, list: &mut WorkList, by: isize) {
        let at = self.all.iter().position(|agent| Some(&agent.id) == list.marked.as_ref()).unwrap_or(0);
        let at = at.saturating_add_signed(by).min(self.all.len().saturating_sub(1));
        list.marked = self.all.get(at).map(|agent| agent.id.clone());
    }

    /// `3 agents   2 working   1 done`
    pub fn totals(&self, waiting: &[String]) -> Line {
        let mut title = Line::new(&format::plural(self.all.len(), "agent", "agents"), TEXT.bold());
        for group in [Group::NeedsYou, Group::Working, Group::Failed, Group::Stopped, Group::Done] {
            let count = self.all.iter().filter(|agent| Self::group(agent, waiting) == group).count();
            if count > 0 {
                let name = group.name().to_lowercase();
                let name = if count > 1 { name.replace("needs", "need") } else { name };
                title.push(&format!("   {count} {name}"), if group == Group::NeedsYou { WARN } else { SOFT });
            }
        }
        title
    }

    pub fn group(agent: &Agent, waiting: &[String]) -> Group {
        match &agent.ended {
            _ if waiting.contains(&agent.id) => Group::NeedsYou,
            None => Group::Working,
            Some((_, false, _)) if agent.was_stopped => Group::Stopped,
            Some((_, false, _)) => Group::Failed,
            Some((_, true, _)) => Group::Done,
        }
    }

    /// The agents that fit the words: who needs the person first, then by when they started. `model` gives the name that
    /// people know a model by.
    pub fn listed(
        &self,
        wanted: &str,
        waiting: &[String],
        model: &dyn Fn(&str) -> String,
        now: u64,
    ) -> Vec<Row> {
        let fits = |agent: &&Agent| {
            let silence = agent.silence(waiting, now).unwrap_or_default();
            let texts = [&agent.name, &agent.task, &agent.model, &silence];
            wanted.is_empty() || texts.iter().any(|text| search::contains(text, wanted))
        };
        let row = |agent: &Agent| {
            let group = Self::group(agent, waiting);
            Row {
                id: agent.id.clone(),
                head: group.name(),
                rank: group as u8,
                mark: group.mark(),
                name: text::exact(&agent.name).replace('\n', " "),
                worker: agent.worker(model(&agent.model)).in_words(),
                last: agent.did_last(waiting, now),
                took: agent.time(waiting, now),
                spent: self.has_cost.then(|| agent.meter.spent.text()),
            }
        };
        let mut listed: Vec<Row> = self.all.iter().filter(fits).map(row).collect();
        listed.sort_by_key(|row| row.rank);
        listed
    }
}

impl Agent {
    pub fn new(id: String, name: String, model: String, task: String, now: u64) -> Self {
        Self {
            id,
            called: name.clone(),
            name,
            model,
            kind: None,
            task,
            started: now,
            called_at: None,
            ended: None,
            was_stopped: false,
            meter: Meter::default(),
            heard: now,
            needs_you_since: now,
            transcript: Transcript::default(),
            prompt: Prompt::default(),
        }
    }

    /// `no answer for 4m 00s`, when the model that works for it says nothing. A command that runs
    /// for long, or a question that waits for the person, is something else.
    pub fn silence(&self, waiting: &[String], now: u64) -> Option<String> {
        let silent = now.saturating_sub(self.heard);
        let waits_for_model =
            self.ended.is_none() && !waiting.contains(&self.id) && self.transcript.doing() != Doing::Working;
        (waits_for_model && silent >= SILENT_MS).then(|| format!("no answer for {}", format::elapsed(silent)))
    }

    /// Who works, beside its name: the kind stands there only where that doesn't say it already. `model` is the name
    /// that people know it by.
    pub fn worker(&self, model: String) -> Worker {
        let kind = self.kind.clone().filter(|kind| *kind != self.called);
        Worker { kind: kind.unwrap_or_default(), model: self.model.clone(), title: model }
    }

    /// How long it has worked, or did.
    pub fn took(&self, now: u64) -> u64 {
        self.ended.as_ref().map_or(now, |(at, ..)| *at).saturating_sub(self.started)
    }

    /// For the rows: how long it has waited for the person, or else worked.
    pub fn time(&self, waiting: &[String], now: u64) -> u64 {
        if Agents::group(self, waiting) == Group::NeedsYou {
            now.saturating_sub(self.needs_you_since)
        } else {
            self.took(now)
        }
    }

    /// What it does, or what it said at its end.
    fn did_last(&self, waiting: &[String], now: u64) -> (String, Style) {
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
        (text::prose(what.trim()).replace('\n', " "), style)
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

    #[test]
    fn who_needs_the_person_comes_first() {
        let mut agents = agents(5);
        agents.add(Agent::new("new".into(), "new".into(), "m".into(), "t".into(), 5));
        let listed = |wanted: &str| agents.listed(wanted, &["new".to_owned()], &str::to_owned, 60_000);
        let names: Vec<String> = listed("").into_iter().map(|row| row.name).collect();
        assert_eq!(names, ["new", "agent 1", "agent 2", "agent 4", "agent 3", "agent 0"]);
        assert_eq!(listed("zzz").len(), 0);
    }
}
