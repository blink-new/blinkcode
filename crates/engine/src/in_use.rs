//! What a skill changes for the agent that uses it: rights, model and effort until the turn is
//! over, and hooks from then on.

use blinkcode_protocol::{Effort, EventBody};

use crate::{
    host::{AgentHost, Wanted},
    lock,
    ports::{Author, Lending, Loan, SkillText},
};

/// What holds for one agent because of the skills it uses.
#[derive(Default)]
pub(crate) struct InUse {
    loans: Vec<Loan>,
    /// The refusals among the rules, for the agents this one starts.
    denied: Vec<String>,
    without_tools: bool,
    model: Option<String>,
    effort: Option<Effort>,
}

impl InUse {
    pub fn apply(&self, wanted: &mut Wanted) {
        if let Some(model) = &self.model {
            wanted.model.clone_from(model);
        }
        wanted.effort = self.effort.or(wanted.effort);
    }

    pub fn denied(&self) -> &[String] {
        &self.denied
    }

    /// Each new prompt says anew whether its answer needs none.
    pub fn go_without_tools(&mut self, is_without: bool) {
        self.without_tools = is_without;
    }

    pub fn is_without_tools(&self) -> bool {
        self.without_tools
    }
}

impl AgentHost {
    /// Lets everything a skill brings count, except its text. `with_model` is for a turn the person
    /// started with it: a model can't move its own turn to another one.
    pub fn take_in(&self, name: &str, skill: &SkillText, with_model: bool) {
        for text in &skill.says {
            self.tell(text.clone());
        }
        self.shared.hooks.add(self.id.as_deref(), &skill.hooks);
        if self.borrow_rules(&skill.lending(name))
            && let Some(text) = &skill.rights
        {
            self.tell(text.clone());
        }
        let model = skill.model.as_deref().filter(|_| with_model).and_then(|model| {
            let found = self.shared.parts.catalog.find(model);
            found
                .map_err(|why| self.tell(format!("{name} asks for another model, and keeps yours. {why}")))
                .ok()
        });
        let mut now = lock(&self.in_use);
        now.model = model.or(now.model.take());
        now.effort = skill.effort.or(now.effort);
    }

    /// What was taken away from the one above is taken away here too. Its rights stay with it.
    pub fn borrow_refusals(&self, deny: &[String]) {
        let from = Author::Person;
        self.borrow_rules(&Lending { skill: "Your skill", from, allow: &[], deny, approved: None });
    }

    /// Rules that end with the turn. False when none count.
    pub fn borrow_rules(&self, wish: &Lending<'_>) -> bool {
        let Lending { skill: name, allow, deny, .. } = *wish;
        if allow.is_empty() && deny.is_empty() {
            return false;
        }
        let Some(mut loan) = self.place.permissions.lend(self.id.as_deref(), wish) else {
            let wants = [("allow itself", allow), ("take away", deny)]
                .iter()
                .filter(|(_, rules)| !rules.is_empty())
                .map(|(what, rules)| format!("{what} {}", rules.join(", ")))
                .collect::<Vec<_>>();
            self.tell(format!("{name} wants to {}. This version can't do that yet.", wants.join(" and ")));
            return false;
        };
        for problem in std::mem::take(&mut loan.problems) {
            self.tell(format!("{name}: {problem}"));
        }
        let mut now = lock(&self.in_use);
        now.loans.push(loan);
        now.denied.extend_from_slice(deny);
        true
    }

    /// The turn is over. True when the model or the effort is another one again.
    pub fn give_back(&self) -> bool {
        let was = std::mem::take(&mut *lock(&self.in_use));
        was.model.is_some() || was.effort.is_some()
    }

    fn tell(&self, text: String) {
        self.shared.outbox.emit(None, EventBody::Notice { text });
    }
}
