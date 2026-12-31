//! What is new since the version that ran here last, said once, and the changelog behind it.

use std::{fs, path::Path};

/// The one of this version, as it was released.
const CHANGELOG: &str = include_str!("../../../../CHANGELOG.md");
const NOW: &str = env!("CARGO_PKG_VERSION");
/// `/changelog` begins with the newest, and nobody reads on for longer.
const VERSIONS: usize = 5;

/// `14 new things, 31 repairs`, at the first start of a new version. Whoever is here for the first time has
/// nothing to compare it with.
pub fn once(data: &Path) -> Option<String> {
    let file = data.join("version");
    let before = fs::read_to_string(&file).ok().map(|text| text.trim().to_owned());
    if before.as_deref() == Some(NOW) {
        return None;
    }
    // Versions up to 0.1.2 left no such file, but whoever used one has written prompts.
    let was_here = before.is_some() || data.join("history.jsonl").exists();
    // Said again next time when it can't be kept, which is better than never.
    let _ = fs::write(&file, NOW);
    was_here.then(|| said(&since(before.as_deref(), CHANGELOG)))?
}

/// For `/changelog`, in Markdown.
pub fn all() -> String {
    let newest: Vec<String> =
        versions(CHANGELOG).take(VERSIONS).map(|(name, text)| format!("## {name}\n{text}")).collect();
    newest.join("\n")
}

/// Each version with its part, the newest first. What isn't released yet has no number and is left out.
fn versions(changelog: &str) -> impl Iterator<Item = (&str, &str)> {
    let parts = changelog.split("\n## [").skip(1);
    parts
        .filter_map(|part| part.split_once(']'))
        .filter(|(name, _)| *name != "Unreleased")
        .map(|(name, rest)| (name, rest.split_once('\n').map_or("", |(_, text)| text)))
}

/// What came after `before`, or with this version alone.
fn since<'a>(before: Option<&'a str>, changelog: &'a str) -> Vec<&'a str> {
    let all: Vec<_> = versions(changelog).skip_while(|(name, _)| *name != NOW).collect();
    let end = match before {
        // A version that isn't in the list was newer, or never released.
        Some(before) => all.iter().position(|(name, _)| *name == before).unwrap_or(0),
        None => 1,
    };
    all.into_iter().take(end).map(|(_, text)| text).collect()
}

fn said(parts: &[&str]) -> Option<String> {
    let (mut new, mut repairs) = (0, 0);
    for part in parts {
        for section in part.split("\n### ").map(|section| section.trim_start_matches("### ")) {
            let count = section.lines().filter(|line| line.starts_with("- ")).count();
            match section.lines().next().map(str::trim) {
                Some("Added" | "Changed") => new += count,
                Some("Fixed" | "Security") => repairs += count,
                _ => {}
            }
        }
    }
    let one = |count: usize, one: &str, many: &str| {
        (count > 0).then(|| format!("{count} {}", if count == 1 { one } else { many }))
    };
    let said: Vec<_> = [one(new, "new thing", "new things"), one(repairs, "repair", "repairs")]
        .into_iter()
        .flatten()
        .collect();
    (!said.is_empty()).then(|| format!("Updated: {}", said.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_counts_what_came_since_the_last_start() {
        let old = "\n## [0.0.2] - x\n\n### Added\n\n- a\n- b\n\n### Fixed\n\n- c\n\n## [0.0.1] - x\n\n### Added\n\n- d\n";
        let text = format!(
            "# Changelog\n\n## [Unreleased]\n\n### Added\n\n- not yet\n\n## [{NOW}] - x\n\n### Security\n\n- e\n{old}"
        );
        let count = |before| said(&since(before, &text));
        assert_eq!(count(Some("0.0.2")).as_deref(), Some("Updated: 1 repair"));
        assert_eq!(count(Some("0.0.1")).as_deref(), Some("Updated: 2 new things, 2 repairs"));
        assert_eq!(count(None).as_deref(), Some("Updated: 1 repair"));
        assert_eq!(count(Some("9.9.9")), None);
        assert_eq!(count(Some(NOW)), None);
    }

    #[test]
    fn it_is_said_once_and_not_to_somebody_new() {
        let data = tempfile::tempdir().unwrap();
        assert_eq!(once(data.path()), None, "nothing was here before");
        fs::remove_file(data.path().join("version")).unwrap();
        fs::write(data.path().join("history.jsonl"), "").unwrap();
        let first = once(data.path());
        assert_eq!(first.is_some(), said(&since(None, CHANGELOG)).is_some());
        assert_eq!(once(data.path()), None, "once is enough");
        assert!(all().starts_with("## 0.") && !all().contains("Unreleased"));
    }
}
