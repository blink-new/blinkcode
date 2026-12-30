//! What a person does with a swarm, and what the screen does with its steps.

use super::*;
use crate::menu::Item;

/// Whether the list of agents speaks about this swarm: from its start until its result is taken.
pub(super) fn is_shown(swarm: &Swarm) -> bool {
    swarm.is_open() && !swarm.progress.is_empty()
}

impl App {
    /// The swarm that the list and the line under the prompt speak about.
    pub(super) fn open_swarm(&self) -> Option<&Swarm> {
        self.swarm.as_ref().filter(|swarm| is_shown(swarm))
    }

    /// Everything that `/swarm` can be followed by.
    pub(super) fn swarm_wish(&mut self, wish: swarm::Wish) {
        let plan = self.swarm.as_ref().filter(|swarm| swarm.phase == SwarmPhase::Proposed);
        let plan = plan.map(|swarm| swarm.plan.clone());
        match (wish, plan) {
            (swarm::Wish::Order(order), _) => self.commands.push(Command::Swarm(order)),
            (swarm::Wish::Look, Some(plan)) => self.open(What::Swarm(swarm::Proposal::new(plan))),
            (swarm::Wish::Look, None) if self.open_swarm().is_some() => self.open_agents(),
            (swarm::Wish::Look, None) => {
                self.say("Several agents on one large job: /swarm and what should be true at the end");
            }
            (swarm::Wish::Start(_), None) => {
                self.say("There is no plan to start. /swarm and the job makes one")
            }
            (swarm::Wish::Start(text), Some(plan)) => match swarm::from_text(&text, &plan) {
                Ok(plan) => self.commands.push(Command::Swarm(SwarmOrder::Start { plan })),
                Err(why) => {
                    // Nothing of what was typed is lost.
                    self.draft.set(&format!("/swarm start{text}"));
                    self.is_command = true;
                    self.say(&why);
                }
            },
            (swarm::Wish::Wrong(why), _) => self.say(&why),
        }
    }

    /// A step of the swarm: into the conversation, and as a question where it is one.
    pub(super) fn swarm_step(&mut self, step: &SwarmStep) {
        let Some(swarm) = &self.swarm else { return };
        let (job, now) = (swarm.plan.job.clone(), self.now);
        let goal = match step {
            SwarmStep::TaskStarted { task, .. } => {
                swarm.position(task).map(|at| swarm.plan.tasks[at].goal.clone())
            }
            _ => None,
        };
        if let Some((words, style)) = swarm::told(step, swarm) {
            self.transcript_of(None).note(&words, style);
        }
        // Whoever started or ended it, the question about it is answered.
        let is_answered = matches!(
            step,
            SwarmStep::Started { .. }
                | SwarmStep::Dismissed
                | SwarmStep::Applied { .. }
                | SwarmStep::Discarded
        );
        if is_answered && matches!(&self.panel, Some(Panel { what: What::Swarm(_) | What::Loss(_), .. })) {
            self.panel = None;
        }
        match step {
            SwarmStep::Proposed { plan } => {
                self.notify("The plan for the swarm waits for you".to_owned());
                self.open(What::Swarm(swarm::Proposal::new(plan.clone())));
            }
            // One agent can do it: the words are there, and Enter sends them.
            SwarmStep::NoPlan { .. } if self.draft.is_empty() && self.shown_agent.is_none() => {
                self.draft.set(&job)
            }
            SwarmStep::WouldLose { what } => self.open(What::Loss(what.clone())),
            SwarmStep::TaskStarted { task, agent, .. } => {
                if let Some(agent) = self.agents.get(agent) {
                    // Its first words are the same for all workers. What it is there for says more.
                    agent.works_on(task, goal.unwrap_or_default());
                }
            }
            SwarmStep::Paused { .. } => self.notify("The swarm is paused".to_owned()),
            SwarmStep::Finished { .. } => self.notify("The swarm is done".to_owned()),
            SwarmStep::Applied { files } => {
                let files = files.len() as u64;
                self.transcript_of(None).files_are_back(files, now);
            }
            _ => {}
        }
    }

    /// The parts of an open swarm for the list behind `@`, before any file. Only at the very
    /// beginning of a prompt the name of a part means whoever works on it.
    pub(super) fn parts_that_fit(&self, menu: &Menu) -> Vec<Item> {
        let Some(swarm) = self.open_swarm().filter(|_| menu.from == 1) else { return Vec::new() };
        let mut items: Vec<Item> = swarm
            .tasks()
            .map(|(task, _)| {
                let goal = task.goal.lines().next().unwrap_or_default();
                Item::new(&task.name, format!("part of the swarm: {goal}")).that_wants_more(true)
            })
            .collect();
        items.push(Item::new("all", "everybody who works on the swarm").that_wants_more(true));
        let names = items.iter().map(|item| item.label.as_str());
        let order = fuzzy::best(&menu.query, names, items.len(), || false).unwrap_or_default();
        if menu.query.is_empty() { items } else { order.into_iter().map(|at| items[at].clone()).collect() }
    }

    /// Sends the draft to the part it names. `false` when it names none.
    pub(super) fn tell_a_part(&mut self, text: &str) -> bool {
        let Some(order) = self.words_for_a_part(text) else { return false };
        if self.draft.parts().iter().any(|part| !matches!(part, Part::Text { .. })) {
            // Nothing is dropped without a word, so all of it stays.
            self.say("A part of a swarm gets words only. Take the attachment out first");
            return true;
        }
        self.draft.take();
        self.say("They read it before their next step");
        self.commands.push(Command::Swarm(order));
        true
    }

    /// Words that begin with `@` and the name of a part are for whoever works on it.
    fn words_for_a_part(&self, text: &str) -> Option<SwarmOrder> {
        let (name, words) = text.trim().strip_prefix('@')?.split_once(char::is_whitespace)?;
        let swarm = self.open_swarm()?;
        let is_known = name == "all" || swarm.position(name).is_some();
        let words = words.trim();
        (is_known && !words.is_empty())
            .then(|| SwarmOrder::Tell { task: name.to_owned(), text: words.to_owned() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::composer::Chip;

    /// A part can't be shown a picture. The person hears that, and the whole prompt stays.
    #[test]
    fn a_picture_for_a_part_is_never_dropped_in_silence() {
        let mut app = App::new(Options::default());
        for line in include_str!("../../tests/sessions/swarm.jsonl").lines() {
            app.event(serde_json::from_str(line).unwrap());
        }
        app.questions.withdraw("1");
        app.take_commands();
        app.draft.type_text("@orders make it look like ");
        app.draft.attach(Chip::image("one.png", "/tmp/one.png", "image/png", "AAAA".into()));
        app.input(Input::Key(Key::new(Code::Enter)));
        assert!(app.take_commands().is_empty());
        assert!(app.draft.full_text().contains("@orders make it look like"), "{}", app.draft.full_text());
        assert_eq!(app.draft.parts().len(), 2);
        app.draft.take();
        app.draft.type_text("@orders use tabs");
        app.input(Input::Key(Key::new(Code::Enter)));
        assert!(matches!(&app.take_commands()[..], [Command::Swarm(SwarmOrder::Tell { .. })]));
    }
}
