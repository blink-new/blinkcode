//! `/init`: a first `AGENTS.md`, or a better one. The model writes it. What can be read without a
//! model, such as the commands of a `package.json`, it is given, so that it doesn't guess them.

use std::{collections::BTreeSet, fs, path::Path};

use blinkcode_config::Config;
use blinkcode_engine::SkillText;
use serde_json::Value;

pub const NAME: &str = "init";
/// A file that is larger is no list of commands.
const LARGEST: u64 = 512 * 1024;
const MOST: usize = 40;

pub fn text(config: &Config, wishes: &str) -> SkillText {
    let root = &config.project().root;
    let there = ["AGENTS.md", "CLAUDE.md"].into_iter().find(|name| root.join(name).is_file());
    let present = match there {
        Some(name) => format!(
            "The project has {name} already. Improve it: keep what is right and the person's own words, correct what no longer holds, and add what is missing."
        ),
        None => "There is none yet.".to_owned(),
    };
    let write = match there {
        Some(name) => format!(
            "Read {name} and change it with Edit, one part at a time, so that the person sees each change before it is made. If nothing needs to change, change nothing."
        ),
        None => format!("Write it to {} with Write.", root.join("AGENTS.md").display()),
    };
    let facts = facts(root);
    let facts =
        if facts.is_empty() { "Nothing: no file that this program knows.".into() } else { facts.join("\n") };
    let wishes = wishes.trim();
    let wishes = if wishes.is_empty() { String::new() } else { format!("\nThe person adds: {wishes}") };
    let text = include_str!("init.md")
        .replace("{{present}}", &present)
        .replace("{{write}}", &write)
        .replace("{{wishes}}", &wishes)
        // Last, because these are words from files.
        .replace("{{facts}}", &facts);
    // The tag tells the screen that these aren't the person's words.
    SkillText { text: format!("<skill name=\"{NAME}\">\n{text}</skill>"), ..SkillText::default() }
}

/// One line for each thing the files of the project say.
fn facts(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let read = |name: &str| {
        let path = root.join(name);
        let is_small = fs::metadata(&path).is_ok_and(|file| file.is_file() && file.len() <= LARGEST);
        is_small.then(|| fs::read_to_string(&path).ok()).flatten()
    };
    let has = |name: &str| root.join(name).exists();
    if let Some(package) = read("package.json").and_then(|text| serde_json::from_str::<Value>(&text).ok()) {
        let locks =
            [("pnpm-lock.yaml", "pnpm"), ("yarn.lock", "yarn"), ("bun.lock", "bun"), ("bun.lockb", "bun")];
        let manager = locks.into_iter().find(|(lock, _)| has(lock)).map_or("npm", |(_, name)| name);
        let scripts = package["scripts"].as_object().into_iter().flatten().take(MOST);
        out.extend(scripts.map(|(name, line)| {
            format!("- package.json: `{manager} run {name}` runs `{}`", one_line(line.as_str().unwrap_or("")))
        }));
    }
    if let Some(cargo) = read("Cargo.toml") {
        let kind = if cargo.contains("[workspace]") { "a workspace" } else { "one crate" };
        out.push(format!("- Cargo.toml: {kind}, so `cargo build` and `cargo test`"));
    }
    for (name, says) in [
        ("go.mod", "a Go module, so `go build ./...` and `go test ./...`"),
        ("pom.xml", "Maven"),
        ("build.gradle", "Gradle"),
        ("build.gradle.kts", "Gradle"),
        ("tox.ini", "tests with tox"),
        ("pytest.ini", "tests with pytest"),
    ] {
        out.extend(has(name).then(|| format!("- {name}: {says}")));
    }
    if let Some(python) = read("pyproject.toml") {
        let tools: BTreeSet<&str> = python
            .lines()
            .filter_map(|line| line.trim().strip_prefix("[tool.")?.split([']', '.']).next())
            .collect();
        out.push(format!("- pyproject.toml: Python, with settings for {}", one_line(&listed(tools))));
    }
    for name in ["Makefile", "makefile", "justfile", "Justfile"] {
        let Some(text) = read(name) else { continue };
        let program = if name.to_lowercase() == "makefile" { "make" } else { "just" };
        let targets: Vec<&str> = text.lines().filter_map(target).take(MOST).collect();
        out.push(format!("- {name}: `{program}` with {}", one_line(&listed(targets))));
        // On some disks both names are one file.
        break;
    }
    let mut checks: Vec<String> = fs::read_dir(root.join(".github/workflows"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .take(MOST)
        .collect();
    checks.sort();
    if !checks.is_empty() {
        out.push(format!(
            "- .github/workflows: {}, which show what is checked",
            one_line(&checks.join(", "))
        ));
    }
    let more =
        ["README.md", "CONTRIBUTING.md", ".editorconfig", ".cursorrules", ".github/copilot-instructions.md"];
    out.extend(more.into_iter().filter(|name| has(name)).map(|name| format!("- {name} is there")));
    out
}

/// `test` of a line `test: build`. Variables and patterns are none.
fn target(line: &str) -> Option<&str> {
    let (name, rest) = line.split_once(':')?;
    let fits = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    (!name.is_empty() && name.chars().all(fits) && !rest.starts_with('=')).then_some(name)
}

fn listed<'a>(names: impl IntoIterator<Item = &'a str>) -> String {
    let names: Vec<&str> = names.into_iter().collect();
    if names.is_empty() { "nothing named".into() } else { names.join(", ") }
}

/// Words of a file, short and without what could end the line.
fn one_line(text: &str) -> String {
    text.chars().filter(|c| !c.is_control() && *c != '`').take(200).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_read_and_not_guessed() {
        let folder = tempfile::tempdir().unwrap();
        let put = |name: &str, text: &str| fs::write(folder.path().join(name), text).unwrap();
        put("package.json", "{\"scripts\": {\"test\": \"vitest run\\u001b[2J\"}}");
        put("pnpm-lock.yaml", "");
        put("Makefile", "CC := gcc\nbuild: x\n\tcc x.c\n%.o: %.c\n.PHONY: build\nlint:\n");
        let found = facts(folder.path());
        assert_eq!(found[0], "- package.json: `pnpm run test` runs `vitest run[2J`");
        assert_eq!(found[1], "- Makefile: `make` with build, lint");
    }
}
