//! The list of agents, and the way into one of them and back.

use super::{draw::Place, *};
use crate::areas::Hit;

impl App {
    pub(super) fn open_agents(&mut self) {
        let marked = self.shown_agent.clone().map(Who::Agent);
        self.agent_list = Some(AgentList { marked, ..AgentList::default() });
        self.move_in_list(0);
    }

    fn move_in_list(&mut self, by: isize) {
        let (waiting, beside) = (self.questions.agents(), self.others());
        let Some(list) = &mut self.agent_list else { return };
        let others = Others { waiting: &waiting, beside: &beside, tasks: self.tasks.all() };
        self.agents.step(list, &others, by, self.now);
    }

    pub(super) fn agents_key(&mut self, key: Key) {
        let Some(list) = &mut self.agent_list else { return };
        let stopping = list.stopping.take();
        match key.code {
            // First the filter goes, then the list.
            Code::Escape if !list.filter.is_empty() => {
                list.filter.clear();
                self.move_in_list(0);
            }
            Code::Escape => self.agent_list = None,
            Code::Up => self.move_in_list(-1),
            Code::Down => self.move_in_list(1),
            Code::PageUp => self.move_in_list(-10),
            Code::PageDown => self.move_in_list(10),
            Code::Enter => {
                if let Some(who) = list.marked.clone() {
                    self.go_to(who);
                }
            }
            Code::Char('x') if key.ctrl => {
                if let Some(who) = list.marked.clone() {
                    self.stop_in_list(&who, stopping.as_ref() == Some(&who));
                }
            }
            _ => {
                list.filter.key(key);
                self.move_in_list(0);
            }
        }
    }

    /// Enter and a click on a row of the list.
    pub(super) fn go_to(&mut self, who: Who) {
        self.agent_list = None;
        match who {
            Who::Agent(id) => self.show_agent(Some(id)),
            Who::Task(id) => match self.tasks.find(&id).map(|task| (task.title.clone(), task.file.clone())) {
                Some((title, Some(file))) => self.effects.push(Effect::ReadOutput { title, file }),
                _ => self.say("What it printed was not kept"),
            },
            Who::Here(place) => self.effects.push(Effect::Go(place)),
            Who::Stored(id) => {
                let is_elsewhere = self
                    .stored
                    .iter()
                    .any(|beside| beside.who == Who::Stored(id.clone()) && beside.is_elsewhere);
                if is_elsewhere {
                    return self.say("Another window has it open. Go on there, or close it first");
                }
                self.effects.push(Effect::Visit(id));
            }
            Who::New => self.effects.push(Effect::Switch(None)),
        }
    }

    /// The first time it says what would happen, and the second time it does it.
    fn stop_in_list(&mut self, who: &Who, is_sure: bool) {
        let (name, is_at_work) = match who {
            Who::Agent(id) => {
                let Some(agent) = self.agents.get(id) else { return };
                (agent.name.clone(), agent.ended.is_none())
            }
            Who::Here(_) => {
                let Some(beside) = self.beside.iter().find(|beside| beside.who == *who) else { return };
                (beside.title.clone(), matches!(beside.state, Group::Working | Group::NeedsYou))
            }
            Who::Task(id) => {
                let Some(task) = self.tasks.find(id) else { return };
                (text::shorten(&task.title, 40).into_owned(), task.ended.is_none())
            }
            Who::Stored(_) | Who::New => return self.say("Nothing of it runs here"),
        };
        if !is_at_work {
            return self.say("It has already ended");
        }
        if !is_sure {
            if let Some(list) = &mut self.agent_list {
                list.stopping = Some(who.clone());
            }
            let name = text::shorten(&text::exact(&name), 40).into_owned();
            return self.say(&format!("ctrl+x again stops {name}. What it did stays"));
        }
        match who {
            Who::Agent(id) => self.commands.push(Command::AgentStop { agent_id: id.clone() }),
            Who::Task(id) => self.commands.push(Command::Stop { id: id.clone() }),
            Who::Here(place) => self.effects.push(Effect::StopOther(*place)),
            Who::Stored(_) | Who::New => {}
        }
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
        let (waiting, beside) = (self.questions.agents(), self.others());
        let Some(list) = &self.agent_list else { return };
        let others = Others { waiting: &waiting, beside: &beside, tasks: self.tasks.all() };
        let rows = self.agents.rows(list, &others, place.width, height.saturating_sub(1), self.now);
        for (at, line) in rows.rows.iter().enumerate() {
            screen.put_line(place.left, 1 + at, place.right, line);
        }
        for (at, (mark, style)) in rows.marks {
            screen.put(place.mark, 1 + at, place.left, mark, style);
        }
        for (at, who) in rows.places {
            screen.areas.push(Area::new(1 + at, place.mark..place.right, Hit::Who(who)));
        }
        if let Some(at) = rows.marked {
            screen.highlight(place.mark, 1 + at, place.right, Paper::Selected);
        }
    }
}
