//! The change a person wants reviewed: what isn't committed, a branch, a commit or a pull
//! request. Git and `gh` only read here, and nothing a repository brings along is run.

use std::{path::Path, process::Stdio, time::Duration};

use blinkcode_account::SECRET_VARIABLES;
use blinkcode_config::git;
use tokio::process::Command;

/// `gh` asks a server, and a large repository takes a while.
const PATIENCE: Duration = Duration::from_secs(60);
/// What a reviewer gets to read at once, in bytes. The rest it reads by itself.
const LONGEST: usize = 400_000;
/// A new file longer than this is only named.
const LONGEST_NEW: u64 = 100_000;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    Uncommitted,
    Against(String),
    Commit(String),
    PullRequest(String),
}

/// The text for the reviewer. `asked` is what stands behind `/review`: a branch, a commit,
/// `#12`, one of `--base`, `--commit` and `--pr`, and words for the reviewer.
pub async fn to_review(folder: &Path, asked: &str, is_trusted: bool) -> Result<String, String> {
    let git = Git { folder, is_trusted };
    if git.run(&["rev-parse", "--is-inside-work-tree"]).await.is_err() {
        return Err("There is nothing to review: this folder is not in a Git repository.".into());
    }
    let (target, words) = git.understand(asked).await?;
    let (task, change) = match &target {
        Target::Uncommitted => (String::new(), git.uncommitted(is_trusted).await?),
        Target::Against(base) => {
            let task =
                git.run(&["log", "--format=- %s", "--end-of-options", &format!("{base}..HEAD")]).await?;
            (task, git.diff(&["--end-of-options", &format!("{base}...HEAD")]).await?)
        }
        Target::Commit(commit) => {
            let task = git.run(&["show", "--no-patch", "--format=%B", "--end-of-options", commit]).await?;
            let change = ["show", "--format=", "--no-ext-diff", "--no-textconv", "--no-color", "-M"];
            (task, git.run(&[&change[..], &["--end-of-options", commit]].concat()).await?)
        }
        Target::PullRequest(number) => {
            let about = ["pr", "view", number, "--json", "title,body", "--jq", ".title + \"\\n\\n\" + .body"];
            (gh(folder, &about).await?, gh(folder, &["pr", "diff", number]).await?)
        }
    };
    if change.trim().is_empty() {
        return Err(match target {
            Target::Uncommitted => {
                "There is nothing to review: nothing changed since the last commit. `/review main` compares \
                 this branch with main."
                    .into()
            }
            Target::Against(base) => {
                format!("There is nothing to review: this branch has nothing that {base} doesn't have.")
            }
            Target::Commit(_) | Target::PullRequest(_) => {
                "There is nothing to review: it changes no file.".into()
            }
        });
    }
    let task = if task.trim().is_empty() {
        "Nobody said what it is for. Judge the change by itself."
    } else {
        task.trim()
    };
    let mut text =
        format!("<task>\n{}\n</task>\n\n<change>\n{}\n</change>\n", harmless(task), harmless(&cut(&change)));
    if !matches!(target, Target::Uncommitted | Target::Against(_)) {
        text.push_str("\nThe files in this folder may be of another version than the change.\n");
    }
    if !words.is_empty() {
        text.push_str(&format!("\nThe person adds: {words}\n"));
    }
    Ok(text)
}

struct Git<'a> {
    folder: &'a Path,
    is_trusted: bool,
}

impl Git<'_> {
    async fn run(&self, arguments: &[&str]) -> Result<String, String> {
        // Only a folder the person trusts may fetch what a partial clone lacks.
        let start = if self.is_trusted { git::careful } else { git::reading };
        let mut command = start(self.folder);
        command.args(["-c", "core.quotePath=false"]).args(arguments);
        output("git", command).await
    }

    async fn diff(&self, what: &[&str]) -> Result<String, String> {
        let plain = ["diff", "--no-ext-diff", "--no-textconv", "--no-color", "-M"];
        self.run(&[&plain[..], what].concat()).await
    }

    async fn is_commit(&self, name: &str) -> bool {
        let name = format!("{name}^{{commit}}");
        !name.starts_with('-')
            && self.run(&["rev-parse", "--verify", "--quiet", "--end-of-options", &name]).await.is_ok()
    }

    async fn understand(&self, asked: &str) -> Result<(Target, String), String> {
        let mut words = asked.split_whitespace();
        let first = words.next().unwrap_or_default();
        let option = ["--base", "--commit", "--pr"].contains(&first);
        let name = if option { words.next().unwrap_or_default() } else { first };
        let rest = words.collect::<Vec<_>>().join(" ");
        let number = name.strip_prefix('#').unwrap_or(name);
        let is_number = !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit());
        if first == "--pr" || (!option && (number != name && is_number || name.contains("/pull/"))) {
            if name.starts_with('-') || !(is_number || name.contains("/pull/")) {
                return Err(format!("{name:?} is no pull request. Write its number or its address."));
            }
            return Ok((Target::PullRequest(number.to_owned()), rest));
        }
        if option {
            if !self.is_commit(name).await {
                return Err(format!("There is no branch or commit {name:?} in this repository."));
            }
            let target = if first == "--base" { Target::Against } else { Target::Commit };
            return Ok((target(name.to_owned()), rest));
        }
        // One word that is a branch or a commit means it. Everything else is for the reviewer.
        if !name.is_empty() && self.is_commit(name).await {
            let is_hash = name.len() >= 7 && name.bytes().all(|byte| byte.is_ascii_hexdigit());
            let target = if is_hash { Target::Commit } else { Target::Against };
            return Ok((target(name.to_owned()), rest));
        }
        Ok((Target::Uncommitted, asked.trim().to_owned()))
    }

    async fn uncommitted(&self, is_trusted: bool) -> Result<String, String> {
        let filters =
            ["config", "--show-scope", "--name-only", "--get-regexp", r"^filter\..*\.(clean|process)$"];
        let filters = self.run(&filters).await.unwrap_or_default();
        let brings_programs =
            filters.lines().any(|line| line.starts_with("local") || line.starts_with("worktree"));
        if brings_programs && !is_trusted {
            return Err("This repository names programs of its own that Git would run for this. Trust the folder first, \
                        or review a commit."
                .into());
        }
        // Before the first commit there is nothing to compare with but the empty tree.
        let mut change = if self.is_commit("HEAD").await {
            self.diff(&["HEAD"]).await?
        } else {
            self.diff(&["--cached"]).await?
        };
        let new = self.run(&["ls-files", "-z", "--others", "--exclude-standard", "--full-name"]).await?;
        let root = self.run(&["rev-parse", "--show-toplevel"]).await?;
        for name in new.split('\0').filter(|name| !name.is_empty()) {
            change.push_str(&new_file(&Path::new(root.trim_end()).join(name), name));
        }
        Ok(change)
    }
}

/// A file Git doesn't know yet, in the form of a difference.
fn new_file(path: &Path, name: &str) -> String {
    let head = format!("diff --git a/{name} b/{name}\nnew file\n--- /dev/null\n+++ b/{name}\n");
    let last = name.rsplit('/').next().unwrap_or(name).to_lowercase();
    let is_private = last.starts_with(".env")
        || last.starts_with("id_")
        || last.ends_with(".pem")
        || last.ends_with(".key");
    let is_short =
        std::fs::symlink_metadata(path).is_ok_and(|about| about.is_file() && about.len() <= LONGEST_NEW);
    let text = std::fs::read_to_string(path).ok().filter(|_| is_short && !is_private);
    match text {
        Some(text) => {
            let lines: Vec<String> = text.lines().map(|line| format!("+{line}\n")).collect();
            format!("{head}@@ -0,0 +1,{} @@\n{}", lines.len(), lines.concat())
        }
        None => format!("{head}(What is in it is not shown: it is private, long, or not text.)\n"),
    }
}

/// Leaves out whole files when the change is too long, and names them.
fn cut(change: &str) -> String {
    if change.len() <= LONGEST {
        return change.to_owned();
    }
    let (mut text, mut left_out) = (String::new(), Vec::new());
    let starts = change
        .match_indices("diff --git ")
        .map(|(at, _)| at)
        .filter(|at| *at == 0 || change.as_bytes()[at - 1] == b'\n');
    let starts: Vec<usize> = starts.chain([change.len()]).collect();
    for pair in starts.windows(2) {
        let file = &change[pair[0]..pair[1]];
        if text.len() + file.len() <= LONGEST {
            text.push_str(file);
        } else {
            let head = file.lines().next().unwrap_or_default();
            left_out.push(head.rsplit(" b/").next().unwrap_or(head).to_owned());
        }
    }
    format!(
        "{text}\nThese changed too, and there was no room for them here. Read them yourself, and say in your report which \
         you have not read: {}",
        left_out.join(", ")
    )
}

/// A change can't end its own part and go on as somebody else.
fn harmless(text: &str) -> String {
    text.replace("</change", "<\\/change").replace("</task", "<\\/task")
}

/// It goes online by itself, and asks Git about the project.
async fn gh(folder: &Path, arguments: &[&str]) -> Result<String, String> {
    let mut command = std::process::Command::new("gh");
    command.args(arguments).current_dir(folder).stdin(Stdio::null());
    git::stay_offline(&mut command);
    output("gh", command).await
}

async fn output(program: &str, command: std::process::Command) -> Result<String, String> {
    let mut command = Command::from(command);
    command
        .kill_on_drop(true)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GH_PROMPT_DISABLED", "1")
        .env("NO_COLOR", "1")
        .env("LC_ALL", "C");
    for name in SECRET_VARIABLES {
        command.env_remove(name);
    }
    let output = match tokio::time::timeout(PATIENCE, command.output()).await {
        Ok(Ok(output)) => output,
        Ok(Err(error)) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!("The program {program} is needed for this, and it is not installed."));
        }
        Ok(Err(error)) => return Err(format!("{program} can't be started: {error}")),
        Err(_) => return Err(format!("{program} gave no answer for {} seconds.", PATIENCE.as_secs())),
    };
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let why = String::from_utf8_lossy(&output.stderr);
    Err(format!("{program} says: {}", why.lines().next().unwrap_or("nothing, but it failed")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_change_names_what_is_left_out() {
        let file =
            |name: &str, size: usize| format!("diff --git a/{name} b/{name}\n{}\n", "+x\n".repeat(size));
        let change = file("a.rs", 10) + &file("huge.sql", 200_000) + &file("b.rs", 10);
        let text = cut(&change);
        assert!(text.contains("b/a.rs") && text.contains("b/b.rs") && text.len() < 1_000);
        assert!(text.ends_with("have not read: huge.sql"), "{text}");
        assert_eq!(cut("diff --git a/x b/x\n"), "diff --git a/x b/x\n");
    }
}
