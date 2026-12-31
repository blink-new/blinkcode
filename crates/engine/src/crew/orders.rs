//! Agents the program itself starts, in place of a model: it gives an order and gets data back.
#![cfg_attr(not(test), expect(dead_code, reason = "the swarm is its first user"))]

use std::{path::Path, pin::Pin, sync::Arc};

use blinkcode_protocol::{Access, EventBody, TurnOutcome};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::{Crew, Order};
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
        let said =
            self.hooks(Moment { event: "PreToolUse", subject: "Bash", fields, fits: &fits }, stop).await;
        match said.block.or(said.stop) {
            Some(reason) => Err(format!("A hook of the person said no. {reason}")),
            None => Ok(()),
        }
    }

    fn working(self: &Arc<Self>, id: &str) -> Working {
        let stop = lock(&self.shared.crew.members).get(id).map(|member| member.stop.clone());
        let mut hold =
            Hold { host: Arc::clone(self), id: id.to_owned(), stop: stop.unwrap_or_default(), begun: false };
        Box::pin(async move {
            hold.begun = true;
            let (host, id) = (&hold.host, &hold.id);
            let report = host.run_member(id, None).await;
            let summary = match &report.error {
                Some(error) => error.chars().take(super::SUMMARY).collect(),
                None => report.words.chars().take(super::SUMMARY).collect(),
            };
            host.emit(EventBody::AgentFinished { id: id.clone(), ok: report.ok(), summary });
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
        let crew = &self.host.shared.crew;
        if !self.begun {
            if let Some(member) = lock(&crew.members).get_mut(&self.id) {
                member.busy = false;
            }
            crew.rested.notify_waiters();
        }
    }
}

#[cfg(test)]
mod tests;
