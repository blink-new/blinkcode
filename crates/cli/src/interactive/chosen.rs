//! What the person has set for a session: its model, how long that thinks, and what it may do without asking. A new
//! session goes on with it, and an earlier one has its own.

use blinkcode_protocol::{Command, Effort, Event, EventBody, PermissionMode};
use blinkcode_store::foreign::Agent;

use crate::{
    headless::args::RunArgs,
    session::{Live, Switch},
};

/// Where the choices for a session come from.
#[derive(Debug, Clone, Default)]
pub enum Source {
    /// The start of the program.
    #[default]
    Start,
    /// The session before it.
    Before(Chosen),
    /// Its own file. The mode is the one that stood on the screen until now, and none when the program begins with
    /// that session.
    File(Option<PermissionMode>),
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
    pub fn of(before: &[Event], switch: &Switch) -> Self {
        let mut chosen = Self::default();
        // What has no number isn't from its file: the start says with it what holds now.
        for event in before.iter().filter(|event| event.seq > 0) {
            // A copy has it once more, where its own part begins. What was held in another program had a model of that.
            if let EventBody::SessionStarted { model, provider, .. } = &event.body
                && !provider.as_deref().is_some_and(Agent::is_one)
            {
                chosen.model.get_or_insert_with(|| model.clone());
            }
            chosen.event(event);
        }
        chosen.model = chosen.model.filter(|model| switch.may_have(model));
        // It was given for that session, when it was started.
        chosen.mode = chosen.mode.filter(|mode| *mode != PermissionMode::Bypass);
        chosen
    }

    /// What stands on the command line goes before what was chosen in the session that it opens.
    pub fn without(mut self, args: &RunArgs) -> Self {
        self.model = self.model.filter(|_| args.model.is_none());
        self.effort = self.effort.filter(|_| args.effort.is_none());
        self.mode = self.mode.filter(|_| args.mode().is_none());
        self
    }

    /// The person has just chosen another model, in the same session.
    pub fn with_another_model(self) -> Self {
        Self { model: None, ..self }
    }

    pub fn mode(&self) -> Option<PermissionMode> {
        self.mode
    }

    /// The mode the session began in, also when nobody chose it there. The next session goes on with it. What an
    /// earlier session gets back of its own was decided when it started.
    pub fn goes_on_in(&mut self, mode: Option<PermissionMode>, is_its_own: bool) {
        self.mode = if is_its_own { mode } else { self.mode.or(mode) };
    }

    /// Takes out what this session may not have, and says why. It is no choice from then on, so it is said once and not
    /// at every session that follows.
    pub async fn take_refused(&mut self, live: &Live, switch: &Switch) -> Vec<String> {
        let mut said = Vec::new();
        if let Some(model) = self.model.take() {
            match switch.take_along(&model).await {
                Ok(model) => self.model = Some(model),
                Err(why) => said.push(format!("The model stays as it was. {why}")),
            }
        }
        if let Some(Err(why)) = self.mode.map(|mode| live.may_use_mode(mode)) {
            self.mode = None;
            said.push(format!("The permission mode stays as it was. {why}"));
        }
        said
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
