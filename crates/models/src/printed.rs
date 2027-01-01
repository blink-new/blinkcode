//! Keys that a program of the person prints.

use std::{
    pin::Pin,
    sync::Arc,
    time::{Duration, Instant},
};

use blinkcode_protocol::Secret;
use tokio::sync::Mutex;

/// What a program printed is used this long, when nobody said another time.
pub(crate) const PRINTED_LASTS: Duration = Duration::from_secs(5 * 60);

/// Gives the key that counts now, or a sentence that says why there is none. With `true` the last one was
/// refused.
pub type Renews =
    Arc<dyn Fn(bool) -> Pin<Box<dyn Future<Output = Result<Secret, String>> + Send>> + Send + Sync>;

/// The last key that a program printed, for everybody who needs it.
#[derive(Default)]
pub struct PrintedKey(Mutex<Option<Held>>);

struct Held {
    by: String,
    key: Secret,
    since: Instant,
}

impl PrintedKey {
    pub const fn new() -> Self {
        Self(Mutex::const_new(None))
    }

    /// `print` runs the program `by`, and only when its last key is too old or was refused. Whoever asks
    /// meanwhile waits for the same run.
    pub async fn get(
        &self,
        by: &str,
        lasts_ms: Option<u64>,
        was_refused: bool,
        print: impl Future<Output = Result<String, String>>,
    ) -> Result<Secret, String> {
        let mut held = self.0.lock().await;
        let usual = lasts_ms.map_or(PRINTED_LASTS, Duration::from_millis);
        // Refused a moment after it was made: that is about the account, and another one wouldn't help.
        let lasts = if was_refused { usual.min(Duration::from_secs(5)) } else { usual };
        if let Some(held) = held.as_ref().filter(|held| held.by == by && held.since.elapsed() < lasts) {
            return Ok(held.key.clone());
        }
        let printed = print.await?;
        let key = printed.trim();
        // What it printed is not shown, because it may be half a key.
        if key.is_empty() || key.contains(char::is_whitespace) {
            return Err("the output must be a single word".into());
        }
        let key = Secret::new(key);
        *held = Some(Held { by: by.into(), key: key.clone(), since: Instant::now() });
        Ok(key)
    }
}
