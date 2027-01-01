//! `/diff`: what changed since some moment, file by file.

use std::{
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
};

use blinkcode_protocol::report::FileCount;

use crate::diff::Diff;

/// Since when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Since {
    /// In that turn of this session, counted from one, or in the last one that changed something.
    Turn(Option<usize>),
    /// Since the last commit, with files that Git doesn't know yet.
    Commit,
    /// Since the branch began, with what isn't committed.
    Branch,
}

impl Since {
    /// What stands behind `/diff`.
    pub fn read(words: &str) -> Option<Self> {
        let mut words = words.split_whitespace();
        let since = match (words.next(), words.next()) {
            (None | Some("commit"), None) => Self::Commit,
            (Some("branch"), None) => Self::Branch,
            (Some("turn"), None) => Self::Turn(None),
            (Some("turn"), Some(number)) => Self::Turn(Some(number.parse().ok().filter(|turn| *turn > 0)?)),
            _ => return None,
        };
        words.next().is_none().then_some(since)
    }

    pub fn title(&self) -> String {
        match self {
            Self::Turn(None) => "Changed in the last turn that changed files".to_owned(),
            Self::Turn(Some(turn)) => format!("Changed in turn {turn}"),
            Self::Commit => "Changed since the last commit".to_owned(),
            Self::Branch => "Changed on this branch".to_owned(),
        }
    }
}

/// One file of a change.
#[derive(Debug, Clone, PartialEq)]
pub struct Changed {
    /// `New`, `Edit`, `Moved` or `Deleted`.
    pub verb: &'static str,
    pub diff: Diff,
    /// There is no text to show, as with a picture.
    pub is_binary: bool,
    /// By its name it holds keys or passwords. It is named, and nothing in it is shown or counted.
    pub is_private: bool,
}

impl Changed {
    pub fn new(verb: &'static str, mut diff: Diff, is_binary: bool) -> Self {
        let is_private = diff.path.split(" → ").any(holds_secrets);
        if is_private {
            diff = Diff { path: diff.path, ..Diff::default() };
        }
        Self { verb, diff, is_binary, is_private }
    }
}

/// Somebody looks over the shoulder, or the screen is shared.
pub fn holds_secrets(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_lowercase();
    if name == ".env" || name == ".envrc" || name.starts_with(".env.") {
        return !["example", "sample", "template", "dist"].iter().any(|ending| name.ends_with(ending));
    }
    let endings = [".pem", ".key", ".p12", ".pfx", ".jks", ".keystore", ".tfvars"];
    let names = [
        ".git-credentials",
        ".htpasswd",
        ".netrc",
        ".npmrc",
        ".pgpass",
        ".pypirc",
        "credentials",
        "id_dsa",
        "id_ecdsa",
        "id_ed25519",
        "id_rsa",
    ];
    let settings = ["credentials.", "secrets.", "service-account"];
    let is_settings = [".json", ".toml", ".yaml", ".yml"].iter().any(|ending| name.ends_with(ending));
    names.contains(&&*name)
        || endings.iter().any(|ending| name.ends_with(ending))
        || is_settings && settings.iter().any(|start| name.starts_with(start))
}

/// The files of a unified diff as Git writes it.
pub fn read(unified: &str) -> Vec<Changed> {
    parts(unified).map(file).collect()
}

/// A unified diff, cut into its files.
fn parts(unified: &str) -> impl Iterator<Item = &str> {
    let mut rest = unified;
    std::iter::from_fn(move || {
        let part = &rest[rest.find("diff --git ")?..];
        // Inside a file every line has its sign, so this can only be the next one.
        let end = part.find("\ndiff --git ").map_or(part.len(), |at| at + 1);
        rest = &part[end..];
        Some(&part[..end])
    })
}

/// What lay in the folder when the session began, and isn't its work.
#[derive(Debug, Default)]
pub struct Before(HashMap<String, Was>);

#[derive(Debug)]
struct Was {
    sum: u64,
    verb: &'static str,
    added: usize,
    removed: usize,
}

impl Before {
    pub fn of(unified: &str) -> Self {
        let known = |part| {
            let Changed { verb, diff, .. } = file(part);
            (diff.path, Was { sum: sum(part), verb, added: diff.added, removed: diff.removed })
        };
        Self(parts(unified).map(known).collect())
    }

    /// The session changed these itself, before it was opened again.
    pub fn forget(&mut self, is_ours: impl Fn(&str) -> bool) {
        self.0.retain(|path, _| !is_ours(path));
    }

    /// What is different from the last commit now, without what is as it was.
    pub fn count(&mut self, unified: &str) -> FileCount {
        let now: Vec<_> = parts(unified).map(|part| (sum(part), file(part))).collect();
        // One that was committed meanwhile begins anew.
        let paths: HashSet<&str> = now.iter().map(|(_, file)| &*file.diff.path).collect();
        self.0.retain(|path, was| was.verb == "New" || paths.contains(&**path));
        let mut count = FileCount::default();
        for (sum, mut file) in now {
            match self.0.get(&file.diff.path) {
                Some(was) if was.sum == sum => continue,
                Some(was) if was.verb == file.verb => {
                    file.diff.added = file.diff.added.saturating_sub(was.added);
                    file.diff.removed = file.diff.removed.saturating_sub(was.removed);
                    // Git doesn't know it yet, but the session didn't make it.
                    file.verb = "Edit";
                }
                _ => {}
            }
            match file.verb {
                "New" => count.created += 1,
                "Deleted" => count.deleted += 1,
                _ => count.changed += 1,
            }
            count.lines_added += file.diff.added as u64;
            count.lines_removed += file.diff.removed as u64;
        }
        count
    }
}

fn sum(part: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    part.hash(&mut hasher);
    hasher.finish()
}

fn file(part: &str) -> Changed {
    let head: Vec<&str> = part.lines().take_while(|line| !line.starts_with("@@ ")).collect();
    let after = |mark: &str| head.iter().find_map(|line| line.strip_prefix(mark)).map(unquoted);
    let has = |mark: &str| head.iter().any(|line| line.starts_with(mark));
    let side = |mark: &str, folder: &str| {
        after(mark)
            .and_then(|name| name.strip_prefix(folder).map(str::to_owned))
            .filter(|name| !name.is_empty())
    };
    let (old, new) = (side("--- ", "a/"), side("+++ ", "b/"));
    let moved = after("rename from ").zip(after("rename to "));
    // A file without lines, or a binary one, stands only in the first line: `a/x b/x`.
    let named = || {
        let names = head.first().and_then(|line| line.strip_prefix("diff --git ")).unwrap_or_default();
        let half = names.split_at(names.len() / 2).1.trim_start();
        unquoted(half).trim_start_matches("b/").to_owned()
    };
    let (verb, path) = match &moved {
        Some((from, to)) => ("Moved", format!("{from} → {to}")),
        None if has("new file") => ("New", new.unwrap_or_else(named)),
        None if has("deleted file") => ("Deleted", old.unwrap_or_else(named)),
        None => ("Edit", new.or(old).unwrap_or_else(named)),
    };
    Changed::new(verb, Diff::parse(&path, part), has("Binary files") || has("GIT binary"))
}

/// Git puts names with odd signs in quotes, and a tab behind names with spaces.
fn unquoted(name: &str) -> String {
    let name = name.trim_end_matches('\t');
    match name.strip_prefix('"').and_then(|name| name.strip_suffix('"')) {
        Some(inner) => inner.replace("\\\"", "\"").replace("\\\\", "\\"),
        None => name.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_diff_of_git_is_read_file_by_file() {
        let unified = "diff --git a/src/a.rs b/src/a.rs\nindex 1..2 100644\n--- a/src/a.rs\n+++ b/src/a.rs\n\
                       @@ -1,2 +1,2 @@\n one\n-diff --git old\n+diff --git new\n\
                       diff --git a/new file.txt b/new file.txt\nnew file mode 100644\n--- /dev/null\n+++ b/new file.txt\t\n\
                       @@ -0,0 +1 @@\n+x\n\
                       diff --git a/gone.txt b/gone.txt\ndeleted file mode 100644\n--- a/gone.txt\n+++ /dev/null\n\
                       @@ -1 +0,0 @@\n-x\n\
                       diff --git a/a.png b/a.png\nindex 1..2 100644\nBinary files a/a.png and b/a.png differ\n\
                       diff --git a/old.rs b/new.rs\nsimilarity index 100%\nrename from old.rs\nrename to new.rs\n";
        let files = read(unified);
        let seen: Vec<_> = files
            .iter()
            .map(|file| {
                (file.verb, file.diff.path.as_str(), file.diff.added, file.diff.removed, file.is_binary)
            })
            .collect();
        let expected = [
            ("Edit", "src/a.rs", 1, 1, false),
            ("New", "new file.txt", 1, 0, false),
            ("Deleted", "gone.txt", 0, 1, false),
            ("Edit", "a.png", 0, 0, true),
            ("Moved", "old.rs → new.rs", 0, 0, false),
        ];
        assert_eq!(seen, expected);
        let expected = FileCount { changed: 3, created: 1, deleted: 1, lines_added: 2, lines_removed: 2 };
        assert_eq!(Before::default().count(unified), expected);
        assert_eq!(Before::of(unified).count(unified), FileCount::default());
    }

    /// 2A10: only what is different from the beginning is the work of the session.
    #[test]
    fn what_lay_there_before_is_not_counted() {
        let edit = |name: &str, lines: &str| {
            format!("diff --git a/{name} b/{name}\n--- a/{name}\n+++ b/{name}\n@@ -1 +1,9 @@\n{lines}")
        };
        let new = |name: &str, lines: &str| {
            format!(
                "diff --git a/{name} b/{name}\nnew file mode 100644\n--- /dev/null\n+++ b/{name}\n@@ -0,0 +1 @@\n{lines}"
            )
        };
        let (theirs, notes) = (edit("a.rs", "-one\n+two\n"), new("notes.md", "+one\n"));
        let mut before = Before::of(&(theirs.clone() + &notes));
        let counts = |changed, created, lines_added, lines_removed| FileCount {
            changed,
            created,
            deleted: 0,
            lines_added,
            lines_removed,
        };
        let ours = edit("b.rs", "-x\n+y\n+z\n");
        assert_eq!(before.count(&(theirs.clone() + &ours + &notes)), counts(1, 0, 2, 1));
        // More in a file of theirs, and in one that Git doesn't know.
        let more = edit("a.rs", "-one\n+two\n+three\n") + &new("notes.md", "+one\n+two\n");
        assert_eq!(before.count(&more), counts(2, 0, 2, 0));
        assert_eq!(before.count(&(theirs + &notes)), counts(0, 0, 0, 0), "it is back");
        // After a commit all in it is new work.
        assert_eq!(before.count(""), counts(0, 0, 0, 0));
        assert_eq!(before.count(&edit("a.rs", "-two\n+one\n")), counts(1, 0, 1, 1));
        let mut before = Before::of(&notes);
        before.forget(|path| path == "notes.md");
        assert_eq!(before.count(&notes), counts(0, 1, 1, 0), "the session wrote it");
    }

    #[test]
    fn a_file_with_secrets_is_named_and_stays_closed() {
        let of = |name: &str| {
            let head =
                format!("diff --git a/{name} b/{name}\nnew file mode 100644\n--- /dev/null\n+++ b/{name}\n");
            read(&format!("{head}@@ -0,0 +1 @@\n+TOKEN=abc\n")).remove(0)
        };
        for name in
            [".env", "web/.env.local", ".envrc", "deploy/server.pem", "id_ed25519", "config/secrets.yml"]
        {
            let file = of(name);
            assert_eq!((file.verb, &*file.diff.path, file.is_private), ("New", name, true));
            assert_eq!((file.diff.added, file.diff.hunks.len()), (0, 0), "{name}");
        }
        for name in [".env.example", "id_ed25519.pub", "src/secrets.rs", "keys.md", "environment.ts"] {
            assert_eq!((of(name).is_private, of(name).diff.added), (false, 1), "{name}");
        }
    }

    #[test]
    fn what_was_asked_for() {
        let cases = [
            ("", Some(Since::Commit)),
            ("commit", Some(Since::Commit)),
            ("branch", Some(Since::Branch)),
            ("turn", Some(Since::Turn(None))),
            ("turn 3", Some(Since::Turn(Some(3)))),
            ("turn 0", None),
            ("main", None),
        ];
        for (words, since) in cases {
            assert_eq!(Since::read(words), since, "{words}");
        }
    }
}
