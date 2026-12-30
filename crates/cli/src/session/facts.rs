//! What is true when a session starts: the date, the system and the state of the repository.

use std::{path::Path, process::Stdio, time::Duration};

use blinkcode_account::SECRET_VARIABLES;
use blinkcode_engine::Opening;
use tokio::process::Command;

/// A repository on a slow disk must not hold up the start.
const GIT_TIME: Duration = Duration::from_secs(1);
const GIT_LINES: usize = 20;

pub fn opening(cwd: &Path, attended: bool) -> Opening {
    Opening {
        date: jiff::ZonedDateTime::now().date().to_string(),
        cwd: cwd.display().to_string(),
        system: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        shell: std::env::var("SHELL").unwrap_or_default(),
        attended,
        ..Opening::default()
    }
}

/// The branch and the changed files, cut short. `None` outside a repository. It can take as long
/// as [`GIT_TIME`], so nothing waits for it before the first prompt.
pub async fn git(cwd: &Path) -> Option<String> {
    if brings_filters(cwd).await {
        // `git status` would run them, and they came with the folder.
        let branch = run_git(cwd, &["symbolic-ref", "--short", "HEAD"], GIT_TIME).await?;
        return Some(format!("branch {}", branch.trim()));
    }
    let status = ["status", "--porcelain=v1", "--branch", "--ignore-submodules=all"];
    run_git(cwd, &status, GIT_TIME).await.map(|status| shorten(&status))
}

/// Whether the repository's own configuration names programs that Git runs on its files.
pub async fn brings_filters(cwd: &Path) -> bool {
    let filters = ["config", "--show-scope", "--name-only", "--get-regexp", r"^filter\..*\.(clean|process)$"];
    let filters = run_git(cwd, &filters, GIT_TIME).await.unwrap_or_default();
    filters.lines().any(|line| line.starts_with("local") || line.starts_with("worktree"))
}

/// The configuration of a repository can name programs to run. None of them may run just
/// because a folder was opened.
pub async fn run_git(cwd: &Path, arguments: &[&str], time: Duration) -> Option<String> {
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
    let output = tokio::time::timeout(time, command.output()).await.ok()?.ok()?;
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
