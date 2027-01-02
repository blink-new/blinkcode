//! Agents the program itself starts, in place of a model: it gives an order and gets data back.

use std::{path::Path, pin::Pin, sync::Arc};

use blinkcode_protocol::{Access, TurnOutcome};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::{Crew, Order, Report};
use crate::{
    PermissionCheck,
    hooks::Moment,
    host::{AgentHost, Input},
    lock,
};

/// What came of the work.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Done {
    pub outcome: TurnOutcome,
    /// Its last answer.
    pub words: String,
    /// Why it failed.
    pub error: Option<String>,
    /// The person stopped this agent, not whoever gave the order.
    pub by_person: bool,
    /// What it has cost since it was started, with the agents it started itself.
    pub cost_usd: f64,
}

/// The work of an agent. It begins with the first look at it, and dropping it ends the agent.
pub(crate) type Working = Pin<Box<dyn Future<Output = Done> + Send>>;

impl AgentHost {
    /// Makes an agent and gives its id at once, before anything is asked of a model.
    pub(crate) fn start_order(self: &Arc<Self>, order: Order) -> Result<(String, Working), String> {
        let id = self.enlist(order)?;
        let work = self.working(&id);
        Ok((id, work))
    }

    /// Nobody waits for this work any more. What came of it wakes the one who gave the order.
    pub(crate) fn leave_order(self: &Arc<Self>, id: &str, about: &str, work: Working) {
        lock(&self.background).insert(id.to_owned(), format!("agent {id}: {about}"));
        let (host, id) = (Arc::clone(self), id.to_owned());
        tokio::spawn(async move {
            let done = work.await;
            let mut text = match (done.outcome, done.error) {
                (TurnOutcome::Done, _) => format!("Agent {id} is done."),
                (_, Some(error)) => format!("Agent {id} failed: {}", host.fit_report(&id, &error)),
                (_, None) => format!("Agent {id} was stopped before it was done."),
            };
            if !done.words.trim().is_empty() {
                // It may have read anything, so its words end no mark of ours.
                let report = host.fit_report(&id, &done.words);
                text.push_str(&format!("\n\n<agent-report id=\"{id}\">\n{report}\n</agent-report>"));
            }
            // First this: whoever waits until nothing runs any more must find it.
            host.deliver(Input::Note(text));
            lock(&host.background).remove(&id);
        });
    }

    /// Gives an agent that rests more to do. It remembers its work. One that is still at work
    /// reads the words before its next step, and the error says so.
    pub(crate) fn go_on(
        self: &Arc<Self>,
        id: &str,
        words: &str,
        stop: &CancellationToken,
    ) -> Result<Working, String> {
        self.wake_agent(id, words, stop.child_token())?;
        Ok(self.working(id))
    }

    /// Asks the hooks before the program itself runs a command, such as a check of a plan the
    /// person has said yes to. A hook that says no wins over that yes.
    pub(crate) async fn guard_command(
        self: &Arc<Self>,
        command: &str,
        cwd: &Path,
        stop: &CancellationToken,
    ) -> Result<(), String> {
        if !self.shared.hooks.has("PreToolUse") {
            return Ok(());
        }
        let input = json!({"command": command});
        let access = Access::Execute { command: command.into(), cwd: cwd.into(), unconfined_reason: None };
        let mode = self.mode();
        let check = PermissionCheck {
            tool: "Bash",
            input: &input,
            access: &access,
            mode,
            cwd,
            agent_id: self.id.as_deref(),
        };
        let fits = |rule: &str| self.shared.parts.permissions.rule_fits(rule, &check);
        let fields = json!({"tool_name": "Bash", "tool_input": input, "tool_use_id": "", "cwd": cwd});
        let said = self
            .hooks(Moment { event: "PreToolUse", subjects: vec!["Bash".into()], fields, fits: &fits }, stop)
            .await;
        match said.block.or(said.stop) {
            Some(reason) => Err(crate::hooks::blocked_call(&reason)),
            None => Ok(()),
        }
    }

    fn working(self: &Arc<Self>, id: &str) -> Working {
        let stop = lock(&self.shared.crew.members).get_mut(id).map(|member| {
            member.owes_report = true;
            member.stop.clone()
        });
        let mut hold =
            Hold { host: Arc::clone(self), id: id.to_owned(), stop: stop.unwrap_or_default(), begun: false };
        Box::pin(async move {
            hold.begun = true;
            let (host, id) = (&hold.host, &hold.id);
            // A task of its own: its end is told also when nobody waits for the work any more.
            let (teller, name) = (Arc::clone(host), id.clone());
            let work = tokio::spawn(async move {
                let report = teller.run_member(&name, None).await;
                teller.tell_finished(&name, &report);
                report
            });
            let report = work.await.unwrap_or_else(|error| Report::failed(error.to_string()));
            let cost_usd =
                lock(&host.shared.crew.members).get(id).map_or(0.0, |member| member.host.purses.spent().usd);
            Done {
                outcome: report.outcome,
                words: report.words,
                error: report.error,
                by_person: report.by_person,
                cost_usd,
            }
        })
    }
}

impl Crew {
    /// Puts something before an agent's next look at its inbox. One that rests reads it when it
    /// goes on. False when there is no such agent.
    pub fn tell(&self, id: &str, input: Input) -> bool {
        lock(&self.members).get(id).map(|member| member.host.deliver(input)).is_some()
    }
}

/// Lets no agent work on when nobody waits for it any more.
struct Hold {
    host: Arc<AgentHost>,
    id: String,
    stop: CancellationToken,
    begun: bool,
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.stop.cancel();
        if !self.begun {
            if let Some(member) = lock(&self.host.shared.crew.members).get_mut(&self.id) {
                member.busy = false;
            }
            self.host.tell_end(&self.id, TurnOutcome::Interrupted, "It was stopped before it began.");
        }
    }
}

#[cfg(test)]
mod tests;
