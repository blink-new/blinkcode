//! Where an agent works: its folder, its files, its rules and its money. An agent takes the
//! place of the one that started it, unless it is given one of its own.

use std::{path::PathBuf, sync::Arc};

use blinkcode_api::FileJournal;
use blinkcode_protocol::{PermissionMode, ScriptSum};

use crate::{
    PermissionCheck, Permissions, Verdict,
    host::AgentHost,
    meter::{Meter, Purses},
};

/// A place of its own for an agent, and for those it starts.
#[derive(Clone)]
pub(crate) struct Place {
    pub cwd: PathBuf,
    pub files: Arc<dyn FileJournal>,
    /// These are asked after the session's own rules, whose no is final.
    pub permissions: Arc<dyn Permissions>,
    /// A limit beside the session's. Every call has to fit into both.
    pub purse: Option<Arc<Meter>>,
}

impl AgentHost {
    /// Works in another folder than the session, so what it does there is not yet a change of
    /// the project.
    pub(crate) fn is_apart(&self) -> bool {
        self.place.cwd != self.shared.cwd
    }

    /// The place of an agent that this one starts.
    pub(crate) fn place_for(&self, id: &str) -> Place {
        let files = if self.is_apart() {
            Arc::clone(&self.place.files)
        } else {
            self.shared.parts.files.for_agent(Some(id))
        };
        // Our own purse is in our purses already.
        Place { files, purse: None, ..self.place.clone() }
    }

    /// What a call of an agent in `place` is paid from: a count of its own, the purse of the
    /// place, and everything we pay from ourselves.
    pub(crate) fn purses_for(&self, place: &Place) -> Purses {
        self.purses.within(place.purse.clone())
    }

    /// What the rules say about a call of this agent.
    pub(crate) fn verdict(&self, check: &PermissionCheck<'_>) -> Verdict {
        let session = &self.shared.parts.permissions;
        // What nobody may be asked about is refused below, by the rules of the place. Here only a no
        // that somebody wrote down counts.
        let mode = match check.mode {
            PermissionMode::DontAsk => PermissionMode::Default,
            mode => mode,
        };
        if !Arc::ptr_eq(session, &self.place.permissions)
            && let no @ Verdict::Deny { .. } = session.check(&PermissionCheck { mode, ..*check })
        {
            return no;
        }
        self.place.permissions.check(check)
    }

    /// The code that a command would run, as it is now. Nothing when nobody can tell.
    pub(crate) fn scripts(&self, check: &PermissionCheck<'_>) -> Option<Vec<ScriptSum>> {
        self.place.permissions.scripts(check).ok()
    }

    /// Told to an agent that works in a folder of its own.
    pub(crate) fn about_folder(&self) -> Option<String> {
        self.is_apart().then(|| {
            format!(
                "<environment>\nYou work in a copy of the project that is yours alone: {}. It is your \
                 working folder in place of any named above. Change files only there.\n</environment>",
                self.place.cwd.display()
            )
        })
    }
}
