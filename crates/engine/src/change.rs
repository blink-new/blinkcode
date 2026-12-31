//! What a change is like, read from its diff: how large it is, and whether it touches what
//! decides if the work is good.

/// So many lines, added and removed together, are a small change.
const SMALL: usize = 30;

/// Folders whose files say what may run, or what is checked.
const FOLDERS: [&str; 12] = [
    ".agents",
    ".blinkcode",
    ".circleci",
    ".claude",
    ".cursor",
    ".git",
    ".github",
    ".gitlab",
    ".husky",
    ".vscode",
    "ci",
    "hooks",
];
/// Files that do.
const FILES: [&str; 28] = [
    ".gitlab-ci.yml",
    ".pre-commit-config.yaml",
    "agents.md",
    "azure-pipelines.yml",
    "build.gradle",
    "build.gradle.kts",
    "build.rs",
    "cargo.toml",
    "claude.md",
    "cmakelists.txt",
    "conftest.py",
    "dockerfile",
    "gemini.md",
    "go.mod",
    "jenkinsfile",
    "justfile",
    "makefile",
    "meson.build",
    "noxfile.py",
    "package.json",
    "pom.xml",
    "pyproject.toml",
    "pytest.ini",
    "rakefile",
    "setup.cfg",
    "setup.py",
    "taskfile.yml",
    "tox.ini",
];
/// And beginnings of names, such as `jest.config.ts`.
const BEGINNINGS: [&str; 8] = [
    ".eslintrc",
    "babel.config",
    "eslint.config",
    "jest.config",
    "karma.conf",
    "playwright.config",
    "tsconfig",
    "vitest.config",
];

/// A few lines, all of them seen, in no file that rules or checks depend on. A test that lost a
/// line counts as such a file: it may pass for that reason.
pub(crate) fn is_small(diff: &str) -> bool {
    let files = read(diff);
    let lines: usize = files.iter().map(|file| file.added + file.removed).sum();
    let decides = |file: &File| decides_checks(&file.path) || (file.removed > 0 && is_test(&file.path));
    !files.is_empty() && lines <= SMALL && !diff.contains(NOT_SHOWN) && !files.iter().any(decides)
}

/// How a diff begins the line that names what it leaves out.
pub const NOT_SHOWN: &str = "Changed too, and not shown here: ";

#[derive(Debug, Default, PartialEq)]
struct File {
    path: String,
    added: usize,
    removed: usize,
}

/// The files of a unified diff. The numbers of a hunk say how long it is, so a line that only
/// looks like a head stays what it is.
fn read(diff: &str) -> Vec<File> {
    let mut files: Vec<File> = Vec::new();
    let (mut old, mut new) = (0usize, 0usize);
    for line in diff.lines() {
        if old + new > 0 {
            let Some(file) = files.last_mut() else { return files };
            match line.as_bytes().first() {
                Some(b'+') => (file.added, new) = (file.added + 1, new.saturating_sub(1)),
                Some(b'-') => (file.removed, old) = (file.removed + 1, old.saturating_sub(1)),
                Some(b'\\') => {}
                _ => (old, new) = (old.saturating_sub(1), new.saturating_sub(1)),
            }
        } else if let Some(path) = line.strip_prefix("--- ") {
            files.push(File { path: path.trim_start_matches("a/").to_owned(), ..File::default() });
        } else if let Some(hunk) = line.strip_prefix("@@ -") {
            let mut ranges = hunk.split(' ').map(|range| {
                let count = range.trim_start_matches('+').split_once(',').map_or("1", |(_, count)| count);
                count.parse().unwrap_or(0)
            });
            (old, new) = (ranges.next().unwrap_or(0), ranges.next().unwrap_or(0));
        }
    }
    files
}

fn decides_checks(path: &str) -> bool {
    let path = path.to_lowercase();
    let mut parts: Vec<&str> = path.split(['/', '\\']).collect();
    let name = parts.pop().unwrap_or_default();
    parts.iter().any(|folder| FOLDERS.contains(folder))
        || FILES.contains(&name)
        || BEGINNINGS.iter().any(|beginning| name.starts_with(beginning))
}

fn is_test(path: &str) -> bool {
    let words = path.to_lowercase();
    words.split(|c: char| !c.is_alphanumeric()).any(|word| ["test", "tests", "spec", "specs"].contains(&word))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diff(path: &str, removed: usize, added: usize) -> String {
        let (minus, plus) = ("-old\n".repeat(removed), "+new\n".repeat(added));
        format!("--- a/{path}\n+++ b/{path}\n@@ -1,{} +1,{} @@\n same\n{minus}{plus}", removed + 1, added + 1)
    }

    #[test]
    fn a_few_lines_of_ordinary_code_are_small() {
        assert!(is_small(&diff("src/price.rs", 1, 1)));
        assert!(is_small(&(diff("src/a.rs", 10, 10) + &diff("tests/a.rs", 0, 10))));
        assert!(!is_small(&(diff("src/a.rs", 10, 10) + &diff("src/b.rs", 1, 10))), "31 lines");
        assert!(!is_small(""));
        let hidden = diff("a.rs", 1, 1) + NOT_SHOWN + "logo.png\n";
        assert!(!is_small(&hidden), "somebody has to see it");
    }

    #[test]
    fn what_decides_about_the_checks_is_never_small() {
        for path in [
            ".github/workflows/ci.yml",
            "package.json",
            "web/tsconfig.build.json",
            "AGENTS.md",
            "a/Makefile",
            ".claude/settings.json",
            "vitest.config.ts",
            "crates/x/Cargo.toml",
        ] {
            assert!(!is_small(&diff(path, 0, 1)), "{path}");
        }
        for path in ["tests/price.rs", "src/price.test.ts", "spec/a_spec.rb", "price_test.go"] {
            assert!(is_small(&diff(path, 0, 5)), "{path}: a new test is fine");
            assert!(!is_small(&diff(path, 1, 0)), "{path}: a test that lost a line isn't");
        }
        assert!(is_small(&diff("src/latest.rs", 1, 1)), "it only sounds like a test");
    }

    #[test]
    fn a_line_that_looks_like_a_head_is_a_line() {
        let text = "--- a/q.sql\n+++ b/q.sql\n@@ -1,2 +1,1 @@\n--- drop it\n+++ keep it\n-x\n--- a/r.sql\n+++ b/r.sql\n@@ -1 +1 @@\n-a\n+b\n";
        assert_eq!(
            read(text),
            [
                File { path: "q.sql".into(), added: 1, removed: 2 },
                File { path: "r.sql".into(), added: 1, removed: 1 }
            ]
        );
    }
}
