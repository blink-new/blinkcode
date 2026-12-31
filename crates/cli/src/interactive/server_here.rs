//! Whether the server on this computer that has the model runs. Somebody has to start it, and should hear that
//! before they have asked something in vain.

use std::time::{Duration, Instant};

use blinkcode_models::Client;
use blinkcode_tui::Inbox;
use tokio::task::AbortHandle;

/// While the screen says that it isn't running, so often it is looked for, and so long.
const LOOK_AGAIN: Duration = Duration::from_secs(2);
const LAST_LOOK: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
pub struct ServerHere(Option<AbortHandle>);

impl ServerHere {
    /// Beside everything else: nobody waits for it.
    pub fn look(&mut self, client: Client, inbox: Inbox) {
        self.stop();
        let look = tokio::spawn(async move {
            let missing = client.not_running().await;
            let is_missing = missing.is_some();
            inbox.server_down(missing);
            let begun = Instant::now();
            while is_missing && begun.elapsed() < LAST_LOOK {
                tokio::time::sleep(LOOK_AGAIN).await;
                if client.not_running().await.is_none() {
                    return inbox.server_down(None);
                }
            }
        });
        self.0 = Some(look.abort_handle());
    }

    fn stop(&mut self) {
        self.0.take().into_iter().for_each(|look| look.abort());
    }
}

impl Drop for ServerHere {
    fn drop(&mut self) {
        self.stop();
    }
}
