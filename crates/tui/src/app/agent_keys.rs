//! The list of agents, and the way into one of them and back.

use super::*;
use crate::{
    agents::{Agents, Group},
    areas::Hit,
    look::{frame, side},
    style::GOOD,
};

impl App {
    /// The agents, then the steps of the work, then neither. What there is none of is passed over.
    pub(super) fn next_list(&mut self) {
        let was_open = self.agent_list.take().is_some();
        // A question stands where they would.
        let has_steps = self.questions.is_empty() && !self.transcript.steps().is_empty();
        if was_open {
            (self.came_to_steps, self.shows_steps) = (has_steps, self.shows_steps || has_steps);
        } else if std::mem::take(&mut self.came_to_steps) && self.shows_steps {
            self.shows_steps = false;
        } else if has_steps && self.agents.is_empty() {
            self.shows_steps = !self.shows_steps;
        } else {
            self.open_agents();
        }
    }

    pub(super) fn open_agents(&mut self) {
        if self.agents.is_empty() {
            return self.say("No other agents have worked here");
        }
        self.page = None;
        let mut list = AgentList { marked: self.shown_agent.clone(), ..AgentList::default() };
        self.agents.step(&mut list, &self.questions.agents(), 0, self.now);
        self.agent_list = Some(list);
    }

    pub(super) fn agents_key(&mut self, key: Key) {
        let waiting = self.questions.agents();
        let Some(list) = &mut self.agent_list else { return };
        match key.code {
            Code::Escape => self.agent_list = None,
            // No name begins like that. It is a command, so it goes where commands are written.
            Code::Char('/') if list.filter.is_empty() && !(key.ctrl || key.alt) => {
                self.agent_list = None;
                self.known_key(key);
            }
            Code::Left | Code::Up if self.places.has_columns => self.agents.step_aside(list, -1),
            Code::Right | Code::Down if self.places.has_columns => self.agents.step_aside(list, 1),
            Code::Char(number @ '1'..='9') if self.places.has_columns && !(key.ctrl || key.alt) => {
                let at = number as usize - '1' as usize;
                if let Some(id) = self.agents.in_order().get(at).map(|agent| agent.id.clone()) {
                    self.agent_list = None;
                    self.show_agent(Some(id));
                }
            }
            Code::Up => self.agents.step(list, &waiting, -1, self.now),
            Code::Down => self.agents.step(list, &waiting, 1, self.now),
            Code::PageUp => self.agents.step(list, &waiting, -10, self.now),
            Code::PageDown => self.agents.step(list, &waiting, 10, self.now),
            Code::Enter => {
                if let Some(id) = list.marked.clone() {
                    self.agent_list = None;
                    self.show_agent(Some(id));
                }
            }
            Code::Char('x') if key.ctrl => {
                let Some(id) = list.marked.clone() else { return };
                let Some(agent) = self.agents.get(&id).filter(|agent| agent.ended.is_none()) else {
                    return self.say("It has already ended");
                };
                let stops = Again::StopAgent(id.clone());
                let words = format!("ctrl+x again stops {}. What it did stays", agent.name);
                if self.is_second(&stops) {
                    self.commands.push(Command::AgentStop { agent_id: id });
                } else {
                    self.ask_again(stops, &words);
                }
            }
            _ => {
                list.filter.key(key);
                self.agents.step(list, &waiting, 0, self.now);
            }
        }
    }

    /// The marked one is at work.
    pub(super) fn can_stop_marked(&self) -> bool {
        let marked = self.agent_list.as_ref().and_then(|list| list.marked.as_deref());
        marked.and_then(|id| self.agents.find(id)).is_some_and(|agent| agent.ended.is_none())
    }

    /// A paste looks for an agent as typing does. The prompt behind the list isn't there to be seen.
    pub(super) fn look_for_agents(&mut self, text: &str) {
        let waiting = self.questions.agents();
        if let Some(list) = &mut self.agent_list {
            list.filter.type_text(text.trim().lines().next().unwrap_or_default());
            self.agents.step(list, &waiting, 0, self.now);
        }
    }

    /// All of them at once. The second press does it, and the work of the main agent goes on.
    pub(super) fn stop_all_agents(&mut self) {
        let at_work: Vec<String> = self.agents.at_work().map(str::to_owned).collect();
        let is_second = self.is_second(&Again::StopAllAgents);
        let count = format::plural(at_work.len(), "agent", "agents");
        if at_work.is_empty() {
            self.say("No agents are at work");
        } else if is_second {
            self.say(&format!("Stopping {count}. What they did stays"));
            self.commands.extend(at_work.into_iter().map(|agent_id| Command::AgentStop { agent_id }));
        } else {
            self.ask_again(Again::StopAllAgents, &format!("alt+x again stops {count}. The session goes on"));
        }
    }

    /// Put another conversation on the screen. Each keeps its place and its prompt.
    pub(super) fn show_agent(&mut self, id: Option<String>) {
        if id == self.shown_agent {
            return;
        }
        self.changes += 1;
        self.selecting.clear();
        self.transcript.close_peeked();
        self.close_list();
        // The one on screen goes back to where it is kept.
        let (transcript, prompt) =
            (std::mem::take(&mut self.transcript), self.change_prompt(Prompt::default()));
        match self.shown_agent.take().and_then(|id| self.agents.get(&id)) {
            Some(agent) => (agent.transcript, agent.prompt) = (transcript, prompt),
            None => self.parked = (transcript, prompt),
        }
        let next = match id.as_deref().and_then(|id| self.agents.get(id)) {
            Some(agent) => {
                self.shown_agent = id;
                (std::mem::take(&mut agent.transcript), std::mem::take(&mut agent.prompt))
            }
            None => std::mem::take(&mut self.parked),
        };
        self.transcript = next.0;
        self.change_prompt(next.1);
        self.transcript.set_view(self.look.view);
        self.reading = None;
    }

    /// A few of them, with what each does. False when there are more, or no room for it.
    pub(super) fn draw_side(
        &mut self,
        screen: &mut Screen,
        place: &Place,
        first: usize,
        bottom: usize,
    ) -> bool {
        self.places.has_columns = false;
        let Some(list) = self.agent_list.as_ref().filter(|list| list.filter.is_empty()) else { return false };
        let height = bottom.saturating_sub(first);
        let count = self.agents.in_order().len();
        if !side::fits(count, place, height) {
            return false;
        }
        let waiting = self.questions.agents();
        let marked = self.agents.in_order().iter().position(|agent| Some(&agent.id) == list.marked.as_ref());
        let shown = self.shown_agent.clone();
        // The conversation on the screen isn't where it is kept.
        let column = |agent: &Agent| {
            let is_shown = shown.as_ref() == Some(&agent.id);
            let transcript = if is_shown { &self.transcript } else { &agent.transcript };
            let worker = agent.worker(self.model_title(&agent.model)).in_words();
            side::Column { worker, ..column(agent, transcript, &waiting, self.now) }
        };
        let columns: Vec<side::Column> = self.agents.in_order().iter().map(column).collect();
        let totals = self.agents.totals(&waiting);
        let main = if shown.is_some() { &self.parked.0 } else { &self.transcript };
        let began = main.last_exchange();
        let marked = marked.unwrap_or(0);
        let id = columns[marked].id.clone();
        let (rows, _) = side::arrange(height);
        // A single one has two more, because its name isn't there again.
        let wanted = if rows > 0 { rows + 2 } else { 0 };
        let can_stop = self.can_stop_marked();
        let below = match self.agents.get(&id) {
            Some(agent) if shown.as_ref() != Some(&id) => agent.transcript.tail(place.width, wanted),
            _ => self.transcript.tail(place.width, wanted),
        };
        side::Side { totals, columns, marked, began, below, can_stop }.draw(screen, place, first, height);
        if let Some(said) = self.said_now(true) {
            // It covers the keys, and one of them may be what it speaks of.
            let line = said.shortened(place.width, SOFT);
            screen.paint(place.mark, bottom - 1, place.right, TEXT);
            screen.put_line(place.left, bottom - 1, place.right, &line);
        }
        self.places.has_columns = true;
        true
    }

    pub(super) fn draw_agents(&mut self, screen: &mut Screen, place: &Place, first: usize, height: usize) {
        let waiting = self.questions.agents();
        let Some(list) = &self.agent_list else { return };
        let rows = {
            let model = |id: &str| self.model_title(id);
            self.agents.rows(list, &waiting, &model, (place.width, height.saturating_sub(1)), self.now)
        };
        for (at, line) in rows.rows.iter().enumerate() {
            screen.put_line(place.left, first + at, place.right, line);
        }
        for (at, (mark, style)) in rows.marks {
            frame::put_sign(screen, place, first + at, signs::badge(mark, style));
        }
        for (at, id) in rows.agents {
            screen.areas.push(Area::new(first + at, place.mark..place.right, Hit::Agent(id)));
        }
        if let Some(at) = rows.marked {
            screen.highlight(place.mark, first + at, place.right, Paper::Chosen);
        }
    }
}

fn column(agent: &Agent, transcript: &Transcript, waiting: &[String], now: u64) -> side::Column {
    let words = |words: &str| words.to_owned();
    let state = match Agents::group(agent, waiting) {
        Group::NeedsYou => (words("Needs you"), WARN),
        Group::Done => (words("Done"), GOOD),
        Group::Failed => (words("Failed"), BAD),
        Group::Stopped => (words("Stopped"), WARN),
        Group::Working => match (agent.silence(waiting, now), transcript.at_work()) {
            (Some(silence), _) => (silence, WARN),
            (None, Some(work)) => (words(work), ACCENT),
            (None, None) => {
                (words(if transcript.doing() == Doing::Writing { "Writing" } else { "Thinking" }), ACCENT)
            }
        },
    };
    let said = match &agent.ended {
        Some((_, _, said)) if !said.trim().is_empty() => Some(said.clone()),
        // The end of a long thought is what it thinks now. Its task stands above its rows already.
        _ => transcript.said_last().map(str::to_owned).or_else(|| {
            transcript
                .last_thought()
                .map(|thought| thought.rsplit("\n\n").next().unwrap_or(thought).to_owned())
        }),
    };
    side::Column {
        id: agent.id.clone(),
        name: text::exact(&agent.name).replace('\n', " "),
        worker: String::new(),
        state,
        took: format::elapsed(agent.time(waiting, now)),
        says: said.unwrap_or_else(|| agent.task.clone()),
        files: transcript.files_in_hand(2),
    }
}
