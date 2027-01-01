//! The screen's questions about who pays, put to the session.

use std::{
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use blinkcode_account::AccountError;
use blinkcode_protocol::ErrorKind;
use blinkcode_tui::{
    Answer, Entrance, Help, OtherModel, OtherWay, SignedIn,
    usage::{self as shown, News},
};
use tokio::{runtime::Handle, sync::watch};
use tokio_util::sync::CancellationToken;

use crate::{
    account::Here,
    blink_key,
    exit::Exit,
    first::{self, Went},
    login, logout, out,
    session::{
        payer::{Payer, Trouble, is_offline, with_ways},
        who_pays::Left,
    },
};

/// A session starts in much less. Only a question that comes before waits at all.
const START: Duration = Duration::from_secs(20);

/// A balance doesn't run out within this time without anybody noticing.
const LOOK_AGAIN: Duration = Duration::from_secs(60);

#[derive(Clone)]
pub struct Paying(Arc<Shared>);

struct Shared {
    entrance: Entrance,
    now: Mutex<State>,
    /// The model that the person chose in place of the one of this session.
    chosen: Mutex<Option<String>>,
    has_started: Condvar,
    /// The model of now is one of another provider, whose troubles have nothing to do with the
    /// account. It still can be signed out of.
    is_elsewhere: AtomicBool,
}

#[derive(Default)]
enum State {
    #[default]
    Starting,
    /// Nothing in this session runs on a Blink account, or it could not start.
    NotBlink,
    Blink(Held),
}

#[derive(Clone)]
struct Held {
    payer: Arc<Payer>,
    /// The screen asks from threads of its own.
    runtime: Handle,
    waits: CancellationToken,
}

impl Paying {
    /// `entrance` is for the pages that ask for another model.
    pub fn new(entrance: Entrance) -> Self {
        let (now, chosen, has_started) = Default::default();
        Self(Arc::new(Shared { entrance, now, chosen, has_started, is_elsewhere: AtomicBool::new(false) }))
    }

    /// Call it on the runtime of the session. `is_on_blink` says whether the first model is one of
    /// Blink; a model that only stands in can be one too.
    pub fn hold(&self, payer: Option<Payer>, is_on_blink: bool) {
        self.0.is_elsewhere.store(!is_on_blink, Ordering::SeqCst);
        *self.lock() = payer.map_or(State::NotBlink, |payer| {
            State::Blink(Held {
                payer: Arc::new(payer),
                runtime: Handle::current(),
                waits: CancellationToken::new(),
            })
        });
        self.0.has_started.notify_all();
    }

    /// The session goes on with another model. `payer` comes with a new client of Blink.
    pub fn goes_on(&self, payer: Option<Payer>, is_on_blink: bool) {
        let Some(mut payer) = payer else {
            return self.0.is_elsewhere.store(!is_on_blink, Ordering::SeqCst);
        };
        if let State::Blink(before) = &*self.lock() {
            payer.joins(&before.payer);
        }
        self.hold(Some(payer), is_on_blink);
    }

    /// Who pays for the model of now, when that is the account.
    fn pays_now(&self) -> Option<Held> {
        self.held().filter(|_| !self.0.is_elsewhere.load(Ordering::SeqCst))
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for the start of the session: somebody may be quicker than that.
    fn held(&self) -> Option<Held> {
        let is_starting = |state: &mut State| matches!(state, State::Starting);
        let waited = self.0.has_started.wait_timeout_while(self.lock(), START, is_starting);
        match &*waited.unwrap_or_else(PoisonError::into_inner).0 {
            State::Blink(held) => Some(held.clone()),
            _ => None,
        }
    }

    pub fn sign_in(&self) -> Result<Option<SignedIn>, String> {
        let Some(Held { payer, runtime, .. }) = self.pays_now() else {
            let here = Here::find().map_err(|failure| failure.words)?;
            if let Some(why) = blink_key::refusal(&here.config) {
                return Err(why);
            }
            return match login::run(login::Arguments::default()) {
                Exit::Done => {
                    self.choose(first::blinks_own_model());
                    Ok(Some(SignedIn::Anew))
                }
                _ => Ok(None),
            };
        };
        runtime.block_on(async {
            if (payer.is_from_variable() || payer.is_printed())
                && let Some(done) = payer.pass_over(out::note).await?
            {
                return Ok(Some(done));
            }
            match login::again(payer.profile(), payer.is_ai_only()).await {
                Ok(Exit::Done) => payer.renew().await.map(Some),
                Ok(_) => Ok(None),
                Err(failure) => Err(failure.words),
            }
        })
    }

    fn choose(&self, model: String) {
        *self.0.chosen.lock().unwrap_or_else(PoisonError::into_inner) = Some(model);
    }

    /// The model for the session that comes after this one.
    pub fn chosen(&self) -> Option<String> {
        self.0.chosen.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    pub fn other_model(&self, way: &OtherWay) -> Result<OtherModel, String> {
        Ok(match first::other_model(way, &self.0.entrance)? {
            Went::To(model) => {
                self.choose(model);
                OtherModel::Chosen
            }
            Went::Said(words) => OtherModel::Said(words),
            Went::Nowhere => OtherModel::Nothing,
        })
    }

    /// What keeps this session from any answer, asked at its start.
    pub async fn trouble(&self) -> Option<Help> {
        let payer = match &*self.lock() {
            State::Blink(held) if !self.0.is_elsewhere.load(Ordering::SeqCst) => Arc::clone(&held.payer),
            _ => return None,
        };
        payer.trouble().await
    }

    /// `Blink Max`, once the account has said so.
    pub fn plan(&self) -> Option<String> {
        match &*self.lock() {
            State::Blink(held) => held.payer.plan(),
            _ => None,
        }
    }

    /// What the account had left, once it has said so.
    pub fn left(&self) -> Option<Left> {
        match &*self.lock() {
            State::Blink(held) => held.payer.left(),
            _ => None,
        }
    }

    /// The session could not start for want of a sign-in or a key.
    pub fn no_start(words: &str) -> Help {
        with_ways(words, Answer::SignIn)
    }

    pub fn look_again(&self) -> Option<Help> {
        let Held { payer, runtime, .. } = self.pays_now()?;
        runtime.block_on(payer.trouble())
    }

    pub fn accept(&self) {
        if let Some(held) = self.held() {
            held.payer.accept();
        }
    }

    pub fn sign_out(&self) -> Result<String, String> {
        let payer = self.held().map(|held| held.payer);
        if payer.as_ref().is_some_and(|payer| payer.is_from_variable()) {
            return Err("This session uses the key in BLINK_API_KEY. Leave, and unset it to sign out".into());
        }
        // First, so that nothing goes out while the files are written.
        let is_printed = payer.as_ref().is_none_or(|payer| payer.is_printed());
        let profile = payer.and_then(|payer| {
            payer.sign_out();
            payer.profile()
        });
        let here = Here::find().map_err(|failure| failure.words)?;
        // A saved sign-in didn't pay here, so it stays.
        if is_printed && blink_key::sign_out(&here.config) {
            return Ok(
                "Signed out. `apiKeyHelper` in the settings isn't asked again before you start Blink Code \
                       again."
                    .into(),
            );
        }
        let said = logout::forget(&here, profile).map_err(|failure| failure.words)?;
        Ok([said.done, said.notes].concat().join(" "))
    }

    pub fn help(&self, kind: ErrorKind, page: Option<String>) -> Option<Help> {
        let Held { payer, runtime, .. } = self.pays_now()?;
        Some(runtime.block_on(payer.help(kind, page)))
    }

    pub fn money(&self) -> Option<Result<(), String>> {
        let Held { payer, runtime, waits } = self.pays_now()?;
        runtime.block_on(async {
            tokio::select! {
                () = waits.cancelled() => None,
                result = payer.money() => Some(match result {
                    Ok(_) => Ok(()),
                    Err(Trouble::Service(AccountError::StillWaiting)) => {
                        Err("Nothing changed in 10 minutes. Write “go on” when it is done".into())
                    }
                    Err(error) => Err(error.to_string()),
                }),
            }
        })
    }

    /// Says once in a session that the money or a limit is nearly used up. `calls` tells of each
    /// model call; the account is asked at most once in [`LOOK_AGAIN`].
    pub async fn warn_once(&self, mut calls: watch::Receiver<u64>, say: impl Fn(String)) {
        let Some(Held { payer, .. }) = self.pays_now() else { return };
        while calls.changed().await.is_ok() {
            if let Some(words) = payer.warning().await {
                return say(words);
            }
            tokio::time::sleep(LOOK_AGAIN).await;
        }
    }

    /// Who pays, and then what the account says. `other` names whoever is paid when it isn't Blink.
    pub fn usage(&self, other: impl FnOnce() -> String, tell: &dyn Fn(News)) {
        let Some(Held { payer, runtime, .. }) = self.held() else {
            return tell(News::Payer(shown::Payer::Other(other())));
        };
        tell(News::Payer(if payer.is_ai_only() { shown::Payer::BlinkKey } else { shown::Payer::Blink }));
        tell(match runtime.block_on(payer.account()) {
            Ok(account) => News::Account(Some(account)),
            Err(Trouble::Service(error)) if is_offline(&error) => News::Offline,
            Err(_) => News::Account(None),
        });
    }

    pub fn stop_waiting(&self) {
        if let State::Blink(held) = &mut *self.lock() {
            std::mem::take(&mut held.waits).cancel();
        }
    }
}
