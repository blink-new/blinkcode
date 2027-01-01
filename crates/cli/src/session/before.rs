//! What a session that goes on had when it stopped, and what of that holds again. The command line
//! always comes first.

use std::path::{Path, PathBuf};

use blinkcode_config::Config;
use blinkcode_protocol::Effort;
use blinkcode_store::{Replay, foreign::Agent};

use super::{BLINK, Draft, Ground, other_provider};

#[derive(Debug, Clone, Default)]
pub struct Before {
    provider: Option<String>,
    model: Option<String>,
    effort: Option<Effort>,
    folder: Option<PathBuf>,
}

/// A session that goes on with something else than before is told so, and goes on with that the
/// next time.
pub fn add(ground: &Ground<'_>, draft: &mut Draft) {
    let options = &mut draft.options;
    let (Some(before), Some(resume)) = (&ground.saved.before, &mut options.resume) else { return };
    let is_same = before.provider == options.provider
        && before.model.as_ref() == Some(&options.model)
        && before.effort == options.effort
        && before.folder.as_ref() == Some(&options.cwd);
    resume.is_changed = !is_same;
    resume.waits_for_person = ground.provider.is_stand_in;
}

impl Before {
    pub fn of(replay: &Replay) -> Self {
        Self {
            provider: replay.provider.clone(),
            model: replay.model.clone(),
            effort: replay.effort,
            folder: replay.cwd.clone(),
        }
    }

    /// As `--model` takes it, also when its provider isn't set up any more: whoever connects to it says so. `None`
    /// when it was held with another program, whose models have names of their own, and when the file doesn't say whose
    /// model it is.
    pub fn model(&self, config: &Config) -> Option<String> {
        let model = self.model.as_ref()?;
        match &self.provider {
            _ if names_a_provider(config, model) => Some(model.clone()),
            None => None,
            Some(name) if name == BLINK => Some(model.clone()),
            Some(name) if Agent::ALL.iter().any(|agent| agent.to_string() == *name) => None,
            Some(name) => Some(format!("{name}:{model}")),
        }
    }

    /// The model of a session of 0.1.3 or before, whose file doesn't say who had it.
    pub fn model_of_somebody(&self, config: &Config) -> Option<&str> {
        let model = self.model.as_deref().filter(|_| self.provider.is_none())?;
        (!names_a_provider(config, model)).then_some(model)
    }

    /// Whether its model can answer again.
    fn is_known(&self, config: &Config) -> bool {
        let Some(model) = &self.model else { return false };
        names_a_provider(config, model)
            || self
                .provider
                .as_ref()
                .is_none_or(|name| name == BLINK || other_provider(config, name).is_some())
    }

    pub fn effort(&self, config: &Config) -> Option<Effort> {
        self.effort.filter(|_| self.is_known(config))
    }

    /// Whether this is the folder it worked in last.
    pub fn was_in(&self, here: &Path) -> bool {
        self.folder.as_deref() == Some(here)
    }
}

/// `openai:gpt-5`: the person chose another provider in the middle of the session. A colon can also belong to the
/// name of a model, as with Ollama.
fn names_a_provider(config: &Config, model: &str) -> bool {
    let provider = model.split_once(':').map(|(provider, _)| provider);
    provider.is_some_and(|name| name == BLINK || other_provider(config, name).is_some())
}
