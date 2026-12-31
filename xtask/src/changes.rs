//! The lines of the changelog wait in `changes/`, one file for each change, so that two pull
//! requests never write in the same place. A release joins them.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, bail, ensure};

/// In the order in which they stand in a release.
const SECTIONS: [&str; 5] = ["Security", "Added", "Changed", "Removed", "Fixed"];
const NEXT: &str = "## [Unreleased]\n";

/// The lines of each section, by its place in [`SECTIONS`].
type Lines = BTreeMap<usize, Vec<String>>;

/// Reads all files and says what is wrong with them. Gives them back for whoever removes them.
pub fn read(root: &Path) -> anyhow::Result<(Vec<PathBuf>, Lines)> {
    let folder = root.join("changes");
    let mut files = Vec::new();
    for entry in fs::read_dir(&folder).with_context(|| format!("{} can't be read", folder.display()))? {
        let file = entry?.path();
        if file.file_name().is_some_and(|name| name != "README.md") {
            files.push(file);
        }
    }
    files.sort();
    let mut all = Lines::new();
    let mut mistakes = Vec::new();
    for file in &files {
        let name = file.strip_prefix(root).unwrap_or(file).display().to_string();
        let text = fs::read_to_string(file).with_context(|| format!("{name} can't be read"))?;
        match lines_of(&text) {
            Ok(lines) => lines.into_iter().for_each(|(at, lines)| all.entry(at).or_default().extend(lines)),
            Err(why) => mistakes.push(format!("{name}: {why}")),
        }
    }
    ensure!(mistakes.is_empty(), "{}\nchanges/README.md says how such a file looks.", mistakes.join("\n"));
    Ok((files, all))
}

fn lines_of(text: &str) -> anyhow::Result<Lines> {
    let mut found = Lines::new();
    let mut section = None;
    for (at, line) in text.lines().map(str::trim_end).enumerate() {
        let number = at + 1;
        if let Some(name) = line.strip_prefix("### ") {
            let known = SECTIONS.iter().position(|section| *section == name);
            let known = known.with_context(|| format!("line {number}: \"{name}\" is no section"))?;
            section = Some(known);
        } else if line.starts_with("- ") {
            let section = section.with_context(|| format!("line {number} stands before any section"))?;
            found.entry(section).or_default().push(line.to_owned());
        } else if !line.is_empty() {
            bail!("line {number} begins neither with \"### \" nor with \"- \"");
        }
    }
    ensure!(!found.is_empty(), "there is no line in it");
    Ok(found)
}

/// Joins the files into the changelog as this version, sets the version, and removes the files.
pub fn release(root: &Path, version: &str, date: &str) -> anyhow::Result<()> {
    let is_number = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    ensure!(
        version.split('.').count() == 3 && version.split('.').all(is_number),
        "\"{version}\" is no version such as 0.1.3"
    );
    let day: Vec<_> = date.split('-').collect();
    ensure!(
        day.iter().map(|part| part.len()).eq([4, 2, 2]) && day.iter().all(|part| is_number(part)),
        "\"{date}\" is no day such as 2027-01-01"
    );
    let (files, lines) = read(root)?;
    ensure!(!files.is_empty(), "There is nothing in changes/ to release.");
    let (changelog, manifest) = (root.join("CHANGELOG.md"), root.join("Cargo.toml"));
    let joined = join(&fs::read_to_string(&changelog)?, version, date, &lines)?;
    let set = set_version(&fs::read_to_string(&manifest)?, version)?;
    fs::write(&changelog, joined)?;
    fs::write(&manifest, set)?;
    for file in files {
        fs::remove_file(&file).with_context(|| format!("{} can't be removed", file.display()))?;
    }
    Ok(())
}

fn join(changelog: &str, version: &str, date: &str, lines: &Lines) -> anyhow::Result<String> {
    ensure!(
        !changelog.contains(&format!("## [{version}]")),
        "CHANGELOG.md has a section for {version} already."
    );
    let (before, after) =
        changelog.split_once(NEXT).context("CHANGELOG.md has no line \"## [Unreleased]\"")?;
    ensure!(
        after.trim_start().starts_with("## [") || after.trim().is_empty(),
        "CHANGELOG.md has lines under \"## [Unreleased]\". They belong into a file in changes/."
    );
    let sections: String = lines
        .iter()
        .map(|(at, lines)| format!("\n### {}\n\n{}\n", SECTIONS[*at], lines.join("\n")))
        .collect();
    Ok(format!("{before}{NEXT}\n## [{version}] - {date}\n{sections}{after}"))
}

/// The first `version` of the manifest is that of the workspace.
fn set_version(manifest: &str, version: &str) -> anyhow::Result<String> {
    let old = manifest.lines().find(|line| line.starts_with("version = \""));
    let old = old.context("Cargo.toml has no version")?;
    Ok(manifest.replacen(old, &format!("version = \"{version}\""), 1))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a test may panic")]

    use super::*;

    const CHANGELOG: &str =
        "# Changelog\n\n## [Unreleased]\n\n## [0.1.2] - 2026-12-31\n\n### Fixed\n\n- Old.\n";

    fn project(changes: &[(&str, &str)]) -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("changes")).unwrap();
        fs::write(root.path().join("CHANGELOG.md"), CHANGELOG).unwrap();
        fs::write(root.path().join("Cargo.toml"), "[workspace.package]\nversion = \"0.1.2\"\n").unwrap();
        fs::write(root.path().join("changes/README.md"), "How it works.\n").unwrap();
        for (name, text) in changes {
            fs::write(root.path().join("changes").join(name), text).unwrap();
        }
        root
    }

    #[test]
    fn a_release_joins_the_files_and_removes_them() {
        let root = project(&[
            ("b.md", "### Fixed\n\n- B is right.\n\n### Added\n\n- B is new.\n"),
            ("a.md", "### Fixed\r\n\r\n- A is right.\r\n"),
        ]);
        release(root.path(), "0.1.3", "2027-01-01").unwrap();
        let read = |name: &str| fs::read_to_string(root.path().join(name)).unwrap();
        assert_eq!(
            read("CHANGELOG.md"),
            "# Changelog\n\n## [Unreleased]\n\n## [0.1.3] - 2027-01-01\n\n### Added\n\n- B is new.\n\n\
             ### Fixed\n\n- A is right.\n- B is right.\n\n## [0.1.2] - 2026-12-31\n\n### Fixed\n\n- Old.\n"
        );
        assert_eq!(read("Cargo.toml"), "[workspace.package]\nversion = \"0.1.3\"\n");
        let left: Vec<_> = fs::read_dir(root.path().join("changes")).unwrap().flatten().collect();
        assert_eq!(left.len(), 1, "only README.md stays");
        assert!(release(root.path(), "0.1.4", "2027-01-02").is_err(), "there is nothing to release");
    }

    /// Nothing is lost when a release can't be made.
    #[test]
    fn a_mistake_is_named_and_changes_nothing() {
        for (text, says) in [
            ("- No section.\n", "line 1 stands before any section"),
            ("### Repaired\n\n- A.\n", "\"Repaired\" is no section"),
            ("### Fixed\n\nA sentence.\n", "line 3 begins neither"),
            ("### Fixed\n", "there is no line in it"),
        ] {
            let root = project(&[("good.md", "### Fixed\n\n- A.\n"), ("bad.md", text)]);
            let error = release(root.path(), "0.1.3", "2027-01-01").unwrap_err().to_string();
            assert!(error.contains(says) && error.contains("bad.md"), "{error}");
            assert_eq!(fs::read_to_string(root.path().join("CHANGELOG.md")).unwrap(), CHANGELOG);
            assert!(root.path().join("changes/good.md").exists());
        }
        let root = project(&[("good.md", "### Fixed\n\n- A.\n")]);
        for version in ["0.1.2", "0.2", "v0.1.3"] {
            assert!(release(root.path(), version, "2027-01-01").is_err(), "{version}");
        }
        assert!(release(root.path(), "0.1.3", "today").is_err());
        assert!(root.path().join("changes/good.md").exists());
    }

    /// The files of this repository. The lint job runs the same check.
    #[test]
    fn our_own_files_can_be_released() {
        read(Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()).unwrap();
    }
}
