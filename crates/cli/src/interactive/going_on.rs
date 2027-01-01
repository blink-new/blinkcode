//! `/background`: the session on the screen goes on in a process of its own.

use std::{collections::BTreeSet, sync::Arc};

use blinkcode_engine::HandedOver;
use blinkcode_protocol::{Event, EventBody};
use tokio::task::JoinHandle;

use super::Started;
use crate::{headless::Report, session::Handed};

/// What is known about the session, for the moment in which the person wants to leave it alone.
#[derive(Default)]
pub struct GoingOn {
    report: Report,
    /// Commands the person runs themselves.
    own: BTreeSet<String>,
    was_warned: bool,
    /// Ends when the turn has come to the end of its step.
    waits: Option<JoinHandle<Option<HandedOver>>>,
}

impl GoingOn {
    pub fn follow(&mut self, event: &Event) {
        self.report.take(event);
        match &event.body {
            EventBody::OwnStarted { id, .. } => drop(self.own.insert(id.clone())),
            EventBody::OwnFinished { id, .. } => drop(self.own.remove(id)),
            _ => {}
        }
    }

    /// Begins with it, or says why it can't be done yet. The session ends when it is ready.
    pub fn ask(&mut self, started: &Started) -> String {
        if cfg!(not(unix)) {
            return "Sessions in the background don't work on Windows yet.".into();
        }
        let report = &self.report;
        if self.waits.is_some() {
            return "It is on its way to the background.".into();
        }
        if started.id.is_none() {
            return "This session leaves no file, so no other process can go on with it.".into();
        }
        if report.questions > 0 {
            return "Answer the question first. Then it can go on without you.".into();
        }
        if !report.in_turn && report.schedules.is_empty() {
            return "Nothing is at work. Leave with /exit; you can go on later.".into();
        }
        let ends = self.what_ends();
        if !ends.is_empty() && !std::mem::replace(&mut self.was_warned, true) {
            return format!(
                "{ends} would end, because they belong to this window. /background once more does it anyway."
            );
        }
        let session = Arc::clone(&started.session);
        self.waits = Some(tokio::spawn(async move { session.hand_over().await }));
        let when = if self.report.in_turn { " after this step" } else { "" };
        format!("It goes to the background{when}.")
    }

    /// Why a session in the background can't come back into this window yet. `None`: it is asked for now.
    #[cfg(unix)]
    pub fn stands_in_its_way(&mut self) -> Option<String> {
        if self.report.questions > 0 {
            return Some("Answer the question first. Then it can come back.".into());
        }
        let ends = self.what_ends();
        let is_news = !ends.is_empty() && !std::mem::replace(&mut self.was_warned, true);
        is_news.then(|| {
            format!(
                "{ends} would end, because they belong to its process. /foreground once more does it anyway."
            )
        })
    }

    #[cfg(unix)]
    pub fn is_in_turn(&self) -> bool {
        self.report.in_turn
    }

    /// Commands and agents beside the turn, which can't be taken along.
    fn what_ends(&self) -> String {
        let count = |number: usize, one: &str| match number {
            0 => None,
            1 => Some(format!("1 {one}")),
            many => Some(format!("{many} {one}s")),
        };
        let commands =
            count(self.report.background.len() + self.report.late.len() + self.own.len(), "command");
        let parts: Vec<_> = commands.into_iter().chain(count(self.report.agents, "agent")).collect();
        parts.join(" and ")
    }

    /// What the next process gets, once the session has ended. `None` when nothing was wanted, or
    /// nothing is left to do.
    pub async fn handed(self, started: &Started) -> Option<Handed> {
        let at_work = self.waits?.await.ok()??;
        let usual = started.start["provider"].as_str().unwrap_or_default();
        let id = started.writer.id().to_string();
        let handed = Handed::new(id, (usual, &started.providers), (started.given)(), at_work);
        Some(handed).filter(|handed| handed.at_work.has_work())
    }
}
