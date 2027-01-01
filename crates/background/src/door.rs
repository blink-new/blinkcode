//! The socket of a session, and who may come in.
//!
//! Whoever comes in can say yes to everything the session asks. So the socket lies in a folder that is
//! closed to everybody else and to commands in the sandbox, only the same person gets in, and nothing
//! that a command of a session has started, or of which the system can't say that. Every other program
//! of this person can come in, as with tmux or an SSH agent.

use std::{
    fs,
    io::{self, ErrorKind},
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
};

use tokio::net::{UnixListener, UnixStream};

use crate::family::{self, Origin};

pub struct Door {
    listener: UnixListener,
    path: PathBuf,
}

/// Somebody who came in, as the system describes them.
#[derive(Debug)]
pub struct Visitor {
    pub stream: UnixStream,
    pub process: u32,
    /// The file of their program.
    pub program: Option<PathBuf>,
}

#[derive(Debug)]
pub enum Knock {
    Come(Visitor),
    /// Somebody who may not come in, and why, in words for them.
    Refused(UnixStream, String),
}

impl Door {
    /// Opens the door at `path`. Its folder is made when it is missing, for this person alone.
    /// [`ErrorKind::AddrInUse`] when a session answers there already.
    pub async fn open(path: &Path) -> io::Result<Self> {
        let folder = path.parent().ok_or(ErrorKind::InvalidInput)?;
        fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
        fs::set_permissions(folder, fs::Permissions::from_mode(0o700))?;
        let listener = match UnixListener::bind(path) {
            Err(error) if error.kind() == ErrorKind::AddrInUse => {
                if UnixStream::connect(path).await.is_ok() {
                    return Err(error);
                }
                // Left behind by one that was killed.
                fs::remove_file(path)?;
                UnixListener::bind(path)?
            }
            other => other?,
        };
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        // Before an update can change it.
        family::ours();
        Ok(Self { listener, path: path.to_owned() })
    }

    /// Waits for the next one who knocks.
    pub async fn next(&self) -> io::Result<Knock> {
        let (stream, _) = self.listener.accept().await?;
        let about = stream.peer_cred()?;
        // SAFETY: it only reads a number of this process.
        if about.uid() != unsafe { libc::geteuid() } {
            return Ok(Knock::Refused(stream, "This session belongs to somebody else.".into()));
        }
        let process = about.pid().and_then(|process| u32::try_from(process).ok()).unwrap_or_default();
        let why = match family::origin(process) {
            Origin::Elsewhere => {
                return Ok(Knock::Come(Visitor { stream, process, program: family::program(process) }));
            }
            Origin::Session(session) => format!(
                "A command of a session (process {session}) can't connect to a session, because it could answer its \
                 questions."
            ),
            Origin::Unknown => {
                "The system doesn't say where this program comes from, so it can't connect to a session."
                    .into()
            }
        };
        Ok(Knock::Refused(stream, format!("{why} Open another terminal for that.")))
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        fs::remove_file(&self.path).ok();
    }
}

/// Goes to the session behind this door. `None` when nobody answers there.
pub async fn enter(path: &Path) -> io::Result<Option<UnixStream>> {
    let is_nobody =
        |kind| matches!(kind, ErrorKind::NotFound | ErrorKind::ConnectionRefused | ErrorKind::NotADirectory);
    match UnixStream::connect(path).await {
        Ok(stream) => Ok(Some(stream)),
        Err(error) if is_nobody(error.kind()) => Ok(None),
        Err(error) => Err(error),
    }
}
