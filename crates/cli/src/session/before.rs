//! What a session that goes on had when it stopped, and what of that holds again. The command line
//! always comes first.

use std::path::{Path, PathBuf};

use blinkcode_config::{Config, Level};
use blinkcode_protocol::{Effort, PermissionMode};
use blinkcode_store::{Replay, foreign::Agent};

use super::{BLINK, Draft, Ground, other_provider};

#[derive(Debug, Clone, Default)]
pub struct Before {
    provider: Option<String>,
    model: Option<String>,
    effort: Option<Effort>,
    mode: Option<PermissionMode>,
    mode_was_chosen: bool,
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
        && before.mode == Some(options.permission_mode)
        && before.mode_was_chosen == options.mode_was_chosen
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
            mode: replay.permission_mode,
            mode_was_chosen: replay.mode_was_chosen,
            folder: replay.cwd.clone(),
        }
    }

    /// As `--model` takes it, also when its provider isn't set up any more: whoever connects to it says so. `None`
    /// when it was held with another program, whose models have names of their own.
    pub fn model(&self, config: &Config) -> Option<String> {
        let model = self.model.as_ref()?;
        match &self.provider {
            _ if names_a_provider(config, model) => Some(model.clone()),
            None => Some(model.clone()),
            Some(name) if Agent::ALL.iter().any(|agent| agent.to_string() == *name) => None,
            Some(name) => Some(format!("{name}:{model}")),
        }
    }

    /// Whether its model can answer again.
    fn is_known(&self, config: &Config) -> bool {
        let Some(model) = &self.model else { return false };
        names_a_provider(config, model)
            || self.provider.as_ref().is_none_or(|name| other_provider(config, name).is_some())
    }

    pub fn effort(&self, config: &Config) -> Option<Effort> {
        self.effort.filter(|_| self.is_known(config))
    }

    /// One that asks at least as much as the usual one comes back. One that asks less has to be
    /// what the person chose in this very folder, as long as they trust it, and never the one
    /// without questions.
    pub fn mode(&self, config: &Config, here: &Path, is_trusted: bool) -> Option<PermissionMode> {
        let mode = self.mode?;
        let set = config.origin("permissions.defaultMode");
        if set.is_some_and(|origin| origin.level == Level::Company) {
            return None;
        }
        let is_known = self.mode_was_chosen || self.is_known(config);
        let holds = match mode {
            PermissionMode::Default | PermissionMode::Plan | PermissionMode::DontAsk => is_known,
            PermissionMode::AcceptEdits | PermissionMode::Auto => {
                let is_here = self.folder.as_deref() == Some(here);
                self.mode_was_chosen && is_here && is_trusted && !config.cautious()
            }
            PermissionMode::Bypass => false,
        };
        (holds && config.may_use_mode(mode).is_ok()).then_some(mode)
    }

    pub fn mode_was_chosen(&self) -> bool {
        self.mode_was_chosen
    }

    /// What the person should know about a mode that didn't come back.
    pub fn lost_mode(&self) -> Option<&'static str> {
        (self.mode == Some(PermissionMode::Bypass)).then_some(
            "This session ran without questions before. That doesn't come back by itself: \
             --permission-mode bypass switches it on again.",
        )
    }
}

/// `openai:gpt-5`: the person chose another provider in the middle of the session. A colon can also belong to the
/// name of a model, as with Ollama.
fn names_a_provider(config: &Config, model: &str) -> bool {
    let provider = model.split_once(':').map(|(provider, _)| provider);
    provider.is_some_and(|name| name == BLINK || other_provider(config, name).is_some())
}
