//! New versions of Blink Code.
//!
//! Nothing here installs by itself. [`Updater::check`] says what there is, [`Updater::install`]
//! runs when the person has said yes, and [`Updater::go_back`] brings the version before it back.
//! The program that is replaced is kept, and stays usable whatever goes wrong on the way.

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]

mod files;
mod install;
mod release;
mod removal;
mod rules;
mod state;
#[cfg(windows)]
mod swap;

#[cfg(test)]
mod crash;
#[cfg(test)]
extern crate self as blinkcode_update;

pub use install::{How, Manager, Name, Reach, install_method};
pub use release::Releases;
pub use removal::Installation;
pub use rules::{Channel, Offer, Rules};
pub use semver::Version;

use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use blinkcode_net::NetError;

/// The version of this program.
pub fn this_version() -> Version {
    // Cargo refuses to build with a version that can't be parsed.
    Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version::new(0, 0, 0))
}

/// The name of the system this program was built for, as in the names of the release files.
pub const TARGET: &str = env!("BLINKCODE_TARGET");

/// Names a moment of an update. A test ends the process at each of them, as a power cut would.
fn at(_moment: &str) {
    #[cfg(test)]
    if std::env::var("BLINKCODE_DIE_AT").is_ok_and(|moment| moment == _moment) {
        std::process::abort();
    }
}

const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone, thiserror::Error)]
pub enum UpdateError {
    #[error("Your company's policy doesn't allow updates here")]
    Forbidden,
    #[error("Version {version} isn't allowed here: {rule}")]
    NotAllowed { version: Version, rule: String },
    #[error("Blink Code was installed with {name}. To update, run `{command}`.")]
    Managed { name: &'static str, command: String },
    #[error(transparent)]
    Network(#[from] NetError),
    #[error("The download redirected to {0}, which isn't an approved release host. Nothing changed.")]
    WrongHost(String),
    #[error("Version {0} isn't available for this system ({TARGET})")]
    NoSuchVersion(String),
    #[error("Couldn't read the release: {0}. Nothing changed.")]
    Unreadable(String),
    #[error(
        "The checksum doesn't match, so the download is damaged or was altered in transit. Nothing changed."
    )]
    Checksum,
    #[error("The new version won't run on this computer: {0}. Nothing changed.")]
    DoesNotRun(String),
    #[error(
        "Can't write to {}, so nothing changed. Use the install script to reinstall in your own folder \
         or run the update from the account that installed Blink Code.", path.display()
    )]
    ReadOnly { path: PathBuf },
    #[error("Couldn't use {}: {reason}. Nothing changed.", path.display())]
    File { path: PathBuf, reason: String },
    #[error("Another update is running. Wait for it to finish.")]
    Busy,
    #[error("No previous version is available to restore")]
    NothingBefore,
}

/// Looks for versions, installs them and goes back. Make one with the paths of this program.
#[derive(Clone)]
pub struct Updater {
    releases: Releases,
    rules: Rules,
    /// Keeps the version before this one, and when we last looked.
    folder: PathBuf,
    program: PathBuf,
    current: Version,
}

/// What an installation or a step back did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changed {
    pub from: Version,
    /// Used from the next start on. The program that runs now stays as it is.
    pub to: Version,
}

impl Updater {
    /// `folder` is a folder of our own, such as `~/.local/share/blinkcode/update`. `program` is
    /// this program, from [`std::env::current_exe`].
    pub fn new(
        releases: Releases,
        rules: Rules,
        folder: impl Into<PathBuf>,
        program: impl Into<PathBuf>,
    ) -> Self {
        let program: PathBuf = program.into();
        // A link in ~/.local/bin or of a package manager: the real file shows who owns it.
        let program = std::fs::canonicalize(&program).unwrap_or(program);
        Self { releases, rules, folder: folder.into(), program, current: this_version() }
    }

    /// For tests, and for a program that asks about another copy.
    pub fn with_current(mut self, version: Version) -> Self {
        self.current = version;
        self
    }

    pub fn how(&self) -> How {
        install_method(&self.program)
    }

    /// Asks which version there is. `None`: this is the right one.
    pub async fn check(&self) -> Result<Option<Offer>, UpdateError> {
        self.rules.may_update()?;
        let newest = match &self.rules.pin {
            Some(pin) => pin.clone(),
            None => self.releases.newest(self.rules.channel).await?,
        };
        state::remember(&self.folder, |state| {
            state.looked_at = state::seconds(SystemTime::now());
            state.newest = Some(newest.clone());
        });
        Ok(self.rules.offer(&self.current, &newest))
    }

    /// For the start of a session: asks once a day and tells about each version until it is
    /// installed or gone back from. It is silent when it fails: being offline is no news.
    pub async fn notice(&self) -> Option<Offer> {
        self.rules.may_update().ok()?;
        let state = state::read(&self.folder);
        let now = SystemTime::now();
        let since = now.duration_since(SystemTime::UNIX_EPOCH + Duration::from_secs(state.looked_at));
        let newest = if self.rules.pin.is_some() || since.is_ok_and(|age| age < CHECK_EVERY) {
            self.rules.pin.clone().or(state.newest)?
        } else {
            // Written before asking, so that a dead network is asked once a day and not at each start.
            state::remember(&self.folder, |state| state.looked_at = state::seconds(now));
            self.releases.newest(self.rules.channel).await.ok()?
        };
        state::remember(&self.folder, |state| state.newest = Some(newest.clone()));
        self.rules.offer(&self.current, &newest).filter(|offer| state.left.as_ref() != Some(&offer.version))
    }

    /// Installs a version, after the person said yes. `progress` gets the bytes so far and, when
    /// it is known, the size.
    pub async fn install(
        &self,
        version: &Version,
        progress: impl Fn(u64, Option<u64>),
    ) -> Result<Changed, UpdateError> {
        self.rules.may_update()?;
        self.rules.may_install(version)?;
        self.how().must_be_ours(version)?;
        let _lock = files::lock(&self.folder)?;
        files::clear_leftovers(&self.program);
        // First of all: is there any point in downloading?
        files::check_writable(&self.program)?;
        let packed = self.releases.download(version, TARGET, progress).await?;
        let new = files::unpack_beside(&self.program, packed).await?;
        at("unpacked");
        new.must_run(version).await?;
        self.swap(new)?;
        state::remember(&self.folder, |state| state.left = None);
        Ok(Changed { from: self.current.clone(), to: version.clone() })
    }

    /// The version that [`Updater::go_back`] would bring back.
    pub fn before(&self) -> Option<Version> {
        files::kept(&self.folder, &self.current).map(|(version, _)| version)
    }

    /// Brings the version before this one back, without the network. Doing it twice undoes it.
    /// It works too when updates are forbidden, as long as the company allows that version.
    pub async fn go_back(&self) -> Result<Changed, UpdateError> {
        let (version, old) = files::kept(&self.folder, &self.current).ok_or(UpdateError::NothingBefore)?;
        self.rules.company_allows(&version)?;
        self.how().must_be_ours(&version)?;
        let _lock = files::lock(&self.folder)?;
        files::clear_leftovers(&self.program);
        files::check_writable(&self.program)?;
        let new = files::copy_beside(&self.program, &old)?;
        at("unpacked");
        new.must_run(&version).await?;
        self.swap(new)?;
        state::remember(&self.folder, |state| state.left = Some(self.current.clone()));
        Ok(Changed { from: self.current.clone(), to: version })
    }

    /// Killed at any moment, it leaves a program that starts and a version to go back to.
    fn swap(&self, new: files::NewProgram) -> Result<(), UpdateError> {
        files::keep(&self.folder, &self.program, &self.current)?;
        at("kept");
        new.put_in_place(&self.program)?;
        at("placed");
        files::forget_older(&self.folder, &self.current);
        Ok(())
    }
}

fn file_error(path: &Path, reason: impl std::fmt::Display) -> UpdateError {
    UpdateError::File { path: path.into(), reason: reason.to_string() }
}
