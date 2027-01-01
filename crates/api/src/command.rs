use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use blinkcode_protocol::Secret;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::Receiver;

/// Runs shell commands, held to a [`Confinement`] by the operating system.
#[async_trait::async_trait]
pub trait CommandRunner: Send + Sync {
    async fn start(&self, request: CommandRequest) -> Result<Box<dyn RunningCommand>, CommandError>;

    /// The same for a command that gets secrets of the person as variables. They are kept apart from
    /// the request, so that whoever passes it on, prints it or saves it never has them. A runner
    /// that doesn't know of them starts nothing.
    async fn start_with_secrets(
        &self,
        request: CommandRequest,
        secrets: Vec<(String, Secret)>,
    ) -> Result<Box<dyn RunningCommand>, CommandError> {
        if secrets.is_empty() {
            return self.start(request).await;
        }
        Err(CommandError::Start("a command can't get a secret here".into()))
    }

    /// Whether this machine can enforce a confinement. When it can't, a command that needs
    /// one is asked about, and never run without it in silence.
    fn can_confine(&self) -> bool;

    /// What a command sees as empty folders in the project although nothing is there. Some sandboxes need them to keep
    /// these places from being made. The model is told, or it looks into each.
    fn kept_empty(&self, _project: &Path, _confinement: &Confinement) -> Vec<&'static str> {
        Vec::new()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CommandRequest {
    /// For a POSIX shell: Bash, Zsh or `sh`, also when the person's own shell is another one.
    pub command: String,
    pub cwd: PathBuf,
    /// Added to a cleaned environment. Our own keys are never in it.
    pub env: Vec<(String, String)>,
    pub confinement: Confinement,
    /// Give it a pseudo-terminal of this many rows and columns, for programs that insist on one.
    pub terminal: Option<(u16, u16)>,
}

/// What a command may touch. Everything else is refused by the system, not by us.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Confinement {
    /// The person, or a rule they wrote, let this run freely.
    None,
    ///
    /// All paths are absolute, and none is a pattern. Of two that fit the more exact one counts,
    /// except for `read_only`. For the same path hidden beats everything.
    Sandbox {
        writable: Vec<PathBuf>,
        /// Beats `writable`, also where that names a place inside. What doesn't exist can't be
        /// made either.
        #[serde(default)]
        read_only: Vec<PathBuf>,
        /// Hidden, also from reading: keys, other people's logins, our own sign-in.
        unreadable: Vec<PathBuf>,
        /// Places that the sandbox hides by itself, or some in them, which may be read all the
        /// same.
        #[serde(default)]
        readable: Vec<PathBuf>,
        /// Variables that it doesn't get, whoever set them.
        #[serde(default)]
        without_variables: Vec<String>,
        /// Sockets of programs outside that the command may talk to. Whoever listens there acts
        /// without a sandbox.
        #[serde(default)]
        unix_sockets: Vec<PathBuf>,
        network: bool,
        /// The only hosts this command may reach, for example because it has a key for them.
        /// Each has to be allowed for the session too, so this never opens anything. A name means
        /// that host alone, and `*.example.com` the domain with all below it. An empty list is no
        /// host at all, and `None` leaves it to the rules of the session.
        #[serde(default)]
        only_hosts: Option<Vec<String>>,
        /// Nobody shares its network: no other command of the session, no server that one started, and
        /// no program outside, also none whose socket the person opened. For a command that holds a secret,
        /// because any of them could send on what it is told. What was written before this existed counts as alone.
        #[serde(default = "yes")]
        alone: bool,
        /// Ports of programs of the person on this computer that the command may reach, such as a
        /// database. Never of our own proxies.
        #[serde(default)]
        local_ports: Vec<u16>,
    },
}

fn yes() -> bool {
    true
}

/// A command and everything it started. Dropping it ends the whole group.
#[async_trait::async_trait]
pub trait RunningCommand: Send {
    /// Everything it prints, complete and as it comes: what to keep of it is for the reader to
    /// decide. The queue is bounded, so a command that prints faster than it is read waits, as
    /// with any pipe. It ends when nothing holds the pipe any more, which can be long after
    /// the shell has ended: `server &` goes on printing.
    fn output(&mut self) -> &mut Receiver<CommandOutput>;
    async fn write(&mut self, input: &[u8]) -> Result<(), CommandError>;
    /// Ask it to stop, then force it after `grace`.
    async fn stop(&mut self, grace: Duration) -> Result<(), CommandError>;
    /// Until the shell itself has ended, whatever it left running. The exit code, or 128 plus
    /// the signal that ended it.
    async fn wait(&mut self) -> Result<i32, CommandError>;
    /// Whether anything it started still runs, the shell itself included. When that can't be
    /// told, it counts as alive.
    fn is_alive(&mut self) -> bool {
        true
    }
    /// Let go of it without ending it, for a server that must outlive the program.
    fn detach(self: Box<Self>);
    /// The same for one that prints to us. Its pipes stay open, for somebody else to read. `None`
    /// when it can't live without us, and then it is ended.
    async fn let_go(self: Box<Self>) -> Option<LetGo> {
        None
    }
    /// The hosts it asked for and didn't get by the rules: each once, in the order it asked, and never
    /// more than a few. A yes can open them, except those that the settings close. **The command
    /// chooses these names,** so a question that shows one says so. Complete once nothing of it runs any
    /// more.
    fn refused_hosts(&self) -> Vec<String> {
        Vec::new()
    }
    /// Hosts that the rules allow and that it didn't reach, so no yes changes that. Its programs show
    /// only a number for it. As above, the command chooses the names.
    fn unreached_hosts(&self) -> Vec<(String, Unreached)> {
        Vec::new()
    }
    /// What stands in its variables and must not be shown or kept: the password of its way out, in each
    /// form in which programs print it. Known as soon as it runs. It counts no more once the command
    /// has ended.
    fn own_secrets(&self) -> Vec<Secret> {
        Vec::new()
    }
}

/// Why a command didn't reach a host that the rules allow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unreached {
    /// The name leads to this computer or into a private network.
    Private,
    /// The name has no address, or nobody could be asked for it.
    NotFound,
    /// It is there and didn't take the connection.
    NoAnswer,
}

/// A command that goes on without us.
pub struct LetGo {
    /// The number of its process group: a signal to it reaches all that stayed together. `None` when
    /// the rest went away from there, as a daemon does.
    pub group: Option<u32>,
    /// What it had printed and nobody has read.
    pub unread: Vec<CommandOutput>,
    /// From here on, whatever it prints goes into this file, from where it was written last.
    pub print_to: Box<dyn FnOnce(std::fs::File) -> std::io::Result<()> + Send>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    pub stream: Stream,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    Out,
    Err,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CommandError {
    #[error("could not start the command: {0}")]
    Start(String),
    #[error("the sandbox refused: {0}")]
    Sandbox(String),
    #[error("{0}")]
    Io(String),
}
