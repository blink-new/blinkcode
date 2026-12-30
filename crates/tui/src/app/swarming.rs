//! What a person does with a swarm, and what the screen does with its steps.

use super::*;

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
            (swarm::Wish::Look, Some(plan)) => self.open(What::Swarm(plan)),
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
                self.open(What::Swarm(plan.clone()));
            }
            // One agent can do it: the words are there, and Enter sends them.
            SwarmStep::NoPlan { .. } if self.draft.is_empty() && self.shown_agent.is_none() => {
                self.draft.set(&job)
            }
            SwarmStep::WouldLose { what } => self.open(What::Loss(what.clone())),
            SwarmStep::TaskStarted { task, agent, .. } => {
                if let Some(agent) = self.agents.get(agent) {
                    // Its first words are the same for all workers. What it is there for says more.
                    agent.name.clone_from(task);
                    agent.task = goal.unwrap_or_default();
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

    /// Words that begin with `@` and the name of a part are for whoever works on it.
    pub(super) fn words_for_a_part(&self, text: &str) -> Option<SwarmOrder> {
        let (name, words) = text.trim().strip_prefix('@')?.split_once(char::is_whitespace)?;
        let swarm = self.open_swarm()?;
        let is_known = name == "all" || swarm.position(name).is_some();
        let words = words.trim();
        (is_known && !words.is_empty())
            .then(|| SwarmOrder::Tell { task: name.to_owned(), text: words.to_owned() })
    }
}
