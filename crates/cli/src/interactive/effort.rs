//! The screen shows the effort a model really works at, which can differ from the one somebody
//! chose, and from one model to the next.

use blinkcode_models::{Client, Providers};
use blinkcode_protocol::{Effort, Event, EventBody};
use serde_json::Value;
use tokio::sync::watch;

pub struct RealEffort {
    providers: Providers,
    model: String,
    chosen: Option<Effort>,
    /// What the screen shows.
    said: Option<Effort>,
    /// In the first session of all, what the models can do is fetched while somebody already chooses.
    news: watch::Receiver<()>,
}

impl RealEffort {
    /// `start` is what the session says about itself.
    pub fn new(providers: Providers, start: &Value, chosen: Option<Effort>) -> Self {
        let model = start["model"].as_str().unwrap_or_default().to_owned();
        let said = serde_json::from_value(start["effort"].clone()).ok();
        let mut news = providers.of(&model).1.catalog().news();
        // The list may have come since the session said that.
        news.mark_changed();
        Self { providers, model, chosen, said, news }
    }

    /// The provider that has the model of this session now.
    pub fn who_answers(&self) -> Client {
        self.providers.of(&self.model).1
    }

    /// The next prompt finds a connection that is open.
    pub fn open_early(&self) {
        self.who_answers().open_early();
    }

    /// Ends when there is a reason to ask [`Self::look_again`]. It costs nothing until then.
    pub async fn news(&mut self) {
        if self.news.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }

    /// The event for the screen, when more is known about the model by now.
    pub fn look_again(&mut self) -> Option<Event> {
        let before = self.said;
        let body = self.now().filter(|_| self.said != before)?;
        Some(Event { seq: 0, at: 0, agent_id: None, body })
    }

    /// The event for the screen, with the real effort. After another model comes one more.
    pub fn of(&mut self, event: Event) -> [Option<Event>; 2] {
        match &event.body {
            _ if event.agent_id.is_some() => return [Some(event), None],
            EventBody::ModelChanged { model } => {
                self.model.clone_from(model);
                self.news = self.who_answers().catalog().news();
            }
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
