//! In CI, whoever opens a pull request writes the files that are checked out. Instructions,
//! settings and skills from there would be a stranger's orders to an agent that may hold a
//! write token. So they are read from the base branch, out of Git and not from the checkout.
//! When the base branch isn't there, they are left out.

use std::{
    collections::BTreeSet,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use crate::{files, git, project::Project};

/// Names of files and folders that tell an agent or this program what to do.
const ORDERS: &[&str] = &[
    ":(top,glob)**/AGENTS.md",
    ":(top,glob)**/CLAUDE.md",
    ":(top,glob)**/AGENTS.local.md",
    ":(top,glob)**/CLAUDE.local.md",
    ":(top,glob)**/.mcp.json",
    ":(top,glob)**/.blinkcode/**",
    ":(top,glob)**/.claude/**",
    ":(top,glob)**/.agents/**",
];
/// Instruction files import other Markdown and text files, so those come along.
const TEXTS: &[&str] =
    &[":(top,glob)**/*.md", ":(top,glob)**/*.mdx", ":(top,glob)**/*.mdc", ":(top,glob)**/*.txt"];

/// Where the usual CI systems name the branch they build.
const BRANCH: &[&str] = &[
    "GITHUB_REF",
    "BUILDKITE_BRANCH",
    "CIRCLE_BRANCH",
    "TRAVIS_BRANCH",
    "BUILD_SOURCEBRANCH",
    "BRANCH_NAME",
    "CI_COMMIT_BRANCH",
    "DRONE_BRANCH",
    "APPVEYOR_REPO_BRANCH",
    "CIRRUS_BRANCH",
    "SEMAPHORE_GIT_BRANCH",
    "CF_BRANCH",
];

/// A build of a pull request, or one in which what lies in the folder may be from one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PullRequest {
    /// The CI system, for messages.
    pub system: String,
    /// The branch it wants to be merged into.
    pub base: Option<String>,
    /// The commit of that branch, or without one the commit that started the build.
    pub commit: Option<String>,
}

/// Where the project's settings, instructions, skills and so on were read from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ProjectFiles {
    /// From the folder as it is. The usual case.
    #[default]
    Folder,
    /// From the base branch of a pull request, or from the commit that started the build.
    Base {
        /// Why not from the folder.
        because: &'static str,
        branch: String,
        commit: String,
        /// Files of the pull request that differ from the base branch and were not used.
        ignored: Vec<String>,
    },
    /// That could not be read, so nothing of the project was used.
    LeftOut { because: &'static str, why: String, ignored: Vec<String> },
}

impl std::fmt::Display for ProjectFiles {
    /// One or two sentences for the output of the build. Empty in the usual case.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (because, ignored) = match self {
            Self::Folder => return Ok(()),
            Self::Base { because, branch, commit, ignored } => {
                let commit = commit.get(..12).unwrap_or(commit);
                write!(f, "{because}, so instructions, settings and skills come from {branch} ({commit}).")?;
                (because, ignored)
            }
            Self::LeftOut { because, why, ignored } => {
                let what = if *because == OTHERS { THAT_COMMIT } else { "its base branch" };
                write!(
                    f,
                    "{because}, and {what} can't be read, so the project's instructions, settings and skills are left out. {why}"
                )?;
                (because, ignored)
            }
        };
        if !ignored.is_empty() {
            let place = if *because == OTHERS { "from here" } else { "from the pull request" };
            write!(f, " Not used {place}: {}.", ignored.join(", "))?;
        }
        Ok(())
    }
}

/// Why the folder doesn't count.
const REQUEST: &str = "This builds a pull request";
const OTHERS: &str = "Nothing says that what lies here is the project's own";
const THAT_COMMIT: &str = "the commit that started this build";

impl PullRequest {
    fn because(&self) -> &'static str {
        if self.base.is_none() && self.commit.is_some() { OTHERS } else { REQUEST }
    }

    /// Looks whether this is a build of a pull request, by the variables of the usual CI
    /// systems. Set `BLINKCODE_PULL_REQUEST_BASE` to the base branch where that can't be seen, as
    /// in a build that a comment starts.
    pub fn detect() -> Option<Self> {
        Self::from_vars(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
    }

    /// Whether the checkout is that very commit, with no other orders in it. Then it is no pull
    /// request, and the folder is read as usual.
    pub(crate) fn is_the_base(&self, project: &Project) -> bool {
        let Some(commit) = self.commit.as_ref().filter(|_| self.base.is_none()) else { return false };
        let head = git::run(&project.root, &["rev-parse", "HEAD"], &[], None).unwrap_or_default();
        String::from_utf8_lossy(&head).trim() == commit && differing(&project.root, Some(commit)).is_empty()
    }

    fn from_vars(var: impl Fn(&str) -> Option<String>) -> Option<Self> {
        let is = |name: &str| var(name).is_some_and(|value| !matches!(value.as_str(), "false" | "0"));
        let build = |system: &str, base: Option<String>, commit: Option<String>| {
            let base = base.map(|base| base.trim_start_matches("refs/heads/").to_owned());
            Some(Self { system: system.into(), base, commit })
        };
        if let Some(base) = var("BLINKCODE_PULL_REQUEST_BASE") {
            return build("BLINKCODE_PULL_REQUEST_BASE", Some(base), None);
        }
        // Whatever system builds it, and also where a push started the build: the queue pushes its branch.
        if let Some(base) = BRANCH.iter().find_map(|name| base_of_queue(&var(name)?)) {
            return build("a merge queue", Some(base), None);
        }
        if is("GITHUB_ACTIONS") {
            let base = var("GITHUB_BASE_REF");
            let (base, commit) = match var("GITHUB_EVENT_NAME").unwrap_or_default().as_str() {
                // Only two of the events of a pull request set the variable.
                event if base.is_some() || event.starts_with("pull_request") || event == "merge_group" => {
                    (base.or_else(|| base_in(&var("GITHUB_EVENT_PATH")?)), None)
                }
                // Whoever can push writes the project.
                "" | "push" => return None,
                // What is deployed can be anybody's, so no commit is known to be the project's.
                "deployment" | "deployment_status" => (None, Some(String::new())),
                // The rest runs a commit of the project, and `GITHUB_SHA` names it. But a workflow that a comment,
                // a timer or a hand starts often checks out a pull request, which nothing here would say.
                _ => (None, var("GITHUB_SHA")),
            };
            return build("GitHub Actions", base, commit);
        }
        if is("GITLAB_CI")
            && (var("CI_MERGE_REQUEST_IID").is_some() || var("CI_MERGE_REQUEST_TARGET_BRANCH_NAME").is_some())
        {
            return build("GitLab", var("CI_MERGE_REQUEST_TARGET_BRANCH_NAME"), None);
        }
        for (system, mark, base) in [
            ("Bitbucket", "BITBUCKET_PR_ID", "BITBUCKET_PR_DESTINATION_BRANCH"),
            ("Azure Pipelines", "SYSTEM_PULLREQUEST_PULLREQUESTID", "SYSTEM_PULLREQUEST_TARGETBRANCH"),
            ("Buildkite", "BUILDKITE_PULL_REQUEST", "BUILDKITE_PULL_REQUEST_BASE_BRANCH"),
            ("Jenkins", "CHANGE_ID", "CHANGE_TARGET"),
            ("Travis CI", "TRAVIS_PULL_REQUEST", "TRAVIS_BRANCH"),
            ("Drone", "DRONE_PULL_REQUEST", "DRONE_TARGET_BRANCH"),
            ("AppVeyor", "APPVEYOR_PULL_REQUEST_NUMBER", "APPVEYOR_REPO_BRANCH"),
            ("Cirrus CI", "CIRRUS_PR", "CIRRUS_BASE_BRANCH"),
            ("Semaphore", "SEMAPHORE_GIT_PR_NUMBER", "SEMAPHORE_GIT_BRANCH"),
            ("Codefresh", "CF_PULL_REQUEST_NUMBER", "CF_PULL_REQUEST_TARGET"),
            ("CircleCI", "CIRCLE_PULL_REQUEST", ""),
            ("Woodpecker", "CI_COMMIT_PULL_REQUEST", "CI_COMMIT_TARGET_BRANCH"),
        ] {
            if is(mark) {
                return build(system, var(base), None);
            }
        }
        None
    }
}

/// The base branch in the file with which GitHub tells what happened.
fn base_in(event: &str) -> Option<String> {
    let event: serde_json::Value = serde_json::from_slice(&fs::read(event).ok()?).ok()?;
    let base = event.pointer("/pull_request/base/ref").or_else(|| event.pointer("/merge_group/base_ref"))?;
    base.as_str().map(str::to_owned)
}

/// The branch GitHub's merge queue merges into, from the name of its own: `gh-readonly-queue/main/pr-12-c0ffee`.
/// What lies there isn't merged yet. Neither is its parent commit, `base_sha`, when others wait before it.
fn base_of_queue(name: &str) -> Option<String> {
    let name = name.trim_start_matches("refs/heads/").strip_prefix("gh-readonly-queue/")?;
    let (base, _) = name.rsplit_once("/pr-")?;
    Some(base.to_owned())
}

/// A copy of the base branch's files, deleted with the last `Config` that uses it.
#[derive(Debug)]
pub(crate) struct View {
    pub root: PathBuf,
    real: PathBuf,
    /// `None` when the base branch could not be read and the copy is empty.
    commit: Option<String>,
    pub origin: ProjectFiles,
}

impl Drop for View {
    fn drop(&mut self) {
        // It lies in our own data folder and does no harm there.
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl View {
    /// Always gives something to read from. When the base branch can't be read, that is empty.
    pub fn open(request: &PullRequest, project: &Project, data: &Path) -> Arc<Self> {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let root = data.join("base").join(format!("{}-{count}", std::process::id()));
        let mut view = Self { real: project.root.clone(), commit: None, origin: ProjectFiles::Folder, root };
        view.origin = match view.fill(request, project) {
            Ok((branch, commit)) => {
                view.commit = Some(commit.clone());
                let ignored = differing(&project.root, Some(&commit));
                ProjectFiles::Base { because: request.because(), branch, commit, ignored }
            }
            Err(why) => {
                // Half a copy is no copy. If it can't be deleted, it must not be found.
                if fs::remove_dir_all(&view.root).is_err() {
                    view.root = view.root.join("nothing");
                }
                ProjectFiles::LeftOut {
                    because: request.because(),
                    why,
                    ignored: differing(&project.root, None),
                }
            }
        };
        Arc::new(view)
    }

    fn fill(&mut self, request: &PullRequest, project: &Project) -> Result<(String, String), String> {
        let (branch, commit) = commit_of(request, project)?;
        let say = |error: std::io::Error| format!("{}: {error}", self.root.display());
        if self.root.exists() {
            fs::remove_dir_all(&self.root).map_err(say)?;
        }
        fs::create_dir_all(&self.root).map_err(say)?;
        let root = files::canonical(&self.root).map_err(say)?;
        self.root = root;
        export(&project.root, &commit, &self.root)?;
        let inside = project.cwd.strip_prefix(&project.root).unwrap_or(Path::new(""));
        fs::create_dir_all(self.root.join(inside)).map_err(|error| error.to_string())?;
        Ok((branch, commit))
    }

    /// The project as it is to be read.
    pub fn project(&self, real: &Project) -> Project {
        Project { cwd: self.seen(&real.cwd), root: self.root.clone(), main: self.root.clone() }
    }

    /// The place in the copy for a file of the project.
    pub fn seen(&self, path: &Path) -> PathBuf {
        if let Ok(inside) = path.strip_prefix(&self.real) {
            return self.root.join(inside);
        }
        // Or a link leads into the checkout.
        let real = files::canonical(path).ok();
        let inside = real.as_ref().and_then(|real| real.strip_prefix(&self.real).ok());
        inside.map_or_else(|| path.to_owned(), |inside| self.root.join(inside))
    }

    /// The other way round, for messages and for rules with relative paths.
    pub fn real(&self, path: &Path) -> PathBuf {
        path.strip_prefix(&self.root).map_or_else(|_| path.to_owned(), |inside| self.real.join(inside))
    }

    /// Whether a file in the checkout is the one of the base branch.
    pub fn is_base(&self, key: &str, hash: &str) -> bool {
        let Some(commit) = &self.commit else { return false };
        let name = format!("{commit}:{key}");
        git::run(&self.real, &["cat-file", "blob", &name], &[], None)
            .is_ok_and(|bytes| files::hash(&bytes) == hash)
    }
}

/// Finds the commit of the base branch. Only what the CI system fetched itself counts: a branch or
/// commit of the pull request can have any name and any parent.
fn commit_of(request: &PullRequest, project: &Project) -> Result<(String, String), String> {
    let root = &project.root;
    let fine = |text: &String| {
        !text.starts_with('-')
            && !text.contains([':', '^', '~', '?', '*', '[', '\\', ' '])
            && !text.contains("..")
            && !text.chars().any(char::is_control)
    };
    let branch = request.base.clone().filter(fine);
    let hint = if request.because() == OTHERS {
        "Fetch it too, for example with `fetch-depth: 0`, or name the base branch in BLINKCODE_PULL_REQUEST_BASE."
    } else {
        "Fetch the base branch too, for example with `fetch-depth: 0`."
    };
    let mut names = Vec::new();
    if let Some(commit) = request
        .commit
        .as_ref()
        .filter(|commit| commit.len() >= 40 && commit.bytes().all(|byte| byte.is_ascii_hexdigit()))
    {
        names.push(commit.clone());
    }
    names.extend(branch.iter().map(|branch| format!("refs/remotes/origin/{branch}")));
    if names.is_empty() {
        return Err(format!(
            "{} doesn't say what the base branch is. Set BLINKCODE_PULL_REQUEST_BASE.",
            request.system
        ));
    }
    let mut last = String::new();
    for name in &names {
        match git::run(
            root,
            &["rev-parse", "--verify", "--quiet", "--end-of-options", &format!("{name}^{{commit}}")],
            &[],
            None,
        ) {
            Ok(out) => {
                let commit = String::from_utf8_lossy(&out).trim().to_owned();
                return Ok((branch.unwrap_or_else(|| THAT_COMMIT.into()), commit));
            }
            Err(why) => last = why,
        }
    }
    let why = if last.trim_end().ends_with(':') { String::new() } else { format!(" {last}") };
    Err(format!("There is no `{}` here.{why} {hint}", names.last().cloned().unwrap_or_default()))
}

/// Copies the files that can hold orders out of a commit. Leaves the checkout and its index alone.
fn export(root: &Path, commit: &str, to: &Path) -> Result<(), String> {
    let index = to.with_extension("index");
    let env: &[(&str, &OsStr)] = &[("GIT_INDEX_FILE", index.as_os_str())];
    let result = (|| {
        git::run(root, &["read-tree", commit], env, None)?;
        let list: Vec<&str> =
            ["ls-files", "-z", "--"].into_iter().chain(ORDERS.iter().chain(TEXTS).copied()).collect();
        let names = git::run(root, &list, env, None)?;
        let prefix = format!("--prefix={}/", to.display().to_string().replace('\\', "/"));
        git::run(root, &["checkout-index", "-z", "--stdin", "--quiet", &prefix], env, Some(names))?;
        Ok(())
    })();
    // The index is a scratch file beside the copy.
    let _ = fs::remove_file(index);
    result
}

/// Files with orders that are in the checkout and differ from the base. Without a base, all.
fn differing(root: &Path, commit: Option<&str>) -> Vec<String> {
    let args: Vec<&str> = match commit {
        Some(commit) => {
            vec!["diff", "--name-only", "-z", "--no-ext-diff", "--no-textconv", "--no-renames", commit, "--"]
        }
        None => vec!["ls-files", "-z", "--"],
    };
    let args: Vec<&str> = args.into_iter().chain(ORDERS.iter().copied()).collect();
    let mut found = BTreeSet::new();
    for args in [
        args,
        ["ls-files", "-z", "--others", "--exclude-standard", "--"]
            .into_iter()
            .chain(ORDERS.iter().copied())
            .collect(),
    ] {
        // Without Git nothing is read from the project anyway; the list is only for the message.
        let names = git::run(root, &args, &[], None).unwrap_or_default();
        found.extend(
            String::from_utf8_lossy(&names)
                .split('\0')
                .filter(|name| !name.is_empty())
                .map(crate::check::clean),
        );
    }
    found.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The queue's branch holds pull requests that aren't merged yet, and so does its parent commit when others
    /// wait before it. A trigger for every push runs there too.
    #[test]
    fn in_a_merge_queue_the_branch_it_merges_into_counts() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("event.json");
        let event = r#"{"merge_group": {"base_ref": "refs/heads/release/2", "base_sha": "c0ffee"}}"#;
        fs::write(&file, event).unwrap();
        let of = |event: &str, branch: &str| {
            PullRequest::from_vars(|name| match name {
                "GITHUB_ACTIONS" => Some("true".into()),
                "GITHUB_EVENT_NAME" => Some(event.into()),
                "GITHUB_SHA" => Some("c0ffee".into()),
                "GITHUB_REF" => Some(format!("refs/heads/{branch}")),
                "GITHUB_EVENT_PATH" => Some(file.display().to_string()),
                _ => None,
            })
            .map(|request| (request.base, request.commit))
        };
        let into = |base: &str| Some((Some(base.to_owned()), None));
        assert_eq!(of("push", "gh-readonly-queue/release/2/pr-12-c0ffee"), into("release/2"));
        assert_eq!(of("push", "gh-readonly-queue/fix/pr-1/pr-12-c0ffee"), into("fix/pr-1"));
        assert_eq!(of("merge_group", "gh-readonly-queue/release/2/pr-12-c0ffee"), into("release/2"));
        assert_eq!(of("merge_group", "named/another/way"), into("release/2"), "the event says it too");
        assert_eq!(of("push", "release/2"), None);
    }

    /// Who may have written what lies in the folder of a build on GitHub. `GITHUB_SHA` is a commit of the project
    /// but for pull requests, merge queues and deployments.
    #[test]
    fn on_github_everything_but_a_push_goes_by_what_started_the_build() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("event.json");
        fs::write(&file, r#"{"action": "created", "pull_request": {"base": {"ref": "dev"}}}"#).unwrap();
        let of = |event: &str| {
            PullRequest::from_vars(|name| match name {
                "GITHUB_ACTIONS" => Some("true".into()),
                "GITHUB_EVENT_NAME" => Some(event.into()),
                "GITHUB_SHA" => Some("c0ffee".into()),
                "GITHUB_EVENT_PATH" => Some(file.display().to_string()),
                _ => None,
            })
            .map(|request| (request.base, request.commit))
        };
        assert_eq!(of("push"), None);
        for event in ["pull_request_review", "pull_request_review_comment"] {
            assert_eq!(of(event), Some((Some("dev".into()), None)), "{event}");
        }
        for event in ["issue_comment", "workflow_dispatch", "workflow_run", "schedule", "repository_dispatch"]
        {
            assert_eq!(of(event), Some((None, Some("c0ffee".into()))), "{event}");
        }
        assert_eq!(of("deployment_status"), Some((None, Some(String::new()))), "none that can be trusted");
    }

    fn detect(vars: &[(&str, &str)]) -> Option<(String, Option<String>)> {
        let var =
            |name: &str| vars.iter().find(|(key, _)| *key == name).map(|(_, value)| (*value).to_owned());
        PullRequest::from_vars(var).map(|request| (request.system, request.base))
    }

    #[test]
    fn a_pull_request_is_noticed_in_every_usual_system() {
        let found = |system: &str, base: &str| Some((system.to_owned(), Some(base.to_owned())));
        for (vars, wanted) in [
            (
                vec![
                    ("GITHUB_ACTIONS", "true"),
                    ("GITHUB_EVENT_NAME", "pull_request"),
                    ("GITHUB_BASE_REF", "main"),
                ],
                found("GitHub Actions", "main"),
            ),
            (
                vec![
                    ("GITHUB_ACTIONS", "true"),
                    ("GITHUB_EVENT_NAME", "pull_request_target"),
                    ("GITHUB_BASE_REF", "main"),
                ],
                found("GitHub Actions", "main"),
            ),
            (vec![("GITHUB_ACTIONS", "true"), ("GITHUB_EVENT_NAME", "push")], None),
            (
                vec![
                    ("GITHUB_ACTIONS", "true"),
                    ("GITHUB_EVENT_NAME", "issue_comment"),
                    ("BLINKCODE_PULL_REQUEST_BASE", "dev"),
                ],
                found("BLINKCODE_PULL_REQUEST_BASE", "dev"),
            ),
            (
                vec![
                    ("GITLAB_CI", "true"),
                    ("CI_MERGE_REQUEST_IID", "3"),
                    ("CI_MERGE_REQUEST_TARGET_BRANCH_NAME", "main"),
                ],
                found("GitLab", "main"),
            ),
            (vec![("GITLAB_CI", "true")], None),
            (vec![("BUILDKITE_PULL_REQUEST", "false"), ("BUILDKITE_PULL_REQUEST_BASE_BRANCH", "")], None),
            (
                vec![
                    ("SYSTEM_PULLREQUEST_PULLREQUESTID", "9"),
                    ("SYSTEM_PULLREQUEST_TARGETBRANCH", "refs/heads/main"),
                ],
                found("Azure Pipelines", "main"),
            ),
            (vec![("TRAVIS_PULL_REQUEST", "false"), ("TRAVIS_BRANCH", "main")], None),
            (
                vec![
                    ("BUILDKITE_PULL_REQUEST", "false"),
                    ("BUILDKITE_BRANCH", "gh-readonly-queue/main/pr-12-c0ffee"),
                ],
                found("a merge queue", "main"),
            ),
            (vec![("CIRCLE_PULL_REQUEST", "https://x/1")], Some(("CircleCI".into(), None))),
            (vec![], None),
        ] {
            assert_eq!(detect(&vars), wanted, "{vars:?}");
        }
    }
}
