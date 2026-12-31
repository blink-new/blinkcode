//! What the person has set for a session: its model, how long that thinks, and what it may do without asking. A new
//! session goes on with it, and an earlier one has its own.

use blinkcode_models::Client;
use blinkcode_protocol::{Command, Effort, Event, EventBody, PermissionMode};

use crate::session::may_be_there;

/// Where the choices for a session come from.
#[derive(Debug, Clone, Default)]
pub enum Source {
    /// The start of the program.
    #[default]
    Start,
    /// The session before it.
    Before(Chosen),
    /// Its own file.
    File,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Chosen {
    model: Option<String>,
    effort: Option<Effort>,
    mode: Option<PermissionMode>,
}

impl Chosen {
    pub fn event(&mut self, event: &Event) {
        if event.agent_id.is_some() {
            return;
        }
        match &event.body {
            EventBody::ModelChanged { model } => self.model = Some(model.clone()),
            EventBody::EffortChanged { effort } => self.effort = Some(*effort),
            EventBody::PermissionModeChanged { mode } => self.mode = Some(*mode),
            _ => {}
        }
    }

    /// Those of an earlier session. The provider may be another one by now, and then its model stays away.
    pub fn of(before: &[Event], client: &Client) -> Self {
        let mut chosen = Self::default();
        // What has no number isn't from its file: the start says with it what holds now.
        for event in before.iter().filter(|event| event.seq > 0) {
            // A copy has it once more, where its own part begins.
            if let EventBody::SessionStarted { model, .. } = &event.body {
                chosen.model.get_or_insert_with(|| model.clone());
            }
            chosen.event(event);
        }
        chosen.model = chosen.model.filter(|model| may_be_there(client, model));
        // It was given for that session, when it was started.
        chosen.mode = chosen.mode.filter(|mode| *mode != PermissionMode::Bypass);
        chosen
    }

    /// As if the person said it again. So everything that can be refused then is refused now, and a session that
    /// was started with full access can still go back to that.
    pub fn commands(self) -> impl Iterator<Item = Command> {
        let model = self.model.map(|model| Command::SetModel { model });
        let effort = self.effort.map(|effort| Command::SetEffort { effort });
        let mode = self.mode.map(|mode| Command::SetPermissionMode { mode });
        [model, effort, mode].into_iter().flatten()
    }
}
