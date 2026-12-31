//! The screen shows the effort a model really works at, which can differ from the one somebody
//! chose, and from one model to the next.

use std::time::Duration;

use blinkcode_models::Client;
use blinkcode_protocol::{Effort, Event, EventBody};
use serde_json::Value;

/// In the first session of all, what the models can do is fetched while somebody already chooses.
pub const LOOK_AGAIN: Duration = Duration::from_millis(250);
const MOST_LOOKS: u32 = 60;

pub struct RealEffort {
    client: Client,
    model: String,
    chosen: Option<Effort>,
    /// What the screen shows.
    said: Option<Effort>,
    looks: u32,
}

impl RealEffort {
    /// `start` is what the session says about itself.
    pub fn new(client: Client, start: &Value, chosen: Option<Effort>) -> Self {
        let model = start["model"].as_str().unwrap_or_default().to_owned();
        let said = serde_json::from_value(start["effort"].clone()).ok();
        Self { client, model, chosen, said, looks: 0 }
    }

    /// Whether to ask [`Self::look_again`].
    pub fn may_change(&self) -> bool {
        self.looks < MOST_LOOKS
    }

    /// The event for the screen, when more is known about the model by now.
    pub fn look_again(&mut self) -> Option<Event> {
        self.looks += 1;
        let before = self.said;
        let event = Event { seq: 0, at: 0, agent_id: None, body: EventBody::Notice { text: String::new() } };
        self.now(&event).filter(|_| self.said != before)
    }

    /// The event for the screen, with the real effort. After another model comes one more.
    pub fn of(&mut self, event: Event) -> [Option<Event>; 2] {
        match &event.body {
            _ if event.agent_id.is_some() => return [Some(event), None],
            EventBody::ModelChanged { model } => self.model.clone_from(model),
            EventBody::EffortChanged { effort } => {
                self.chosen = Some(*effort);
                return [self.now(&event), None];
            }
            _ => return [Some(event), None],
        }
        let effort = self.now(&event);
        [Some(event), effort]
    }

    /// `None` for a model without such a setting.
    fn now(&mut self, event: &Event) -> Option<Event> {
        self.said = self.client.effort(&self.model, self.chosen).level();
        let effort = self.said?;
        Some(Event { body: EventBody::EffortChanged { effort }, ..event.clone() })
    }
}
