//! The change a person wants reviewed: what isn't committed, a branch, a commit or a pull
//! request. Git and `gh` only read here, and nothing a repository brings along is run.

use std::{ffi::OsString, path::Path, process::Stdio, time::Duration};

use blinkcode_account::SECRET_VARIABLES;
use blinkcode_config::{
    git::{self, DIFF},
    keys_on_view,
};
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
/// Before the names of files, for the reviewer and for the person.
const HIDDEN: &str = "Changed too, and not part of this review because a rule hides them: ";
const STRANGE: &str = "Changed too, and not part of this review because Git shows them in another form: ";
/// How our own text for a file begins that Git doesn't know yet, and what stands in place of one that isn't shown.
const NEW_FILE: &str = "new file";
const NOT_SHOWN: &str = "(What is in it is not shown: it is private, long, or not text.)";

#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    Uncommitted,
    Against(String),
    Commit(String),
    PullRequest(String),
}

/// The text for the reviewer. `asked` is what stands behind `/review`: a branch, a commit,
/// `#12`, one of `--uncommitted`, `--base`, `--commit` and `--pr`, and words for the reviewer. What a rule keeps from
/// being read is only named, and the person hears that from the second text.
pub async fn to_review(
    folder: &Path,
    asked: &str,
    is_trusted: bool,
    refuses: &(dyn Fn(&Path) -> bool + Send + Sync),
) -> Result<(String, Option<String>), String> {
    let git = Git { folder, is_trusted };
    let (target, words) = git.understand(asked).await?;
    let (task, change) = git.change(&target).await?;
    let root = git.run(&["rev-parse", "--show-toplevel"]).await?;
    let root = Path::new(root.trim_end_matches(['\r', '\n']));
    let (change, hidden) = without(&change, &|name| refuses(&root.join(name)));
    if change.trim().is_empty() {
        return Err(hidden.unwrap_or_else(|| "There is nothing in this change that can be reviewed.".into()));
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
    if let Some(hidden) = &hidden {
        text.push_str(&format!("\n{}\n", harmless(hidden)));
    }
    if !words.is_empty() {
        text.push_str(&format!("\nThe person adds: {words}\n"));
    }
    Ok((text, hidden))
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
    let subject = Subject { asked: asked.to_owned(), name, files: 0, added: 0, removed: 0 };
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
    Some((
        Subject {
            asked: format!("--commit {hash}"),
            name: format!("{hash} {subject}"),
            files,
            added,
            removed,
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
                // What a merge brought to the branch it was made on. Without this Git shows both sides of it at once.
                let show = ["show", "--format=", "-m", "--first-parent"];
                let change = [&show[..], &DIFF, &["--end-of-options", commit]].concat();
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
                    "No changes since the last commit. Use `/review main` to compare this branch with main."
                        .into()
                }
                Target::Against(base) => {
                    format!("No changes to review against {base}")
                }
                Target::Commit(_) | Target::PullRequest(_) => "No file changes to review".into(),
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
            return Err("This folder isn't in a Git repository. Run the review in a repository.".into());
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
    // As Git does it, so that no name ends its line.
    let side = |side: &str| match format!("{side}/{name}") {
        plain if !plain.contains(['"', '\\']) && !plain.contains(char::is_control) => plain,
        strange => format!("{strange:?}"),
    };
    let (before, after) = (side("a"), side("b"));
    let head = format!("diff --git {before} {after}\n{NEW_FILE}\n--- /dev/null\n+++ {after}\n");
    let last = name.rsplit('/').next().unwrap_or(name).to_lowercase();
    let is_private = last.starts_with(".env")
        || last.ends_with(".env")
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
        None => format!("{head}{NOT_SHOWN}\n"),
    }
}

/// A change, file by file.
#[derive(Default)]
struct Parts<'a> {
    files: Vec<&'a str>,
    /// What Git wrote in another form, such as the one for a merge, which has two sides before the change. Nobody
    /// passes that on: its names can't be held against a rule.
    strange: Vec<&'a str>,
}

/// Takes only what has the usual form, line by line, and counts the lines of each hunk. So nothing that stands before,
/// between or behind the files goes along with one of them.
fn parts(change: &str) -> Parts<'_> {
    let mut parts = Parts::default();
    // Where the file began that is read now, and how many lines of its hunk are still to come.
    let (mut began, mut old, mut new): (Option<usize>, u64, u64) = (None, 0, 0);
    let mut at = 0;
    for line in change.split_inclusive('\n') {
        let (start, text) = (at, line.trim_end_matches(['\n', '\r']));
        at += line.len();
        if old > 0 || new > 0 {
            let (is_old, is_new) = match text.as_bytes().first() {
                Some(b'-') => (1, 0),
                Some(b'+') => (0, 1),
                // Some programs take the space away from an empty line.
                Some(b' ') | None => (1, 1),
                Some(b'\\') => (0, 0),
                Some(_) => (old + 1, new + 1),
            };
            if is_old <= old && is_new <= new {
                (old, new) = (old - is_old, new - is_new);
                continue;
            }
            (old, new) = (0, 0);
        }
        if text.starts_with("diff --git ") {
            parts.files.extend(began.replace(start).map(|began| &change[began..start]));
        } else if began.is_some() && text.starts_with("@@ ") {
            (old, new) = lines_of_hunk(text).unwrap_or_default();
        } else if began.is_none() || !is_of_a_file(text) {
            parts.files.extend(began.take().map(|began| &change[began..start]));
            parts.strange.extend((!text.is_empty()).then_some(text));
        }
    }
    parts.files.extend(began.map(|began| &change[began..]));
    parts
}

/// `@@ -1,2 +1,6 @@ fn name()`: so many lines before, and so many after.
fn lines_of_hunk(head: &str) -> Option<(u64, u64)> {
    let mut words = head.split(' ').skip(1);
    let mut count = |sign| {
        let place = words.next()?.strip_prefix(sign)?;
        place.split_once(',').map_or(Some(1), |(_, count)| count.parse().ok())
    };
    Some((count('-')?, count('+')?))
}

/// The lines that stand between the name of a file and its hunks, and the one about a missing end.
fn is_of_a_file(line: &str) -> bool {
    const HEADS: [&str; 16] = [
        "old mode ",
        "new mode ",
        "deleted file mode ",
        "new file mode ",
        "similarity index ",
        "dissimilarity index ",
        "rename from ",
        "rename to ",
        "copy from ",
        "copy to ",
        "index ",
        "--- ",
        "+++ ",
        "Binary files ",
        "\\ ",
        NOT_SHOWN,
    ];
    line.is_empty() || line == NEW_FILE || HEADS.iter().any(|head| line.starts_with(head))
}

/// The file that a line in one of Git's other forms is about.
fn named(line: &str) -> Option<&str> {
    ["diff --cc ", "diff --combined ", "* Unmerged path "].iter().find_map(|head| line.strip_prefix(head))
}

/// The change without the files that nobody may read, and what the person and the reviewer hear about those and about
/// what isn't in the usual form. A file whose name can't be told is left out, too.
fn without(change: &str, refuses: &dyn Fn(&str) -> bool) -> (String, Option<String>) {
    let Parts { files, strange } = parts(change);
    let (mut text, mut hidden) = (String::new(), Vec::new());
    for file in files {
        let names = names_of(file);
        match names.iter().find(|name| refuses(name)) {
            Some(name) => hidden.push(name.clone()),
            None if names.is_empty() => hidden.push("a file with an unusual name".into()),
            None => text.push_str(file),
        }
    }
    let mut others: Vec<&str> = strange.iter().filter_map(|line| named(line)).collect();
    if others.is_empty() && !strange.is_empty() {
        others.push("a part that names no file");
    }
    let said = [(HIDDEN, hidden.join(", ")), (STRANGE, others.join(", "))];
    let said: Vec<String> = said
        .into_iter()
        .filter(|(_, names)| !names.is_empty())
        .map(|(why, names)| format!("{why}{names}"))
        .collect();
    (text, (!said.is_empty()).then(|| said.join("\n")))
}

/// What a file was called before and after the change, as Git writes it above the lines that differ.
fn names_of(file: &str) -> Vec<String> {
    let head: Vec<&str> = file.lines().take_while(|line| !line.starts_with("@@")).collect();
    let after = |start: &str, side: &str| {
        let name = head.iter().find_map(|line| line.strip_prefix(start))?.trim_end_matches('\t');
        let name = if name.starts_with('"') { unquoted(name)? } else { name.to_owned() };
        name.strip_prefix(side).map(str::to_owned)
    };
    let moved = [after("rename from ", ""), after("rename to ", ""), after("copy from ", "")];
    let sides = [after("--- ", "a/"), after("+++ ", "b/")];
    let names: Vec<String> = moved.into_iter().chain(sides).flatten().collect();
    if !names.is_empty() {
        return names;
    }
    // No line differs, such as in a picture. Then both names are the same, and each is half of this line.
    let both = head.first().and_then(|line| line.strip_prefix("diff --git ")).unwrap_or_default();
    let (one, other) = both.split_at_checked(both.len() / 2).unwrap_or_default();
    let other = other.strip_prefix(' ').unwrap_or_default();
    let plain = |name: &str| if name.starts_with('"') { unquoted(name) } else { Some(name.to_owned()) };
    let (one, other) = (plain(one).unwrap_or_default(), plain(other).unwrap_or_default());
    one.strip_prefix("a/")
        .filter(|name| other.strip_prefix("b/") == Some(name))
        .map(str::to_owned)
        .into_iter()
        .collect()
}

/// A name that Git wrote in quotes, because there is a sign in it that would break the line.
fn unquoted(name: &str) -> Option<String> {
    let mut rest = name.strip_prefix('"')?.strip_suffix('"')?.bytes().peekable();
    let mut bytes = Vec::new();
    while let Some(byte) = rest.next() {
        if byte != b'\\' {
            bytes.push(byte);
            continue;
        }
        bytes.push(match rest.next()? {
            b'n' => b'\n',
            b't' => b'\t',
            b'r' => b'\r',
            b'a' => 7,
            b'b' => 8,
            b'v' => 11,
            b'f' => 12,
            digit @ b'0'..=b'3' => {
                let mut value = digit - b'0';
                for _ in 0..2 {
                    let digit = rest.next().filter(|digit| (b'0'..=b'7').contains(digit))?;
                    value = value * 8 + (digit - b'0');
                }
                value
            }
            sign @ (b'"' | b'\\') => sign,
            _ => return None,
        });
    }
    String::from_utf8(bytes).ok()
}

/// Leaves out whole files when the change is too long, and names them.
fn cut(change: &str) -> String {
    if change.len() <= LONGEST {
        return change.to_owned();
    }
    let (mut text, mut left_out) = (String::new(), Vec::new());
    for file in parts(change).files {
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
    no_login_but_its_own(&mut command);
    output("gh", command).await
}

/// For `gh`, before it gets variables from us.
pub fn no_login_but_its_own(command: &mut std::process::Command) {
    let is_its_own =
        |name: &OsString| ["GH_", "GITHUB_"].iter().any(|start| name.to_string_lossy().starts_with(start));
    keys_on_view().iter().filter(|name| !is_its_own(name)).for_each(|name| _ = command.env_remove(name));
}

async fn output(program: &str, command: std::process::Command) -> Result<String, String> {
    let mut command = Command::from(command);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GH_PROMPT_DISABLED", "1")
        .env("NO_COLOR", "1")
        .env("LC_ALL", "C");
    for name in SECRET_VARIABLES {
        command.env_remove(name);
    }
    let output = match tokio::time::timeout(PATIENCE, async {
        blinkcode_api::Start::start(&mut command)?.wait_with_output().await
    })
    .await
    {
        Ok(Ok(output)) => output,
        Ok(Err(error)) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!("Missing program: {program}. Install it and try again."));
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

    /// Every way in which Git names a file, and none of its text goes through for one that a rule hides.
    #[test]
    fn a_hidden_file_is_taken_out_whatever_its_name_is() {
        let folder = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            let me = ["-c", "user.name=a", "-c", "user.email=a@example.com", "-c", "commit.gpgsign=false"];
            let mut git = std::process::Command::new("git");
            git.args(me).args(["-c", "core.quotePath=false"]).args(args).current_dir(folder.path());
            let output = git.output().unwrap();
            assert!(output.status.success(), "git {args:?}");
            String::from_utf8(output.stdout).unwrap()
        };
        git(&["init", "-q"]);
        std::fs::create_dir(folder.path().join("secrets")).unwrap();
        let long = "ZZSECRET line\n".repeat(20);
        let mut names =
            vec!["secrets/a.txt", "secrets/moved.txt", "secrets/gone.txt", "secrets/a b/c", "secrets/ä"];
        names.extend(if cfg!(windows) {
            &[][..]
        } else {
            &["secrets/a\tb", "secrets/say \"hi\"", "secrets/c b/secrets/c"]
        });
        let write = |name: &str, text: &[u8]| {
            let path = folder.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        for name in names.iter().chain(&["secrets/picture"]) {
            write(name, long.as_bytes());
        }
        write("secrets/gone.txt", "ZZSECRET and gone\n".repeat(20).as_bytes());
        write("open.txt", b"open\n");
        git(&["add", "--all"]);
        git(&["commit", "-q", "-m", "1"]);
        for name in names.iter().filter(|name| !name.ends_with("gone.txt")) {
            write(name, format!("{long}ZZSECRET\n").as_bytes());
        }
        write("open.txt", b"-- a/secrets/x\ndiff --git a/secrets/x b/secrets/x\n");
        write("secrets/picture", b"\0ZZSECRET");
        write("secrets/new", b"ZZSECRET");
        std::fs::remove_file(folder.path().join("secrets/gone.txt")).unwrap();
        std::fs::rename(folder.path().join("secrets/moved.txt"), folder.path().join("now open.txt")).unwrap();
        git(&["add", "--all"]);
        let change = git(&[&["diff"], &DIFF[..], &["--cached"]].concat());
        assert!(change.contains("rename from secrets/moved.txt"), "{change}");
        let (left, said) = without(&change, &|name| name.starts_with("secrets/"));
        assert!(!left.contains("ZZSECRET"), "{left}");
        assert!(
            left.starts_with("diff --git a/open.txt b/open.txt") && parts(&left).files.len() == 1,
            "{left}"
        );
        let mut expected: Vec<&str> = [&names[..], &["secrets/new", "secrets/picture"]].concat();
        expected.sort_unstable();
        let said = said.unwrap();
        let mut hidden: Vec<&str> = said.strip_prefix(HIDDEN).unwrap().split(", ").collect();
        hidden.sort_unstable();
        assert_eq!(hidden, expected);
        assert_eq!(without(&change, &|_| false), (change.clone(), None));
        let new = new_file(&folder.path().join("secrets/new"), "secrets/a\nb \"c\"");
        assert_eq!(without(&new, &|name| name == "secrets/a\nb \"c\"").0, "", "{new}");
        let odd = "diff --git \"a/secrets/\\9\" \"b/secrets/\\9\"\nBinary files differ\n";
        let (left, said) = without(odd, &|_| false);
        assert!(left.is_empty() && said.unwrap().ends_with("a file with an unusual name"), "nobody can tell");
    }

    /// The form for a merge has no name that could be held against a rule, wherever it stands.
    #[test]
    fn a_part_in_another_form_goes_along_with_no_file() {
        let usual = |name: &str| {
            format!(
                "diff --git a/{name} b/{name}\nindex 1..2 100644\n--- a/{name}\n+++ b/{name}\n@@ -1,2 +1,2 @@ x\n one\n-{name}\n+diff --cc {name}\n\\ No newline at end of file\n"
            )
        };
        let merged = "diff --cc secrets/a.txt\nindex 1,2..3\n--- a/secrets/a.txt\n+++ b/secrets/a.txt\n\
                      @@@ -1,2 -1,2 +1,2 @@@\n  one\n- ZZSECRET\n -ZZSECRET\n++ZZSECRET\n";
        let unmerged = "* Unmerged path b.txt\n";
        let (one, two) = (usual("one.txt"), usual("two.txt"));
        for (change, names) in [
            (format!("{merged}{one}{two}"), "secrets/a.txt"),
            (format!("{one}{merged}{two}"), "secrets/a.txt"),
            (format!("{one}{two}{merged}{unmerged}"), "secrets/a.txt, b.txt"),
            (format!("ZZSECRET\n{one}{two}ZZSECRET\n"), "a part that names no file"),
            (format!("{one}{two}@@ -1 +1 @@ x\n-a\n+b\n ZZSECRET\n"), "a part that names no file"),
        ] {
            let (left, said) = without(&change, &|_| false);
            assert!(
                !left.contains("ZZSECRET") && left.starts_with(&format!("{one}{two}")),
                "{change}: {left}"
            );
            assert_eq!(said.unwrap(), format!("{STRANGE}{names}"));
        }
        assert_eq!(without(merged, &|_| false).0, "");
        assert_eq!(without(&one, &|_| false), (one.clone(), None));
    }

    #[test]
    fn a_long_change_names_what_is_left_out() {
        let file = |name: &str, size: usize| {
            format!(
                "diff --git a/{name} b/{name}\n--- a/{name}\n+++ b/{name}\n@@ -0,0 +1,{size} @@\n{}",
                "+x\n".repeat(size)
            )
        };
        let change = file("a.rs", 10) + &file("huge.sql", 200_000) + &file("b.rs", 10);
        let text = cut(&change);
        assert!(text.contains("b/a.rs") && text.contains("b/b.rs") && text.len() < 1_000);
        assert!(text.ends_with("have not read: huge.sql"), "{text}");
        assert_eq!(cut("diff --git a/x b/x\n"), "diff --git a/x b/x\n");
    }
}
