//! Where secrets are kept that belong to neither a Blink account nor a provider: sign-ins and keys
//! of MCP servers, and what a person gave the agent for a command. In the system's keychain, or in
//! private files on a computer that has none.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use blinkcode_protocol::Secret;

use crate::{
    Keychain, SystemKeychain,
    keychain::keep,
    long_secret::DAMAGED,
    profiles::{make_private_folder, save_private},
};

/// A keychain can wait for a person who isn't there.
const PATIENCE: Duration = Duration::from_secs(10);

/// A place for secrets. The program passes the system's keychain. Calls may block.
pub trait Vault: Send + Sync {
    fn read(&self, account: &str) -> Result<Option<Secret>, VaultError>;
    fn write(&self, account: &str, secret: &Secret) -> Result<(), VaultError>;
    fn delete(&self, account: &str) -> Result<(), VaultError>;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VaultError {
    /// This computer has no keychain. Then, and only then, secrets go to a private file.
    #[error("no keychain available")]
    Missing,
    /// There is one, and it is locked, broken, or the person said no.
    #[error("the keychain refused: {0}")]
    Refused(String),
}

/// Where a sign-in or a key is kept.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kept {
    Keychain,
    /// This computer has no keychain. Tell the person about the file.
    File(PathBuf),
}

/// Files only this person can read. Used where there is no keychain, as on many servers.
#[derive(Debug, Clone)]
struct PrivateFiles(PathBuf);

impl PrivateFiles {
    fn path(&self, account: &str) -> PathBuf {
        self.0.join(format!("{account}.json"))
    }

    fn read(&self, account: &str) -> Result<Option<Secret>, String> {
        match fs::read_to_string(self.path(account)) {
            Ok(text) => Ok(Some(Secret::new(text))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    fn write(&self, account: &str, secret: &Secret) -> Result<(), String> {
        save_private(&self.path(account), secret.expose().as_bytes()).map_err(|error| error.to_string())
    }

    fn delete(&self, account: &str) -> Result<(), String> {
        match fs::remove_file(self.path(account)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.to_string()),
            _ => Ok(()),
        }
    }
}

/// The system's keychain.
struct SystemVault(SystemKeychain);

impl SystemVault {
    /// Only after a failure, because it asks the system once more.
    fn why(&self, reason: String) -> VaultError {
        if self.0.is_there() { VaultError::Refused(reason) } else { VaultError::Missing }
    }
}

impl Vault for SystemVault {
    fn read(&self, account: &str) -> Result<Option<Secret>, VaultError> {
        self.0.read(account).map_err(|reason| self.why(reason))
    }

    fn write(&self, account: &str, secret: &Secret) -> Result<(), VaultError> {
        self.0.write(account, secret).map_err(|reason| self.why(reason))
    }

    fn delete(&self, account: &str) -> Result<(), VaultError> {
        self.0.delete(account).map_err(|reason| self.why(reason))
    }
}

/// Why nothing was kept.
#[derive(Debug, thiserror::Error)]
pub enum NotKept {
    #[error("couldn't write the private file: {0}")]
    File(String),
    #[error("{0}")]
    Vault(VaultError),
}

/// Keeps secrets by a name that is safe as the name of a file. All of them go with
/// `blinkcode uninstall --data`. Cheap to clone; share one, so that a keychain that hangs is waited
/// for only once.
#[derive(Clone)]
pub struct SecretPlace {
    /// Without one everything goes to private files.
    vault: Option<Arc<dyn Vault>>,
    files: PrivateFiles,
    /// An empty file for each entry in the keychain, which can't be asked for a list.
    names: PathBuf,
    hangs: Arc<AtomicBool>,
}

impl SecretPlace {
    /// For a person who wants a file, also where there is a keychain. [`read`](Self::read) of the one of this
    /// computer finds what is in it.
    pub fn in_files(data_dir: &Path) -> Self {
        Self::new(None, data_dir)
    }

    /// With the system's keychain.
    pub fn of_this_computer(data_dir: &Path) -> Self {
        Self::new(Some(Arc::new(SystemVault(SystemKeychain))), data_dir)
    }

    pub fn new(vault: Option<Arc<dyn Vault>>, data_dir: &Path) -> Self {
        let folder = data_dir.join("secrets");
        Self {
            vault,
            files: PrivateFiles(folder.join("private")),
            names: folder.join("kept"),
            hangs: Arc::default(),
        }
    }

    /// What the keychain alone has.
    pub async fn in_vault(&self, account: &str) -> Result<Option<Secret>, VaultError> {
        let account = account.to_owned();
        self.ask(move |vault| vault.read(&account)).await
    }

    /// What the private files alone have.
    pub fn in_file(&self, account: &str) -> Result<Option<Secret>, String> {
        self.files.read(account)
    }

    /// Whichever place has it. An error only when it may be in a keychain that refuses. The file is first,
    /// because who has one there may have a keychain that never answers.
    pub async fn read(&self, account: &str) -> Result<Option<Secret>, String> {
        if let Some(secret) = self.in_file(account)? {
            return Ok(Some(secret));
        }
        match self.in_vault(account).await {
            Err(VaultError::Missing) => Ok(None),
            read => read.map_err(|refused| refused.to_string()),
        }
    }

    /// Goes to a file only where there is no keychain, never because one refused.
    pub async fn save(&self, account: &str, secret: &Secret) -> Result<Kept, NotKept> {
        match self.save_in_keychain(account, secret).await {
            Ok(()) => Ok(Kept::Keychain),
            Err(NotKept::Vault(VaultError::Missing)) => {
                self.files.write(account, secret).map_err(NotKept::File)?;
                Ok(Kept::File(self.files.path(account)))
            }
            Err(refused) => Err(refused),
        }
    }

    /// For what must be in no file. `NotKept::Vault(VaultError::Missing)` where there is no keychain,
    /// and then neither the value nor its name was written.
    pub async fn save_in_keychain(&self, account: &str, secret: &Secret) -> Result<(), NotKept> {
        let (entry, value) = (account.to_owned(), secret.clone());
        let done = self.ask_alone(move |vault, names| {
            let name = names.join(&entry);
            // First, so that nothing is ever in the keychain that nobody knows of.
            let noted = make_private_folder(names).and_then(|()| fs::write(&name, ""));
            if let Err(error) = noted {
                return Ok(Err(NotKept::File(error.to_string())));
            }
            let write = || vault.write(&entry, &value);
            let is_damaged = |error: &VaultError| matches!(error, VaultError::Refused(why) if why == DAMAGED);
            let done = match keep(&value, write, || vault.read(&entry), || vault.delete(&entry), is_damaged) {
                Ok(true) => Ok(()),
                Ok(false) => Err(VaultError::Refused("it did not keep what was written".into())),
                Err(error) => Err(error),
            };
            if done == Err(VaultError::Missing) {
                fs::remove_file(&name).ok();
            }
            Ok(done.map_err(NotKept::Vault))
        });
        done.await.map_err(NotKept::Vault)??;
        // From a time without a keychain, and older than what is in it now.
        self.files.delete(account).ok();
        Ok(())
    }

    /// Out of both places. An error when it may still be in the keychain.
    pub async fn forget(&self, account: &str) -> Result<(), String> {
        let is_only_in_a_file = self.files.path(account).exists() && !self.names.join(account).exists();
        self.files.delete(account)?;
        let entry = account.to_owned();
        let gone = self.ask_alone(move |vault, names| {
            let gone = vault.delete(&entry);
            if matches!(gone, Ok(()) | Err(VaultError::Missing)) {
                fs::remove_file(names.join(&entry)).ok();
            }
            gone
        });
        match gone.await {
            Ok(()) | Err(VaultError::Missing) => Ok(()),
            Err(_) if is_only_in_a_file => Ok(()),
            Err(refused) => Err(refused.to_string()),
        }
    }

    /// The names of all entries we have in the keychain, whoever put them there. Each kind of secret
    /// begins its names with a word of its own, such as `mcp-key-`.
    pub fn names(&self) -> Vec<String> {
        let names = fs::read_dir(&self.names).into_iter().flatten().flatten();
        names.filter_map(|name| name.file_name().into_string().ok()).collect()
    }

    /// A file to lock, for the one window that renews it. Its folder is there.
    pub fn lock_of(&self, account: &str) -> io::Result<PathBuf> {
        make_private_folder(&self.files.0)?;
        Ok(self.files.0.join(format!("{account}.lock")))
    }

    /// For a change, which one window makes at a time: the parts of a long value and its name belong
    /// together.
    async fn ask_alone<T: Send + 'static>(
        &self,
        change: impl FnOnce(&dyn Vault, &Path) -> Result<T, VaultError> + Send + 'static,
    ) -> Result<T, VaultError> {
        let names = self.names.clone();
        self.ask(move |vault| {
            let lock = names.with_file_name("lock");
            let folder = lock.parent().map_or(Ok(()), make_private_folder);
            let open = || fs::OpenOptions::new().create(true).truncate(false).write(true).open(&lock);
            let ours = folder.and_then(|()| open()).and_then(|file| file.lock().map(|()| file));
            // Let go when the file is closed.
            let _ours = ours.map_err(|error| VaultError::Refused(format!("its lock: {error}")))?;
            change(vault, &names)
        })
        .await
    }

    /// On a thread of its own, because it may never come back.
    async fn ask<T: Send + 'static>(
        &self,
        question: impl FnOnce(&dyn Vault) -> Result<T, VaultError> + Send + 'static,
    ) -> Result<T, VaultError> {
        const HANGS: &str = "it did not answer, and may be locked";
        let Some(vault) = self.vault.clone() else { return Err(VaultError::Missing) };
        if self.hangs.load(Ordering::Relaxed) {
            return Err(VaultError::Refused(HANGS.into()));
        }
        let (send, answer) = tokio::sync::oneshot::channel();
        // Nobody listens any more when we stopped waiting.
        let work = move || drop(send.send(question(&*vault)));
        std::thread::Builder::new()
            .name("keychain".into())
            .spawn(work)
            .map_err(|error| VaultError::Refused(error.to_string()))?;
        match tokio::time::timeout(PATIENCE, answer).await {
            Ok(Ok(answer)) => answer,
            Ok(Err(_)) => Err(VaultError::Refused("it stopped working".into())),
            Err(_) => {
                // Waiting for it again with every server would take minutes.
                self.hangs.store(true, Ordering::Relaxed);
                Err(VaultError::Refused(HANGS.into()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, sync::Mutex};

    use super::*;

    #[derive(Default)]
    struct Memory(Mutex<BTreeMap<String, String>>);

    impl Vault for Memory {
        fn read(&self, account: &str) -> Result<Option<Secret>, VaultError> {
            Ok(self.0.lock().unwrap().get(account).map(Secret::new))
        }

        fn write(&self, account: &str, secret: &Secret) -> Result<(), VaultError> {
            self.0.lock().unwrap().insert(account.into(), secret.expose().into());
            Ok(())
        }

        fn delete(&self, account: &str) -> Result<(), VaultError> {
            self.0.lock().unwrap().remove(account);
            Ok(())
        }
    }

    /// All but the lock, which holds nothing.
    fn files(folder: &Path) -> Vec<PathBuf> {
        let entries = fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
        let entries = entries.filter(|path| !path.ends_with("secrets/lock"));
        entries.flat_map(|path| if path.is_dir() { files(&path) } else { vec![path] }).collect()
    }

    /// Loses writes, and shows what was there before for a while, as the one of Windows does.
    #[derive(Default)]
    struct Slow {
        now: Memory,
        /// So many writes are said to be done and lost.
        loses: Mutex<usize>,
        before: Mutex<Option<String>>,
        shows_before: Mutex<usize>,
    }

    impl Vault for Slow {
        fn read(&self, account: &str) -> Result<Option<Secret>, VaultError> {
            let mut left = self.shows_before.lock().unwrap();
            if *left > 0 {
                *left -= 1;
                return Ok(self.before.lock().unwrap().as_ref().map(Secret::new));
            }
            self.now.read(account)
        }

        fn write(&self, account: &str, secret: &Secret) -> Result<(), VaultError> {
            let mut left = self.loses.lock().unwrap();
            if *left > 0 {
                *left -= 1;
                return Ok(());
            }
            self.now.write(account, secret)
        }

        fn delete(&self, account: &str) -> Result<(), VaultError> {
            self.now.delete(account)
        }
    }

    #[tokio::test]
    async fn a_value_that_is_late_or_lost_is_kept_all_the_same() {
        let data = tempfile::tempdir().unwrap();
        let vault = Arc::new(Slow::default());
        let place = SecretPlace::new(Some(vault.clone()), data.path());
        for (before, value) in [(None, "first"), (Some("first"), "second")] {
            *vault.before.lock().unwrap() = before.map(str::to_owned);
            *vault.shows_before.lock().unwrap() = 5;
            *vault.loses.lock().unwrap() = 2;
            place.save_in_keychain("a", &Secret::new(value)).await.unwrap();
            assert_eq!(place.read("a").await.unwrap().unwrap().expose(), value);
        }
        // Never there: that is an error, and what stands there isn't ours to delete.
        *vault.shows_before.lock().unwrap() = usize::MAX;
        assert!(place.save_in_keychain("a", &Secret::new("third")).await.is_err());
        *vault.shows_before.lock().unwrap() = 0;
        assert_eq!(place.read("a").await.unwrap().unwrap().expose(), "third");
        assert_eq!(place.names(), ["a"], "it may be there, so it is known");
    }

    /// The keychain asks the person, and they say no to reading.
    #[tokio::test]
    async fn a_no_to_reading_is_asked_for_once() {
        #[derive(Default)]
        struct Refuses {
            writes: Mutex<usize>,
            reads: Mutex<usize>,
            /// So many looks find a value of which a part is missing.
            damaged: usize,
        }
        impl Vault for Refuses {
            fn read(&self, _: &str) -> Result<Option<Secret>, VaultError> {
                let mut reads = self.reads.lock().unwrap();
                *reads += 1;
                let why = if *reads > self.damaged { "the person said no" } else { DAMAGED };
                Err(VaultError::Refused(why.into()))
            }
            fn write(&self, _: &str, _: &Secret) -> Result<(), VaultError> {
                *self.writes.lock().unwrap() += 1;
                Ok(())
            }
            fn delete(&self, _: &str) -> Result<(), VaultError> {
                panic!("what stands there isn't ours to delete")
            }
        }
        let data = tempfile::tempdir().unwrap();
        // Only a value that lost a part is written again.
        for damaged in [0, 2] {
            let vault = Arc::new(Refuses { damaged, ..Refuses::default() });
            let place = SecretPlace::new(Some(vault.clone()), data.path());
            let refused = place.save("a", &Secret::new("hunter2")).await.unwrap_err();
            assert!(refused.to_string().contains("the person said no"), "{refused}");
            assert_eq!(
                (*vault.writes.lock().unwrap(), *vault.reads.lock().unwrap()),
                (damaged + 1, damaged + 1)
            );
        }
        let place = SecretPlace::new(None, data.path());
        assert_eq!(place.names(), ["a"], "it may be there, so it is known");
        assert!(!data.path().join("secrets/private").exists(), "a no is no reason for a file");
    }

    #[tokio::test]
    async fn only_in_the_keychain_means_in_no_file() {
        let data = tempfile::tempdir().unwrap();
        let secret = Secret::new("hunter2");
        let without = SecretPlace::new(None, data.path());
        let refused = without.save_in_keychain("agent-a", &secret).await;
        assert!(matches!(refused, Err(NotKept::Vault(VaultError::Missing))), "{refused:?}");
        assert!(!data.path().join("secrets").exists() && without.names().is_empty());

        // A file from before there was a keychain goes once the value is in it.
        assert!(matches!(without.save("agent-a", &secret).await, Ok(Kept::File(_))));
        let with = SecretPlace::new(Some(Arc::new(Memory::default())), data.path());
        with.save_in_keychain("agent-a", &secret).await.unwrap();
        assert_eq!(with.names(), ["agent-a"]);
        assert_eq!(with.read("agent-a").await.unwrap().unwrap().expose(), "hunter2");
        assert!(files(data.path()).iter().all(|file| fs::read(file).unwrap().is_empty()));
        #[cfg(unix)]
        {
            let mode = |path: &Path| {
                std::os::unix::fs::PermissionsExt::mode(&path.metadata().unwrap().permissions()) & 0o777
            };
            assert_eq!(mode(&data.path().join("secrets/kept")), 0o700, "names can tell something too");
        }
        with.forget("agent-a").await.unwrap();
        assert!(files(data.path()).is_empty() && with.names().is_empty());
    }
}
