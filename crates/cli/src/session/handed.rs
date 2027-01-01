//! A session that another process had until now.

use blinkcode_engine::HandedOver;
use blinkcode_models::Providers;
use serde::{Deserialize, Serialize};

use super::BLINK;
use crate::headless::args::RunArgs;

/// All that the next process has to know beside the session file and the options of the first one.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Handed {
    pub id: String,
    /// As `--model` takes it.
    pub model: String,
    /// What the person allowed until the session ends.
    pub rules: Vec<String>,
    pub at_work: HandedOver,
}

/// A session in the background on its way into a window.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HandedBack {
    /// The command line with which it was started first.
    pub options: Vec<String>,
    pub handed: Handed,
}

impl Handed {
    /// `usual` is the provider with which this process was started.
    pub fn new(
        id: String,
        (usual, providers): (&str, &Providers),
        rules: Vec<String>,
        at_work: HandedOver,
    ) -> Self {
        // The person may have changed the provider since.
        let (provider, _, there) = providers.of(&at_work.model);
        let is_usual = provider == BLINK && usual == BLINK;
        let model = if is_usual { there.to_owned() } else { format!("{provider}:{there}") };
        Self { id, model, rules, at_work }
    }

    /// The same options, for going on with this session.
    pub fn go_on(self, run: &mut RunArgs) {
        run.resume = Some(self.id.clone());
        run.model = Some(self.model.clone());
        run.permission_mode = Some(self.at_work.mode);
        run.dangerously_skip_permissions = false;
        run.effort = self.at_work.effort.or(run.effort);
        (run.prompt, run.session_id, run.name) = (None, None, None);
        (run.continue_last, run.fork_session) = (false, false);
        run.file.clear();
        run.image.clear();
        run.handed = Some(Box::new(self));
    }
}
