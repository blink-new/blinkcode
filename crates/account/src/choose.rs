use std::{fmt, fs, io, path::PathBuf};

use blinkcode_protocol::Secret;

use crate::{
    AccountError, Environment, PastedKeyProblem, Profile, Profiles, clean_pasted_key,
    profiles::{check_name, save_private},
};

/// What the person asked for on the command line or by switching.
#[derive(Debug, Clone, Default)]
pub struct KeyRequest {
    /// `--api-key`
    pub key: Option<String>,
    /// `--profile`
    pub profile: Option<String>,
    /// What [`ActiveProfile::get`] says.
    pub active: Option<String>,
    /// What the command in `apiKeyHelper` printed. Don't run it when a key before it counts.
    pub printed: Option<String>,
}

/// Where a key came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeySource {
    CommandLine,
    /// `BLINK_API_KEY`
    Variable,
    /// `apiKeyHelper` in the settings
    Helper,
    Profile(String),
}

impl fmt::Display for KeySource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CommandLine => f.write_str("--api-key"),
            Self::Variable => f.write_str("BLINK_API_KEY"),
            Self::Helper => f.write_str("apiKeyHelper"),
            Self::Profile(name) => write!(f, "the saved sign-in \"{name}\""),
        }
    }
}

/// The key to use, and how it was chosen. A session keeps its own, so switching in one session
/// never changes who pays for another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChosenKey {
    pub key: Secret,
    pub source: KeySource,
    /// Known only when a profile says so.
    pub workspace_id: Option<String>,
    /// Other keys that were there and lost. Say so once: another workspace may be meant to pay.
    pub passed_over: Vec<KeySource>,
}

impl ChosenKey {
    /// One or two sentences for `/status` and the start of a session.
    pub fn explain(&self) -> String {
        let why = match &self.source {
            KeySource::CommandLine => "Using the key from --api-key".to_owned(),
            KeySource::Variable => "Using the key from BLINK_API_KEY".to_owned(),
            KeySource::Helper => "Using the key from apiKeyHelper".to_owned(),
            KeySource::Profile(name) => format!("Using the saved sign-in \"{name}\""),
        };
        match self.passed_over.as_slice() {
            [] => why,
            others => {
                let names: Vec<String> = others.iter().map(ToString::to_string).collect();
                format!("{why}. It overrides the different key from {}.", names.join(" and "))
            }
        }
    }
}

/// Why there is no key to use.
#[derive(Debug, thiserror::Error)]
pub enum NoKey {
    #[error("You're not signed in. Run `blinkcode login` or set BLINK_API_KEY.")]
    SignedOut,
    #[error("No saved sign-in named \"{name}\".{}", known_names(.known))]
    UnknownProfile { name: String, known: Vec<String> },
    /// Nobody else pays in its place: that could be another workspace.
    #[error("`apiKeyHelper` returned no key: {0}.")]
    Helper(String),
    #[error("{source_name}: {problem}")]
    Unusable { source_name: String, problem: PastedKeyProblem },
    #[error(transparent)]
    File(#[from] AccountError),
}

fn known_names(names: &[String]) -> String {
    match names {
        [] => " Run `blinkcode login`.".into(),
        names => format!(" Saved sign-ins: {}.", names.join(", ")),
    }
}

/// The same order as the `blink` CLI: the command line, then `BLINK_API_KEY`, then the profile.
/// What `apiKeyHelper` printed comes before the profile, and only Blink Code knows that setting.
/// The profile is the one asked for, else the one switched to, else `default`.
///
/// A profile that was named and isn't there is an error. Falling back to another one would let the
/// wrong workspace pay.
pub fn choose_key(
    request: &KeyRequest,
    environment: &Environment,
    profiles: &Profiles,
) -> Result<ChosenKey, NoKey> {
    let named = request.profile.as_deref().or(request.active.as_deref());
    let given = request.key.as_deref().filter(|key| !key.trim().is_empty());
    let variable = environment.get("BLINK_API_KEY");
    let printed = request.printed.as_deref();
    let saved = profiles.get(named.unwrap_or(Profiles::DEFAULT));

    let mut candidates = Vec::new();
    for (source, text) in
        [(KeySource::CommandLine, given), (KeySource::Variable, variable), (KeySource::Helper, printed)]
    {
        if let Some(text) = text {
            candidates.push((source, usable(text), None));
        }
    }
    match saved {
        Ok(Some(Profile { name, key, workspace_id })) => {
            candidates.push((KeySource::Profile(name), usable(key.expose()), workspace_id));
        }
        // A broken file matters only when nothing else gives a key.
        Err(error) if candidates.is_empty() => return Err(error.into()),
        _ => {}
    }
    let mut candidates = candidates.into_iter();
    let Some((source, key, workspace_id)) = candidates.next() else {
        return Err(match named {
            Some(name) => NoKey::UnknownProfile {
                name: name.into(),
                known: profiles.list()?.into_iter().map(|profile| profile.name).collect(),
            },
            None => NoKey::SignedOut,
        });
    };
    let key = key.map_err(|problem| NoKey::Unusable { source_name: source.to_string(), problem })?;
    let passed_over =
        candidates.filter(|(_, other, _)| other.as_ref().is_ok_and(|o| *o != key)).map(|(s, ..)| s);
    Ok(ChosenKey { passed_over: passed_over.collect(), key, source, workspace_id })
}

fn usable(text: &str) -> Result<Secret, PastedKeyProblem> {
    clean_pasted_key(text)
}

/// Which profile the person switched to, in a small file of our own: the shared file has no place
/// for it, and the `blink` CLI must not be changed by a switch here.
#[derive(Debug, Clone)]
pub struct ActiveProfile {
    path: PathBuf,
}

impl ActiveProfile {
    /// Pass a file in the data folder, such as `~/.local/share/blinkcode/profile`.
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn get(&self) -> Result<Option<String>, AccountError> {
        match fs::read_to_string(&self.path) {
            Ok(text) => Ok(Some(text.trim().to_owned()).filter(|name| check_name(name).is_ok())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(self.failed(&error)),
        }
    }

    /// Switches for new sessions. `None` goes back to `default`.
    pub fn set(&self, name: Option<&str>) -> Result<(), AccountError> {
        match name {
            Some(name) => {
                check_name(name)?;
                save_private(&self.path, name.as_bytes()).map_err(|error| self.failed(&error))
            }
            None => match fs::remove_file(&self.path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => Err(self.failed(&error)),
                _ => Ok(()),
            },
        }
    }

    fn failed(&self, error: &io::Error) -> AccountError {
        AccountError::File { path: self.path.clone(), reason: error.to_string() }
    }
}
