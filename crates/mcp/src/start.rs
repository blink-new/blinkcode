//! A yes to a command is a yes to the files it runs, with the content they had. `config` knows
//! those files; here is the one place that starts something of a server, and it always asks.

use std::{io, path::Path, sync::Arc};

use serde::Serialize;

use crate::{ServerEntry, Settings, connection::Failure};

/// The files of a command were the approved ones a moment ago. Asked again right after the
/// start, because somebody may have swapped one in between.
pub struct Clearance(Box<dyn Fn() -> bool + Send + Sync>);

impl Clearance {
    /// `still_holds` reads the files again.
    pub fn new(still_holds: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        Self(Box::new(still_holds))
    }
}

/// Why a server was not started: something it runs is new or changed since the person's yes.
/// Show it, let `config` keep the yes, then call [`Mcp::reload`](crate::Mcp::reload).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Held {
    /// The command line.
    pub what: String,
    pub files: Vec<HeldFile>,
    /// What can't be told about what it runs. Say this in the question.
    pub unclear: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct HeldFile {
    pub path: String,
    /// The text the person said yes to before. `None` for a new file.
    pub before: Option<String>,
    /// The text it has now. `None` when it isn't text.
    pub now: Option<String>,
}

/// Stands in front of every start of one server.
#[derive(Clone)]
pub(crate) struct Gatekeeper {
    settings: Arc<dyn Settings>,
    entry: Arc<ServerEntry>,
}

impl Gatekeeper {
    pub(crate) fn new(settings: Arc<dyn Settings>, entry: ServerEntry) -> Self {
        Self { settings, entry: Arc::new(entry) }
    }

    /// Start something, with its files checked before and after. What was started is dropped,
    /// and must end with that, when a file was swapped meanwhile.
    pub(crate) async fn start<T: Send + 'static>(
        &self,
        folder: &Path,
        start: impl FnOnce() -> io::Result<T>,
    ) -> Result<io::Result<T>, Failure> {
        let clearance = self.ask(folder).await?;
        let started = match start() {
            Ok(started) => started,
            Err(error) => return Ok(Err(error)),
        };
        let holds = tokio::task::spawn_blocking(move || (clearance.0)()).await.unwrap_or(false);
        if holds {
            return Ok(Ok(started));
        }
        drop(started);
        // Says what is there now. If it was swapped back, there is only this to say.
        self.ask(folder).await?;
        Err("a file it runs was changed while it started, so it was stopped".to_owned().into())
    }

    async fn ask(&self, folder: &Path) -> Result<Clearance, Failure> {
        let (settings, entry, folder) =
            (Arc::clone(&self.settings), Arc::clone(&self.entry), folder.to_owned());
        // It reads files, and some are large.
        let asked = tokio::task::spawn_blocking(move || settings.clear_to_start(&entry, &folder));
        match asked.await {
            Ok(Ok(clearance)) => Ok(clearance),
            Ok(Err(held)) => Err(Failure::held(held)),
            Err(_) => Err("the files it runs could not be checked".to_owned().into()),
        }
    }
}
