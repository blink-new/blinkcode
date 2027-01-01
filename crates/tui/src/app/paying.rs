//! A turn that nobody pays for, and going on with it.

use blinkcode_protocol::{Command, ErrorKind};

use super::{App, Effect, What};
use crate::payer::{Answer, Help, OtherWay, Question, SignedIn};

/// How long the program looks for new money.
const PATIENCE_MS: u64 = 10 * 60 * 1_000;

#[derive(Debug, Default)]
pub struct Paying {
    /// The last turn of the main agent stopped for this, and nothing has gone on since.
    stopped: Option<(ErrorKind, Option<String>)>,
    /// The program looks for money until then, and this is where it can be added.
    waits: Option<(u64, String)>,
}

impl App {
    /// The main agent reported an error.
    pub(super) fn note_error(&mut self, kind: ErrorKind, url: Option<&str>) {
        // The rest is about the request, and says itself what to do.
        let is_ours = matches!(kind, ErrorKind::SignIn | ErrorKind::Payment | ErrorKind::Unavailable);
        self.paying.stopped = is_ours.then(|| (kind, url.map(str::to_owned)));
    }

    /// The turn has ended without an answer.
    pub(super) fn ask_what_helps(&mut self) {
        if let Some((kind, url)) = self.paying.stopped.clone() {
            self.effects.push(Effect::FindHelp { kind, url });
        }
    }

    /// Something goes on, so nothing is waited for.
    pub(super) fn paying_is_over(&mut self) {
        self.paying.stopped = None;
        self.stop_waiting();
        if matches!(self.panel.as_ref().map(|panel| &panel.what), Some(What::Payer(Question::Help(_)))) {
            self.panel = None;
        }
    }

    pub fn help(&mut self, help: Option<Help>) {
        // Meanwhile the person may have found a way of their own.
        if let Some(help) = help.filter(|_| self.paying.stopped.is_some() && self.panel.is_none()) {
            self.open(What::Payer(Question::Help(help)));
        }
    }

    /// Nothing will answer, and that was found before anybody asked. What is written stays.
    pub fn trouble(&mut self, help: Help) {
        if self.turn.is_none() && self.panel.is_none() && self.questions.is_empty() {
            self.open(What::Payer(Question::Help(help)));
        }
    }

    /// The service answers again, or `None` when nothing is wrong any more.
    pub fn looked_again(&mut self, help: Option<Help>) {
        match help {
            Some(help) => self.open(What::Payer(Question::Help(help))),
            None => {
                self.say("Blink answers");
                self.go_on();
            }
        }
    }

    /// The draft, and whether a prompt waits for its answer, for the session that comes after this.
    pub(crate) fn left_behind(&self) -> (crate::Words, bool) {
        (self.main_draft().words(), self.paying.stopped.is_some())
    }

    /// The program gave the terminal back after a sign-in. `None` when it was cancelled.
    pub fn signed_in(&mut self, result: Result<Option<SignedIn>, String>) {
        match result {
            Ok(Some(SignedIn::Done(who))) => {
                self.say(&format!("You are signed in, and {who} pays"));
                self.go_on();
            }
            Ok(Some(SignedIn::Other(name))) => self.open(What::Payer(Question::Other(name))),
            // The session is over by then.
            Ok(Some(SignedIn::Anew)) => {}
            Ok(None) => self.say("Nothing was changed. /login asks again"),
            Err(why) => self.say(&why),
        }
    }

    /// There is money, or the reason why nobody looks for it any more.
    pub fn money(&mut self, result: Result<(), String>) {
        if self.paying.waits.take().is_none() {
            return;
        }
        match result {
            Ok(()) => {
                self.say("It is done, so this goes on");
                self.go_on();
            }
            Err(why) => self.say(&why),
        }
    }

    /// The failed request goes out again. No tool runs again, and nobody has to repeat a word.
    fn go_on(&mut self) {
        if self.paying.stopped.take().is_some() && self.turn.is_none() {
            self.commands.push(Command::Prompt { parts: Vec::new() });
        }
    }

    pub(super) fn answer_payer(&mut self, question: &Question, choice: usize) {
        let page = question.page().map(str::to_owned);
        match question.answers().get(choice) {
            Some(Answer::SignIn) => self.effects.push(Effect::SignIn),
            Some(Answer::OpenAndWait) => {
                let page = page.unwrap_or_default();
                self.effects.extend([Effect::Open(page.clone()), Effect::AwaitMoney]);
                self.paying.waits = Some((self.now + PATIENCE_MS, page));
            }
            Some(Answer::Open) => self.effects.extend(page.map(Effect::Open)),
            Some(Answer::OwnKey) => self.effects.push(Effect::OtherModel(OtherWay::OwnKey)),
            Some(Answer::Local) => self.effects.push(Effect::OtherModel(OtherWay::Local)),
            Some(Answer::Server) => self.effects.push(Effect::OtherModel(OtherWay::Server(None))),
            Some(Answer::TryAgain) => self.effects.push(Effect::LookAgain),
            Some(Answer::Accept) => {
                self.effects.push(Effect::AcceptPayer);
                self.go_on();
            }
            Some(Answer::Offline | Answer::Leave) | None => {}
        }
    }

    /// How long still, and the address.
    pub(super) fn waits_for_money(&self) -> Option<(u64, &str)> {
        let (until, page) = self.paying.waits.as_ref()?;
        Some((until.saturating_sub(self.now), page))
    }

    /// True when there was something to stop.
    pub(super) fn stop_waiting(&mut self) -> bool {
        let waited = self.paying.waits.take().is_some();
        if waited {
            self.effects.push(Effect::StopWaiting);
        }
        waited
    }
}
