use std::{
    collections::{BTreeMap, HashMap},
    fs, io,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, SystemTime},
};

use blinkcode_api::{Start as _, output_of};
use blinkcode_config::{Cleared, HeldBack};
use blinkcode_protocol::Secret;
use serde::{Deserialize, Serialize};
use tokio::{process::Command, time::Instant};
use url::Url;

use crate::{
    Environment, Keychain, SECRET_VARIABLES, SystemKeychain,
    keychain::{NO_KEYCHAIN, ask, keep},
    long_secret::DAMAGED,
    profiles::{lock, save_private},
};

/// A locked keychain must not hold up a model call for longer than this.
const READ_PATIENCE: Duration = Duration::from_secs(2);
/// Saving may ask the person for a password.
const WRITE_PATIENCE: Duration = Duration::from_secs(60);
const COMMAND_PATIENCE: Duration = Duration::from_secs(30);
const COMMAND_KEY_LIFE: Duration = Duration::from_secs(300);
const LONGEST_KEY: usize = 64 * 1024;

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
    #[error("No key for {provider}. Set {variable} or save a key with `blinkcode login {provider}`.")]
    Missing { provider: String, variable: String },
    /// It may well hold the key.
    #[error(
        "The key for {provider} can't be read. System keychain unavailable: {why}. You can set {variable} instead."
    )]
    Unread { provider: String, variable: String, why: String },
    #[error("Environment variable {0} isn't set")]
    NoVariable(String),
    #[error("System keychain unavailable: {0}. Use an environment variable, a command or a private file.")]
    Keychain(String),
    #[error("The system keychain returned a different value. Nothing was saved.")]
    NotKept,
    #[error("The {provider} key command failed: {reason}. Run the command directly to see why.")]
    Command { provider: String, reason: String },
    /// Show the question; after the yes the command runs.
    #[error("The {provider} key command is blocked: {question}")]
    Held { provider: String, question: Box<HeldBack> },
    #[error("Couldn't use {}: {reason}", path.display())]
    File { path: PathBuf, reason: String },
    #[error("{0} has moved to another address. Start Blink Code again to use it.")]
    Moved(String),
    #[error("That's a Blink key. Blink Code never sends it to {0}.")]
    BlinkKey(String),
    #[error("\"{0}\" can't be the name of a provider. Use letters, digits, - and _.")]
    Name(String),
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

/// What the keychain and the file have said so far. One for the whole program, however many ask: on a Mac each question
/// for a key can be a window.
#[derive(Default)]
pub struct Looked {
    /// `None` until a list needs them.
    names: tokio::sync::Mutex<Option<Names>>,
    answers: Mutex<HashMap<String, Answer>>,
    file: Mutex<Option<(Stamp, BTreeMap<String, String>)>>,
}

/// As the keychain gave them. The error counts for all names.
type Names = Result<Option<Vec<String>>, String>;
/// Held while the keychain is asked, so that nobody else asks the same.
type Answer = Arc<tokio::sync::Mutex<Option<Result<Option<Secret>, String>>>>;
/// Another program may have written the file since.
type Stamp = (PathBuf, Option<(SystemTime, u64)>);

impl Looked {
    /// A list that was shown before is fetched again. Keys may have come and gone in other windows, and what was read
    /// stays read.
    pub async fn again(&self) {
        *self.names.lock().await = None;
    }

    fn answer(&self, provider: &str) -> Answer {
        let mut answers = self.answers.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(answers.entry(provider.to_owned()).or_default())
    }

    async fn forget(&self, provider: &str) {
        self.answers.lock().unwrap_or_else(PoisonError::into_inner).remove(provider);
        *self.names.lock().await = None;
        *self.file.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

/// What a key is wanted for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wanted {
    /// A request of the person's. One that wasn't there before may have been saved in another window.
    Now,
    /// A list of what there is. Whoever has no key isn't asked about.
    ForList,
}

type Printed = Arc<tokio::sync::Mutex<Option<(Secret, Instant)>>>;

/// Whether this provider is at this address now.
type IsAt = dyn Fn(&str, &Url) -> bool + Send + Sync;

/// Asks `config` for one start of a key command.
type Clear = dyn Fn(&str) -> Result<Cleared, blinkcode_config::Refusal> + Send + Sync;

/// Finds and keeps the keys of other providers. Share one; many agents then run a key command once.
pub struct ProviderKeys {
    environment: Environment,
    keychain: Arc<dyn Keychain>,
    file: PathBuf,
    is_at: Box<IsAt>,
    printed: Mutex<HashMap<String, Printed>>,
    looked: Arc<Looked>,
    wanted: Wanted,
    clear: Option<Box<Clear>>,
}

impl ProviderKeys {
    /// `file` is the private file for people who choose one, such as
    /// `~/.local/share/blinkcode/provider-keys.json`. Keep it where no command can read.
    ///
    /// `is_at` says whether a provider is at this address by the settings as they are now. It is asked after each look at
    /// a saved key, because another window may have moved the provider and saved its new key a moment before.
    pub fn new(
        environment: Environment,
        file: impl Into<PathBuf>,
        is_at: impl Fn(&str, &Url) -> bool + Send + Sync + 'static,
    ) -> Self {
        Self::with_keychain(environment, file, Arc::new(SystemKeychain), is_at)
    }

    pub fn with_keychain(
        environment: Environment,
        file: impl Into<PathBuf>,
        keychain: Arc<dyn Keychain>,
        is_at: impl Fn(&str, &Url) -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            environment,
            keychain,
            file: file.into(),
            is_at: Box::new(is_at),
            printed: Mutex::default(),
            looked: Arc::default(),
            wanted: Wanted::Now,
            clear: None,
        }
    }

    /// Takes part in what others of this program have read already.
    pub fn sharing(mut self, looked: &Arc<Looked>, wanted: Wanted) -> Self {
        (self.looked, self.wanted) = (Arc::clone(looked), wanted);
        self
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
                (self.in_file(provider)?.ok_or_else(|| missing(provider, &variable))?, "file".to_owned())
            }
            ProviderKeySource::Auto | ProviderKeySource::Keychain => {
                let first =
                    matches!(source, ProviderKeySource::Auto).then(|| self.variable(&variable)).flatten();
                match first {
                    Some(secret) => (secret, variable),
                    None => match self.in_keychain(provider).await {
                        Ok(Some(secret)) => (secret, "keychain".to_owned()),
                        found => {
                            let trouble = found.err();
                            let (secret, name) = match (self.variable(&variable), self.in_file(provider)?) {
                                (Some(secret), _) => (secret, variable),
                                (None, Some(secret)) => (secret, "file".to_owned()),
                                (None, None)
                                    if *source == ProviderKeySource::Keychain && trouble.is_some() =>
                                {
                                    return Err(ProviderKeyError::Keychain(trouble.unwrap_or_default()));
                                }
                                (None, None) => {
                                    return Err(match trouble {
                                        // Most servers have none, and nobody misses it there.
                                        Some(why) if why != NO_KEYCHAIN => ProviderKeyError::Unread {
                                            provider: provider.into(),
                                            variable,
                                            why,
                                        },
                                        _ => missing(provider, &variable),
                                    });
                                }
                            };
                            note = trouble.map(|why| {
                                format!("System keychain unavailable: {why}. Using {name} for {provider}.")
                            });
                            (secret, name)
                        }
                    },
                }
            }
        };
        // A saved key goes only to the address it was saved for. This is the one place that reads them.
        if matches!(&*source, "keychain" | "file") && !(self.is_at)(provider, home) {
            return Err(ProviderKeyError::Moved(provider.into()));
        }
        if secret.expose().starts_with("blnk_") {
            return Err(ProviderKeyError::BlinkKey(home.host_str().unwrap_or(provider).to_owned()));
        }
        Ok(ProviderKey { secret, home: home.clone(), source, note })
    }

    /// The provider refused this key. A command runs again at the next [`ProviderKeys::get`], once
    /// for all agents that were refused, and what is saved is read again. Nothing that is saved is ever deleted for
    /// a refusal.
    pub async fn refused(&self, provider: &str, key: &ProviderKey) {
        let slot = self.slot(provider);
        let mut kept = slot.lock().await;
        if kept.as_ref().is_some_and(|(secret, _)| *secret == key.secret) {
            *kept = None;
        }
        drop(kept);
        let answer = self.looked.answer(provider);
        let mut answer = answer.lock().await;
        // Whoever was refused with the one before finds the new one here.
        if matches!(&*answer, Some(Ok(Some(secret))) if *secret == key.secret) {
            *answer = None;
        }
    }

    /// Which of these have a saved key, in the same order. No key is read for it, unless the system can't tell the
    /// names alone.
    pub async fn saved(&self, among: &[&str]) -> Vec<String> {
        let mut saved = Vec::new();
        for provider in among {
            let has =
                |names: Option<&Vec<String>>| names.map(|names| names.iter().any(|name| name == provider));
            let in_keychain = match &*self.names().await {
                Some(Ok(names)) => has(names.as_ref()),
                _ => Some(false),
            };
            let is_saved = match in_keychain {
                Some(is_there) => is_there,
                None => matches!(self.in_keychain(provider).await, Ok(Some(_))),
            };
            if is_saved || matches!(self.in_file(provider), Ok(Some(_))) {
                saved.push((*provider).to_owned());
            }
        }
        saved
    }

    /// Saves a key in the system keychain and reads it back, because some keychains cut long ones.
    pub async fn save_in_keychain(&self, provider: &str, secret: &Secret) -> Result<(), ProviderKeyError> {
        check_name(provider)?;
        let (account, secret) = (provider.to_owned(), secret.clone());
        let kept = ask(&self.keychain, WRITE_PATIENCE, move |keychain| {
            let write = || keychain.write(&account, &secret);
            keep(
                &secret,
                write,
                || keychain.read(&account),
                || keychain.delete(&account),
                |why| why == DAMAGED,
            )
        });
        let kept = kept.await;
        self.looked.forget(provider).await;
        if kept.map_err(ProviderKeyError::Keychain)? { Ok(()) } else { Err(ProviderKeyError::NotKept) }
    }

    /// Saves a key in the plain file, readable by this person only. Call it only after they chose it.
    pub fn save_in_file(&self, provider: &str, secret: &Secret) -> Result<(), ProviderKeyError> {
        check_name(provider)?;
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
        let gone = ask(&self.keychain, WRITE_PATIENCE, move |keychain| keychain.delete(&account)).await;
        self.looked.forget(provider).await;
        match gone {
            // Who keeps keys in the file often has no keychain at all.
            Err(_) if was_in_file => Ok(()),
            result => result.map_err(ProviderKeyError::Keychain),
        }
    }

    fn variable(&self, name: &str) -> Option<Secret> {
        self.environment.get(name).map(Secret::new)
    }

    async fn in_keychain(&self, provider: &str) -> Result<Option<Secret>, String> {
        let is_for_list = self.wanted == Wanted::ForList;
        if is_for_list {
            match &*self.names().await {
                Some(Ok(Some(names))) if !names.iter().any(|name| name == provider) => return Ok(None),
                Some(Err(why)) => return Err(why.clone()),
                _ => {}
            }
        }
        let answer = self.looked.answer(provider);
        let mut answer = answer.lock().await;
        match &*answer {
            Some(Ok(Some(secret))) => return Ok(Some(secret.clone())),
            Some(Err(why)) if is_for_list => return Err(why.clone()),
            // Where the system tells the names, this one has come since.
            Some(Ok(None)) if is_for_list && !self.has_names().await => return Ok(None),
            _ => {}
        }
        let account = provider.to_owned();
        let said = ask(&self.keychain, READ_PATIENCE, move |keychain| keychain.read(&account)).await;
        *answer = Some(said.clone());
        said
    }

    /// Asked for once, by whoever comes first.
    async fn names(&self) -> tokio::sync::MutexGuard<'_, Option<Names>> {
        let mut names = self.looked.names.lock().await;
        if names.is_none() {
            *names = Some(ask(&self.keychain, READ_PATIENCE, |keychain| keychain.names()).await);
        }
        names
    }

    /// The system can tell the names alone.
    async fn has_names(&self) -> bool {
        matches!(&*self.names().await, Some(Ok(Some(_))))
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
        let about = fs::metadata(&self.file).ok();
        let stamp = (self.file.clone(), about.and_then(|about| Some((about.modified().ok()?, about.len()))));
        let mut read = self.looked.file.lock().unwrap_or_else(PoisonError::into_inner);
        if read.as_ref().is_none_or(|(before, _)| *before != stamp) {
            *read = Some((stamp, read_file(&self.file)?));
        }
        let key = read.as_ref().and_then(|(_, keys)| keys.get(provider));
        Ok(key.filter(|key| !key.is_empty()).map(Secret::new))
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
        command.arg("/C").raw_arg(run).envs(blinkcode_api::only_from_path());
        command
    };
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    for name in SECRET_VARIABLES {
        command.env_remove(name);
    }
    let work = async {
        let child = command.start().map_err(|error| error.to_string())?;
        // What it leaves running on purpose, such as an agent that holds the sign-in, keeps nobody waiting.
        let printed = output_of(child, LONGEST_KEY).await.map_err(|error| error.to_string())?;
        if !printed.status.success() {
            return Err(printed
                .status
                .code()
                .map_or("it was stopped".into(), |code| format!("it ended with code {code}")));
        }
        let text = String::from_utf8(printed.stdout).map_err(|_| "the output isn't text".to_owned())?;
        match text.trim() {
            "" => Err("no output".into()),
            key if key.contains(|c: char| c.is_whitespace() || c.is_control()) => {
                Err("the output includes more than a key".into())
            }
            key => Ok(Secret::new(key)),
        }
    };
    tokio::time::timeout(COMMAND_PATIENCE, work)
        .await
        .unwrap_or_else(|_| Err(format!("the command timed out after {} s", COMMAND_PATIENCE.as_secs())))
}
