//! A session that another process had until now.

use blinkcode_engine::HandedOver;
use serde::{Deserialize, Serialize};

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

impl Handed {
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
