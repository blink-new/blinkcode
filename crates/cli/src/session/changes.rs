//! The change a person wants reviewed: what isn't committed, a branch, a commit or a pull
//! request. Git and `gh` only read here, and nothing a repository brings along is run.

use std::{path::Path, process::Stdio, time::Duration};

use blinkcode_account::SECRET_VARIABLES;
use blinkcode_config::git::{self, DIFF};
use blinkcode_models::estimate_tokens;
use tokio::process::Command;

use super::facts::needs_trust;

/// `gh` asks a server, and a large repository takes a while.
const PATIENCE: Duration = Duration::from_secs(60);
/// What a reviewer gets to read at once, in bytes. The rest it reads by itself.
const LONGEST: usize = 400_000;
/// A new file longer than this is only named.
const LONGEST_NEW: u64 = 100_000;
/// Names of branches that others begin from.
const OTHERS_BEGIN_FROM: [&str; 8] =
    ["main", "master", "develop", "development", "dev", "trunk", "next", "staging"];
/// Each one is a question for Git.
const MOST_BASES: usize = 20;
/// To choose from. Older ones are found by the words of their subject.
const MOST_COMMITS: usize = 20;
/// For the size of a commit that is only counted and not read: lines that stand around each change,
/// and tokens for a line of code.
const LINES_AROUND: usize = 12;
const TOKENS_A_LINE: u64 = 12;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    Uncommitted,
    Against(String),
    Commit(String),
    PullRequest(String),
}

/// The text for the reviewer. `asked` is what stands behind `/review`: a branch, a commit,
/// `#12`, one of `--uncommitted`, `--base`, `--commit` and `--pr`, and words for the reviewer.
pub async fn to_review(folder: &Path, asked: &str, is_trusted: bool) -> Result<String, String> {
    let git = Git { folder, is_trusted };
    let (target, words) = git.understand(asked).await?;
    let (task, change) = git.change(&target).await?;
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

/// What somebody can have reviewed, before they say yes to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subject {
    /// What stands behind `/review` for it.
    pub asked: String,
    pub name: String,
    pub files: usize,
    pub added: usize,
    pub removed: usize,
    /// What the reviewer gets to read at once, in tokens. `None` when only a server knows.
    pub tokens: Option<u64>,
}

/// What a review of this would look at, or why there is nothing. Asks no server.
pub async fn subject(folder: &Path, asked: &str, is_trusted: bool) -> Result<Subject, String> {
    let git = Git { folder, is_trusted };
    let (target, words) = git.understand(asked).await?;
    let mut name = match &target {
        Target::Uncommitted => "What isn't committed".to_owned(),
        Target::Against(base) => format!("This branch against {base}"),
        Target::Commit(commit) => format!("The commit {commit}"),
        Target::PullRequest(number) => format!("The pull request {number}"),
    };
    if !words.is_empty() {
        name.push_str(", with your words");
    }
    let subject = Subject { asked: asked.to_owned(), name, files: 0, added: 0, removed: 0, tokens: None };
    if matches!(target, Target::PullRequest(_)) {
        return Ok(subject);
    }
    let (_, change) = git.change(&target).await?;
    let count = |sign: &str, head: &str| {
        change.lines().filter(|line| line.starts_with(sign) && !line.starts_with(head)).count()
    };
    Ok(Subject {
        files: change.lines().filter(|line| line.starts_with("diff --git ")).count(),
        added: count("+", "+++ "),
        removed: count("-", "--- "),
        tokens: Some(estimate_tokens(&cut(&change))),
        ..subject
    })
}

/// The branch this one most likely began from, when this one has something it doesn't have: the one
/// it follows, or of those that others begin from the one with the fewest commits in between.
pub async fn base(folder: &Path) -> Option<String> {
    let git = Git { folder, is_trusted: false };
    let here = git.run(&["symbolic-ref", "--short", "-q", "HEAD"]).await.unwrap_or_default();
    let follows = git.run(&["rev-parse", "--symbolic-full-name", "@{upstream}"]).await.unwrap_or_default();
    let (here, follows) = (here.trim(), follows.trim());
    let format = "--format=%(refname)%1f%(refname:short)%1f%(symref)";
    let all = git.run(&["for-each-ref", format, "refs/remotes", "refs/heads"]).await.ok()?;
    let all: Vec<[&str; 3]> =
        all.lines().filter_map(|line| line.split('\u{1f}').collect::<Vec<_>>().try_into().ok()).collect();
    // The branch that a server hands out first is one that others begin from, whatever its name is.
    let first: Vec<&str> =
        all.iter().map(|[.., target]| *target).filter(|target| !target.is_empty()).collect();
    let is_begun_from = |full: &str| first.contains(&full) || OTHERS_BEGIN_FROM.contains(&branch_in(full));
    let is_one = |[full, _, target]: &&[&str; 3]| {
        let is_itself = branch_in(full) == here;
        // On such a branch itself only what the server doesn't have yet is new.
        let could_be = if OTHERS_BEGIN_FROM.contains(&here) {
            is_itself && full.starts_with("refs/remotes/")
        } else {
            !is_itself && (is_begun_from(full) || *full == follows)
        };
        could_be && target.is_empty()
    };
    let mut closest: Option<(u64, &str)> = None;
    for [full, short, _] in all.iter().filter(is_one).take(MOST_BASES) {
        let between = git.run(&["rev-list", "--count", "--end-of-options", &format!("{full}..HEAD")]).await;
        let between = between.ok().and_then(|count| count.trim().parse().ok()).unwrap_or(0);
        // The one it follows is no guess.
        let distance = if *full == follows { 1 } else { between };
        if between > 0 && closest.is_none_or(|(least, _)| distance < least) {
            closest = Some((distance, short));
        }
    }
    closest.map(|(_, name)| name.to_owned())
}

/// `feat/x` for `refs/heads/feat/x` and for `refs/remotes/origin/feat/x`.
fn branch_in(full: &str) -> &str {
    let remote = full.strip_prefix("refs/remotes/").and_then(|rest| rest.split_once('/'));
    remote.map(|(_, name)| name).or(full.strip_prefix("refs/heads/")).unwrap_or(full)
}

/// The latest commits with these words in their subject, each with its time in seconds since 1970.
pub async fn commits(folder: &Path, words: &str) -> Vec<(Subject, u64)> {
    let git = Git { folder, is_trusted: false };
    let log = ["log", "-n", "200", "--no-merges", "--shortstat", "--format=%x1e%h%x1f%s%x1f%ct"];
    let all = git.run(&[&log[..], &DIFF[..]].concat()).await.unwrap_or_default();
    let words = words.to_lowercase();
    let has_words = |(subject, _): &(Subject, u64)| {
        let name = subject.name.to_lowercase();
        words.split_whitespace().all(|word| name.contains(word))
    };
    all.split('\u{1e}').filter_map(commit).filter(has_words).take(MOST_COMMITS).collect()
}

/// `1a2b3c4<sep>Retry payments<sep>1735600000`, and below it `2 files changed, 7 insertions(+)`.
fn commit(entry: &str) -> Option<(Subject, u64)> {
    let (head, counts) = entry.split_once('\n').unwrap_or((entry, ""));
    let [hash, subject, time] = head.split('\u{1f}').collect::<Vec<_>>()[..] else { return None };
    let count = |what: &str| {
        let part = counts.split(',').find(|part| part.contains(what))?;
        part.split_whitespace().next()?.parse::<usize>().ok()
    };
    let (files, added, removed) =
        (count("file")?, count("insertion").unwrap_or(0), count("deletion").unwrap_or(0));
    let lines = (added + removed + files * LINES_AROUND) as u64;
    Some((
        Subject {
            asked: format!("--commit {hash}"),
            name: format!("{hash} {subject}"),
            files,
            added,
            removed,
            tokens: Some(lines * TOKENS_A_LINE),
        },
        time.trim().parse().ok()?,
    ))
}

struct Git<'a> {
    folder: &'a Path,
    is_trusted: bool,
}

impl Git<'_> {
    /// What it is for, as far as its author said so, and the difference. An error when it is empty.
    async fn change(&self, target: &Target) -> Result<(String, String), String> {
        let git = self;
        let (task, change) = match target {
            Target::Uncommitted => (String::new(), git.uncommitted().await?),
            Target::Against(base) => {
                let task =
                    git.run(&["log", "--format=- %s", "--end-of-options", &format!("{base}..HEAD")]).await?;
                (task, git.diff(&["--end-of-options", &format!("{base}...HEAD")]).await?)
            }
            Target::Commit(commit) => {
                let task =
                    git.run(&["show", "--no-patch", "--format=%B", "--end-of-options", commit]).await?;
                let change = [&["show", "--format="], &DIFF[..], &["--end-of-options", commit]].concat();
                (task, git.run(&change).await?)
            }
            Target::PullRequest(number) => {
                let about =
                    ["pr", "view", number, "--json", "title,body", "--jq", ".title + \"\\n\\n\" + .body"];
                (gh(self.folder, &about).await?, gh(self.folder, &["pr", "diff", number]).await?)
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
        Ok((task, change))
    }

    async fn run(&self, arguments: &[&str]) -> Result<String, String> {
        // Only a folder the person trusts may fetch what a partial clone lacks.
        let start = if self.is_trusted { git::careful } else { git::reading };
        let mut command = start(self.folder);
        command.args(["-c", "core.quotePath=false"]).args(arguments);
        output("git", command).await
    }

    async fn diff(&self, what: &[&str]) -> Result<String, String> {
        self.run(&[&["diff"], &DIFF[..], what].concat()).await
    }

    async fn is_commit(&self, name: &str) -> bool {
        let name = format!("{name}^{{commit}}");
        !name.starts_with('-')
            && self.run(&["rev-parse", "--verify", "--quiet", "--end-of-options", &name]).await.is_ok()
    }

    async fn understand(&self, asked: &str) -> Result<(Target, String), String> {
        if self.run(&["rev-parse", "--is-inside-work-tree"]).await.is_err() {
            return Err("There is nothing to review: this folder is not in a Git repository.".into());
        }
        let mut words = asked.split_whitespace();
        let first = words.next().unwrap_or_default();
        if first == "--uncommitted" {
            return Ok((Target::Uncommitted, words.collect::<Vec<_>>().join(" ")));
        }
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

    async fn uncommitted(&self) -> Result<String, String> {
        if !self.is_trusted && needs_trust(self.folder, PATIENCE).await {
            return Err(
                "This repository names programs that Git would run for this, or another folder whose files \
                 it would show, or Git didn't say. Trust the folder first, or review a commit."
                    .into(),
            );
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
    command.args(arguments).current_dir(folder);
    git::stay_offline(&mut command);
    output("gh", command).await
}

async fn output(program: &str, command: std::process::Command) -> Result<String, String> {
    let mut command = Command::from(command);
    command
        .stdin(Stdio::null())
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
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use super::*;

    /// Somebody who began at `develop` doesn't want to pay for all that `main` lacks.
    #[tokio::test]
    async fn a_branch_is_compared_with_the_one_it_began_from() {
        let (server, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let git = |folder: &Path, args: &str| {
            let me = ["-c", "user.name=a", "-c", "user.email=a@example.com", "-c", "commit.gpgsign=false"];
            let mut git = std::process::Command::new("git");
            git.args(me).args(args.split(' ')).current_dir(folder);
            assert!(git.output().unwrap().status.success(), "git {args}");
        };
        let (at, here) = (server.path(), folder.path());
        git(at, "init -q");
        git(at, "symbolic-ref HEAD refs/heads/main");
        git(at, "commit -q --allow-empty -m 1");
        git(at, "checkout -q -b develop");
        git(at, "commit -q --allow-empty -m 2");
        git(at, "checkout -q main");
        git(here, &format!("clone -q {} .", at.display()));
        assert_eq!(base(here).await, None, "nothing here that the server doesn't have");
        git(here, "commit -q --allow-empty -m 3");
        assert_eq!(base(here).await.as_deref(), Some("origin/main"), "not sent yet");

        git(here, "checkout -q -b days origin/develop --no-track");
        git(here, "commit -q --allow-empty -m 4");
        assert_eq!(base(here).await.as_deref(), Some("origin/develop"), "one commit away, and main is two");
        git(here, "checkout -q -b more --no-track");
        git(here, "commit -q --allow-empty -m 5");
        assert_eq!(base(here).await.as_deref(), Some("origin/develop"), "`days` is nobody's beginning");
        git(here, "branch -q --set-upstream-to days");
        assert_eq!(base(here).await.as_deref(), Some("days"), "but this one says that it follows it");
    }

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
