//! From what a model wrote to the file it means, and back to something short to read.

use std::{
    ffi::OsStr,
    path::{Component, Path, PathBuf},
    time::{Duration, Instant},
};

use blinkcode_api::{Confinement, ToolContext, ToolError, holds_a_home};
use blinkcode_protocol::{away, within_reach};

use crate::{
    place::{Folder, Place},
    tool::{CallOfAgent, Shared, lock},
    walk::PassedBy,
};

/// Looking for a similar name must not take longer than being told that there is none.
const TIME_TO_LOOK: Duration = Duration::from_millis(300);
const MOST_SUGGESTIONS: usize = 5;

impl Shared {
    /// The absolute path for `given`, with `~` and `..` worked out. Symlinks stay: the
    /// permission engine looks through them.
    pub(crate) fn path(&self, given: &str, context: &ToolContext) -> Result<PathBuf, ToolError> {
        absolute(given, &self.folder(context))
    }

    /// Like [`path`](Self::path), and remember where it really leads for [`Self::claim`].
    ///
    /// That place is among the paths when it has another name. Whoever judges the call looks at the disk a moment
    /// later, when the path may lead elsewhere, and must say yes to the place that will be opened.
    pub(crate) fn ask_for(&self, given: &str, context: &ToolContext) -> Result<Vec<PathBuf>, ToolError> {
        self.ask_for_all(&[given], context)
    }

    pub(crate) fn ask_for_all(
        &self,
        given: &[&str],
        context: &ToolContext,
    ) -> Result<Vec<PathBuf>, ToolError> {
        let places = self.places(given, context)?;
        let mut paths: Vec<PathBuf> = places.iter().map(|place| place.to_path_buf()).collect();
        for place in &places {
            if !paths.iter().any(|path| path == place.real()) {
                paths.push(place.real().to_owned());
            }
        }
        let mut asked = lock(&self.asked);
        // Calls that were refused never come back for theirs.
        if asked.len() > 1000 {
            asked.clear();
        }
        asked.insert(call_of(context), places);
        Ok(paths)
    }

    /// The path of a call that may run now. It must still lead where it led when the person
    /// or a rule allowed it: a folder may have become a symlink in between. What happens after this
    /// moment changes nothing, because the [`Place`] that was judged is opened, and no link on the way.
    pub(crate) fn claim(&self, given: &str, context: &ToolContext) -> Result<Place, ToolError> {
        self.claim_all(&[given], context).map(|mut paths| paths.remove(0))
    }

    pub(crate) fn claim_all(&self, given: &[&str], context: &ToolContext) -> Result<Vec<Place>, ToolError> {
        let now = self.places(given, context)?;
        // The very ones that were judged. Looking again only shows whether the person would still mean them.
        let places = lock(&self.asked).remove(&call_of(context)).unwrap_or_default();
        for (index, path) in now.iter().enumerate() {
            if places.get(index) != Some(path) {
                let path = path.display();
                return Err(ToolError::Failed(format!(
                    "{path} points to a different location than it did at approval, so nothing ran. Try the call again."
                )));
            }
            if is_hidden(path, self.confinement(path.real(), context)) {
                return Err(ToolError::Failed(format!("Read access denied for {}", path.display())));
            }
        }
        Ok(places)
    }

    fn places(&self, given: &[&str], context: &ToolContext) -> Result<Vec<Place>, ToolError> {
        given.iter().map(|given| self.path(given, context).map(Place::of)).collect()
    }

    /// What holds for reading at a place, by its real path. Our own data is hidden from commands, and with it the
    /// outputs of this session. The model gets their names from us, so it may read those.
    pub(crate) fn confinement<'a>(&self, real_path: &Path, context: &'a ToolContext) -> &'a Confinement {
        if real_path.starts_with(real(&self.options.output_folder)) {
            return &Confinement::None;
        }
        &context.confinement
    }

    /// Short, for reading: relative when it is inside the agent's folder.
    pub(crate) fn shown(&self, path: &Path, context: &ToolContext) -> String {
        short(path, &self.folder(context))
    }
}

fn call_of(context: &ToolContext) -> CallOfAgent {
    (context.agent_id.clone(), context.call_id.clone())
}

pub fn absolute(given: &str, folder: &Path) -> Result<PathBuf, ToolError> {
    let text = given.trim_matches(['\n', '\r']);
    if text.trim().is_empty() {
        return Err(ToolError::Failed("the path is empty".into()));
    }
    if let Some(at) = text.find('\0') {
        return Err(ToolError::Failed(format!("the path has a NUL character at position {at}")));
    }
    let text = text.strip_prefix("file://").unwrap_or(text);
    let path = match text.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => match std::env::home_dir() {
            Some(home) => home.join(rest.trim_start_matches(['/', '\\'])),
            None => {
                return Err(ToolError::Failed(
                    "Can't find the home folder for `~`. Use the full path.".into(),
                ));
            }
        },
        _ => folder.join(text),
    };
    Ok(tidy(&path))
}

/// Take out `.` and `..`. Only for `..` after a symlink the system is asked, because there
/// `a/link/..` is not `a`.
fn tidy(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                // Behind a link to another computer it is the folder above that place, and nobody has to go there.
                if let Some(place) = away(&out) {
                    out = place;
                } else if out.is_symlink() {
                    out = real(&out);
                }
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// Where a path leads, also when its end does not exist yet. A path to another computer stays as it is: this is asked
/// before anybody has said yes, and to look there is to go there.
pub fn real(path: &Path) -> PathBuf {
    if let Some(away) = away(path) {
        return away;
    }
    let mut rest = Vec::new();
    let mut at = path;
    loop {
        if let Ok(real) = at.canonicalize() {
            return rest.iter().rev().fold(plain(real), |path, name| path.join(name));
        }
        match (at.parent(), at.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name);
                at = parent;
            }
            _ => return path.to_owned(),
        }
    }
}

/// Windows gives real paths as `\\?\C:\…`, which other programs refuse.
pub fn plain(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|text| text.strip_prefix(r"\\?\")) {
        Some(text) if !text.starts_with("UNC") => PathBuf::from(text),
        _ => path,
    }
}

pub fn is_hidden(path: &Place, confinement: &Confinement) -> bool {
    let real = path.real();
    // The variables and the memory of running programs, our own keys among them. No rule and no
    // mode opens these.
    if real.starts_with("/proc")
        && matches!(real.file_name().and_then(OsStr::to_str), Some("environ" | "mem"))
    {
        return true;
    }
    let Confinement::Sandbox { unreadable, .. } = confinement else { return false };
    unreadable.iter().any(|hidden| path.starts_with(hidden) || real.starts_with(hidden))
}

pub fn short(path: &Path, folder: &Path) -> String {
    let short = match path.strip_prefix(folder) {
        Ok(inside) if inside.as_os_str().is_empty() => Path::new("."),
        Ok(inside) => inside,
        Err(_) => path,
    };
    printable(&short.to_string_lossy())
}

/// A name with a line break or a direction mark must not look like something else.
pub fn printable(name: &str) -> String {
    let odd = |c: char| {
        c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    if !name.contains(odd) {
        return name.to_owned();
    }
    name.chars().map(|c| if odd(c) { c.escape_default().to_string() } else { c.to_string() }).collect()
}

/// The answer to a path that does not exist: what it was, and what may have been meant.
pub fn missing(path: &Place, folder: &Path, context: &ToolContext) -> ToolError {
    let project = context.cwd.as_path();
    let mut text = format!("{} does not exist.", short(path, folder));
    if folder != project {
        text.push_str(&format!(" Relative paths start at {}.", folder.display()));
    }
    let near = similar(path, folder, project, &context.confinement);
    if !near.is_empty() {
        let names: Vec<String> = near.iter().map(|path| short(path, folder)).collect();
        text.push_str(&format!(" Did you mean: {}?", names.join(", ")));
    } else if let Some(parent) = nearest_folder(path).filter(|parent| Some(*parent) != path.parent()) {
        text.push_str(&format!(" The nearest folder that exists is {}.", short(parent, folder)));
    }
    ToolError::Failed(text)
}

fn nearest_folder(path: &Path) -> Option<&Path> {
    path.ancestors().skip(1).find(|parent| parent.is_dir())
}

fn similar(path: &Place, folder: &Path, project: &Path, confinement: &Confinement) -> Vec<PathBuf> {
    let Some(name) = path.file_name() else { return Vec::new() };
    // The same relative path from the other starting point, and `/src/a.rs` for `src/a.rs`.
    let relative = path.strip_prefix(folder).or_else(|_| path.strip_prefix(project)).unwrap_or(path);
    let relative: PathBuf =
        relative.components().filter(|part| matches!(part, Component::Normal(_))).collect();
    let mut found: Vec<PathBuf> =
        [project.join(&relative), folder.join(&relative)].into_iter().filter_map(within_reach).collect();
    found.retain(|path| path.exists());

    let beside = path.real().parent().and_then(|folder| Folder::open(folder).ok()?.names().ok());
    if let (Some(names), Some(folder)) = (beside, path.parent()) {
        let alike = names.iter().filter(|(there, _)| alike(there, name));
        found.extend(alike.map(|(there, _)| folder.join(there)));
    }
    if found.is_empty() && !holds_a_home(project) {
        let until = Instant::now() + TIME_TO_LOOK;
        let wanted = squeeze(name);
        let mut elsewhere: Vec<PathBuf> = crate::walk::files(
            &Place::of(project.to_owned()),
            confinement,
            Box::new(|_| false),
            &PassedBy::default(),
        )
        .build()
        .take_while(|_| Instant::now() < until)
        .flatten()
        .filter(|entry| squeeze(entry.file_name()) == wanted)
        .map(ignore::DirEntry::into_path)
        .take(200)
        .collect();
        // The one that shares the most folders with the wrong path comes first.
        elsewhere.sort_by_cached_key(|found| (std::cmp::Reverse(shared_ending(found, path)), found.clone()));
        found.extend(elsewhere);
    }
    let mut seen = std::collections::HashSet::new();
    found.retain(|path| seen.insert(path.clone()));
    found.truncate(MOST_SUGGESTIONS);
    found
}

fn shared_ending(a: &Path, b: &Path) -> usize {
    a.components().rev().zip(b.components().rev()).take_while(|(a, b)| a == b).count()
}

fn alike(there: &OsStr, given: &OsStr) -> bool {
    let (there, given) = (squeeze(there), squeeze(given));
    let stem = |name: &str| name.rsplit_once('.').map_or(name.len(), |(stem, _)| stem.len());
    there == given
        || (stem(&given) >= 3 && there[..stem(&there)] == given[..stem(&given)])
        || (given.chars().count() >= 5 && crate::args::distance_at_most_two(&there, &given))
}

/// Without case, spaces of any kind and separators: `Screen Shot.png` is `screen_shot.png`.
fn squeeze(name: &OsStr) -> String {
    name.to_string_lossy()
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '-' | '_' | '\\'))
        .flat_map(char::to_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// STATE-105
    #[test]
    fn odd_paths_are_refused_or_tidied() {
        let folder = Path::new(if cfg!(windows) { r"C:\w" } else { "/w" });
        assert!(
            absolute("notes\0.txt", folder).unwrap_err().to_string().contains("NUL character at position 5")
        );
        assert!(absolute("  ", folder).is_err());
        assert_eq!(absolute("./a/../b.txt\n", folder).unwrap(), folder.join("b.txt"));
        assert_eq!(absolute(" a b ", folder).unwrap(), folder.join(" a b "));
    }

    /// STATE-099, STATE-100
    #[test]
    fn a_name_cannot_pretend() {
        assert_eq!(printable("a\nb"), "a\\nb");
        assert_eq!(printable("safe\u{202e}txt.exe"), "safe\\u{202e}txt.exe");
        assert_eq!(printable("größe 1.txt"), "größe 1.txt");
    }

    /// SAFE-038: `..` behind a symlink leads where the system says.
    #[cfg(unix)]
    #[test]
    fn a_step_back_from_a_symlink_is_real() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("far/deep")).unwrap();
        std::os::unix::fs::symlink(root.join("far/deep"), root.join("link")).unwrap();
        assert_eq!(absolute("link/../x", &root).unwrap(), root.join("far/x"));
    }
}
