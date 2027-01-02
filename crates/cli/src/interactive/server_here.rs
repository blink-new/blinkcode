//! Whether the server on this computer that has the model runs. Somebody has to start it, and should hear that
//! before they have asked something in vain.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use blinkcode_models::Client;
use blinkcode_tui::Inbox;
use tokio::task::AbortHandle;

/// It looks when there is a reason to, and never by the clock: a prompt that nobody uses costs nothing. A turn that
/// needs the server finds out by itself.
#[derive(Default)]
pub struct ServerHere {
    look: Option<AbortHandle>,
    /// The screen says so.
    is_missing: Arc<AtomicBool>,
}

impl ServerHere {
    /// Beside everything else: nobody waits for it.
    pub fn look(&mut self, client: Client, inbox: Inbox) {
        self.stop();
        let is_missing = Arc::clone(&self.is_missing);
        let look = tokio::spawn(async move {
            let missing = client.not_running().await;
            is_missing.store(missing.is_some(), Ordering::Relaxed);
            inbox.server_down(missing);
        });
        self.look = Some(look.abort_handle());
    }

    /// Somebody comes back to this terminal, maybe from the one where they have started it. Typing after a while counts
    /// as well, because not every terminal says who comes and goes.
    pub fn look_again(&mut self, client: Client, inbox: &Inbox) {
        if self.is_missing.load(Ordering::Relaxed) {
            self.look(client, inbox.clone());
        }
    }

    fn stop(&mut self) {
        self.look.take().into_iter().for_each(|look| look.abort());
    }
}

impl Drop for ServerHere {
    fn drop(&mut self) {
        self.stop();
    }
}
