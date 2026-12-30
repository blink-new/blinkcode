use std::{
    collections::{BTreeMap, HashMap},
    fs, io,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use blinkcode_config::{Cleared, HeldBack};
use blinkcode_protocol::Secret;
use serde::{Deserialize, Serialize};
use tokio::{io::AsyncReadExt, process::Command, time::Instant};
use url::Url;

use crate::{
    Environment, Keychain, SECRET_VARIABLES, SystemKeychain,
    keychain::ask,
    profiles::{lock, save_private},
};

/// A locked keychain must not hold up a model call for longer than this.
const READ_PATIENCE: Duration = Duration::from_secs(2);
/// Saving may ask the person for a password.
const WRITE_PATIENCE: Duration = Duration::from_secs(60);
const COMMAND_PATIENCE: Duration = Duration::from_secs(30);
const COMMAND_KEY_LIFE: Duration = Duration::from_secs(300);
const LONGEST_KEY: u64 = 64 * 1024;

/// Where the key of a provider other than Blink comes from, as written in the person's settings.
/// Never take it from a project that isn't trusted: `Command` runs a program.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKeySource {
    /// The usual variable, then the keychain, then the file if the person has made one.
    #[default]
    Auto,
    Variable(String),
    Keychain,
    /// A shell command that prints the key, such as `op read op://work/openai/key`.
    Command {
        run: String,
        /// How long the printed key is used before the command runs again. 5 minutes by default.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seconds: Option<u64>,
    },
    /// The plain file. Written only when the person chooses it.
    File,
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum ProviderKeyError {
    #[error(
        "There is no key for {provider}. Set {variable}, or save a key with `blinkcode login {provider}`."
    )]
    Missing { provider: String, variable: String },
    #[error("The variable {0} is not set.")]
    NoVariable(String),
    #[error(
        "The system keychain can't be used: {0}. You can use a variable, a command or a private file instead."
    )]
    Keychain(String),
    #[error("The system keychain can't hold this key; it gave back something else. Nothing was kept.")]
    NotKept,
    #[error("The command for the {provider} key failed: {reason}. Run it yourself to see why.")]
    Command { provider: String, reason: String },
    /// Show the question; after the yes the command runs.
    #[error("The command for the {provider} key may not run: {question}.")]
    Held { provider: String, question: Box<HeldBack> },
    #[error("Could not use {}: {reason}", path.display())]
    File { path: PathBuf, reason: String },
    #[error("That is a Blink key. It is never sent to {0}.")]
    BlinkKey(String),
    #[error(
        "The saved key for {provider} belongs to {saved_for}, and the address is another one now. To use it \
         there too, save it again with `blinkcode connect {provider}`."
    )]
    OtherAddress { provider: String, saved_for: String },
    #[error("\"{0}\" can't be the name of a provider. Use letters, digits, - and _.")]
    Name(String),
}

/// How a key lies in the keychain or the file: with the address it may go to.
#[derive(Serialize, Deserialize)]
struct Kept {
    key: String,
    /// Scheme, host and port.
    home: String,
}

impl Kept {
    fn text(secret: &Secret, home: Option<&Url>) -> Secret {
        let whole = home.and_then(|home| {
            let kept = Kept { key: secret.expose().into(), home: home.origin().ascii_serialization() };
            serde_json::to_string(&kept).ok()
        });
        whole.map_or_else(|| secret.clone(), Secret::new)
    }

    /// The key, unless it was saved for another address. One saved without any is a key alone.
    fn key_for(text: Secret, provider: &str, home: &Url) -> Result<Secret, ProviderKeyError> {
        let Ok(kept) = serde_json::from_str::<Self>(text.expose()) else { return Ok(text) };
        if kept.home != home.origin().ascii_serialization() {
            return Err(ProviderKeyError::OtherAddress { provider: provider.into(), saved_for: kept.home });
        }
        Ok(Secret::new(kept.key))
    }
}

/// A key that is tied to the address it belongs to.
#[derive(Debug, Clone)]
pub struct ProviderKey {
    secret: Secret,
    home: Url,
    /// Where it came from, for `/status`: `OPENAI_API_KEY`, `keychain`, `command` or `file`.
    pub source: String,
    /// Something to say once, such as that the keychain did not answer.
    pub note: Option<String>,
}

impl ProviderKey {
    /// The key, if this address belongs to the provider. `None` means: send the request without it
    /// or not at all.
    pub fn for_address(&self, address: &Url) -> Option<&Secret> {
        (address.origin() == self.home.origin()).then_some(&self.secret)
    }

    /// For the [`Masker`](blinkcode_protocol::Masker) and for [`ProviderKeys::refused`].
    pub fn secret(&self) -> &Secret {
        &self.secret
    }
}

type Printed = Arc<tokio::sync::Mutex<Option<(Secret, Instant)>>>;

/// Asks `config` for one start of a key command.
type Clear = dyn Fn(&str) -> Result<Cleared, blinkcode_config::Refusal> + Send + Sync;

/// Finds and keeps the keys of other providers. Share one; many agents then run a key command once.
pub struct ProviderKeys {
    environment: Environment,
    keychain: Arc<dyn Keychain>,
    file: PathBuf,
    printed: Mutex<HashMap<String, Printed>>,
    clear: Option<Box<Clear>>,
}

impl ProviderKeys {
    /// `file` is the private file for people who choose one, such as
    /// `~/.local/share/blinkcode/provider-keys.json`. Keep it where no command can read.
    pub fn new(environment: Environment, file: impl Into<PathBuf>) -> Self {
        Self::with_keychain(environment, file, Arc::new(SystemKeychain))
    }

    pub fn with_keychain(
        environment: Environment,
        file: impl Into<PathBuf>,
        keychain: Arc<dyn Keychain>,
    ) -> Self {
        Self { environment, keychain, file: file.into(), printed: Mutex::default(), clear: None }
    }

    /// Lets commands print keys. `clear` is `Config::clear_to_start` with the line, asked right
    /// before each run; without it no command runs. Pass its `HeldBack` on as it is.
    pub fn with_commands(
        mut self,
        clear: impl Fn(&str) -> Result<Cleared, blinkcode_config::Refusal> + Send + Sync + 'static,
    ) -> Self {
        self.clear = Some(Box::new(clear));
        self
    }

    /// Takes over the keys of a file from an earlier place, and removes that file once they are
    /// safely in this one. A key that is here already wins. When anything goes wrong the old file
    /// stays as it was.
    pub fn take_over(&self, old: &Path) -> Result<(), ProviderKeyError> {
        if old == self.file || !old.exists() {
            return Ok(());
        }
        let found = read_file(old)?;
        self.change_file(|keys| {
            let before = keys.len();
            for (provider, key) in &found {
                keys.entry(provider.clone()).or_insert_with(|| key.clone());
            }
            keys.len() != before
        })?;
        let now = read_file(&self.file)?;
        if found.keys().all(|provider| now.contains_key(provider)) {
            match fs::remove_file(old) {
                // Another start was quicker.
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(file_error(old, &error)),
                _ => {}
            }
        }
        Ok(())
    }

    /// Whether a provider can have this name.
    pub fn check_name(provider: &str) -> Result<(), ProviderKeyError> {
        check_name(provider)
    }

    /// The key for a provider whose requests go to `home`.
    pub async fn get(
        &self,
        provider: &str,
        source: &ProviderKeySource,
        home: &Url,
    ) -> Result<ProviderKey, ProviderKeyError> {
        check_name(provider)?;
        let variable = usual_variable(provider);
        let mut note = None;
        let (secret, source) = match source {
            ProviderKeySource::Variable(name) => {
                (self.variable(name).ok_or_else(|| ProviderKeyError::NoVariable(name.clone()))?, name.clone())
            }
            ProviderKeySource::Command { run, seconds } => {
                (self.printed(provider, run, *seconds).await?, "command".to_owned())
            }
            ProviderKeySource::File => {
                let kept = self.in_file(provider)?.ok_or_else(|| missing(provider, &variable))?;
                (Kept::key_for(kept, provider, home)?, "file".to_owned())
            }
            ProviderKeySource::Auto | ProviderKeySource::Keychain => {
                let first =
                    matches!(source, ProviderKeySource::Auto).then(|| self.variable(&variable)).flatten();
                match first {
                    Some(secret) => (secret, variable),
                    None => {
                        match self.in_keychain(provider).await {
                            Ok(Some(kept)) => (Kept::key_for(kept, provider, home)?, "keychain".to_owned()),
                            found => {
                                let trouble = found.err();
                                let (secret, name) = match (self.variable(&variable), self.in_file(provider)?)
                                {
                                    (Some(secret), _) => (secret, variable),
                                    (None, Some(kept)) => {
                                        (Kept::key_for(kept, provider, home)?, "file".to_owned())
                                    }
                                    (None, None)
                                        if *source == ProviderKeySource::Keychain && trouble.is_some() =>
                                    {
                                        return Err(ProviderKeyError::Keychain(trouble.unwrap_or_default()));
                                    }
                                    (None, None) => return Err(missing(provider, &variable)),
                                };
                                note = trouble.map(|why| format!("The system keychain can't be used: {why}. Using {name} for {provider}."));
                                (secret, name)
                            }
                        }
                    }
                }
            }
        };
        if secret.expose().starts_with("blnk_") {
            return Err(ProviderKeyError::BlinkKey(home.host_str().unwrap_or(provider).to_owned()));
        }
        Ok(ProviderKey { secret, home: home.clone(), source, note })
    }

    /// The provider refused this key. A command runs again at the next [`ProviderKeys::get`], once
    /// for all agents that were refused. Nothing that is saved is ever deleted for a refusal.
    pub async fn refused(&self, provider: &str, key: &ProviderKey) {
        let slot = self.slot(provider);
        let mut kept = slot.lock().await;
        if kept.as_ref().is_some_and(|(secret, _)| *secret == key.secret) {
            *kept = None;
        }
    }

    /// Saves a key in the system keychain and reads it back, because some keychains cut long ones.
    /// It is then given out for `home` alone.
    pub async fn save_in_keychain(
        &self,
        provider: &str,
        secret: &Secret,
        home: Option<&Url>,
    ) -> Result<(), ProviderKeyError> {
        check_name(provider)?;
        let (account, secret) = (provider.to_owned(), Kept::text(secret, home));
        let kept = ask(&self.keychain, WRITE_PATIENCE, move |keychain| {
            keychain.write(&account, &secret)?;
            let same = keychain.read(&account)?.as_ref() == Some(&secret);
            if !same {
                keychain.delete(&account)?;
            }
            Ok(same)
        });
        if kept.await.map_err(ProviderKeyError::Keychain)? { Ok(()) } else { Err(ProviderKeyError::NotKept) }
    }

    /// Saves a key in the plain file, readable by this person only. Call it only after they chose it.
    pub fn save_in_file(
        &self,
        provider: &str,
        secret: &Secret,
        home: Option<&Url>,
    ) -> Result<(), ProviderKeyError> {
        check_name(provider)?;
        let secret = Kept::text(secret, home);
        self.change_file(|keys| {
            keys.insert(provider.into(), secret.expose().into()).as_deref() != Some(secret.expose())
        })
    }

    /// Takes the key out of the keychain and the file. The provider's website ends the key itself.
    pub async fn forget(&self, provider: &str) -> Result<(), ProviderKeyError> {
        check_name(provider)?;
        self.slot(provider).lock().await.take();
        let was_in_file = self.file.exists() && self.in_file(provider)?.is_some();
        if was_in_file {
            self.change_file(|keys| keys.remove(provider).is_some())?;
        }
        let account = provider.to_owned();
        match ask(&self.keychain, WRITE_PATIENCE, move |keychain| keychain.delete(&account)).await {
            // Who keeps keys in the file often has no keychain at all.
            Err(_) if was_in_file => Ok(()),
            result => result.map_err(ProviderKeyError::Keychain),
        }
    }

    fn variable(&self, name: &str) -> Option<Secret> {
        self.environment.get(name).map(Secret::new)
    }

    async fn in_keychain(&self, provider: &str) -> Result<Option<Secret>, String> {
        let account = provider.to_owned();
        ask(&self.keychain, READ_PATIENCE, move |keychain| keychain.read(&account)).await
    }

    fn slot(&self, provider: &str) -> Printed {
        let mut printed = self.printed.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(printed.entry(provider.to_owned()).or_default())
    }

    /// Whoever comes first runs the command; the others wait and take what it printed.
    async fn printed(
        &self,
        provider: &str,
        run: &str,
        seconds: Option<u64>,
    ) -> Result<Secret, ProviderKeyError> {
        let slot = self.slot(provider);
        let mut kept = slot.lock().await;
        if let Some((secret, until)) = &*kept
            && Instant::now() < *until
        {
            return Ok(secret.clone());
        }
        let failed = |reason| ProviderKeyError::Command { provider: provider.into(), reason };
        let clear = self.clear.as_ref().ok_or_else(|| failed("commands are not used here".into()))?;
        let cleared = clear(run).map_err(|why| match why {
            blinkcode_config::Refusal::Held(question) => {
                ProviderKeyError::Held { provider: provider.into(), question }
            }
            blinkcode_config::Refusal::Other(reason) => failed(reason),
        })?;
        let printed = cleared.start(async |program| {
            if program.args.is_some() || program.command != run {
                return Err("the settings have changed".to_owned());
            }
            print_key(&program.command).await
        });
        let secret = printed.await.map_err(|error| failed(error.to_string()))?;
        let life = seconds.map_or(COMMAND_KEY_LIFE, Duration::from_secs).min(Duration::from_secs(86_400));
        *kept = Some((secret.clone(), Instant::now() + life));
        Ok(secret)
    }

    fn in_file(&self, provider: &str) -> Result<Option<Secret>, ProviderKeyError> {
        Ok(read_file(&self.file)?.remove(provider).filter(|key| !key.is_empty()).map(Secret::new))
    }

    fn change_file(
        &self,
        change: impl FnOnce(&mut BTreeMap<String, String>) -> bool,
    ) -> Result<(), ProviderKeyError> {
        let failed = |error: io::Error| file_error(&self.file, &error);
        let _lock = lock(self.file.parent().unwrap_or(Path::new("."))).map_err(failed)?;
        let mut keys = read_file(&self.file)?;
        if change(&mut keys) {
            let text = serde_json::to_vec_pretty(&keys).map_err(|error| failed(error.into()))?;
            save_private(&self.file, &text).map_err(failed)?;
        }
        Ok(())
    }
}

/// The variable most programs use for a provider.
pub fn usual_variable(provider: &str) -> String {
    let known = match provider {
        "google" | "gemini" => "GEMINI_API_KEY",
        "moonshotai" | "kimi" => "MOONSHOT_API_KEY",
        "z-ai" | "zhipu" => "ZAI_API_KEY",
        _ => "",
    };
    if known.is_empty() {
        format!("{}_API_KEY", provider.to_uppercase().replace('-', "_"))
    } else {
        known.into()
    }
}

fn missing(provider: &str, variable: &str) -> ProviderKeyError {
    ProviderKeyError::Missing { provider: provider.into(), variable: variable.into() }
}

fn check_name(provider: &str) -> Result<(), ProviderKeyError> {
    crate::profiles::check_name(provider).map_err(|_| ProviderKeyError::Name(provider.into()))
}

fn file_error(path: &Path, error: &dyn std::fmt::Display) -> ProviderKeyError {
    ProviderKeyError::File { path: path.into(), reason: error.to_string() }
}

fn read_file(path: &Path) -> Result<BTreeMap<String, String>, ProviderKeyError> {
    match fs::read(path) {
        // The parser's own message could repeat a key.
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|error| {
            file_error(
                path,
                &format!("line {} is not what we wrote. Repair or delete the file", error.line()),
            )
        }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(error) => Err(file_error(path, &error)),
    }
}

/// Runs the person's command. What it prints on the error stream is not shown: it can hold a secret.
async fn print_key(run: &str) -> Result<Secret, String> {
    #[cfg(unix)]
    let mut command = {
        let mut command = Command::new("sh");
        command.arg("-c").arg(run);
        command
    };
    #[cfg(windows)]
    let mut command = {
        let mut command = Command::new("cmd");
        command.arg("/C").raw_arg(run);
        command
    };
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    for name in SECRET_VARIABLES {
        command.env_remove(name);
    }
    let work = async {
        let mut child = command.spawn().map_err(|error| error.to_string())?;
        let mut bytes = Vec::new();
        if let Some(out) = child.stdout.take() {
            out.take(LONGEST_KEY).read_to_end(&mut bytes).await.map_err(|error| error.to_string())?;
        }
        let status = child.wait().await.map_err(|error| error.to_string())?;
        if !status.success() {
            return Err(status
                .code()
                .map_or("it was stopped".into(), |code| format!("it ended with code {code}")));
        }
        let text =
            String::from_utf8(bytes).map_err(|_| "it printed something that is not text".to_owned())?;
        match text.trim() {
            "" => Err("it printed nothing".into()),
            key if key.contains(|c: char| c.is_whitespace() || c.is_control()) => {
                Err("it printed more than a key".into())
            }
            key => Ok(Secret::new(key)),
        }
    };
    tokio::time::timeout(COMMAND_PATIENCE, work)
        .await
        .unwrap_or_else(|_| Err(format!("it took longer than {} seconds", COMMAND_PATIENCE.as_secs())))
}
