//! What is true when a session starts: the date, the system and the state of the repository.

use std::{path::Path, process::Stdio, time::Duration};

use blinkcode_engine::Opening;
use tokio::process::Command;

/// A repository on a slow disk must not hold up the start.
const GIT_TIME: Duration = Duration::from_secs(1);
const GIT_LINES: usize = 20;

pub async fn opening(cwd: &Path, attended: bool) -> Opening {
    Opening {
        date: jiff::Zoned::now().date().to_string(),
        cwd: cwd.display().to_string(),
        system: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        shell: std::env::var("SHELL").unwrap_or_default(),
        git: git(cwd).await.unwrap_or_default(),
        attended,
        ..Opening::default()
    }
}

/// The branch and the changed files, cut short. `None` outside a repository.
async fn git(cwd: &Path) -> Option<String> {
    let mut command = Command::new("git");
    command
        // The configuration of a repository can name programs to run. None of them may run
        // just because a folder was opened.
        .args(["-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null", "--no-optional-locks"])
        .args(["status", "--porcelain=v1", "--branch"])
        .current_dir(cwd)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let output = tokio::time::timeout(GIT_TIME, command.output()).await.ok()?.ok()?;
    output.status.success().then(|| shorten(&String::from_utf8_lossy(&output.stdout)))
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
}
