//! What an agent did to files, as we saw it. Its own words may say anything.

use std::{
    collections::BTreeSet,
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

    pub fn ran(&mut self, changed: usize) {
        self.by_commands += changed;
    }

    pub fn ended(&mut self, command: &str, exit_code: i32) {
        self.last = Some((short(command), exit_code));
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
