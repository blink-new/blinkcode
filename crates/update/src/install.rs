use std::path::Path;

use semver::Version;

use crate::UpdateError;

/// Who put this program here, read from where it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// The install script, or a person: we may replace it.
    Ours,
    Homebrew,
    Npm,
    Pnpm,
    Bun,
    Cargo,
    Nix,
}

/// `program` is the real file, with links followed.
pub fn install_method(program: &Path) -> How {
    let parts: Vec<String> = program.iter().map(|part| part.to_string_lossy().to_lowercase()).collect();
    let has = |name: &str| parts.iter().any(|part| part == name);
    if has("node_modules") {
        return if has(".pnpm") || has("pnpm") {
            How::Pnpm
        } else if has(".bun") {
            How::Bun
        } else {
            How::Npm
        };
    }
    if has("cellar") || has("linuxbrew") {
        How::Homebrew
    } else if has(".cargo") {
        How::Cargo
    } else if parts.windows(2).any(|pair| pair == ["nix", "store"]) {
        How::Nix
    } else {
        How::Ours
    }
}

/// The name of the npm package that `packaging/npm` makes.
const NPM_PACKAGE: &str = "@blinkdotnew/blinkcode";

impl How {
    /// The command that updates it, when a package manager owns it.
    pub fn command(self, version: &Version) -> Option<(&'static str, String)> {
        Some(match self {
            Self::Ours => return None,
            Self::Homebrew => ("Homebrew", "brew upgrade blinkcode".into()),
            Self::Npm => ("npm", format!("npm install -g {NPM_PACKAGE}@{version}")),
            Self::Pnpm => ("pnpm", format!("pnpm add -g {NPM_PACKAGE}@{version}")),
            Self::Bun => ("Bun", format!("bun add -g {NPM_PACKAGE}@{version}")),
            Self::Cargo => (
                "Cargo",
                format!(
                    "cargo install --locked --git https://github.com/blink-new/blinkcode --tag v{version} blinkcode"
                ),
            ),
            Self::Nix => ("Nix", "the way you installed it, such as `nix profile upgrade blinkcode`".into()),
        })
    }

    /// The command that removes it, when a package manager owns it.
    pub fn removal(self) -> Option<(&'static str, String)> {
        Some(match self {
            Self::Ours => return None,
            Self::Homebrew => ("Homebrew", "brew uninstall blinkcode".into()),
            Self::Npm => ("npm", format!("npm uninstall -g {NPM_PACKAGE}")),
            Self::Pnpm => ("pnpm", format!("pnpm remove -g {NPM_PACKAGE}")),
            Self::Bun => ("Bun", format!("bun remove -g {NPM_PACKAGE}")),
            Self::Cargo => ("Cargo", "cargo uninstall blinkcode".into()),
            Self::Nix => ("Nix", "the way you installed it, such as `nix profile remove blinkcode`".into()),
        })
    }

    pub(crate) fn must_be_ours(self, version: &Version) -> Result<(), UpdateError> {
        match self.command(version) {
            None => Ok(()),
            Some((name, command)) => Err(UpdateError::Managed { name, command }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_owner_is_read_from_the_path() {
        for (path, how) in [
            ("/home/a/.local/bin/blinkcode", How::Ours),
            ("/opt/homebrew/Cellar/blinkcode/0.1.0/bin/blinkcode", How::Homebrew),
            ("/home/linuxbrew/.linuxbrew/Cellar/blinkcode/0.1.0/bin/blinkcode", How::Homebrew),
            ("/usr/lib/node_modules/@blinkdotnew/blinkcode-linux-x64/bin/blinkcode", How::Npm),
            ("/home/a/.local/share/pnpm/global/5/node_modules/x/blinkcode", How::Pnpm),
            ("/home/a/.bun/install/global/node_modules/x/blinkcode", How::Bun),
            ("/home/a/.cargo/bin/blinkcode", How::Cargo),
            ("/nix/store/abc-blinkcode/bin/blinkcode", How::Nix),
        ] {
            assert_eq!(install_method(Path::new(path)), how, "{path}");
        }
        assert_eq!(How::Ours.command(&Version::new(1, 0, 0)), None);
        assert_eq!(How::Ours.removal(), None);
    }
}
