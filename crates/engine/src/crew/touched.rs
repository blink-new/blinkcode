//! What an agent did to files, as we saw it. Its own words may say anything.

use std::{
    collections::BTreeSet,
    mem::take,
    path::{Path, PathBuf},
};

use crate::receipt::short;

/// So many names are said, and then how many more there are.
const NAMES: usize = 20;

#[derive(Debug, Default)]
pub(crate) struct Touched {
    changed: BTreeSet<PathBuf>,
    /// It wanted to change these, and nothing came of it.
    not_changed: BTreeSet<PathBuf>,
    /// Files its commands changed. Which ones isn't known here.
    by_commands: usize,
    /// After one of them nobody could look in time.
    is_unsure: bool,
    /// The last command, and how it ended.
    last: Option<(String, i32)>,
}

impl Touched {
    /// A call of a file tool, and whether it went through.
    pub fn wrote(&mut self, paths: &[PathBuf], went_through: bool) {
        for path in paths {
            if went_through {
                self.not_changed.remove(path);
                self.changed.insert(path.clone());
            } else if !self.changed.contains(path) {
                self.not_changed.insert(path.clone());
            }
        }
    }

    /// How many files it changed so far, each counted once. This looks at the disk, as [`each_once`](Self::each_once).
    pub fn changed(&self) -> usize {
        let files: BTreeSet<_> = self.changed.iter().map(|file| real(file)).collect();
        files.len() + self.by_commands
    }

    /// `None` when nobody could say in time how many files it changed.
    pub fn ran(&mut self, changed: Option<usize>) {
        self.by_commands += changed.unwrap_or_default();
        self.is_unsure |= changed.is_none();
    }

    pub fn ended(&mut self, command: &str, exit_code: i32) {
        self.last = Some((short(command), exit_code));
    }

    /// Keeps one name for each file. A call names a file twice when it has another name than the one that was
    /// given: behind a link, or where Windows knows a folder by a short name too. This looks at the disk.
    pub fn each_once(mut self, folder: &Path) -> Self {
        let mut seen = BTreeSet::new();
        for files in [&mut self.changed, &mut self.not_changed] {
            // The names inside the folder come first, because these are shown without it.
            let (inside, others): (Vec<_>, Vec<_>) =
                take(files).into_iter().partition(|file| file.starts_with(folder));
            *files = inside.into_iter().chain(others).filter(|file| seen.insert(real(file))).collect();
        }
        self
    }

    /// For the one who started it. Empty when it only looked at things.
    pub fn in_words(&self, folder: &Path) -> String {
        let count = |n: usize| if n == 1 { "1 file".to_owned() } else { format!("{n} files") };
        let mut text = String::new();
        if !self.changed.is_empty() {
            text.push_str(&format!(
                " It changed {}: {}.",
                count(self.changed.len()),
                names(&self.changed, folder)
            ));
        }
        if self.by_commands > 0 {
            text.push_str(&format!(" Its commands made {} changes to files.", self.by_commands));
        }
        if self.is_unsure {
            text.push_str(" Its commands may have changed files; nobody could look in time.");
        }
        if !self.not_changed.is_empty() {
            let (many, names) = (count(self.not_changed.len()), names(&self.not_changed, folder));
            text.push_str(&format!(" It tried to change {many} and could not: {names}."));
        }
        if let Some((command, code)) = &self.last {
            text.push_str(&format!(" Its last command ended with exit code {code}: `{command}`."));
        }
        text
    }
}

/// Where a file is, also when it or its folder doesn't exist.
fn real(file: &Path) -> PathBuf {
    let found =
        file.ancestors().find_map(|at| Some(at.canonicalize().ok()?.join(file.strip_prefix(at).ok()?)));
    found.unwrap_or_else(|| file.to_owned())
}

fn names(files: &BTreeSet<PathBuf>, folder: &Path) -> String {
    let shown = files.iter().take(NAMES).map(|file| file.strip_prefix(folder).unwrap_or(file));
    let shown = shown.map(|file| file.display().to_string()).collect::<Vec<_>>().join(", ");
    match files.len().saturating_sub(NAMES) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_nobody_saw_is_not_left_out() {
        let mut touched = Touched::default();
        touched.ran(Some(0));
        assert_eq!(touched.in_words(Path::new("/work")), "");
        touched.ran(Some(2));
        touched.ran(None);
        assert_eq!(
            touched.in_words(Path::new("/work")),
            " Its commands made 2 changes to files. Its commands may have changed files; nobody could look in time."
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_file_with_two_names_is_one_file() {
        let place = tempfile::tempdir().unwrap();
        let (folder, other) = (place.path().join("work"), place.path().join("other"));
        std::fs::create_dir(&folder).unwrap();
        std::fs::create_dir(&other).unwrap();
        std::os::unix::fs::symlink(&other, folder.join("link")).unwrap();
        std::fs::write(other.join("a"), "").unwrap();
        let mut touched = Touched::default();
        touched.wrote(&[folder.join("link/a"), other.join("a")], true);
        // Refused, so there is no such folder.
        touched.wrote(&[folder.join("link/new/b"), other.join("new/b")], false);
        assert_eq!(
            touched.each_once(&folder).in_words(&folder),
            " It changed 1 file: link/a. It tried to change 1 file and could not: link/new/b."
        );
    }

    #[test]
    fn what_was_refused_and_done_later_counts_as_done() {
        let folder = Path::new("/p");
        let file = |name: &str| vec![folder.join(name)];
        let mut touched = Touched::default();
        assert_eq!(touched.in_words(folder), "");
        touched.wrote(&file("a"), false);
        touched.wrote(&file("a"), true);
        touched.wrote(&file("a"), false);
        touched.wrote(&[folder.join("src/b"), "/elsewhere/c".into()], false);
        assert_eq!(
            touched.in_words(folder),
            " It changed 1 file: a. It tried to change 2 files and could not: /elsewhere/c, src/b."
        );
        for n in 0..30 {
            touched.wrote(&file(&format!("many/{n:02}")), true);
        }
        assert!(touched.in_words(folder).contains("31 files: a, many/00,"));
        assert!(touched.in_words(folder).contains("many/18 and 11 more."));
    }
}
