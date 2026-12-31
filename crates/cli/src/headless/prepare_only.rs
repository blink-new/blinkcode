//! `--init-only`: the hooks that prepare a project and those of a session's start, and nothing else.

use blinkcode_protocol::{Command, Event, EventBody};

use super::args::RunArgs;
use crate::{
    exit::Exit,
    out,
    session::{self, Assembled, Failure, Request},
};

/// Waits for them however long they take, because installing something can take minutes. No model is
/// asked.
pub async fn run(args: &RunArgs) -> Result<Exit, Failure> {
    let request = Request { args, attended: false, has_screen: false, folder: None };
    let Assembled { session, scratch: _scratch, .. } = session::assemble(request).await?;
    {
        let prepared = session.prepared();
        tokio::pin!(prepared);
        loop {
            tokio::select! {
                () = &mut prepared => break,
                event = session.next_event() => match event {
                    Some(event) => tell(&event),
                    None => return Ok(Exit::Failed),
                },
            }
        }
    }
    session.send(Command::Shutdown).await;
    while let Some(event) = session.next_event().await {
        tell(&event);
    }
    Ok(Exit::Done)
}

fn tell(event: &Event) {
    if let EventBody::Notice { text } = &event.body {
        out::note(text);
    }
}
