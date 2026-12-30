//! Tokens of MCP servers: where they are kept, and renewing them once for all windows.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use blinkcode_protocol::Secret;
use rmcp::transport::auth::{
    AuthError, AuthorizationMetadata, CredentialRefreshGuard, CredentialStore, StoredCredentials,
};
use serde::{Deserialize, Serialize};

use crate::{Host, LogLevel, config::fingerprint, content::create_private};

/// A keychain can wait for a person who isn't there.
const VAULT_PATIENCE: Duration = Duration::from_secs(10);
const LOCK_PATIENCE: Duration = Duration::from_secs(40);
/// A token that ends this soon may have been renewed by another window: look before using it.
const SOON: u64 = 60;

/// A place for secrets. The program passes the system's keychain. Calls may block.
pub trait Vault: Send + Sync {
    fn read(&self, account: &str) -> Result<Option<Secret>, VaultError>;
    fn write(&self, account: &str, secret: &Secret) -> Result<(), VaultError>;
    fn delete(&self, account: &str) -> Result<(), VaultError>;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VaultError {
    /// This computer has no keychain. Then, and only then, tokens go to a private file.
    #[error("there is no keychain")]
    Missing,
    /// There is one, and it is locked, broken, or the person said no.
    #[error("the keychain refused: {0}")]
    Refused(String),
}

/// Where the tokens of a sign-in are kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kept {
    Keychain,
    /// This computer has no keychain. Tell the person about the file.
    File(PathBuf),
}

/// Files only this person can read. Used where there is no keychain, as on many servers.
#[derive(Debug, Clone)]
pub(crate) struct PrivateFiles(PathBuf);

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
        let save = || {
            make_private_folder(&self.0)?;
            let part = self.0.join(format!("{account}.{}.part", std::process::id()));
            // Left behind by a crash.
            fs::remove_file(&part).ok();
            let mut file = create_private(&part)?;
            io::Write::write_all(&mut file, secret.expose().as_bytes())?;
            file.sync_all()?;
            fs::rename(&part, self.path(account))
        };
        save().map_err(|error: io::Error| error.to_string())
    }

    fn delete(&self, account: &str) -> Result<(), String> {
        match fs::remove_file(self.path(account)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.to_string()),
            _ => Ok(()),
        }
    }
}

fn make_private_folder(folder: &Path) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    #[cfg(unix)]
    fs::set_permissions(folder, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    Ok(())
}

/// What is saved for one server.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Record {
    saved_at: u64,
    pub(crate) credentials: StoredCredentials,
    /// Given out with a registration. The SDK doesn't keep it.
    pub(crate) client_secret: Option<String>,
    /// The sign-in server as it described itself, for when it can't be asked.
    pub(crate) metadata: Option<AuthorizationMetadata>,
}

/// The tokens for one server at one address. Another address has none, so a token never goes to
/// a server it wasn't made for.
#[derive(Clone)]
pub(crate) struct Tokens(Arc<Inner>);

struct Inner {
    server: String,
    account: String,
    vault: Arc<dyn Vault>,
    files: PrivateFiles,
    host: Arc<dyn Host>,
    /// Shared by all servers.
    hangs: Arc<AtomicBool>,
    known: Mutex<Known>,
}

#[derive(Default)]
struct Known {
    read: bool,
    record: Option<Record>,
    /// Kept aside until the tokens come.
    client_secret: Option<String>,
    metadata: Option<AuthorizationMetadata>,
    /// The person is signing in right now, so they hear at once when nothing can be kept.
    signing_in: bool,
    kept: Option<Kept>,
}

/// Where all tokens are.
#[derive(Clone)]
pub(crate) struct TokenPlace {
    pub(crate) vault: Arc<dyn Vault>,
    pub(crate) folder: PathBuf,
    host: Arc<dyn Host>,
    hangs: Arc<AtomicBool>,
}

impl TokenPlace {
    pub(crate) fn new(vault: Arc<dyn Vault>, folder: PathBuf, host: Arc<dyn Host>) -> Self {
        Self { vault, folder, host, hangs: Arc::default() }
    }

    pub(crate) fn tokens(&self, server: &str, address: &url::Url) -> Tokens {
        let account = format!("mcp-{}", fingerprint(&serde_json::json!([server, address.as_str()])));
        let (vault, files) = (Arc::clone(&self.vault), PrivateFiles(self.folder.clone()));
        let (host, hangs) = (Arc::clone(&self.host), Arc::clone(&self.hangs));
        let server = server.to_owned();
        Tokens(Arc::new(Inner { server, account, vault, files, host, hangs, known: Mutex::default() }))
    }
}

/// For a program without a keychain: everything goes to private files.
#[derive(Debug, Clone, Copy)]
pub(crate) struct NoVault;

impl Vault for NoVault {
    fn read(&self, _account: &str) -> Result<Option<Secret>, VaultError> {
        Err(VaultError::Missing)
    }

    fn write(&self, _account: &str, _secret: &Secret) -> Result<(), VaultError> {
        Err(VaultError::Missing)
    }

    fn delete(&self, _account: &str) -> Result<(), VaultError> {
        Err(VaultError::Missing)
    }
}

impl Tokens {
    fn known(&self) -> std::sync::MutexGuard<'_, Known> {
        self.0.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) async fn record(&self) -> Option<Record> {
        {
            let known = self.known();
            if known.read && !known.record.as_ref().is_some_and(ends_soon) {
                return known.record.clone();
            }
        }
        self.read().await
    }

    async fn read(&self) -> Option<Record> {
        let from_vault = self.ask(|inner| inner.vault.read(&inner.account)).await;
        let from_file = self.0.files.read(&self.0.account);
        let parsed = |secret: Option<Secret>| serde_json::from_str::<Record>(secret?.expose()).ok();
        let mut known = self.known();
        // Locked since: what we have goes on.
        let ours = known.record.clone().filter(|_| matches!(from_vault, Err(VaultError::Refused(_))));
        // A place that can't be read counts as empty. Most servers need no sign-in, and one that
        // does will say so.
        let (vault, file) = (from_vault.ok().flatten(), from_file.ok().flatten());
        let all = [ours, parsed(vault), parsed(file)];
        let record = all.into_iter().flatten().max_by_key(|record| record.saved_at);
        known.read = true;
        known.record.clone_from(&record);
        record
    }

    /// Remember what belongs to the next tokens that are saved.
    pub(crate) fn expect(&self, client_secret: Option<String>, metadata: AuthorizationMetadata) {
        let mut known = self.known();
        known.client_secret = client_secret;
        known.metadata = Some(metadata);
        known.signing_in = true;
    }

    /// Where the last ones went.
    pub(crate) fn kept(&self) -> Option<Kept> {
        self.known().kept.clone()
    }

    async fn write(&self, credentials: StoredCredentials) -> Result<(), String> {
        let record = {
            let known = self.known();
            let before = known.record.as_ref();
            Record {
                saved_at: now(),
                credentials,
                client_secret: known.client_secret.clone().or_else(|| before?.client_secret.clone()),
                metadata: known.metadata.clone().or_else(|| before?.metadata.clone()),
            }
        };
        let secret = Secret::new(serde_json::to_string(&record).map_err(|error| error.to_string())?);
        let kept = secret.clone();
        // Read back, because some keychains cut a long value without a word.
        let in_vault = self
            .ask(move |inner| {
                inner.vault.write(&inner.account, &kept)?;
                if inner.vault.read(&inner.account)?.is_some_and(|there| there.expose() == kept.expose()) {
                    return Ok(());
                }
                inner.vault.delete(&inner.account)?;
                Err(VaultError::Refused("it gave back something else".into()))
            })
            .await;
        let kept = match in_vault {
            Ok(()) => {
                // From a time without a keychain, and older than what is in it now.
                self.0.files.delete(&self.0.account).ok();
                Kept::Keychain
            }
            Err(VaultError::Missing) => {
                self.0.files.write(&self.0.account, &secret)?;
                Kept::File(self.0.files.path(&self.0.account))
            }
            Err(refused) if self.known().signing_in => {
                let refused = refused.to_string();
                let refused = refused.trim_end_matches('.');
                return Err(format!("{refused}. Unlock it and sign in again"));
            }
            Err(refused) => {
                // Renewed while nobody watches: it works until the program ends.
                let text = format!("its renewed sign-in could not be kept, because {refused}");
                self.0.host.log(&self.0.server, LogLevel::Warning, &text);
                let mut known = self.known();
                known.record = Some(record);
                return Ok(());
            }
        };
        let mut known = self.known();
        known.read = true;
        known.record = Some(record);
        known.signing_in = false;
        known.kept = Some(kept);
        Ok(())
    }

    pub(crate) async fn forget(&self) -> Result<(), String> {
        *self.known() = Known { read: true, ..Known::default() };
        self.0.files.delete(&self.0.account)?;
        match self.ask(|inner| inner.vault.delete(&inner.account)).await {
            Ok(()) | Err(VaultError::Missing) => Ok(()),
            Err(refused) => Err(refused.to_string()),
        }
    }

    /// On a thread of its own, because it may never come back.
    async fn ask<T: Send + 'static>(
        &self,
        question: impl FnOnce(&Inner) -> Result<T, VaultError> + Send + 'static,
    ) -> Result<T, VaultError> {
        const HANGS: &str = "it did not answer, and may be locked";
        if self.0.hangs.load(Ordering::Relaxed) {
            return Err(VaultError::Refused(HANGS.into()));
        }
        let (send, answer) = tokio::sync::oneshot::channel();
        let inner = Arc::clone(&self.0);
        // Nobody listens any more when we stopped waiting.
        let work = move || drop(send.send(question(&inner)));
        std::thread::Builder::new()
            .name("keychain".into())
            .spawn(work)
            .map_err(|error| VaultError::Refused(error.to_string()))?;
        match tokio::time::timeout(VAULT_PATIENCE, answer).await {
            Ok(Ok(answer)) => answer,
            Ok(Err(_)) => Err(VaultError::Refused("it stopped working".into())),
            Err(_) => {
                // Waiting for it again with every server would take minutes.
                self.0.hangs.store(true, Ordering::Relaxed);
                Err(VaultError::Refused(HANGS.into()))
            }
        }
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

fn ends_soon(record: &Record) -> bool {
    use rmcp::transport::auth::OAuthTokenResponse;
    let lasts = |token: &OAuthTokenResponse| {
        // Read as JSON, so that we need no part of the library under the SDK.
        serde_json::to_value(token).ok()?.get("expires_in")?.as_u64()
    };
    let credentials = &record.credentials;
    match (credentials.token_response.as_ref().and_then(lasts), credentials.token_received_at) {
        (Some(lasts), Some(since)) => now() + SOON.min(lasts / 2) >= since + lasts,
        _ => false,
    }
}

fn failed(reason: String) -> AuthError {
    AuthError::CredentialStoreError(reason)
}

#[async_trait::async_trait]
impl CredentialStore for Tokens {
    async fn load(&self) -> Result<Option<StoredCredentials>, AuthError> {
        Ok(self.record().await.map(|record| record.credentials))
    }

    async fn save(&self, credentials: StoredCredentials) -> Result<(), AuthError> {
        if credentials.token_response.is_none() {
            return self.clear().await;
        }
        self.write(credentials).await.map_err(failed)
    }

    /// The SDK calls this when the server names another sign-in server than before. These tokens
    /// are not used then, but they stay: it may only be a page of a network that wants a sign-in
    /// first. The next sign-in replaces them.
    async fn clear(&self) -> Result<(), AuthError> {
        let mut known = self.known();
        known.read = true;
        known.record = None;
        Ok(())
    }

    /// A refresh token often works once. All windows wait here, so that one renews and the
    /// others read what it got.
    async fn acquire_refresh_guard(&self) -> Result<Option<CredentialRefreshGuard>, AuthError> {
        let path = self.0.files.0.join(format!("{}.lock", self.0.account));
        let lock = tokio::task::spawn_blocking(move || {
            if let Some(folder) = path.parent() {
                make_private_folder(folder)?;
            }
            let file = fs::OpenOptions::new().create(true).truncate(false).write(true).open(path)?;
            let start = std::time::Instant::now();
            loop {
                match file.try_lock() {
                    Ok(()) => return Ok(file),
                    Err(fs::TryLockError::WouldBlock) if start.elapsed() < LOCK_PATIENCE => {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    Err(error) => return Err(io::Error::from(error)),
                }
            }
        });
        let file = lock.await.map_err(|error| failed(error.to_string()))?;
        let file =
            file.map_err(|error| failed(format!("another window keeps the tokens locked: {error}")))?;
        self.read().await;
        Ok(Some(CredentialRefreshGuard::new(file)))
    }
}
