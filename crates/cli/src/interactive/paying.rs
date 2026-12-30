//! The screen's questions about who pays, put to the session.

use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use blinkcode_account::AccountError;
use blinkcode_protocol::ErrorKind;
use blinkcode_tui::{Help, SignedIn};
use tokio::{runtime::Handle, sync::watch};
use tokio_util::sync::CancellationToken;

use crate::{account::Here, exit::Exit, login, logout, session::payer::Payer};

/// A session starts in much less. Only a question that comes before waits at all.
const START: Duration = Duration::from_secs(20);

/// A balance doesn't run out within this time without anybody noticing.
const LOOK_AGAIN: Duration = Duration::from_secs(60);

#[derive(Clone, Default)]
pub struct Paying(Arc<Shared>);

#[derive(Default)]
struct Shared {
    now: Mutex<State>,
    has_started: Condvar,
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
    /// Call it on the runtime of the session.
    pub fn hold(&self, payer: Option<Payer>) {
        *self.lock() = payer.map_or(State::NotBlink, |payer| {
            State::Blink(Held {
                payer: Arc::new(payer),
                runtime: Handle::current(),
                waits: CancellationToken::new(),
            })
        });
        self.0.has_started.notify_all();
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
        let Some(Held { payer, runtime, .. }) = self.held() else {
            return match login::run(login::Arguments::default()) {
                Exit::Done => Err("You are signed in. The next session can use it".into()),
                _ => Ok(None),
            };
        };
        runtime.block_on(async {
            match login::again(payer.profile(), payer.is_ai_only()).await {
                Ok(Exit::Done) => payer.renew().await.map(Some),
                Ok(_) => Ok(None),
                Err(failure) => Err(failure.words),
            }
        })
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
        let profile = payer.and_then(|payer| {
            payer.sign_out();
            payer.profile()
        });
        let said =
            Here::find().and_then(|here| logout::forget(&here, profile)).map_err(|failure| failure.words)?;
        Ok([said.done, said.notes].concat().join(" "))
    }

    pub fn help(&self, kind: ErrorKind, page: Option<String>) -> Option<Help> {
        let Held { payer, runtime, .. } = self.held()?;
        Some(runtime.block_on(payer.help(kind, page)))
    }

    pub fn money(&self) -> Option<Result<(), String>> {
        let Held { payer, runtime, waits } = self.held()?;
        runtime.block_on(async {
            tokio::select! {
                () = waits.cancelled() => None,
                result = payer.money() => Some(match result {
                    Ok(_) => Ok(()),
                    Err(AccountError::StillWaiting) => {
                        Err("No money came in 10 minutes. Write “go on” when it is there".into())
                    }
                    Err(error) => Err(error.to_string()),
                }),
            }
        })
    }

    /// Says once in a session that the money or a limit is nearly used up. `calls` tells of each
    /// model call; the account is asked at most once in [`LOOK_AGAIN`].
    pub async fn warn_once(&self, mut calls: watch::Receiver<u64>, say: impl Fn(String)) {
        let Some(Held { payer, .. }) = self.held() else { return };
        while calls.changed().await.is_ok() {
            if let Some(words) = payer.warning().await {
                return say(words);
            }
            tokio::time::sleep(LOOK_AGAIN).await;
        }
    }

    pub fn stop_waiting(&self) {
        if let State::Blink(held) = &mut *self.lock() {
            std::mem::take(&mut held.waits).cancel();
        }
    }
}
