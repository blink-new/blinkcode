use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use blinkcode_protocol::Secret;
use tokio::sync::oneshot;

#[cfg(target_os = "macos")]
use crate::security_tool as system;
use crate::{
    long_secret::{self, Entries},
    stand_in,
};

/// Where the system keeps secrets: Keychain on macOS, Credential Manager on Windows, the Secret
/// Service on Linux. Calls may block, and may never come back; [`ask`] deals with that.
pub trait Keychain: Send + Sync {
    fn read(&self, account: &str) -> Result<Option<Secret>, String>;
    fn write(&self, account: &str, secret: &Secret) -> Result<(), String>;
    fn delete(&self, account: &str) -> Result<(), String>;

    /// The accounts that have an entry. No secret is read for it, so no window opens. `None` where the system
    /// can't tell without reading them.
    fn names(&self) -> Result<Option<Vec<String>>, String> {
        Ok(None)
    }
}

/// Why nothing can be read on most servers. Nobody misses a keychain there.
pub(crate) const NO_KEYCHAIN: &str = "this computer has none";

/// The real one, with the provider as the account. On macOS an entry is called `Blink Code`, and
/// elsewhere `blinkcode`.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemKeychain;

/// The keychain of Windows and of Linux desktops. macOS has a file of its own.
#[cfg(not(target_os = "macos"))]
mod system {
    use super::{Arc, NO_KEYCHAIN, SystemKeychain, words};

    fn entry(account: &str) -> Result<keyring_core::Entry, String> {
        #[cfg(windows)]
        let store = windows_native_keyring_store::Store::new();
        #[cfg(not(windows))]
        let store = zbus_secret_service_keyring_store::Store::new();
        let store: Arc<keyring_core::CredentialStore> = store.map_err(why)?;
        keyring_core::Entry::new_in_store(&store, "blinkcode", account).map_err(words)
    }

    /// Most servers have no keychain, and what the system says about that is for nobody.
    fn why(error: keyring_core::Error) -> String {
        if SystemKeychain.is_there() { words(error) } else { NO_KEYCHAIN.into() }
    }

    /// Windows gives the names only together with every secret of the person.
    #[cfg(windows)]
    pub fn names() -> Result<Option<Vec<String>>, String> {
        Ok(None)
    }

    /// Attributes can be read while the keychain is locked. The search of the store would unlock it, with a window.
    #[cfg(not(windows))]
    pub fn names() -> Result<Option<Vec<String>>, String> {
        let names = zbus::block_on(super::names_by_bus("blinkcode"));
        names
            .map(Some)
            .map_err(|error| if SystemKeychain.is_there() { error.to_string() } else { NO_KEYCHAIN.into() })
    }

    pub fn get(name: &str) -> Result<Option<String>, String> {
        match entry(name)?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(error) => Err(words(error)),
        }
    }

    pub fn set(name: &str, value: &str) -> Result<(), String> {
        entry(name)?.set_password(value).map_err(words)
    }

    pub fn remove(name: &str) -> Result<(), String> {
        match entry(name)?.delete_credential() {
            Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
            Err(error) => Err(words(error)),
        }
    }
}

impl SystemKeychain {
    /// Whether this computer has one, locked or not. Most servers have none. May block.
    pub fn is_there(self) -> bool {
        if let Some(instead) = stand_in::here() {
            return instead.is_there();
        }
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

/// https://specifications.freedesktop.org/secret-service/latest/lookup-attributes.html
#[cfg(all(unix, not(target_os = "macos")))]
async fn names_by_bus(service: &str) -> zbus::Result<Vec<String>> {
    use std::collections::HashMap;
    use zbus::{OwnedObjectPath, OwnedVariant};
    const NAME: &str = "org.freedesktop.secrets";
    let bus = zbus::Connection::session().await?;
    let wanted = HashMap::from([("service", service)]);
    let place = "/org/freedesktop/secrets";
    let interface = Some("org.freedesktop.Secret.Service");
    let found = bus.call_method(Some(NAME), place, interface, "SearchItems", &(wanted,)).await?;
    let (open, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) = found.body().deserialize()?;
    let mut names = Vec::new();
    for item in open.iter().chain(&locked) {
        let asks = ("org.freedesktop.Secret.Item", "Attributes");
        let interface = Some("org.freedesktop.DBus.Properties");
        let said = bus.call_method(Some(NAME), item, interface, "Get", &asks).await?;
        let said: OwnedVariant = said.body().deserialize()?;
        names.extend(HashMap::<String, String>::try_from(said)?.remove("username"));
    }
    Ok(names)
}

/// What one entry takes, in units of UTF-16.
#[cfg(target_os = "macos")]
const MOST: usize = system::MOST;
#[cfg(not(target_os = "macos"))]
const MOST: usize = if cfg!(windows) { 1_280 } else { usize::MAX };

impl Entries for SystemKeychain {
    fn get(&self, name: &str) -> Result<Option<String>, String> {
        stand_in::here().map_or_else(|| system::get(name), |instead| instead.get(name))
    }

    fn set(&self, name: &str, value: &str) -> Result<(), String> {
        stand_in::here().map_or_else(|| system::set(name, value), |instead| instead.set(name, value))
    }

    fn remove(&self, name: &str) -> Result<(), String> {
        stand_in::here().map_or_else(|| system::remove(name), |instead| instead.remove(name))
    }
}

impl Keychain for SystemKeychain {
    fn read(&self, account: &str) -> Result<Option<Secret>, String> {
        Ok(long_secret::read(self, account)?.map(Secret::new))
    }

    fn write(&self, account: &str, secret: &Secret) -> Result<(), String> {
        #[cfg(windows)]
        let _alone = alone();
        long_secret::write(self, account, secret.expose(), MOST)
    }

    fn delete(&self, account: &str) -> Result<(), String> {
        #[cfg(windows)]
        let _alone = alone();
        long_secret::remove(self, account)
    }

    fn names(&self) -> Result<Option<Vec<String>>, String> {
        stand_in::here().map_or_else(system::names, |instead| instead.names().map(Some))
    }
}

/// How long to look for a value that was written, and how often to write it. The keychain of Windows
/// says yes to a write and loses it when another program writes its own at that moment: 5 of 1,800 in
/// a trial, three of them for good.
const SETTLES: Duration = Duration::from_millis(500);
const TRIES: usize = 6;

/// Writes `secret` until it is there. False when it never was. Some keychains cut a long value without a
/// word; that one is taken away again. Anything else is not ours to delete.
pub(crate) fn keep<E>(
    secret: &Secret,
    write: impl Fn() -> Result<(), E>,
    read: impl Fn() -> Result<Option<Secret>, E>,
    delete: impl FnOnce() -> Result<(), E>,
    is_damaged: impl Fn(&E) -> bool,
) -> Result<bool, E> {
    for _ in 0..TRIES {
        write()?;
        let start = Instant::now();
        while start.elapsed() < SETTLES {
            let there = match read() {
                // A part of it was lost, so it has to be written again.
                Err(error) if is_damaged(&error) => break,
                // This can be the person's no, and they aren't asked again.
                there => there?,
            };
            let words = there.as_ref().map_or("", Secret::expose);
            if words == secret.expose() {
                return Ok(true);
            }
            if !words.is_empty() && secret.expose().starts_with(words) {
                return delete().map(|()| false);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    Ok(false)
}

/// All of our programs change the keychain of Windows one after the other, whatever entry it is about.
/// Let go when it is dropped. Without the file the write is tried all the same.
#[cfg(windows)]
fn alone() -> Option<std::fs::File> {
    let of_person = std::env::var_os("LOCALAPPDATA").map(|folder| std::path::Path::new(&folder).join("Temp"));
    let folder = of_person.unwrap_or_else(std::env::temp_dir);
    let mut open = std::fs::OpenOptions::new();
    let file = open.create(true).truncate(false).write(true).open(folder.join("blinkcode-keychain.lock"));
    file.and_then(|file| file.lock().map(|()| file)).ok()
}

#[cfg(not(target_os = "macos"))]
/// Some of these errors carry the secret itself, so only their kind is told. What nobody needs to read stands in the log of
/// `--debug`, in words of ours.
pub(crate) fn words(error: keyring_core::Error) -> String {
    use keyring_core::Error as E;
    let (kind, behind) = crate::keychain_cause::cause(&error);
    tracing::debug!(target: "keychain", kind, behind, "failed");
    stand_in::tell(kind, behind);
    match error {
        // What the service of Linux says there, such as "SS error", is for nobody.
        E::PlatformFailure(_) if cfg!(target_os = "linux") => {
            "one is installed, but it doesn't work in this session".into()
        }
        E::NoStorageAccess(_) if cfg!(target_os = "linux") => "it is locked".into(),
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
        Err(_) => Err("no response, possibly locked or waiting for a password".into()),
    }
}
