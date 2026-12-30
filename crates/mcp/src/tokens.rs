//! Tokens of MCP servers: where they are kept, and renewing them once for all windows.

use std::{
    fs, io,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use blinkcode_protocol::Secret;
use rmcp::transport::auth::{
    AuthError, AuthorizationMetadata, CredentialRefreshGuard, CredentialStore, StoredCredentials,
};
use serde::{Deserialize, Serialize};

use crate::{
    Host, Kept, LogLevel,
    config::fingerprint,
    place::{NotKept, Place, VaultError, make_private_folder},
};

const LOCK_PATIENCE: Duration = Duration::from_secs(40);
/// A token that ends this soon may have been renewed by another window: look before using it.
const SOON: u64 = 60;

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
    place: Place,
    host: Arc<dyn Host>,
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
    pub(crate) place: Place,
    host: Arc<dyn Host>,
}

impl TokenPlace {
    pub(crate) fn new(place: Place, host: Arc<dyn Host>) -> Self {
        Self { place, host }
    }

    pub(crate) fn tokens(&self, server: &str, address: &url::Url) -> Tokens {
        let account = format!("mcp-{}", fingerprint(&serde_json::json!([server, address.as_str()])));
        let (place, host) = (self.place.clone(), Arc::clone(&self.host));
        let server = server.to_owned();
        Tokens(Arc::new(Inner { server, account, place, host, known: Mutex::default() }))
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
        let from_vault = self.0.place.in_vault(&self.0.account).await;
        let from_file = self.0.place.in_file(&self.0.account);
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
        let kept = match self.0.place.save(&self.0.account, &secret).await {
            Ok(kept) => kept,
            Err(NotKept::File(reason)) => return Err(reason),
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
        self.0.place.forget(&self.0.account).await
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
        let path = self.0.place.lock_of(&self.0.account);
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
