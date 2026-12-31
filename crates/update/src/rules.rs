use semver::Version;
use url::Url;

use crate::UpdateError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Channel {
    /// Releases that are not marked as a preview.
    #[default]
    Stable,
    /// Previews too.
    Latest,
}

/// What the person's settings and the company's policy say.
#[derive(Debug, Clone, Default)]
pub struct Rules {
    pub channel: Channel,
    /// The person wants exactly this version, newer or older.
    pub pin: Option<Version>,
    /// The company wants no updates.
    pub forbidden: bool,
    /// The oldest and the newest version the company allows.
    pub minimum: Option<Version>,
    pub maximum: Option<Version>,
}

/// A version to tell the person about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub version: Version,
    /// What changed, for a person.
    pub notes: Url,
    /// The settings name this version, and this program is another one.
    pub pinned: bool,
}

impl Rules {
    pub(crate) fn may_update(&self) -> Result<(), UpdateError> {
        if self.forbidden { Err(UpdateError::Forbidden) } else { Ok(()) }
    }

    pub(crate) fn may_install(&self, version: &Version) -> Result<(), UpdateError> {
        self.company_allows(version)?;
        match &self.pin {
            Some(pin) if pin != version => Err(UpdateError::NotAllowed {
                version: version.clone(),
                rule: format!("your settings pin version {pin}. Change `updates.version` first."),
            }),
            _ => Ok(()),
        }
    }

    pub(crate) fn company_allows(&self, version: &Version) -> Result<(), UpdateError> {
        let refuse = |rule: String| Err(UpdateError::NotAllowed { version: version.clone(), rule });
        match (&self.minimum, &self.maximum) {
            (Some(least), _) if version < least => {
                refuse(format!("your company requires version {least} or later"))
            }
            (_, Some(most)) if version > most => refuse(format!("your company allows at most {most}")),
            _ => Ok(()),
        }
    }

    /// Never an older version, unless the settings name it, and never one the company refuses.
    pub(crate) fn offer(&self, current: &Version, newest: &Version) -> Option<Offer> {
        let pinned = self.pin.is_some();
        let wanted = if pinned { newest != current } else { newest > current };
        let notes = Url::parse("https://github.com/blink-new/blinkcode/blob/main/CHANGELOG.md").ok()?;
        (wanted && self.company_allows(newest).is_ok()).then(|| Offer {
            version: newest.clone(),
            notes,
            pinned,
        })
    }
}
