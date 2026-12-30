//! The sessions of one window. One is on the screen, and the others go on beside it.

use std::sync::Arc;

use blinkcode_protocol::Command;

use super::{Finder, Host, Inbox};
use crate::{
    agents::Group,
    app::App,
    beside::{self, Beside},
    text,
};

/// A session for the screen, and the way out of it.
pub struct Opened {
    pub app: App,
    /// What it asks the rest of the program for.
    pub host: Arc<dyn Host>,
    /// Takes what the person wants from the engine.
    pub send: Box<dyn FnMut(Command)>,
}

/// Opens sessions beside the one on the screen.
pub trait Opener {
    /// The session with this id, or a new one. Its events go into `inbox`, and nothing here may
    /// wait for it. `None` when only one session is possible.
    fn open(&mut self, id: Option<String>, inbox: Inbox) -> Option<Opened>;

    /// The person leaves. These were open until now, the one on the screen first.
    fn leaves(&mut self, _open: Vec<String>) {}
}

/// There is only the one.
pub struct Alone;

impl Opener for Alone {
    fn open(&mut self, _: Option<String>, _: Inbox) -> Option<Opened> {
        None
    }
}

pub(super) struct Session {
    pub app: App,
    pub host: Arc<dyn Host>,
    pub inbox: Inbox,
    pub finder: Finder,
    pub send: Box<dyn FnMut(Command)>,
    /// Its name in the files. A new one says it once it has one.
    pub id: Option<String>,
    /// The engine sends nothing more.
    pub is_over: bool,
    /// The file with the person's own keys, as it was read last.
    pub shortcuts: String,
    /// Where somebody came from to have a look, by number.
    back: Option<usize>,
    /// It was opened from its file for that look.
    is_guest: bool,
    /// How it stood when the others looked last.
    stood: Option<Group>,
    /// It ended while another one was on the screen.
    is_new: bool,
}

impl Session {
    pub fn new(opened: Opened, id: Option<String>, inbox: Inbox) -> Self {
        let Opened { app, host, send } = opened;
        Self {
            finder: Finder::new(Arc::clone(&host), &inbox),
            app,
            host,
            inbox,
            send,
            id,
            is_over: false,
            shortcuts: String::new(),
            back: None,
            is_guest: false,
            stood: None,
            is_new: false,
        }
    }

    /// Its place in the inbox, which it keeps as long as the window is open.
    pub fn number(&self) -> usize {
        self.inbox.number()
    }

    fn title(&self) -> String {
        self.app.standing(self.number()).title
    }
}

pub(super) struct Sessions {
    all: Vec<Session>,
    /// The number of the one on the screen.
    front: usize,
}

/// Why somebody goes to another session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Way {
    /// To work there. What is finished here is closed.
    Settle,
    /// To have a look, or to answer. Esc leads back.
    Visit,
}

impl Sessions {
    pub fn new(first: Session) -> Self {
        Self { front: first.number(), all: vec![first] }
    }

    #[expect(clippy::expect_used, reason = "the session on the screen is never taken out")]
    pub fn front(&mut self) -> &mut Session {
        let front = self.front;
        self.get(front).expect("the session on the screen")
    }

    pub fn is_front(&self, number: usize) -> bool {
        self.front == number
    }

    pub fn get(&mut self, number: usize) -> Option<&mut Session> {
        self.all.iter_mut().find(|session| session.number() == number)
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Session> {
        self.all.iter_mut()
    }

    /// The session with this id, when it is open here.
    pub fn with_id(&self, id: &str) -> Option<usize> {
        self.all.iter().find(|session| session.id.as_deref() == Some(id)).map(Session::number)
    }

    /// One more, on the screen from now on.
    pub fn add(&mut self, mut session: Session, way: Way) {
        session.is_guest = way == Way::Visit;
        let number = session.number();
        // How somebody wants the screen to be holds for all of it.
        session.app.set_look(self.front().app.look().clone());
        self.all.push(session);
        self.go(number, way);
    }

    /// Show another one. This one goes on, unless it is finished and nobody comes back to it.
    pub fn go(&mut self, number: usize, way: Way) {
        if number == self.front || self.get(number).is_none() {
            return;
        }
        let from = self.front;
        let title = self.front().title();
        // Who looks at one after the other goes back to where that began.
        let origin =
            self.front().back.filter(|origin| self.all.iter().any(|other| other.number() == *origin));
        let back = (way == Way::Visit).then(|| origin.unwrap_or(from)).filter(|back| *back != number);
        let title = match (back, origin) {
            (Some(origin), Some(_)) => self.get(origin).map(|session| session.title()).unwrap_or_default(),
            _ => title,
        };
        self.front = number;
        let front = self.front();
        (front.back, front.is_new) = (back, false);
        front.app.arrive(back.map(|_| title.as_str()));
        let leaves_nothing = |session: &mut Session| session.app.is_finished();
        let is_left = way == Way::Settle || self.get(from).is_some_and(|session| session.is_guest);
        if is_left && self.get(from).is_some_and(leaves_nothing) {
            self.close(from);
        }
    }

    pub fn go_back(&mut self) {
        let Some(back) = self.front().back.take() else { return };
        let from = self.front;
        if self.get(back).is_none() {
            return;
        }
        self.front = back;
        self.front().is_new = false;
        self.front().app.arrive(None);
        if self.get(from).is_some_and(|session| session.is_guest && session.app.is_finished()) {
            self.close(from);
        }
    }

    pub fn go_to_next(&mut self) {
        let front = self.front;
        match beside::next(&self.beside(), front) {
            Some(number) => self.go(number, Way::Visit),
            None => self.front().app.say("No other session needs you"),
        }
    }

    fn close(&mut self, number: usize) {
        if let Some(at) = self.all.iter().position(|session| session.number() == number) {
            (self.all.remove(at).send)(Command::Shutdown);
        }
    }

    /// The person leaves, and with them everything. Gives the ids of what was open.
    pub fn close_all(&mut self) -> Vec<String> {
        self.all.iter_mut().for_each(|session| (session.send)(Command::Shutdown));
        self.all.sort_by_key(|session| session.number() != self.front);
        self.all.iter().filter_map(|session| session.id.clone()).collect()
    }

    /// How the others stand, the one that was opened last first.
    fn beside(&self) -> Vec<Beside> {
        let others = self.all.iter().rev().filter(|session| session.number() != self.front);
        others
            .map(|session| {
                let standing = session.app.standing(session.number());
                Beside { is_new: session.is_new && standing.state > Group::Working, ..standing }
            })
            .collect()
    }

    /// Look what the others do. Gives words for somebody who should know, and whether anything is
    /// different from the last look.
    pub fn look_around(&mut self) -> (Vec<String>, bool) {
        let mut said = Vec::new();
        let front = self.front;
        for session in &mut self.all {
            let standing = session.app.standing(session.number());
            let before = session.stood.replace(standing.state);
            if session.number() == front || before.is_none_or(|before| before == standing.state) {
                continue;
            }
            let title = text::shorten(&text::exact(&standing.title), 40).into_owned();
            match standing.state {
                Group::NeedsYou => said.push(format!("{title} needs you. ctrl+n goes there")),
                Group::Failed | Group::Done => {
                    session.is_new = true;
                    let how = if standing.state == Group::Done { "is done" } else { "stopped too early" };
                    said.push(format!("{title} {how}. ctrl+n goes there"));
                }
                _ => {}
            }
        }
        let beside = self.beside();
        let open: Vec<String> = self.all.iter().filter_map(|session| session.id.clone()).collect();
        let is_changed = self.front().app.set_beside(beside, open);
        (said, is_changed)
    }
}
