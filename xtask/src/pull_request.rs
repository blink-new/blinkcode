//! What a pull request may not bring: lines in `CHANGELOG.md` itself, and a path that names whose
//! computer it was written on.

use std::{collections::BTreeSet, path::Path, process::Command};

use anyhow::{Context, ensure};

/// Names that stand for nobody, on any system.
const NOBODY: [&str; 14] = [
    "agent",
    "default",
    "dev",
    "linuxbrew",
    "me",
    "name",
    "node",
    "public",
    "runner",
    "runneradmin",
    "shared",
    "tester",
    "user",
    "you",
];

/// `base` is what the pull request would change, and `messages` those of its commits.
pub fn check(root: &Path, base: &str, messages: &str) -> anyhow::Result<Vec<String>> {
    let diff = git(root, &["diff", "--no-color", "--no-ext-diff", "--no-renames", "-U0", base, "HEAD"])?;
    let there = git(root, &["grep", "-hIE", "(/|\\\\)(Users|home)(/|\\\\)", base, "--"])?;
    Ok(mistakes(&diff, messages, &names_in(&there).map(str::to_lowercase).collect()))
}

fn git(root: &Path, args: &[&str]) -> anyhow::Result<String> {
    let done = Command::new("git").current_dir(root).args(args).output().context("Git can't be started")?;
    let said = String::from_utf8_lossy(&done.stderr);
    ensure!(done.status.success(), "git {}: {said}", args.join(" "));
    Ok(String::from_utf8_lossy(&done.stdout).into_owned())
}

fn mistakes(diff: &str, messages: &str, known: &BTreeSet<String>) -> Vec<String> {
    let is_somebody = |text: &str| {
        names_in(text).map(str::to_lowercase).any(|name| !known.contains(&name) && !NOBODY.contains(&&*name))
    };
    let mut found = Vec::new();
    // The log is public as well, so the path itself is never repeated.
    let instead = "names a folder of somebody's computer. Write /home/dev in place of it, or ~";
    if messages.lines().any(is_somebody) {
        found.push(format!(
            "The message of a commit {instead}. `git commit --amend` or `git rebase` changes it."
        ));
    }
    let (mut file, mut number) = ("", 0);
    let (mut new, mut old, mut is_release) = (0, 0, false);
    // Lines of the head of a file look like changes: `--- a/file` and `+++ b/file`.
    let mut is_head = false;
    for line in diff.lines() {
        if line.starts_with("diff --git ") {
            is_head = true;
        } else if is_head && let Some(name) = line.strip_prefix("+++ ") {
            file = name.strip_prefix("b/").unwrap_or(name);
        }
        if let Some(place) = line.strip_prefix("@@ ") {
            is_head = false;
            number = place.split_once('+').map_or(0, |(_, rest)| {
                rest.split([',', ' ']).next().and_then(|at| at.parse::<usize>().ok()).unwrap_or(0)
            });
        } else if !is_head && let Some(text) = line.strip_prefix('+') {
            if is_somebody(text) {
                found.push(format!("{file}:{number} {instead}."));
            }
            new += usize::from(file == "CHANGELOG.md" && text.starts_with("- "));
            is_release |= file == "Cargo.toml" && text.starts_with("version = ");
            number += 1;
        } else if !is_head && let Some(text) = line.strip_prefix('-') {
            old += usize::from(file == "CHANGELOG.md" && text.starts_with("- "));
        }
    }
    // As many as before is somebody who corrects a line.
    if new > old && !is_release {
        found.push(
            "CHANGELOG.md has new lines. Please put them into a file of their own in changes/. \
             changes/README.md says how."
                .into(),
        );
    }
    found
}

/// The names behind `/home/`, `/Users/` and `\Users\`.
fn names_in(text: &str) -> impl Iterator<Item = &str> {
    let places = ["/home/", "/Users/", "\\Users\\", "\\\\Users\\\\"];
    places.into_iter().flat_map(move |place| {
        text.match_indices(place).filter_map(move |(at, _)| {
            // `example.com/home/page` is an address and no folder.
            let before = text[..at].chars().next_back();
            if place.starts_with('/') && before.is_some_and(|sign| sign.is_alphanumeric()) {
                return None;
            }
            let rest = &text[at + place.len()..];
            let end = rest.find(|sign: char| !sign.is_alphanumeric() && !"._-~".contains(sign));
            let name = rest[..end.unwrap_or(rest.len())].trim_end_matches('.');
            (!name.is_empty()).then_some(name)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diff(file: &str, lines: &str) -> String {
        format!(
            "diff --git a/{file} b/{file}\nindex 1..2 100644\n--- a/{file}\n+++ b/{file}\n@@ -3 +7,2 @@ fn a\n{lines}"
        )
    }

    fn found(diff: &str, messages: &str) -> Vec<String> {
        mistakes(diff, messages, &["mina".to_owned()].into())
    }

    // Written in two parts, or this file would be refused by its own rule.
    fn somebody(place: &str) -> String {
        format!("{place}zacharias")
    }

    #[test]
    fn a_path_of_somebody_is_refused_and_not_repeated() {
        for place in ["/Users/", "/home/", "C:\\Users\\", "C:\\\\Users\\\\", "C:/Users/", "file:///Users/"] {
            let path = somebody(place);
            let said = found(&diff("src/a.rs", &format!("+fine\n+see {path}/code/a.rs\n")), "");
            assert!(said.len() == 1 && said[0].starts_with("src/a.rs:8 names"), "{place}: {said:?}");
            assert!(!said[0].contains("zacharias"));
            let said = found("", &format!("Merge\n\nin {path}/code\n"));
            assert!(said.len() == 1 && said[0].starts_with("The message"), "{place}: {said:?}");
        }
    }

    #[test]
    fn what_stands_for_nobody_is_fine() {
        for text in [
            "/home/mina/shop",
            "/Users/Mina",
            "/home/dev",
            "C:\\Users\\runneradmin",
            "/Users/<name>/",
            "/home/$USER",
            "https://example.com/home/welcome",
            "/home/",
            "~/code",
        ] {
            assert_eq!(found(&diff("a.md", &format!("+{text}\n")), text), [""; 0], "{text}");
        }
        // Whoever takes one away does what we want.
        assert_eq!(found(&diff("a.md", &format!("-{}\n", somebody("/home/"))), ""), [""; 0]);
    }

    #[test]
    fn only_a_release_and_a_correction_write_into_the_changelog() {
        let new = diff("CHANGELOG.md", "+- A line.\n");
        assert!(found(&new, "")[0].contains("changes/README.md"));
        assert_eq!(found(&diff("CHANGELOG.md", "-- A lien.\n+- A line.\n"), ""), [""; 0]);
        let release = diff("Cargo.toml", "-version = \"0.1.2\"\n+version = \"0.1.3\"\n");
        assert_eq!(found(&format!("{new}{release}"), ""), [""; 0]);
        assert_eq!(found(&diff("changes/a.md", "+- A line.\n"), ""), [""; 0]);
    }
}
