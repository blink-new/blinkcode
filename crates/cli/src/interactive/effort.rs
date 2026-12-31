//! The screen shows the effort a model really works at, which can differ from the one somebody
//! chose, and from one model to the next.

use std::time::Duration;

use blinkcode_models::{Client, Providers};
use blinkcode_protocol::{Effort, Event, EventBody};
use serde_json::Value;

/// In the first session of all, what the models can do is fetched while somebody already chooses.
pub const LOOK_AGAIN: Duration = Duration::from_millis(250);
const MOST_LOOKS: u32 = 60;

pub struct RealEffort {
    providers: Providers,
    model: String,
    chosen: Option<Effort>,
    /// What the screen shows.
    said: Option<Effort>,
    looks: u32,
}

impl RealEffort {
    /// `start` is what the session says about itself.
    pub fn new(providers: Providers, start: &Value, chosen: Option<Effort>) -> Self {
        let model = start["model"].as_str().unwrap_or_default().to_owned();
        let said = serde_json::from_value(start["effort"].clone()).ok();
        Self { providers, model, chosen, said, looks: 0 }
    }

    /// The provider that has the model of this session now.
    pub fn who_answers(&self) -> Client {
        self.providers.of(&self.model).1
    }

    /// The next prompt finds a connection that is open.
    pub fn open_early(&self) {
        self.who_answers().open_early();
    }

    /// Whether to ask [`Self::look_again`].
    pub fn may_change(&self) -> bool {
        self.looks < MOST_LOOKS
    }

    /// The event for the screen, when more is known about the model by now.
    pub fn look_again(&mut self) -> Option<Event> {
        self.looks += 1;
        let before = self.said;
        let body = self.now().filter(|_| self.said != before)?;
        Some(Event { seq: 0, at: 0, agent_id: None, body })
    }

    /// The event for the screen, with the real effort. After another model comes one more.
    pub fn of(&mut self, event: Event) -> [Option<Event>; 2] {
        match &event.body {
            _ if event.agent_id.is_some() => return [Some(event), None],
            EventBody::ModelChanged { model } => self.model.clone_from(model),
            EventBody::EffortChanged { effort } => {
                self.chosen = Some(*effort);
                return [self.now().map(|body| Event { body, ..event }), None];
            }
            _ => return [Some(event), None],
        }
        let effort = self.now().map(|body| Event { body, ..event.clone() });
        [Some(event), effort]
    }

    /// `None` for a model without such a setting.
    fn now(&mut self) -> Option<EventBody> {
        let (_, client, model) = self.providers.of(&self.model);
        self.said = client.effort(model, self.chosen).level();
        let effort = self.said?;
        Some(EventBody::EffortChanged { effort })
    }
}
