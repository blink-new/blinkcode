//! What runs when no command is given: the screen, joined to a session.
//!
//! The screen opens at once. The session is put together meanwhile, and what the person types
//! before it is ready waits for it.

mod folder;
#[cfg(test)]
mod tests;

use std::{future::Future, path::PathBuf, sync::Arc, time::Duration};

use blinkcode_engine::Session;
use blinkcode_protocol::{Command, Event, EventBody, event::ErrorKind};
use blinkcode_tui::{App, Ended, Inbox, Options, Setup, end_by, run_plain};
use folder::Folder;
use tokio::sync::mpsc;

use crate::{exit::Exit, out};

/// Commands a person can give before the session takes them. Nobody types faster.
const COMMAND_QUEUE: usize = 256;
/// How long the session may take to end its work after the screen has closed.
const GOODBYE: Duration = Duration::from_secs(2);

/// What the screen shows before the session says anything.
pub struct Front {
    pub options: Options,
    pub setup: Setup,
    /// Lines in words instead of a screen.
    pub plain: bool,
}

impl Front {
    /// For the folder the program was started in.
    pub fn here() -> Self {
        let here = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let folder = Folder::new(here);
        let options = Options { folder: folder.name(), branch: folder.branch(), ..Options::default() };
        let mut setup = Setup::from_environment();
        setup.host = Arc::new(folder);
        let plain = setup.term == "dumb";
        Self { options, setup, plain }
    }
}

pub fn run() -> Exit {
    // The function that puts a session together belongs here once it exists.
    let start = async { Err::<Session, _>("This version can't start a session yet.".to_owned()) };
    show(Front::here(), start)
}

/// Shows the session that `start` puts together, until the person leaves.
pub fn show(front: Front, start: impl Future<Output = Result<Session, String>> + Send + 'static) -> Exit {
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            out::error(&format!("The program could not start its threads: {error}"));
            return Exit::Failed;
        }
    };
    let inbox = Inbox::new();
    let (commands, received) = mpsc::channel(COMMAND_QUEUE);
    let session = runtime.spawn(relay(start, inbox.clone(), received));

    let send = move |command: Command| {
        // Full means that nothing has been taken for a long time, and the screen shows that.
        let _ = commands.try_send(command);
    };
    // `send` goes with the screen, which is how the session learns that nobody is there.
    let ended = if front.plain {
        run_plain(&inbox, send)
    } else {
        blinkcode_tui::run(App::new(front.options), &front.setup, &inbox, send)
    };
    let ended_in_time = runtime.block_on(async { tokio::time::timeout(GOODBYE, session).await.is_ok() });
    if !ended_in_time {
        out::note("Something was still running and has been stopped.");
    }
    runtime.shutdown_background();
    match ended {
        Ok(Ended::Left) => Exit::Done,
        Ok(Ended::Gone) => Exit::Failed,
        Ok(Ended::Signal(signal)) => end_by(signal),
        Err(error) => {
            out::error(&format!(
                "The screen could not open: {error}. `blinkcode --help` shows what works without it."
            ));
            Exit::Failed
        }
    }
}

/// Carries commands to the session and events back.
async fn relay(
    start: impl Future<Output = Result<Session, String>>,
    inbox: Inbox,
    mut commands: mpsc::Receiver<Command>,
) {
    let session = match start.await {
        Ok(session) => session,
        Err(reason) => {
            let body = EventBody::Error { kind: ErrorKind::Internal, message: reason, url: None };
            inbox.send(Event { seq: 0, at: 0, agent_id: None, body });
            // The person reads it, and leaves when they want to.
            while commands.recv().await.is_some_and(|command| command != Command::Shutdown) {}
            return;
        }
    };
    let mut is_leaving = false;
    loop {
        tokio::select! {
            event = session.next_event() => match event {
                Some(event) => inbox.send(event),
                None => break,
            },
            command = commands.recv(), if !is_leaving => {
                // The screen is gone when no command can come any more.
                let command = command.unwrap_or(Command::Shutdown);
                is_leaving = command == Command::Shutdown;
                session.send(command).await;
            }
        }
    }
    inbox.close();
}
