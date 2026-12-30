//! The list of agents, and the way into one of them and back.

use super::{draw::Place, *};
use crate::{areas::Hit, swarm::Standing};

impl App {
    pub(super) fn open_agents(&mut self) {
        if self.agents.is_empty() && self.open_swarm().is_none() {
            return self.say("No other agents have worked here");
        }
        let mut list = AgentList { marked: self.shown_agent.clone(), ..AgentList::default() };
        self.agents.step(&mut list, &self.questions.agents(), self.open_swarm(), 0, self.now);
        self.agent_list = Some(list);
    }

    pub(super) fn agents_key(&mut self, key: Key) {
        let waiting = self.questions.agents();
        let swarm = self.swarm.as_ref().filter(|swarm| super::swarming::is_shown(swarm));
        let Some(list) = &mut self.agent_list else { return };
        let stopping = list.stopping.take();
        match key.code {
            // First the filter goes, then the list.
            Code::Escape if !list.filter.is_empty() => {
                list.filter.clear();
                self.agents.step(list, &waiting, swarm, 0, self.now);
            }
            Code::Escape => self.agent_list = None,
            Code::Up => self.agents.step(list, &waiting, swarm, -1, self.now),
            Code::Down => self.agents.step(list, &waiting, swarm, 1, self.now),
            Code::PageUp => self.agents.step(list, &waiting, swarm, -10, self.now),
            Code::PageDown => self.agents.step(list, &waiting, swarm, 10, self.now),
            Code::Enter => {
                if let Some(id) = list.marked.clone() {
                    self.open_listed(id);
                }
            }
            Code::Char('x') if key.ctrl => {
                let Some(id) = list.marked.clone() else { return };
                // A part of a swarm is stopped by its name, whoever works on it and whether
                // anybody does.
                let part = part_of(&id).or_else(|| Some(&swarm?.task_of(&id)?.name)).map(str::to_owned);
                let agent = self.agents.get(&id);
                let has_ended = agent.as_ref().is_some_and(|agent| agent.ended.is_some());
                let standing = swarm.and_then(|swarm| swarm::standing(swarm, &id, has_ended));
                let is_over = matches!(standing, Some(Standing::Done | Standing::Failed));
                if is_over || has_ended && standing.is_none() {
                    return self.say("It has already ended");
                }
                if stopping.as_ref() == Some(&id) {
                    self.commands.push(match part {
                        Some(task) => Command::Swarm(SwarmOrder::Stop { task: Some(task) }),
                        None => Command::AgentStop { agent_id: id },
                    });
                } else {
                    let name = part.or_else(|| agent.map(|agent| agent.name.clone())).unwrap_or_default();
                    list.stopping = Some(id);
                    self.say(&format!("ctrl+x again stops {name}. What it did stays"));
                }
            }
            _ => {
                list.filter.key(key);
                self.agents.step(list, &waiting, swarm, 0, self.now);
            }
        }
    }

    /// What Enter and a click do on a row of the list.
    pub(super) fn open_listed(&mut self, id: String) {
        if let Some(part) = part_of(&id) {
            return self.say(&format!("Nobody works on {part} yet"));
        }
        self.agent_list = None;
        self.show_agent(Some(id));
    }

    /// Put another conversation on the screen. Each keeps its place and its draft.
    pub(super) fn show_agent(&mut self, id: Option<String>) {
        if id == self.shown_agent {
            return;
        }
        self.selecting.clear();
        // The one on screen goes back to where it is kept.
        let (transcript, draft) = (std::mem::take(&mut self.transcript), std::mem::take(&mut self.draft));
        match self.shown_agent.take().and_then(|id| self.agents.get(&id)) {
            Some(agent) => (agent.transcript, agent.draft) = (transcript, draft),
            None => self.parked = (transcript, draft),
        }
        let next = match id.as_deref().and_then(|id| self.agents.get(id)) {
            Some(agent) => {
                self.shown_agent = id;
                (std::mem::take(&mut agent.transcript), std::mem::take(&mut agent.draft))
            }
            None => std::mem::take(&mut self.parked),
        };
        (self.transcript, self.draft) = next;
        (self.menu, self.reading, self.is_command) = (None, None, false);
    }

    pub(super) fn draw_agents(&mut self, screen: &mut Screen, place: &Place, height: usize) {
        let waiting = self.questions.agents();
        let Some(list) = &self.agent_list else { return };
        let swarm = self.open_swarm();
        let rows = self.agents.rows(list, &waiting, swarm, place.width, height.saturating_sub(1), self.now);
        for (at, line) in rows.rows.iter().enumerate() {
            screen.put_line(place.left, 1 + at, place.right, line);
        }
        for (at, (mark, style)) in rows.marks {
            screen.put(place.mark, 1 + at, place.left, mark, style);
        }
        for (at, id) in rows.agents {
            screen.areas.push(Area::new(1 + at, place.mark..place.right, Hit::Agent(id)));
        }
        if let Some(at) = rows.marked {
            screen.highlight(place.mark, 1 + at, place.right, Paper::Selected);
        }
    }
}
