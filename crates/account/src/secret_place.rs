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
    #[error("there is no keychain")]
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
    #[error("the private file for it could not be written: {0}")]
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

    /// Whichever place has it. An error only when it may be in a keychain that refuses.
    pub async fn read(&self, account: &str) -> Result<Option<Secret>, String> {
        match self.in_vault(account).await {
            Ok(Some(secret)) => Ok(Some(secret)),
            Ok(None) | Err(VaultError::Missing) => self.in_file(account),
            Err(refused) => Err(refused.to_string()),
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
    /// and then nothing was written.
    pub async fn save_in_keychain(&self, account: &str, secret: &Secret) -> Result<(), NotKept> {
        // First, so that nothing is ever in the keychain that nobody knows of.
        let name = self.names.join(account);
        let noted = make_private_folder(&self.names).and_then(|()| fs::write(&name, ""));
        noted.map_err(|error| NotKept::File(error.to_string()))?;
        let (entry, value) = (account.to_owned(), secret.clone());
        // Read back, because some keychains cut a long value without a word.
        let in_vault = self.ask(move |vault| {
            vault.write(&entry, &value)?;
            if vault.read(&entry)?.is_some_and(|there| there.expose() == value.expose()) {
                return Ok(());
            }
            vault.delete(&entry)?;
            Err(VaultError::Refused("it gave back something else".into()))
        });
        let done = in_vault.await;
        match &done {
            // From a time without a keychain, and older than what is in it now.
            Ok(()) => drop(self.files.delete(account)),
            Err(VaultError::Missing) => drop(fs::remove_file(&name)),
            Err(VaultError::Refused(_)) => {}
        }
        done.map_err(NotKept::Vault)
    }

    /// Out of both places. An error when it may still be in the keychain.
    pub async fn forget(&self, account: &str) -> Result<(), String> {
        self.files.delete(account)?;
        let entry = account.to_owned();
        match self.ask(move |vault| vault.delete(&entry)).await {
            Ok(()) | Err(VaultError::Missing) => {
                fs::remove_file(self.names.join(account)).ok();
                Ok(())
            }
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

    fn files(folder: &Path) -> Vec<PathBuf> {
        let entries = fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
        entries.flat_map(|path| if path.is_dir() { files(&path) } else { vec![path] }).collect()
    }

    #[tokio::test]
    async fn only_in_the_keychain_means_in_no_file() {
        let data = tempfile::tempdir().unwrap();
        let secret = Secret::new("hunter2");
        let without = SecretPlace::new(None, data.path());
        let refused = without.save_in_keychain("agent-a", &secret).await;
        assert!(matches!(refused, Err(NotKept::Vault(VaultError::Missing))), "{refused:?}");
        assert!(files(data.path()).is_empty() && without.names().is_empty());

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
