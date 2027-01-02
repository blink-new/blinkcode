//! Where everything is.

use std::{
    env,
    path::{Path, PathBuf},
};

use crate::{Managed, files::canonical};

/// The folders outside the project. Tests make their own; the program uses [`Paths::from_env`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// The person's settings, instructions, skills and so on.
    pub config: PathBuf,
    /// Sessions, notes, plugins and what the person trusts.
    pub data: PathBuf,
    /// For `~`, and for the `.claude` and `.agents` folders of other tools.
    pub home: Option<PathBuf>,
    /// The company's files, first the folder of the system. More folders can only add limits:
    /// what else they say counts like an environment variable.
    pub company: Vec<PathBuf>,
    /// Where device management puts the company's settings.
    pub managed: Vec<Managed>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("There is no home folder: HOME is not set. Set BLINKCODE_HOME to a folder this user can write to.")]
pub struct NoHome;

impl Paths {
    /// `BLINKCODE_HOME` moves settings and data together. `BLINKCODE_POLICY` names one more
    /// folder with company rules; the system's own can't be switched off this way.
    pub fn from_env() -> Result<Self, NoHome> {
        Self::from_vars(|name| env::var_os(name).map(PathBuf::from))
    }

    fn from_vars(var: impl Fn(&str) -> Option<PathBuf>) -> Result<Self, NoHome> {
        // A relative path here would mean another folder in every project.
        let var = |name: &str| var(name).filter(|path| path.is_absolute());
        let home =
            var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).filter(|home| home.parent().is_some());
        let mut company = vec![system_folder(&var)];
        company.extend(var("BLINKCODE_POLICY"));
        let (config, data) = if let Some(own) = var("BLINKCODE_HOME") {
            (own.clone(), own.join("data"))
        } else {
            let (config, data) = if cfg!(windows) {
                ("APPDATA", "LOCALAPPDATA")
            } else {
                ("XDG_CONFIG_HOME", "XDG_DATA_HOME")
            };
            let place = |name: &str, usual: &str| {
                var(name)
                    .or_else(|| home.as_ref().map(|home| home.join(usual)))
                    .map(|folder| folder.join("blinkcode"))
            };
            let usual = if cfg!(windows) {
                ("AppData/Roaming", "AppData/Local")
            } else {
                (".config", ".local/share")
            };
            (place(config, usual.0).ok_or(NoHome)?, place(data, usual.1).ok_or(NoHome)?)
        };
        Ok(Self { config, data, home, company, managed: Managed::of_system() })
    }

    pub fn user_settings(&self) -> PathBuf {
        self.config.join("settings.json")
    }

    /// The folders whose files are the person's own, whatever folder we work in, with links followed.
    /// Only what lies right in them: somebody else's project can lie further below.
    pub(crate) fn persons(&self) -> Vec<PathBuf> {
        let home =
            self.home.iter().flat_map(|home| [home.clone(), home.join(".claude"), home.join(".agents")]);
        home.chain([self.config.clone()]).filter_map(|folder| canonical(&folder).ok()).collect()
    }

    pub(crate) fn trust(&self) -> PathBuf {
        self.data.join("trust.json")
    }

    pub(crate) fn first_led(&self) -> PathBuf {
        self.data.join("named-folders.json")
    }

    /// `~/x` with the home folder in place of `~`. Anything else is taken from `base`.
    pub fn resolve(&self, base: &Path, text: &str) -> PathBuf {
        let rest = text.strip_prefix("~/").or_else(|| text.strip_prefix(r"~\").filter(|_| cfg!(windows)));
        match (&self.home, rest) {
            (Some(home), Some(rest)) => home.join(rest),
            (Some(home), None) if text == "~" => home.clone(),
            _ => base.join(text),
        }
    }
}

/// For a person to read: `~` in place of the home folder. Both are the real ones.
pub fn with_tilde(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(inside) if inside.as_os_str().is_empty() => "~".into(),
        Some(inside) => Path::new("~").join(inside).display().to_string(),
        None => path.display().to_string(),
    }
}

fn system_folder(var: &impl Fn(&str) -> Option<PathBuf>) -> PathBuf {
    // Tests can't write to the real one. A released program doesn't know this variable, because
    // with it anybody could put their own rules in place of the company's.
    if cfg!(debug_assertions)
        && let Some(folder) = var("BLINKCODE_TEST_SYSTEM_FOLDER")
    {
        return folder;
    }
    if cfg!(windows) {
        PathBuf::from(r"C:\Program Files\Blinkcode")
    } else if cfg!(target_os = "macos") {
        PathBuf::from("/Library/Application Support/Blinkcode")
    } else {
        PathBuf::from("/etc/blinkcode")
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn paths(vars: &[(&str, &str)]) -> Result<Paths, NoHome> {
        Paths::from_vars(|name| {
            vars.iter().find(|(key, _)| *key == name).map(|(_, value)| PathBuf::from(value))
        })
    }

    #[test]
    fn the_usual_places() {
        let usual = paths(&[("HOME", "/h")]).unwrap();
        assert_eq!(usual.config, Path::new("/h/.config/blinkcode"));
        assert_eq!(usual.data, Path::new("/h/.local/share/blinkcode"));
        let moved =
            paths(&[("HOME", "/h"), ("XDG_CONFIG_HOME", "/c"), ("XDG_DATA_HOME", "relative")]).unwrap();
        assert_eq!(moved.config, Path::new("/c/blinkcode"));
        assert_eq!(moved.data, Path::new("/h/.local/share/blinkcode"));
        assert_eq!(paths(&[("BLINKCODE_HOME", "/b")]).unwrap().data, Path::new("/b/data"));
    }

    /// A user without a home gets a clear message, and nothing is written to `/`.
    #[test]
    fn no_home_is_said() {
        assert_eq!(paths(&[]), Err(NoHome));
        assert_eq!(paths(&[("HOME", "/")]), Err(NoHome));
    }

    #[test]
    fn a_policy_folder_is_only_ever_added() {
        let paths = paths(&[("HOME", "/h"), ("BLINKCODE_POLICY", "/p")]).unwrap();
        assert_eq!(paths.company, [system_folder(&|_| None), PathBuf::from("/p")]);
    }
}
