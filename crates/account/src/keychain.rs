use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use blinkcode_protocol::Secret;
use tokio::sync::oneshot;

use crate::long_secret::{self, Entries};

/// Where the system keeps secrets: Keychain on macOS, Credential Manager on Windows, the Secret
/// Service on Linux. Calls may block, and may never come back; [`ask`] deals with that.
pub trait Keychain: Send + Sync {
    fn read(&self, account: &str) -> Result<Option<Secret>, String>;
    fn write(&self, account: &str, secret: &Secret) -> Result<(), String>;
    fn delete(&self, account: &str) -> Result<(), String>;
}

/// The real one. Entries are named `blinkcode`, with the provider as the account.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemKeychain;

impl SystemKeychain {
    fn entry(account: &str) -> Result<keyring_core::Entry, String> {
        #[cfg(target_os = "macos")]
        let store = apple_native_keyring_store::keychain::Store::new();
        #[cfg(windows)]
        let store = windows_native_keyring_store::Store::new();
        #[cfg(all(unix, not(target_os = "macos")))]
        let store = zbus_secret_service_keyring_store::Store::new();
        let store: Arc<keyring_core::CredentialStore> = store.map_err(words)?;
        keyring_core::Entry::new_in_store(&store, "blinkcode", account).map_err(words)
    }
}

impl SystemKeychain {
    /// Whether this computer has one, locked or not. Most servers have none. May block.
    pub fn is_there(self) -> bool {
        #[cfg(all(unix, not(target_os = "macos")))]
        return zbus::block_on(has_secret_service()).unwrap_or(false);
        #[cfg(any(not(unix), target_os = "macos"))]
        true
    }
}

/// Runs already, or starts when it is asked. Without a bus there is nobody to ask.
#[cfg(all(unix, not(target_os = "macos")))]
async fn has_secret_service() -> zbus::Result<bool> {
    const NAME: &str = "org.freedesktop.secrets";
    let bus = zbus::Connection::session().await?;
    let bus = zbus::fdo::DBusProxy::new(&bus).await?;
    if bus.name_has_owner(NAME.try_into()?).await? {
        return Ok(true);
    }
    Ok(bus.list_activatable_names().await?.iter().any(|name| name.as_str() == NAME))
}

/// What one entry takes, in units of UTF-16.
const MOST: usize = if cfg!(windows) { 1_280 } else { usize::MAX };

impl Entries for SystemKeychain {
    fn get(&self, name: &str) -> Result<Option<String>, String> {
        match Self::entry(name)?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(error) => Err(words(error)),
        }
    }

    fn set(&self, name: &str, value: &str) -> Result<(), String> {
        Self::entry(name)?.set_password(value).map_err(words)
    }

    fn remove(&self, name: &str) -> Result<(), String> {
        match Self::entry(name)?.delete_credential() {
            Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
            Err(error) => Err(words(error)),
        }
    }
}

impl Keychain for SystemKeychain {
    fn read(&self, account: &str) -> Result<Option<Secret>, String> {
        Ok(long_secret::read(self, account)?.map(Secret::new))
    }

    fn write(&self, account: &str, secret: &Secret) -> Result<(), String> {
        long_secret::write(self, account, secret.expose(), MOST)
    }

    fn delete(&self, account: &str) -> Result<(), String> {
        long_secret::remove(self, account)
    }
}

/// How long a value that was written may take until it is there.
const SETTLES: Duration = Duration::from_secs(3);

/// Whether `secret` is there after it was written. Some keychains cut a long value without a word, and
/// that of Windows may show what was there before for a moment. A cut one is taken away again. Anything
/// else is not ours to delete.
pub(crate) fn is_kept<E>(
    secret: &Secret,
    read: impl Fn() -> Result<Option<Secret>, E>,
    delete: impl FnOnce() -> Result<(), E>,
) -> Result<bool, E> {
    let start = Instant::now();
    loop {
        let there = read();
        let words = there.as_ref().ok().and_then(Option::as_ref).map_or("", Secret::expose);
        if words == secret.expose() {
            return Ok(true);
        }
        if !words.is_empty() && secret.expose().starts_with(words) {
            return delete().map(|()| false);
        }
        if start.elapsed() >= SETTLES {
            return there.map(|_| false);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Some of these errors carry the secret itself, so only their kind is told.
fn words(error: keyring_core::Error) -> String {
    use keyring_core::Error as E;
    match error {
        E::PlatformFailure(cause) | E::NoStorageAccess(cause) => cause.to_string(),
        E::TooLong(_, most) => format!("it takes at most {most} characters"),
        E::BadEncoding(_) | E::BadDataFormat(..) | E::BadStoreFormat(_) => "the entry is damaged".into(),
        E::Ambiguous(_) => "there is more than one entry with this name".into(),
        _ => "it is not available here".into(),
    }
}

/// Asks on a thread of its own and stops waiting after a while. A plain thread, because the
/// runtime would wait for its own threads when the program ends.
pub(crate) async fn ask<T: Send + 'static>(
    keychain: &Arc<dyn Keychain>,
    patience: Duration,
    question: impl FnOnce(&dyn Keychain) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let (send, answer) = oneshot::channel();
    let keychain = Arc::clone(keychain);
    std::thread::Builder::new()
        .name("keychain".into())
        // The receiver is gone when we stopped waiting.
        .spawn(move || drop(send.send(question(&*keychain))))
        .map_err(|error: std::io::Error| error.to_string())?;
    match tokio::time::timeout(patience, answer).await {
        Ok(Ok(answer)) => answer,
        Ok(Err(_)) => Err("it stopped working".into()),
        Err(_) => Err("it did not answer; it may be locked or waiting for a password".into()),
    }
}
