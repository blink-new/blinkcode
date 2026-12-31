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

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test that can't read its events should fail")]
mod tests {
    use std::{cell::RefCell, rc::Rc};

    use blinkcode_protocol::Event;
    use serde_json::{Value, json};

    use super::*;
    use crate::{app::Options, input::Code, input::Input, input::Key, screen::Screen};

    struct Nothing;

    impl Host for Nothing {}

    type Sent = Rc<RefCell<Vec<(usize, Command)>>>;

    struct Desk {
        sessions: Sessions,
        window: Inbox,
        sent: Sent,
    }

    fn session(inbox: Inbox, id: &str, sent: &Sent) -> Session {
        let (number, sent) = (inbox.number(), Rc::clone(sent));
        let send = Box::new(move |command| sent.borrow_mut().push((number, command)));
        let app = App::new(Options { still: true, ..Options::default() });
        Session::new(Opened { app, host: Arc::new(Nothing), send }, Some(id.to_owned()), inbox)
    }

    fn sees(session: &mut Session, body: Value) {
        let mut event = json!({"seq": 1, "at": 5_000});
        event.as_object_mut().unwrap().extend(body.as_object().unwrap().clone());
        session.app.event(serde_json::from_value::<Event>(event).unwrap());
    }

    fn works(session: &mut Session, words: &str) {
        sees(session, json!({"type": "turn_started", "turn": 1}));
        let message = json!({"role": "user", "parts": [{"type": "text", "text": words}]});
        sees(session, json!({"type": "message_added", "message": message}));
    }

    fn ends(session: &mut Session) {
        sees(session, json!({"type": "turn_finished", "turn": 1, "outcome": "done", "duration_ms": 9}));
    }

    impl Desk {
        fn new() -> Self {
            let (window, sent) = (Inbox::new(), Sent::default());
            Self { sessions: Sessions::new(session(window.clone(), "first", &sent)), window, sent }
        }

        /// Opens one more, which begins to work, and gives its number.
        fn opens(&mut self, id: &str, way: Way) -> usize {
            self.sessions.add(session(self.window.beside(), id, &self.sent), way);
            works(self.sessions.front(), id);
            self.sessions.front().number()
        }

        fn closed(&self) -> Vec<usize> {
            let sent = self.sent.borrow();
            sent.iter().filter(|(_, sent)| *sent == Command::Shutdown).map(|(number, _)| *number).collect()
        }

        fn on_screen(&mut self) -> usize {
            self.sessions.front().number()
        }
    }

    #[test]
    fn what_works_goes_on_and_what_is_finished_closes() {
        let mut desk = Desk::new();
        works(desk.sessions.front(), "first");
        let second = desk.opens("second", Way::Settle);
        assert!(desk.closed().is_empty(), "the first one works");
        ends(desk.sessions.front());
        let third = desk.opens("third", Way::Settle);
        assert_eq!(desk.closed(), [second], "nothing is left to do in it");
        assert_eq!(desk.sessions.with_id("third"), Some(third));
        // Words that weren't sent are something to come back to.
        ends(desk.sessions.front());
        desk.sessions.front().app.input(Input::Key(Key::new(Code::Char('a'))));
        desk.opens("fourth", Way::Settle);
        assert_eq!(desk.closed(), [second]);
        assert_eq!(desk.sessions.close_all(), ["fourth", "first", "third"], "the one on the screen first");
    }

    #[test]
    fn a_look_leads_back_to_where_it_began() {
        let mut desk = Desk::new();
        works(desk.sessions.front(), "first");
        let second = desk.opens("second", Way::Settle);
        let third = desk.opens("third", Way::Settle);
        for number in [0, second] {
            let ask = json!({"type": "question_asked", "request_id": "q",
                "questions": [{"question": "Which?", "header": "h", "options": []}]});
            sees(desk.sessions.get(number).unwrap(), ask);
        }
        desk.sessions.look_around();
        desk.sessions.go_to_next();
        assert_eq!(desk.on_screen(), 0);
        desk.sessions.go_to_next();
        assert_eq!(desk.on_screen(), second);
        desk.sessions.go_back();
        assert_eq!(desk.on_screen(), third, "not to the one in between");
        desk.sessions.go_back();
        assert_eq!(desk.on_screen(), third, "it is where somebody works");
        assert!(desk.closed().is_empty());
    }

    #[test]
    fn a_session_opened_for_a_look_is_closed_after_it() {
        let mut desk = Desk::new();
        let guest = desk.opens("guest", Way::Visit);
        ends(desk.sessions.front());
        desk.sessions.go_back();
        assert_eq!((desk.on_screen(), desk.closed()), (0, vec![guest]));
        // One that was given work is no guest any more.
        let other = desk.opens("other", Way::Visit);
        desk.sessions.go_back();
        assert_eq!(desk.closed(), [guest]);
        assert!(desk.sessions.get(other).is_some());
    }

    #[test]
    fn each_change_of_another_one_is_said_once() {
        let mut desk = Desk::new();
        works(desk.sessions.front(), "first");
        desk.opens("second", Way::Settle);
        assert!(desk.sessions.look_around().0.is_empty());
        ends(desk.sessions.get(0).unwrap());
        assert_eq!(desk.sessions.look_around().0, ["first is done. ctrl+n goes there"]);
        assert!(desk.sessions.look_around().0.is_empty());
        let mut screen = Screen::new(100, 30);
        desk.sessions.front().app.draw(&mut screen);
        assert!(screen.text().contains("1 done, ctrl+n"), "{}", screen.text());
        desk.sessions.go_to_next();
        desk.sessions.go_back();
        desk.sessions.look_around();
        desk.sessions.front().app.draw(&mut screen);
        assert!(!screen.text().contains("1 done"), "somebody has looked\n{}", screen.text());
    }
}
