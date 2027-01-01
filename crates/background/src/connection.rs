//! Being connected to a session that another process runs.

use std::{
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use blinkcode_protocol::{Command, Event, HOST_VERSION, HostCommand, HostEvent, Opened};
use tokio::{io::BufReader, sync::mpsc, task::JoinHandle};

use crate::{audience::Pieces, door, lines};

/// A session that is there answers at once, also in the middle of its work.
const PATIENCE: Duration = Duration::from_secs(10);
/// The name of the session on this connection, which holds only one.
const NAME: &str = "it";
/// A start waits so long for what the others say.
const A_MOMENT: Duration = Duration::from_secs(1);

/// What is behind a door, without going in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Neighbor {
    Nobody,
    /// A session that may still spend this, in dollars.
    Works {
        may_spend_usd: f64,
    },
    /// Somebody is there and doesn't say it: of another version, or it hangs.
    Silent,
}

/// Knocks and asks what the session may still spend. It doesn't note that as a visit.
pub async fn ask(path: &Path) -> Neighbor {
    let stream = match door::enter(path).await {
        Ok(Some(stream)) => stream,
        Ok(None) => return Neighbor::Nobody,
        Err(_) => return Neighbor::Silent,
    };
    let (from, mut to) = stream.into_split();
    let hello = HostCommand::Hello { version: HOST_VERSION, client: String::new() };
    let answer = async {
        lines::write(&mut to, &hello).await.ok()?;
        lines::read::<HostEvent>(&mut BufReader::new(from)).await.ok()??.ok()
    };
    match tokio::time::timeout(A_MOMENT, answer).await {
        Ok(Some(HostEvent::Hello { may_spend_usd: Some(may_spend_usd), .. })) => {
            Neighbor::Works { may_spend_usd }
        }
        _ => Neighbor::Silent,
    }
}

/// The screen of a session in another process. Whoever reads too slowly is let go there, and joins again here without
/// anybody noticing.
pub struct Connection {
    pub opened: Opened,
    path: PathBuf,
    id: String,
    wire: Wire,
    seen: Seen,
    /// Said while there was no connection.
    unsent: Vec<HostCommand>,
    /// On its way back. Nobody who stops waiting for the next event stops this.
    joining: Option<JoinHandle<Joining>>,
    is_over: bool,
}

type Joining = io::Result<Option<Result<(Opened, Wire), String>>>;

struct Wire {
    commands: mpsc::UnboundedSender<HostCommand>,
    heard: mpsc::Receiver<Heard>,
}

/// What the reader has, to go on from there.
#[derive(Default)]
struct Seen {
    /// The number of the last recorded event.
    last: u64,
    pieces: Pieces,
    /// Those of them that come once more after joining again.
    again: Pieces,
}

impl Seen {
    fn news(&mut self, event: Event) -> Option<Event> {
        if event.body.is_recorded() {
            self.last = self.last.max(event.seq);
            self.pieces.forget(&event);
            self.again.forget(&event);
            return Some(event);
        }
        let event = self.again.rest_of(event)?;
        self.pieces.keep(&event);
        Some(event)
    }
}

#[derive(Debug)]
pub enum Heard {
    Event(Box<Event>),
    /// What was sent last, or before, isn't done. The reason is for the person.
    Refused(String),
    /// The session goes on here. This is what its process knew, which ends now.
    HandedOver(serde_json::Value),
    /// The session is over, and not only the connection.
    Over,
}

impl Connection {
    /// Joins the session behind this door. Everything after the event `after` comes, first of all
    /// what is recorded. `Ok(None)`: nobody is there. The inner error says why we may not come in.
    pub async fn join(path: &Path, id: &str, after: u64) -> io::Result<Option<Result<Self, String>>> {
        let seen = Seen { last: after, ..Seen::default() };
        let joined = Wire::join(path.to_owned(), id.to_owned(), after).await?;
        Ok(joined.map(|joined| {
            joined.map(|(opened, wire)| Self {
                opened,
                path: path.to_owned(),
                id: id.to_owned(),
                wire,
                seen,
                unsent: Vec::new(),
                joining: None,
                is_over: false,
            })
        }))
    }

    pub fn send(&mut self, command: Command) {
        self.say(HostCommand::Send { session: NAME.into(), command });
    }

    fn say(&mut self, command: HostCommand) {
        if let Err(unsent) = self.wire.commands.send(command) {
            self.unsent.push(unsent.0);
        }
    }

    /// The answer is [`Heard::HandedOver`], or why it can't be.
    pub fn take_back(&mut self) {
        self.say(HostCommand::TakeBack { session: NAME.into() });
    }

    /// Ends the session, and returns when its last word was said.
    pub async fn end(mut self) {
        self.say(HostCommand::Close { session: NAME.into() });
        while !matches!(self.next().await, None | Some(Heard::Over)) {}
    }

    /// `None` and [`Heard::Over`] both mean that the session has ended: `None` when nobody is behind the door any more.
    pub async fn next(&mut self) -> Option<Heard> {
        while !self.is_over {
            match self.wire.heard.recv().await {
                Some(Heard::Event(event)) => {
                    if let Some(event) = self.seen.news(*event) {
                        return Some(Heard::Event(Box::new(event)));
                    }
                }
                Some(Heard::Over) => {
                    self.is_over = true;
                    return Some(Heard::Over);
                }
                Some(other) => return Some(other),
                None => {
                    if let Err(why) = self.join_again().await {
                        self.is_over = true;
                        return why.map(Heard::Refused);
                    }
                }
            }
        }
        None
    }

    /// The connection broke: this reader was too slow, or the session is gone.
    async fn join_again(&mut self) -> Result<(), Option<String>> {
        let joining = self.joining.get_or_insert_with(|| {
            tokio::spawn(Wire::join(self.path.clone(), self.id.clone(), self.seen.last))
        });
        let joined = joining.await;
        self.joining = None;
        let (opened, wire) = match joined {
            Ok(Ok(Some(joined))) => joined.map_err(Some)?,
            Ok(Ok(None)) => return Err(None),
            Ok(Err(error)) => return Err(Some(format!("The connection to the session broke: {error}"))),
            Err(error) => return Err(Some(error.to_string())),
        };
        (self.opened, self.wire) = (opened, wire);
        self.seen.again = self.seen.pieces.clone();
        std::mem::take(&mut self.unsent).into_iter().for_each(|command| self.say(command));
        Ok(())
    }
}

impl Wire {
    async fn join(path: PathBuf, id: String, after: u64) -> Joining {
        let Some(stream) = door::enter(&path).await? else { return Ok(None) };
        let (from, mut to) = stream.into_split();
        let mut from = BufReader::new(from);
        let client = format!("blinkcode {}", env!("CARGO_PKG_VERSION"));
        let hello = HostCommand::Hello { version: HOST_VERSION, client };
        let attach = HostCommand::Attach { session: NAME.into(), id, after };
        // It may close the door while we write. What it said before that is the reason.
        let written = async {
            lines::write(&mut to, &hello).await?;
            lines::write(&mut to, &attach).await
        };
        let written = written.await;
        let answer = tokio::time::sleep(PATIENCE);
        tokio::pin!(answer);
        let opened = loop {
            let line = tokio::select! {
                line = lines::read(&mut from) => line?,
                () = &mut answer => {
                    let why = "The session runs in the background and doesn't answer. Its process may hang.";
                    return Ok(Some(Err(why.into())));
                }
            };
            match line {
                Some(Ok(HostEvent::Opened(opened))) => break opened,
                Some(Ok(HostEvent::Refused { message, .. }) | Err(message)) => {
                    return Ok(Some(Err(message)));
                }
                Some(Ok(_)) => {}
                None => return written.map(|()| None),
            }
        };
        let (commands, mut waiting) = mpsc::unbounded_channel();
        let (tell, heard) = mpsc::channel(256);
        tokio::spawn(async move {
            while let Some(command) = waiting.recv().await {
                if lines::write(&mut to, &command).await.is_err() {
                    return;
                }
            }
        });
        tokio::spawn(async move {
            while let Ok(Some(message)) = lines::read(&mut from).await {
                let next = match message {
                    Ok(HostEvent::Event { event, .. }) => Heard::Event(Box::new(event)),
                    Ok(HostEvent::Refused { message, .. }) => Heard::Refused(message),
                    Ok(HostEvent::HandedOver { what, .. }) => Heard::HandedOver(what),
                    Ok(HostEvent::Closed { .. }) => Heard::Over,
                    // Of a newer version.
                    Ok(_) | Err(_) => continue,
                };
                let is_over = matches!(next, Heard::Over);
                if tell.send(next).await.is_err() || is_over {
                    return;
                }
            }
        });
        Ok(Some(Ok((opened, Self { commands, heard }))))
    }
}
