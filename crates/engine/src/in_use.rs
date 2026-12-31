//! What a skill changes for the agent that uses it: rights, model and effort until the turn is
//! over, and hooks from then on.

use std::{
    sync::{Arc, atomic::Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use blinkcode_protocol::{Effort, EventBody, ToolCall, ToolResult};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::{
    crew::defang,
    host::{AgentHost, Wanted},
    lock,
    ports::{Author, Lending, Loan, SkillLine, SkillText},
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
    /// Commands in the text an agent of its own was started with.
    lines: Vec<SkillLine>,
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

    /// For the answer that comes now, and no longer.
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

    /// Keeps the commands of a skill until the agent that was made for it begins.
    pub fn run_later(&self, lines: &[SkillLine]) {
        lock(&self.in_use).lines = lines.to_vec();
    }

    pub fn lines_to_run(&self) -> Vec<SkillLine> {
        std::mem::take(&mut lock(&self.in_use).lines)
    }

    /// Makes a skill ready and lets it count, or says why it can't be used. Its commands run first, with
    /// what it allows itself, and when one gives no result nothing of the skill stays behind.
    pub async fn use_skill(
        self: &Arc<Self>,
        name: &str,
        skill: &mut SkillText,
        with_model: bool,
        cancel: &CancellationToken,
    ) -> Result<(), String> {
        if !skill.lines.is_empty() {
            let loan = self.place.permissions.lend(self.id.as_deref(), &skill.lending(name));
            // Said before anything runs because of it.
            if let Some(text) = skill.rights.take_if(|_| loan.is_some()) {
                self.tell(text);
            }
            self.fill_lines(name, &mut skill.text, &skill.lines, cancel).await?;
        }
        self.take_in(name, skill, with_model);
        Ok(())
    }

    /// Runs the commands a skill has in its text and puts their output there. Each goes the way of
    /// every call, with the question, the sandbox and the hooks, and the person sees it. One that fails
    /// or is refused is an error: a skill without what it asked for would say something else.
    pub async fn fill_lines(
        self: &Arc<Self>,
        name: &str,
        text: &mut String,
        lines: &[SkillLine],
        cancel: &CancellationToken,
    ) -> Result<(), String> {
        self.hear_of_hooks().await;
        let mut from = 0;
        for line in lines {
            // Behind what was filled in, so that no output can ask for the next one's.
            let Some(at) = text[from..].find(&line.place).map(|at| from + at) else { continue };
            let result = self.run_line(&line.command, cancel).await;
            let words = defang(&crate::calls::text_of(&result));
            let words = words.trim_end();
            if result.is_error {
                let command = defang(&line.command);
                return Err(format!(
                    "{name} was not used, because its command `{command}` gave no result. {words}"
                ));
            }
            text.replace_range(at..at + line.place.len(), words);
            from = at + words.len();
        }
        Ok(())
    }

    async fn run_line(self: &Arc<Self>, command: &str, cancel: &CancellationToken) -> ToolResult {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
        let number = self.tool_calls.load(Ordering::Relaxed);
        let call = ToolCall {
            id: format!("{}{now}-{number}", ToolCall::OF_SKILL),
            name: "Bash".into(),
            arguments: json!({ "command": command }).to_string(),
        };
        self.run_alone(call, cancel).await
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
