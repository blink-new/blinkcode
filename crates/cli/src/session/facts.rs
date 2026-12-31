//! What is true when a session starts: the date, the system and the state of the repository.

use std::{
    path::Path,
    process::Stdio,
    sync::{Arc, OnceLock},
    time::Duration,
};

use blinkcode_account::SECRET_VARIABLES;
use blinkcode_config::{Attribution, Config, Instructions};
use blinkcode_engine::Opening;
use tokio::process::Command;

use super::{Draft, Ground, skills};

/// A repository on a slow disk must not hold up the start.
const GIT_TIME: Duration = Duration::from_secs(1);
const GIT_LINES: usize = 20;
/// A subject line that is longer is no example to follow.
const SUBJECT: usize = 100;
const MADE_WITH: &str = "Made with Blink Code (https://github.com/blink-new/blinkcode)";

/// What the conversation begins with. The state of the repository comes when it is known.
pub fn add(ground: &Ground<'_>, draft: &mut Draft) {
    // A bare run reads none on purpose, so there is nothing to say about them.
    if !ground.cli.bare {
        ground.instructions.problems().into_iter().for_each(|text| ground.notes.add(text));
    }
    draft.options.opening = Some(Beginning::of(ground).text(&ground.instructions, &ground.config));
    let (folder, attribution) = (ground.cwd.clone(), ground.config.settings().attribution.clone());
    let list = skills::later(ground);
    draft.options.opening_rest = Some(Box::pin(async move {
        let (repository, list) = tokio::join!(repository(&folder, &attribution), list);
        let parts: Vec<String> = [repository, list].into_iter().flatten().collect();
        (!parts.is_empty()).then(|| parts.join("\n\n"))
    }));
}

fn opening(cwd: &Path, attended: bool) -> Opening {
    Opening {
        date: today(),
        cwd: cwd.display().to_string(),
        system: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        shell: std::env::var("SHELL").unwrap_or_default(),
        attended,
        ..Opening::default()
    }
}

/// What a conversation begins with, and begins with again after a summary.
pub struct Beginning {
    pub opening: Opening,
    /// The names of all skills. They stay as they were at the start of the session, so that
    /// everything after them stays in the provider's cache. Empty until the window is known.
    pub skills: Arc<OnceLock<String>>,
}

impl Beginning {
    pub fn of(ground: &Ground<'_>) -> Self {
        let mut opening = opening(&ground.cwd, ground.attended);
        opening.added_folders = ground.roots[2..].iter().map(|root| root.display().to_string()).collect();
        Self { opening, skills: Arc::clone(&ground.skills) }
    }

    pub fn text(&self, instructions: &Instructions, config: &Config) -> String {
        Opening {
            date: today(),
            more: vec![
                instructions.prompt(),
                within("notes", &config.memory_prompt()),
                self.skills.get().map(|list| skills::shown(list)).unwrap_or_default(),
            ],
            ..self.opening.clone()
        }
        .text()
    }
}

pub fn within(mark: &str, text: &str) -> String {
    match text.trim() {
        "" => String::new(),
        text => format!("<{mark}>\n{text}\n</{mark}>"),
    }
}

pub fn today() -> String {
    jiff::ZonedDateTime::now().date().to_string()
}

/// What the model knows of the repository: its state, how its commits are written, and the line
/// about us, unless the person took it away. `None` outside a repository.
pub async fn repository(cwd: &Path, attribution: &Attribution) -> Option<String> {
    let (state, commits) = tokio::join!(git(cwd), latest_commits(cwd));
    let mut text = format!("Git: {}", state?);
    if let Some(commits) = commits {
        text.push_str(&format!("\nLatest commits, as an example of how to write one:\n{commits}"));
    }
    let own = |line: &Option<String>| line.as_deref().unwrap_or(MADE_WITH).trim().to_owned();
    let (commit, pull_request) = (own(&attribution.commit), own(&attribution.pull_request));
    let end = |what: &str, line: &str| format!("\nEnd {what} with this line: {line}");
    if commit == pull_request && !commit.is_empty() {
        text.push_str(&end("commit messages and pull requests", &commit));
    } else {
        for (what, line) in [("commit messages", commit), ("pull requests", pull_request)] {
            if !line.is_empty() {
                text.push_str(&end(what, &line));
            }
        }
    }
    Some(text)
}

async fn latest_commits(cwd: &Path) -> Option<String> {
    // Checking signatures would start a program the repository names.
    let log = ["log", "--no-show-signature", "--no-merges", "--format=%s", "-n", "5"];
    let subjects = run_git(cwd, &log).await?;
    let lines: Vec<String> = subjects
        .lines()
        .map(|line| format!("- {}", line.chars().take(SUBJECT).collect::<String>()))
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// The branch and the changed files, cut short. `None` outside a repository. It can take as long
/// as [`GIT_TIME`], so nothing waits for it before the first prompt.
pub async fn git(cwd: &Path) -> Option<String> {
    let filters = ["config", "--show-scope", "--name-only", "--get-regexp", r"^filter\..*\.(clean|process)$"];
    let filters = run_git(cwd, &filters).await.unwrap_or_default();
    if filters.lines().any(|line| line.starts_with("local") || line.starts_with("worktree")) {
        // `git status` would run them, and they came with the folder.
        let branch = run_git(cwd, &["symbolic-ref", "--short", "HEAD"]).await?;
        return Some(format!("branch {}", branch.trim()));
    }
    let status = ["status", "--porcelain=v1", "--branch", "--ignore-submodules=all"];
    run_git(cwd, &status).await.map(|status| shorten(&status))
}

/// The configuration of a repository can name programs to run. None of them may run just
/// because a folder was opened.
async fn run_git(cwd: &Path, arguments: &[&str]) -> Option<String> {
    let mut command = Command::new("git");
    command
        .args(["-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null", "--no-optional-locks"])
        .args(arguments)
        .current_dir(cwd)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    for name in SECRET_VARIABLES {
        command.env_remove(name);
    }
    let output = tokio::time::timeout(GIT_TIME, command.output()).await.ok()?.ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

fn shorten(status: &str) -> String {
    let mut lines = status.lines();
    let branch = lines.next().unwrap_or_default().trim_start_matches("## ");
    let changed: Vec<&str> = lines.collect();
    if changed.is_empty() {
        return format!("branch {branch}, nothing changed");
    }
    let mut text =
        format!("branch {branch}, changed:\n{}", changed[..changed.len().min(GIT_LINES)].join("\n"));
    if changed.len() > GIT_LINES {
        text.push_str(&format!("\n… and {} more", changed.len() - GIT_LINES));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_status_is_cut() {
        assert_eq!(shorten("## main...origin/main\n"), "branch main...origin/main, nothing changed");
        let many: String = (0..50).map(|n| format!(" M file{n}\n")).collect();
        let text = shorten(&format!("## main\n{many}"));
        assert!(text.starts_with("branch main, changed:\n M file0\n") && text.ends_with("… and 30 more"));
    }
    #[cfg(unix)]
    #[tokio::test]
    async fn opening_a_folder_runs_nothing_that_came_with_it() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        let set_up = "git init -q -b work . && echo one > a.txt && git add a.txt && echo '* filter=x' > .gitattributes \
                      && git config filter.x.clean 'touch ran; cat' && sleep 0.01 && echo two > a.txt";
        let done = std::process::Command::new("sh").args(["-c", set_up]).current_dir(root).status().unwrap();
        assert!(done.success());
        assert_eq!(git(root).await.as_deref(), Some("branch work"));
        assert!(!root.join("ran").exists());
        let unset = ["config", "--remove-section", "filter.x"];
        std::process::Command::new("git").args(unset).current_dir(root).status().unwrap();
        let status = git(root).await.unwrap();
        assert!(status.contains("No commits yet on work") && status.contains("AM a.txt"), "{status}");
    }
}
