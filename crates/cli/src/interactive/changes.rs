//! What changed: what the session did by itself and nobody has committed yet, for the start of the conversation and `/diff`,
//! and what Git knows about the whole folder, for the other pages of `/diff`.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::Weak,
    time::Duration,
};

use blinkcode_api::holds_a_home;
use blinkcode_config::git::DIFF;
use blinkcode_engine::{Session, Touched};
use blinkcode_protocol::{Access, EventBody};
use blinkcode_store::{ObjectId, head_moves};
use blinkcode_tui::{Changed, Inbox, Others, Since, read_diff};
use tokio::{
    sync::watch,
    task::spawn_blocking,
    time::{Instant, sleep, timeout},
};

use super::trust::Waiting;
use crate::session::{asks_about_a_home, needs_trust, run_git};

/// A person waits for it, and a large repository may take a moment.
const PATIENCE: Duration = Duration::from_secs(20);
/// Of files that Git doesn't know, the first ones, and only those a person would read.
const MOST_NEW: usize = 200;
const LARGEST_NEW: u64 = 256 * 1024;

const NO_COMMITS: &str = "This repository has no commits yet";

/// Calls and edits that end close together are one.
const SETTLED: Duration = Duration::from_millis(50);
/// What Git gets to answer in before the files are counted without it. It is there to take away what was committed,
/// so that nobody sees a number that is wrong a moment later.
const MOMENT: Duration = Duration::from_millis(500);
/// Where Git takes long, it rests this many times as long before it is asked again.
const REST: u32 = 4;
/// The longest line of names that Git is started with. Windows takes no longer one.
const LONGEST_LINE: usize = if cfg!(windows) { 16_000 } else { 200_000 };

/// Tells which events may have changed files: the end of every call that isn't only reading.
#[derive(Debug, Default)]
pub struct Changing(HashSet<String>);

impl Changing {
    pub fn event(&mut self, body: &EventBody) -> bool {
        match body {
            EventBody::ToolStarted { call, access, .. } => {
                if !matches!(access, Access::Read { .. } | Access::Network { .. }) {
                    self.0.insert(call.id.clone());
                }
                false
            }
            EventBody::ToolFinished { call_id, .. } => self.0.remove(call_id),
            EventBody::OwnFinished { .. } | EventBody::Rewound { .. } | EventBody::TurnFinished { .. } => {
                true
            }
            _ => false,
        }
    }
}

/// What Git says about a file that the session has changed.
#[derive(Debug, Clone)]
enum Told {
    /// All that the session did to it is committed, or gone again.
    Committed,
    /// Nobody has committed anything of it since the session began, so the session itself knows what is new.
    Open,
    /// Something of it was committed since then, and this wasn't.
    Since(Changed),
}

/// What Git has told last, each for the file as the session had changed it then.
type Answers = HashMap<String, (u64, Told)>;

/// Tells the screen what the session has changed and nobody has committed yet, at the start and whenever `changed`
/// rings, until the session is over. The session knows its files by itself. Git only says what was committed, and
/// it may take its time or be missing.
pub async fn keep(
    root: PathBuf,
    session: Weak<Session>,
    mut changed: watch::Receiver<()>,
    inbox: Inbox,
    waiting: Waiting,
) {
    let (ask, asked) = watch::channel(Touched::default());
    let (answer, mut told) = watch::channel(Answers::new());
    tokio::spawn(ask_git(root, asked, answer, waiting));
    let mut touched = Touched::default();
    changed.mark_changed();
    inbox.work_may_be_new();
    loop {
        tokio::select! {
            rang = changed.changed() => {
                if rang.is_err() {
                    return;
                }
                sleep(SETTLED).await;
                changed.borrow_and_update();
                let Some(session) = session.upgrade() else { return };
                touched = session.touched().await;
                drop(session);
                if !touched.files.is_empty() {
                    ask.send_replace(touched.clone());
                    let _ = timeout(MOMENT, told.changed()).await;
                }
            }
            answered = told.changed() => if answered.is_err() { return },
        }
        let answers = told.borrow_and_update().clone();
        let Some(session) = session.upgrade() else { return };
        let (files, more) = not_committed(&session, &touched, answers).await;
        inbox.work(files, more);
    }
}

/// The files with what is new in them, by name, and how many more there are than a page has room for.
async fn not_committed(session: &Session, touched: &Touched, mut told: Answers) -> (Vec<Changed>, u64) {
    let (mut files, mut of_session) = (Vec::new(), HashSet::new());
    for (name, last) in &touched.files {
        match told.remove(name).filter(|(was, _)| was == last) {
            Some((_, Told::Committed)) => {}
            Some((_, Told::Since(file))) => files.push(file),
            Some((_, Told::Open)) | None => drop(of_session.insert(name.clone())),
        }
    }
    let (unified, more) = session.diff_of(of_session).await;
    files.extend(read_diff(&unified));
    files.sort_by(|one, other| one.diff.path.cmp(&other.diff.path));
    (files, more)
}

/// Asks about the files of the session whenever they are others, and only about those.
async fn ask_git(
    root: PathBuf,
    mut asked: watch::Receiver<Touched>,
    answer: watch::Sender<Answers>,
    waiting: Waiting,
) {
    while asked.changed().await.is_ok() {
        let Touched { since, files } = asked.borrow_and_update().clone();
        let began = Instant::now();
        let mut answers = Answers::new();
        for (top, files) in by_repository(&root, files) {
            let is_trusted = waiting.is_trusted() && root.starts_with(&top);
            // Where it says nothing, all of them stand.
            answers.extend(told_by_git(&top, &files, since, is_trusted).await.into_iter().flatten());
        }
        if answer.send(answers).is_err() {
            return;
        }
        sleep(began.elapsed() * REST).await;
    }
}

struct InRepository {
    /// As the session calls it.
    name: String,
    /// When the session changed it.
    last: u64,
    /// As Git calls it.
    path: String,
}

/// Each file with the others of the same repository. Those that are in none are left out.
fn by_repository(root: &Path, files: Vec<(String, u64)>) -> BTreeMap<PathBuf, Vec<InRepository>> {
    let mut tops: HashMap<PathBuf, Option<PathBuf>> = HashMap::new();
    let mut all: BTreeMap<PathBuf, Vec<InRepository>> = BTreeMap::new();
    for (name, last) in files {
        let path = root.join(&name);
        let Some(folder) = path.parent() else { continue };
        let top = tops.entry(folder.to_owned()).or_insert_with(|| {
            folder.ancestors().find(|folder| folder.join(".git").exists()).map(Path::to_owned)
        });
        let inside = top.as_ref().and_then(|top| Some((top, path.strip_prefix(top).ok()?)));
        if let Some((top, inside)) = inside {
            let path = inside.display().to_string().replace(std::path::MAIN_SEPARATOR, "/");
            all.entry(top.clone()).or_default().push(InRepository { name, last, path });
        }
    }
    all
}

/// What Git says about these files of one repository.
async fn told_by_git(top: &Path, files: &[InRepository], since: u64, is_trusted: bool) -> Option<Answers> {
    if !is_trusted && needs_trust(top, PATIENCE).await {
        return None;
    }
    let head = last_commit(top).await.unwrap_or_else(ObjectId::empty_tree);
    let paths: Vec<&str> = files.iter().map(|file| &*file.path).collect();
    let unknown = ["ls-files", "--others", "-z", "--"];
    let (other, unknown) = tokio::join!(other_since(top, &head, None, &paths), about(top, &unknown, &paths));
    let mut open = other?;
    open.extend(names(&unknown?));

    let folder = top.to_owned();
    // It can be long.
    let moves = spawn_blocking(move || head_moves(&folder, since)).await.unwrap_or_default();
    // Where it stood when such a second began, if it went on since.
    let stood = |second: u64| moves.iter().take_while(|went| went.at >= second).last().map(|went| &went.from);
    // What was committed after the session changed it last is committed, and what is in it now is somebody else's.
    let mut later: BTreeMap<&ObjectId, Vec<&str>> = BTreeMap::new();
    for file in files.iter().filter(|file| open.contains(&file.path)) {
        if let Some(from) = stood(file.last / 1000 + 1) {
            later.entry(from).or_default().push(&file.path);
        }
    }
    for (from, paths) in later {
        for path in other_since(top, from, Some(&head), &paths).await? {
            open.remove(&path);
        }
    }
    // What was committed before that counts from there, and only Git knows how it was then.
    let mut new = HashMap::new();
    if let Some(from) = stood(since / 1000) {
        let paths: Vec<&str> = open.iter().map(String::as_str).collect();
        let committed = other_since(top, from, Some(&head), &paths).await?;
        let paths: Vec<&str> = committed.iter().map(String::as_str).collect();
        let options = ["--no-renames", "--end-of-options", head.as_str(), "--"];
        let diff = [&["-c", "core.quotepath=false", "diff"], &DIFF[..], &options];
        let unified = about(top, &diff.concat(), &paths).await?;
        new.extend(read_diff(&unified).into_iter().map(|file| (file.diff.path.clone(), file)));
    }
    let answer = |InRepository { name, last, path }: &InRepository| {
        let told = match new.remove(path) {
            Some(mut file) => {
                file.diff.path.clone_from(name);
                Told::Since(file)
            }
            None if open.contains(path) => Told::Open,
            None => Told::Committed,
        };
        (name.clone(), (*last, told))
    };
    Some(files.iter().map(answer).collect())
}

/// Which of these files are other in a commit than in another one, or than they are now.
async fn other_since(
    top: &Path,
    from: &ObjectId,
    to: Option<&ObjectId>,
    paths: &[&str],
) -> Option<HashSet<String>> {
    let options = ["--no-renames", "--name-only", "-z", "--end-of-options"];
    let commits = [from].into_iter().chain(to).map(ObjectId::as_str);
    let arguments = [&["diff"], &DIFF[..], &options].concat();
    let arguments: Vec<&str> = arguments.into_iter().chain(commits).chain(["--"]).collect();
    Some(names(&about(top, &arguments, paths).await?))
}

fn names(text: &str) -> HashSet<String> {
    text.split('\0').filter(|name| !name.is_empty()).map(str::to_owned).collect()
}

/// What Git prints about files of these names, and about no others. It is started again for those that have no room
/// in one line.
async fn about(top: &Path, arguments: &[&str], mut names: &[&str]) -> Option<String> {
    let mut text = String::new();
    while !names.is_empty() {
        let mut length = 0;
        let fits = |name: &&&str| {
            length += name.len() + 3;
            length <= LONGEST_LINE
        };
        let (now, later) = names.split_at(names.iter().take_while(fits).count().max(1));
        text.push_str(&git(top, &[&["--literal-pathspecs"], arguments, now].concat()).await?);
        names = later;
    }
    Some(text)
}

/// What there is in the folder beside the files of these names, which the session changed.
pub fn others(folder: &Path, ours: &HashSet<String>, is_trusted: bool) -> Others {
    if holds_a_home(folder) {
        return Others::Home;
    }
    // Nobody has asked for the others, and Git would go through all documents of the person.
    if asks_about_a_home(folder) {
        return Others::Files(0);
    }
    let all = of(folder, &Since::Commit, is_trusted).ok().flatten().unwrap_or_default();
    let is_ours = |file: &Changed| ours.contains(&file.diff.path);
    Others::Files(read_diff(&all).iter().filter(|file| !is_ours(file)).count())
}

/// A unified diff as Git writes it, or `None` in a folder without Git. In a folder the person trusts, Git may do
/// what its settings say.
pub fn of(folder: &Path, since: &Since, is_trusted: bool) -> Result<Option<String>, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    runtime.block_on(find(folder, since, is_trusted))
}

async fn find(folder: &Path, since: &Since, is_trusted: bool) -> Result<Option<String>, String> {
    let Some(top) = git(folder, &["rev-parse", "--show-toplevel"]).await else { return Ok(None) };
    if !is_trusted && needs_trust(folder, PATIENCE).await {
        return Err(
            "This repository's own settings run programs on every file, or lead to the files of another \
             folder. Its changes are shown when you trust it: start blinkcode with --trust"
                .into(),
        );
    }
    let has_commits = last_commit(folder).await.is_some();
    let from = match since {
        Since::Branch if !has_commits => return Err(NO_COMMITS.into()),
        Since::Branch => branch_began(folder).await?,
        // Before the first commit everything is new.
        _ if !has_commits => ObjectId::empty_tree().as_str().to_owned(),
        _ => "HEAD".to_owned(),
    };
    let diff = [&["-c", "core.quotepath=false", "diff"], &DIFF[..], &[&from, "--"]].concat();
    let Some(mut text) = git(folder, &diff).await else {
        return Err("Git gave no answer".into());
    };
    let top = Path::new(top.trim_end_matches(['\n', '\r']));
    let list = ["ls-files", "--others", "--exclude-standard", "-z", "--full-name", ":/"];
    let new = git(folder, &list).await.unwrap_or_default();
    for name in new.split('\0').filter(|name| !name.is_empty()).take(MOST_NEW) {
        text.push_str(&new_file(top, name));
    }
    if text.is_empty() && !has_commits {
        return Err(format!("{NO_COMMITS}, and no files"));
    }
    Ok(Some(text))
}

async fn git(folder: &Path, arguments: &[&str]) -> Option<String> {
    run_git(folder, arguments, PATIENCE).await
}

async fn last_commit(folder: &Path) -> Option<ObjectId> {
    ObjectId::parse(git(folder, &["rev-parse", "--verify", "-q", "HEAD"]).await?.trim())
}

/// The last commit that the main branch has too.
async fn branch_began(folder: &Path) -> Result<String, String> {
    for main in ["origin/HEAD", "origin/main", "origin/master", "main", "master"] {
        if let Some(commit) = git(folder, &["merge-base", "HEAD", main]).await {
            return Ok(commit.trim().to_owned());
        }
    }
    Err("No main branch to compare against".into())
}

fn new_file(top: &Path, name: &str) -> String {
    let head = format!("diff --git a/{name} b/{name}\nnew file mode 100644\n");
    let path = top.join(name);
    // Links and pipes are named and not opened.
    let is_small = |file: &fs::Metadata| file.is_file() && file.len() <= LARGEST_NEW;
    let text = fs::symlink_metadata(&path)
        .ok()
        .filter(is_small)
        .and_then(|_| fs::read_to_string(&path).ok())
        .filter(|text| !text.contains('\0'));
    let Some(text) = text else { return format!("{head}Binary files /dev/null and b/{name} differ\n") };
    let count = text.lines().count();
    let mut out = format!("{head}--- /dev/null\n+++ b/{name}\n");
    if count > 0 {
        out.push_str(&format!("@@ -0,0 +1,{count} @@\n"));
        text.lines().for_each(|line| out.push_str(&format!("+{line}\n")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 4P36: a name of a file is never a pattern, and what a repository doesn't know stays with the session.
    #[tokio::test]
    async fn git_says_of_each_file_what_became_of_it() {
        let folder = tempfile::tempdir().unwrap();
        let top = folder.path();
        let git = |arguments: &[&str]| {
            let who = ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "core.autocrlf=false"];
            let done = std::process::Command::new("git").args(who).args(arguments).current_dir(top).status();
            assert!(done.unwrap().success(), "{arguments:?}");
        };
        let write = |name: &str, text: &str| fs::write(top.join(name), text).unwrap();
        fs::create_dir(top.join("sub")).unwrap();
        git(&["init", "-q"]);
        for name in ["open.txt", "done.txt", "more.txt", "[a].txt", "a.txt", "sub/in.txt", "theirs.txt"] {
            write(name, "one\n");
        }
        write(".gitignore", "*.local\n");
        git(&["add", "."]);
        git(&["-c", "core.logAllRefUpdates=true", "commit", "-qm", "start"]);
        // As if that had been long ago.
        let record = top.join(".git/logs/HEAD");
        let text = fs::read_to_string(&record).unwrap();
        let (who, what) = text.split_once("> ").unwrap();
        let what = &what[what.find(' ').unwrap()..];
        fs::write(&record, format!("{who}> 1000{what}")).unwrap();

        for name in ["open.txt", "done.txt", "more.txt", "[a].txt", "sub/in.txt", "theirs.txt"] {
            write(name, "one\ntwo\n");
        }
        for name in ["new.txt", "own.local", "fleeting.txt"] {
            write(name, "new\n");
        }
        git(&["add", "done.txt", "more.txt", "fleeting.txt", "theirs.txt"]);
        git(&["commit", "-qm", "some of it"]);
        write("more.txt", "one\ntwo\nthree\n");
        write("theirs.txt", "one\ntwo\nthe person goes on\n");
        fs::remove_file(top.join("fleeting.txt")).unwrap();
        // The session changed them long before that commit, or after it.
        let (before, after) = (3_000_000, 1 << 50);
        let all = [
            ("open.txt", before, "open"),
            ("done.txt", before, "committed"),
            ("more.txt", after, "Edit +1 −0"),
            ("theirs.txt", before, "committed"),
            ("[a].txt", before, "open"),
            ("a.txt", before, "committed"),
            ("sub/in.txt", before, "open"),
            ("new.txt", before, "open"),
            ("own.local", before, "open"),
            ("fleeting.txt", after, "Deleted +0 −1"),
            ("never.txt", before, "committed"),
        ];
        let files = all.map(|(name, last, _)| (name.to_owned(), last)).to_vec();
        let in_repository = by_repository(top, files);
        assert_eq!(in_repository.keys().collect::<Vec<_>>(), [top]);
        let told = told_by_git(top, &in_repository[top], 2_000_000, false).await.unwrap();
        for (name, last, wanted) in all {
            let (was, told) = &told[name];
            let says = match told {
                Told::Committed => "committed".to_owned(),
                Told::Open => "open".to_owned(),
                Told::Since(file) => format!("{} +{} −{}", file.verb, file.diff.added, file.diff.removed),
            };
            assert_eq!((*was, &*says), (last, wanted), "{name}");
        }
        let (top, ours) = (top.to_owned(), HashSet::from(["open.txt".to_owned()]));
        let others = tokio::task::spawn_blocking(move || others(&top, &ours, false));
        assert_eq!(others.await.unwrap(), Others::Files(6));
    }

    /// STATE-206: Git's record is a file like any other. It can come with a folder, and a command of the agent can write it. Our
    /// own Git runs outside of the sandbox, so an option there in place of a commit must never reach it.
    #[tokio::test]
    async fn a_record_that_holds_an_option_makes_git_write_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let top = folder.path();
        fs::write(top.join("a.txt"), "one\n").unwrap();
        for arguments in [&["init", "-q"][..], &["add", "a.txt"], &["commit", "-qm", "start"]] {
            let who = ["-c", "user.name=t", "-c", "user.email=t@example.com"];
            let done = std::process::Command::new("git").args(who).args(arguments).current_dir(top).status();
            assert!(done.unwrap().success(), "{arguments:?}");
        }
        fs::write(top.join("a.txt"), "one\ntwo\n").unwrap();
        let (written, commit) = (top.join("written"), "0123456789".repeat(4));
        let option = format!("--output={}", written.display());
        for (from, to) in [(&option, &commit), (&commit, &option), (&option, &option)] {
            let line = format!("{from} {to} t <t@example.com> 2000 +0000\tcommit: one\n");
            fs::write(top.join(".git/logs/HEAD"), line).unwrap();
            let files = by_repository(top, vec![("a.txt".to_owned(), 1_000_000)]);
            let told = told_by_git(top, &files[top], 1_000_000, false).await;
            assert!(!written.exists(), "{from} {to}: {:?}", fs::read_to_string(&written));
            assert!(matches!(told.unwrap()["a.txt"], (1_000_000, Told::Open)), "{from} {to}");
        }
    }
}
