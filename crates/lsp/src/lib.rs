//! What an edit broke, told by a language server.
//!
//! [`Servers::errors_after`] starts the right server for a file on first use, tells it about
//! the edit, waits a short time and gives the errors that were not there before. An error
//! that a slow server finds later comes with the next edit.
//!
//! Only programs the person has installed are used. Nothing is ever downloaded, and a server
//! runs as a command held to the [`Confinement`] it is given, because most of them run code
//! of the project they look at.

mod client;
mod list;
mod wire;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use blinkcode_api::{CommandRunner, Confinement};
use client::Client;
pub use list::{Asked, Server, common};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

/// How long an edit waits for its errors.
const WAIT: Duration = Duration::from_millis(2_500);

/// The language servers of one session. Dropping this ends them.
pub struct Servers {
    known: Vec<Server>,
    wait: Duration,
    running: Mutex<HashMap<ServerAndFolder, Running>>,
    stop: CancellationToken,
}

type ServerAndFolder = (String, PathBuf);
/// `None` once it has failed: it isn't tried again.
type Running = Option<Arc<Client>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub path: PathBuf,
    /// Counts from one.
    pub line: u64,
    pub message: String,
    /// The name of the server.
    pub from: String,
}

impl Drop for Servers {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

impl Default for Servers {
    fn default() -> Self {
        Self::new()
    }
}

impl Servers {
    /// Starts nothing yet. Make one only for a project the person trusts.
    pub fn new() -> Self {
        Self { known: list::common(), wait: WAIT, running: Mutex::default(), stop: CancellationToken::new() }
    }

    /// These and no others. The first one for an ending that is installed and works is used.
    pub fn with(mut self, known: Vec<Server>) -> Self {
        self.known = known;
        self
    }

    pub fn with_wait(mut self, wait: Duration) -> Self {
        self.wait = wait;
        self
    }

    /// Errors that were not there before this edit. `before` is `None` for a new file.
    ///
    /// Empty also when no server is installed, when it is still starting, or when it failed:
    /// an edit never fails because of it. `confinement` holds for a server this starts.
    pub async fn errors_after(
        &self,
        commands: &Arc<dyn CommandRunner>,
        confinement: &Confinement,
        project: &Path,
        path: &Path,
        before: Option<&str>,
        after: &str,
    ) -> Vec<Problem> {
        let Some(ending) = path.extension().and_then(|ending| ending.to_str()).map(str::to_lowercase) else {
            return Vec::new();
        };
        let candidates = self.known.iter().filter_map(|server| Some((server, server.language(&ending)?)));
        for (server, language) in candidates {
            let root = server.root(path, project);
            let Some(client) = self.client(server, root, project, commands, confinement).await else {
                continue;
            };
            let found = client.errors_after(path, language, before, after, self.wait).await;
            // One that is there but doesn't work leaves the file to the next one.
            if !client.has_ended() {
                return found;
            }
        }
        Vec::new()
    }

    async fn client(
        &self,
        server: &Server,
        root: PathBuf,
        project: &Path,
        commands: &Arc<dyn CommandRunner>,
        confinement: &Confinement,
    ) -> Option<Arc<Client>> {
        let mut running = self.running.lock().await;
        let key = (server.name.clone(), root);
        if let Some(known) = running.get(&key) {
            return known.clone().filter(|client| !client.has_ended());
        }
        let started = match server.program(&key.1, project) {
            Some(program) => {
                let token = self.stop.child_token();
                Client::start(server, &program, &key.1, commands, confinement, token).await.map(Arc::new)
            }
            None => None,
        };
        running.insert(key, started.clone());
        started
    }
}
