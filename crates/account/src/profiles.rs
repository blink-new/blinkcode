use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write as _},
    path::{Path, PathBuf},
};

use blinkcode_protocol::Secret;

use crate::{AccountError, KeyKind};

/// One saved sign-in: a section of the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    pub key: Secret,
    /// A note only: the key decides which workspace pays. Missing after a key was pasted.
    pub workspace_id: Option<String>,
}

/// `~/.config/blink/config.toml`, which the `blink` CLI reads and writes too.
///
/// That CLI has its own small reader, and this one accepts exactly the same lines. When we write,
/// only the lines of one profile change: comments, other profiles and other keys stay.
#[derive(Debug, Clone)]
pub struct Profiles {
    path: PathBuf,
}

impl Profiles {
    pub const DEFAULT: &str = "default";
    /// Where a key that only runs AI is saved, so that it never takes the place of the shared one.
    pub const AI_ONLY: &str = "ai";

    /// The file in the person's home folder, on every system. `XDG_CONFIG_HOME` is not used here,
    /// because the CLI doesn't look there.
    pub fn of_this_person() -> Result<Self, AccountError> {
        let home = std::env::home_dir().filter(|home| home.is_absolute()).ok_or(AccountError::NoHome)?;
        Ok(Self::at(home.join(".config").join("blink").join("config.toml")))
    }

    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Whether a sign-in can have this name. Ask before the person goes to the browser.
    pub fn check_name(name: &str) -> Result<(), AccountError> {
        check_name(name)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Every profile that has a key, in the order of the file.
    pub fn list(&self) -> Result<Vec<Profile>, AccountError> {
        let text = self.read()?;
        let mut names: Vec<&str> = Vec::new();
        for line in lines(&text) {
            if !names.contains(&line.section) {
                names.push(line.section);
            }
        }
        Ok(names.into_iter().filter_map(|name| profile(&text, name)).collect())
    }

    pub fn get(&self, name: &str) -> Result<Option<Profile>, AccountError> {
        Ok(profile(&self.read()?, name))
    }

    /// Adds the profile, or replaces its key and workspace. Check a key with the service before.
    pub fn save(&self, new: &Profile) -> Result<(), AccountError> {
        check_name(&new.name)?;
        if new.name == Self::DEFAULT && !KeyKind::of(&new.key).is_some_and(KeyKind::is_workspace) {
            return Err(AccountError::NotForTheSharedProfile);
        }
        let id = new.workspace_id.as_deref();
        if !is_plain(new.key.expose()) || !id.is_none_or(is_plain) {
            return Err(self.failed("the key or the workspace has characters that can't be saved"));
        }
        self.change(|text| {
            let text = set(text, &new.name, "api_key", Some(new.key.expose()));
            Some(set(&text, &new.name, "workspace_id", id))
        })
        .map(|_| ())
    }

    /// Forgets a profile. False when there was none. The key itself still exists on the server:
    /// say so, and show [`Hosts::keys_page`](crate::Hosts::keys_page).
    pub fn remove(&self, name: &str) -> Result<bool, AccountError> {
        self.change(|text| {
            let mut found = false;
            let kept: String = lines(text)
                .filter(|line| {
                    let ours = line.section == name && !line.is_comment();
                    found |= ours;
                    !ours
                })
                .map(|line| line.raw)
                .collect();
            found.then_some(kept)
        })
    }

    fn read(&self) -> Result<String, AccountError> {
        match fs::read(&self.path) {
            Ok(bytes) => String::from_utf8(bytes).map_err(|_| self.failed("it is not a text file")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            Err(error) => Err(self.failed(error)),
        }
    }

    /// Reads, changes and writes under a lock, so that two of our programs never lose a change.
    /// The CLI knows no lock, so the file is compared once more just before it is replaced.
    fn change(&self, edit: impl Fn(&str) -> Option<String>) -> Result<bool, AccountError> {
        let folder = self.path.parent().ok_or(AccountError::NoHome)?;
        let _lock = lock(folder).map_err(|error| self.failed(error))?;
        for _ in 0..20 {
            let before = self.read()?;
            let Some(after) = edit(&before) else { return Ok(false) };
            let next =
                Replacement::write(&self.path, after.as_bytes()).map_err(|error| self.failed(error))?;
            if self.read()? == before {
                next.put_in_place().map_err(|error| self.failed(error))?;
                return Ok(true);
            }
        }
        Err(self.failed("another program keeps changing it"))
    }

    fn failed(&self, reason: impl std::fmt::Display) -> AccountError {
        AccountError::File { path: self.path.clone(), reason: reason.to_string() }
    }
}

struct Line<'a> {
    raw: &'a str,
    /// The section it belongs to. A header belongs to the section it opens.
    section: &'a str,
    entry: Option<(&'a str, &'a str)>,
}

impl Line<'_> {
    fn is_comment(&self) -> bool {
        trim(self.raw).starts_with('#')
    }
}

/// JavaScript's `trim`, which also takes a byte order mark.
fn trim(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

/// The CLI's own reading of the file, line by line. Lines before the first header are `default`.
fn lines(text: &str) -> impl Iterator<Item = Line<'_>> {
    let mut section = Profiles::DEFAULT;
    text.split_inclusive('\n').map(move |raw| {
        let line = trim(raw);
        if let Some(name) = line.strip_prefix('[').and_then(|rest| rest.strip_suffix(']'))
            && !name.is_empty()
        {
            section = name;
            return Line { raw, section, entry: None };
        }
        Line { raw, section, entry: if line.starts_with('#') { None } else { entry(line) } }
    })
}

/// `^(\w+)\s*=\s*"?([^"]*)"?$`
fn entry(line: &str) -> Option<(&str, &str)> {
    let (key, value) = line.split_once('=')?;
    let key = key.trim_end();
    let word = !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    let value = value.trim_start();
    let value = value.strip_prefix('"').unwrap_or(value);
    let value = value.strip_suffix('"').unwrap_or(value);
    (word && !value.contains('"')).then_some((key, value))
}

fn profile(text: &str, name: &str) -> Option<Profile> {
    let value = |wanted: &str| {
        let found = lines(text).filter(|line| line.section == name).filter_map(|line| line.entry);
        found
            .filter(|(key, _)| *key == wanted)
            .last()
            .map(|(_, value)| value)
            .filter(|value| !value.is_empty())
    };
    Some(Profile {
        name: name.into(),
        key: Secret::new(value("api_key")?),
        workspace_id: value("workspace_id").map(Into::into),
    })
}

/// Sets, or takes away, one value of one section and leaves every other line as it is.
fn set(text: &str, section: &str, key: &str, value: Option<&str>) -> String {
    let is_old = |line: &Line<'_>| line.section == section && line.entry.is_some_and(|(k, _)| k == key);
    let mut kept: Vec<&str> = Vec::new();
    // After the header or the last value of the section, before the empty lines that follow it.
    let mut place = None;
    let mut old_place = None;
    for line in lines(text) {
        if is_old(&line) {
            old_place = Some(kept.len());
            continue;
        }
        kept.push(line.raw);
        if line.section == section && !trim(line.raw).is_empty() && !line.is_comment() {
            place = Some(kept.len());
        }
    }
    let Some(value) = value else { return kept.concat() };
    let new = format!("{key} = \"{value}\"\n");
    let mut out = String::with_capacity(text.len() + new.len() + 16);
    let end_line = |out: &mut String| {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
    };
    match old_place.or(place) {
        Some(at) => {
            out.extend(kept[..at].iter().copied());
            end_line(&mut out);
            out.push_str(&new);
            out.extend(kept[at..].iter().copied());
        }
        None => {
            out.extend(kept);
            end_line(&mut out);
            if !trim(&out).is_empty() {
                out.push('\n');
            }
            out.push_str(&format!("[{section}]\n{new}"));
        }
    }
    out
}

fn is_plain(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

pub(crate) fn check_name(name: &str) -> Result<(), AccountError> {
    let good = name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
    if good { Ok(()) } else { Err(AccountError::ProfileName(name.into())) }
}

pub(crate) fn lock(folder: &Path) -> io::Result<File> {
    make_private_folder(folder)?;
    let file =
        OpenOptions::new().create(true).truncate(false).write(true).open(folder.join(".blinkcode.lock"))?;
    file.lock()?;
    Ok(file)
}

pub(crate) fn make_private_folder(folder: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Somebody else's folder can't be changed. The file itself is private all the same.
        let _ = fs::set_permissions(folder, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

/// Replaces a private file in one step: a reader sees the old text or the new, never half of it.
pub(crate) fn save_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        make_private_folder(folder)?;
    }
    Replacement::write(path, bytes)?.put_in_place()
}

/// The new file, complete and private, waiting beside the old one.
struct Replacement {
    waiting: PathBuf,
    target: PathBuf,
    placed: bool,
}

impl Replacement {
    fn write(path: &Path, bytes: &[u8]) -> io::Result<Self> {
        use std::sync::atomic::{AtomicU32, Ordering};
        static COUNT: AtomicU32 = AtomicU32::new(0);
        // A link into a dotfiles folder stays a link, also when what it names isn't there yet.
        let target = match fs::canonicalize(path) {
            Ok(real) => real,
            Err(_) => fs::read_link(path).map_or_else(
                |_| path.to_path_buf(),
                |link| path.parent().map_or_else(|| link.clone(), |folder| folder.join(&link)),
            ),
        };
        let mut name = target.file_name().ok_or(io::ErrorKind::InvalidInput)?.to_owned();
        name.push(format!(".{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
        let waiting = target.with_file_name(name);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&waiting)?;
        let next = Self { waiting, target, placed: false };
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(next)
    }

    fn put_in_place(mut self) -> io::Result<()> {
        let mut tries = 0;
        loop {
            match fs::rename(&self.waiting, &self.target) {
                Ok(()) => {
                    self.placed = true;
                    return Ok(());
                }
                // Windows refuses while a virus scanner or another reader has the old file open.
                Err(error)
                    if cfg!(windows) && error.kind() == io::ErrorKind::PermissionDenied && tries < 40 =>
                {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
                Err(error) => return Err(error),
            }
        }
    }
}

impl Drop for Replacement {
    fn drop(&mut self) {
        if !self.placed {
            // It holds a key, so it must not stay behind. When this fails too, nothing more can be done.
            let _ = fs::remove_file(&self.waiting);
        }
    }
}
