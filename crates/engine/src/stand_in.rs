//! Another model answers while the chosen one can't: the next of the person's list, until their
//! next prompt. One that broke off in the middle is asked nothing more, and its half answer is
//! not part of the conversation.

use std::time::Duration;

use blinkcode_api::ModelError;
use blinkcode_protocol::EventBody;

use crate::{
    agent::{Agent, MARGIN},
    retry::Failures,
};

/// A model that is only busy for a moment gets this many further chances.
const CHANCES: u32 = 2;
/// Nobody waits longer than this for one model while another one could answer.
const LONG: Duration = Duration::from_secs(10);

impl Agent {
    /// The model that is asked now.
    pub fn model(&self) -> &str {
        self.stand_in.map_or(self.using.model.as_str(), |at| self.host.shared.stand_ins[at].as_str())
    }

    /// Lets the next model of the list answer when this failure won't go away soon. False when
    /// there is none that could.
    pub fn let_another_answer(&mut self, error: &ModelError, failures: &Failures, input: u64) -> bool {
        let is_for_long = match error {
            ModelError::NoModel { .. } => true,
            error if error.may_retry() => {
                failures.count >= CHANCES || error.retry_after().is_some_and(|wait| wait > LONG)
            }
            _ => false,
        };
        if !is_for_long {
            return false;
        }
        let shared = self.host.shared.clone();
        let from = self.stand_in.map_or(0, |at| at + 1);
        let fits = |name: &String| {
            let info = shared.parts.catalog.info(name);
            *name != self.using.model
                && info.context_window > input + MARGIN
                && (info.price.is_some() || !self.host.purses.need_a_price())
        };
        let Some(next) = shared.stand_ins[from..].iter().position(fits) else { return false };
        self.stand_in = Some(from + next);
        // What the first one had begun to say is taken off the screen.
        self.host.emit(EventBody::Retrying {
            attempt: 1,
            max_attempts: 1,
            delay_ms: 0,
            reason: shared.masker.mask(&error.to_string()).into_owned(),
            status: error.status(),
        });
        let text = format!("{} answers now, until your next prompt.", self.model());
        self.host.emit(EventBody::Notice { text });
        true
    }
}
