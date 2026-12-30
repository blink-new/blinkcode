//! The screen's questions about who pays, put to the session.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use blinkcode_account::AccountError;
use blinkcode_protocol::ErrorKind;
use blinkcode_tui::{Help, SignedIn};
use tokio::runtime::Handle;
use tokio_util::sync::CancellationToken;

use crate::{account::Here, exit::Exit, login, logout, session::payer::Payer};

const NOT_BLINK: &str = "Nothing in this session runs on a Blink account";

/// Empty until the session has started, and when nothing in it runs on a Blink account.
#[derive(Clone, Default)]
pub struct Paying(Arc<Mutex<Option<Held>>>);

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
        *self.lock() = payer.map(|payer| Held {
            payer: Arc::new(payer),
            runtime: Handle::current(),
            waits: CancellationToken::new(),
        });
    }

    fn lock(&self) -> MutexGuard<'_, Option<Held>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn held(&self) -> Result<Held, String> {
        self.lock().clone().ok_or_else(|| NOT_BLINK.into())
    }

    pub fn sign_in(&self) -> Result<Option<SignedIn>, String> {
        let Held { payer, runtime, .. } = self.held()?;
        runtime.block_on(async {
            match login::again(payer.profile(), payer.is_ai_only()).await {
                Ok(Exit::Done) => payer.renew().await.map(Some),
                Ok(_) => Ok(None),
                Err(failure) => Err(failure.words),
            }
        })
    }

    pub fn accept(&self) {
        if let Ok(held) = self.held() {
            held.payer.accept();
        }
    }

    pub fn sign_out(&self) -> Result<String, String> {
        let Held { payer, .. } = self.held()?;
        if payer.is_from_variable() {
            return Err("This session uses the key in BLINK_API_KEY. Leave, and unset it to sign out".into());
        }
        // First, so that nothing goes out while the files are written.
        payer.sign_out();
        let said = Here::find()
            .and_then(|here| logout::forget(&here, payer.profile()))
            .map_err(|failure| failure.words)?;
        Ok([said.done, said.notes].concat().join(" "))
    }

    pub fn help(&self, kind: ErrorKind, page: Option<String>) -> Option<Help> {
        let Held { payer, runtime, .. } = self.held().ok()?;
        Some(runtime.block_on(payer.help(kind, page)))
    }

    pub fn money(&self) -> Option<Result<(), String>> {
        let Held { payer, runtime, waits } = self.held().ok()?;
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

    pub fn stop_waiting(&self) {
        if let Some(held) = &mut *self.lock() {
            std::mem::take(&mut held.waits).cancel();
        }
    }
}
