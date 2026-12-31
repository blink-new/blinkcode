//! The screen shows the effort a model really works at, which can differ from the one somebody
//! chose, and from one model to the next.

use blinkcode_models::Client;
use blinkcode_protocol::{Effort, Event, EventBody};

pub struct RealEffort {
    client: Client,
    model: String,
    chosen: Option<Effort>,
}

impl RealEffort {
    pub fn new(client: Client, model: &str, chosen: Option<Effort>) -> Self {
        Self { client, model: model.to_owned(), chosen }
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
    fn now(&self, event: &Event) -> Option<Event> {
        let effort = self.client.effort(&self.model, self.chosen).level()?;
        Some(Event { body: EventBody::EffortChanged { effort }, ..event.clone() })
    }
}
