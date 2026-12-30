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
pub use list::Server;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

/// How long an edit waits for its errors.
const WAIT: Duration = Duration::from_millis(2_500);

/// The language servers of one session. Dropping this ends them.
pub struct Servers {
    confinement: Confinement,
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

impl Servers {
    /// Starts nothing yet. Make one only for a project the person trusts.
    pub fn new(confinement: Confinement) -> Self {
        Self {
            confinement,
            known: list::common(),
            wait: WAIT,
            running: Mutex::default(),
            stop: CancellationToken::new(),
        }
    }

    /// Add a server, or replace the built-in one for the same endings.
    pub fn with_server(mut self, server: Server) -> Self {
        self.known.insert(0, server);
        self
    }

    pub fn with_wait(mut self, wait: Duration) -> Self {
        self.wait = wait;
        self
    }

    /// Errors that were not there before this edit. `before` is `None` for a new file.
    ///
    /// Empty also when no server is installed, when it is still starting, or when it failed:
    /// an edit never fails because of it.
    pub async fn errors_after(
        &self,
        commands: &Arc<dyn CommandRunner>,
        project: &Path,
        path: &Path,
        before: Option<&str>,
        after: &str,
    ) -> Vec<Problem> {
        let Some((server, language)) = self.server_for(path) else { return Vec::new() };
        let root = server.root(path, project);
        let key = (server.name.clone(), root.clone());
        let client = {
            let mut running = self.running.lock().await;
            if let Some(Some(client)) = running.get(&key)
                && client.has_ended()
            {
                running.insert(key.clone(), None);
            }
            match running.get(&key) {
                Some(known) => known.clone(),
                None => {
                    let token = self.stop.child_token();
                    let started = Client::start(server, &root, commands, &self.confinement, token).await;
                    let started = started.map(Arc::new);
                    running.insert(key, started.clone());
                    started
                }
            }
        };
        match client {
            Some(client) => client.errors_after(path, language, before, after, self.wait).await,
            None => Vec::new(),
        }
    }

    fn server_for(&self, path: &Path) -> Option<(&Server, &str)> {
        let ending = path.extension()?.to_str()?.to_lowercase();
        self.known
            .iter()
            .filter_map(|server| Some((server, server.language(&ending)?)))
            .find(|(server, _)| server.is_installed())
    }
}
