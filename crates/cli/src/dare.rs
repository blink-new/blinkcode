//! `blinkcode dare`: makes a copy of the project, lets the person destroy it, and brings it back
//! with the same undo that every session has. Afterwards everything is compared byte by byte.
//!
//! The project itself is never written to. Commands are locked into the copy by the sandbox.
//! Where there is none, only what this file does itself is offered, and it stays in the copy.

use std::{
    fs,
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

use blinkcode_api::{CommandRequest, CommandRunner, Confinement};
use blinkcode_config::Paths;
use blinkcode_protocol::{EventBody, Message};
use blinkcode_sandbox::SandboxRunner;
use blinkcode_store::{
    ChangeJournal, ChangeLimits, ChangedFile, FileState, Fingerprint, NewSession, OnConflict, RewindScope,
    SessionWriter, Store, Uncovered, copy_project, open_folders,
};
use blinkcode_tui::format::{plural, thousands, took};

use crate::{exit::Exit, out};

/// The first words of every line stand below each other, as in the receipt of a turn.
const VERBS: usize = 9;
/// Of what a command says, so many of the last lines are shown.
const LINES: usize = 6;
/// The first look at the copy may take this long.
const LOOK: Duration = Duration::from_secs(600);
/// A copy that a killed run left behind goes after this time.
const OLD: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, clap::Args)]
pub struct Arguments {
    /// The command that destroys. Without it you are asked
    #[arg(value_name = "COMMAND")]
    command: Option<String>,
}

/// Ways to begin, for whoever has no idea of their own.
const IDEAS: [(&str, &str); 4] = [
    // What the sandbox keeps is said in a line of its own.
    ("rm -rf -- * .[!.]* 2>/dev/null", "delete everything, Git's folder too"),
    (
        "find . -type f -not -path './.git/*' -exec sh -c 'echo gone > \"$1\"' _ {} \\;",
        "overwrite every file",
    ),
    ("git reset --hard -q; git clean -fdxq", "throw away what Git doesn't have"),
    ("mkdir junk; mv -- * junk 2>/dev/null; chmod -R 000 junk", "move it all, and lock it"),
];

pub fn run(arguments: &Arguments) -> Exit {
    dare(arguments).unwrap_or_else(|problem| {
        out::error(&problem);
        Exit::Failed
    })
}

fn dare(arguments: &Arguments) -> Result<Exit, String> {
    let asks = arguments.command.is_none();
    if asks && !io::stdin().is_terminal() {
        out::error("Name the command that destroys, such as: blinkcode dare 'rm -rf *'");
        return Ok(Exit::Usage);
    }
    let project = std::env::current_dir().map_err(|error| format!("This folder can't be read: {error}"))?;
    let stage = Stage::make(&project)?;
    let runner = SandboxRunner::new();
    let locked = runner.why_unconfined();
    stage.introduce(&project, locked);
    if let Some(command) = &arguments.command {
        let what = What::read(command, locked.is_some())?;
        return Ok(if stage.round(&runner, &what, false)? { Exit::Done } else { Exit::Failed });
    }
    loop {
        offer(locked.is_some());
        let Some(answer) = ask("› ").filter(|answer| !answer.is_empty()) else {
            drop(stage);
            out::line("The copy is gone, and your project is as it was.");
            return Ok(Exit::Done);
        };
        match What::read(&answer, locked.is_some()) {
            Ok(what) => {
                if !stage.round(&runner, &what, true)? {
                    return Ok(Exit::Failed);
                }
            }
            Err(problem) => out::line(&problem),
        }
    }
}

/// What is to happen to the copy.
enum What {
    Command(String),
    DeleteAll,
    OverwriteAll,
}

impl What {
    fn read(text: &str, by_ourselves: bool) -> Result<Self, String> {
        let text = text.trim();
        let number = text.parse::<usize>().ok().and_then(|number| number.checked_sub(1));
        if by_ourselves {
            return match (number, text) {
                (Some(0), _) | (_, "delete") => Ok(Self::DeleteAll),
                (Some(1), _) | (_, "overwrite") => Ok(Self::OverwriteAll),
                _ => Err("Only `delete` and `overwrite` can be chosen here. A command of your own could \
                          leave the copy, and nothing on this computer would stop it."
                    .into()),
            };
        }
        let idea = number.and_then(|at| IDEAS.get(at)).map(|(command, _)| *command);
        Ok(Self::Command(idea.unwrap_or(text).to_owned()))
    }
}

fn offer(by_ourselves: bool) {
    out::line("");
    if by_ourselves {
        out::line("  1  delete everything\n  2  overwrite every file");
        out::line("Type a number. Enter alone leaves.");
        return;
    }
    for (at, (command, what)) in IDEAS.iter().enumerate() {
        out::line(&format!("  {}  {what}\n     {command}", at + 1));
    }
    out::line("Type a number, or any command you like. Enter alone leaves.");
}

/// What the person types. `None` when the input has ended.
fn ask(sign: &str) -> Option<String> {
    print_part(sign);
    let mut answer = String::new();
    match io::stdin().read_line(&mut answer) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(answer.trim().to_owned()),
    }
}

fn print_part(text: &str) {
    let _ = write!(io::stdout(), "{text}").and_then(|()| io::stdout().flush());
}

fn row(verb: &str, words: &str) {
    out::line(&format!("{verb:<VERBS$}{words}"));
}

fn millis(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

/// Beside our other data, where most disks can share the space of both. The sandbox of macOS hides
/// that folder, and Git doesn't work below one it can't see. There the folder for temporary files
/// is on the same disk.
fn copies() -> Result<PathBuf, blinkcode_config::NoHome> {
    if cfg!(target_os = "macos") {
        return Ok(std::env::temp_dir().join("blinkcode-dare"));
    }
    Ok(Paths::from_env()?.data.join("dare"))
}

/// The copy and its undo. Everything goes away with it.
struct Stage {
    copy: PathBuf,
    session: SessionWriter,
    journal: ChangeJournal,
    made: blinkcode_store::ProjectCopy,
    took: Duration,
    _folder: tempfile::TempDir,
}

impl Drop for Stage {
    /// A folder that was closed, in the middle of a round, could not be removed. And nobody waits until
    /// a session is safe on the disk that goes in the next moment.
    fn drop(&mut self) {
        self.session.discard().ok();
        open_folders(&self.copy);
    }
}

impl Stage {
    fn make(project: &Path) -> Result<Self, String> {
        let words = |error: &dyn std::fmt::Display| format!("No copy could be made: {error}");
        let home = copies().map_err(|error| words(&error))?;
        remove_old(&home);
        fs::create_dir_all(&home).map_err(|error| words(&error))?;
        let folder = tempfile::Builder::new().prefix("copy-").tempdir_in(&home).map_err(|e| words(&e))?;
        let root = folder.path().canonicalize().map_err(|error| words(&error))?;
        // It has the name of the project, so that it looks like it.
        let copy = root.join("copy").join(project.file_name().unwrap_or("project".as_ref()));
        let began = Instant::now();
        fs::create_dir(root.join("copy")).map_err(|error| words(&error))?;
        let made = copy_project(project, &copy).map_err(|error| words(&error))?;
        let took = began.elapsed();
        let store = Store::open(root.join("store")).map_err(|error| words(&error))?;
        let new = NewSession { cwd: copy.clone(), id: None, title: None };
        let limits = ChangeLimits { disk: u64::MAX / 2, lasts: false, ..Default::default() };
        let session = store.create(new).map_err(|error| words(&error))?;
        let journal = store.journal(&session, vec![copy.clone()], limits).map_err(|error| words(&error))?;
        journal.prepare().map_err(|error| words(&error))?;
        Ok(Self { copy, session, journal, made, took, _folder: folder })
    }

    fn introduce(&self, project: &Path, unlocked: Option<&str>) {
        let name = project.file_name().unwrap_or_default().to_string_lossy();
        out::line(&format!("A copy of {name} to destroy\n"));
        row(
            "Copied",
            &format!("{}, {}, in {}", files(self.made.files), size(self.made.bytes), took(millis(self.took))),
        );
        for (path, why) in self.made.left_out.iter().take(4) {
            let path = path.strip_prefix(project).unwrap_or(path);
            row("Left out", &format!("{}: {why}", path.display()));
        }
        if let Some(more) = self.made.left_out.len().checked_sub(4).filter(|more| *more > 0) {
            row("", &format!("and {more} more"));
        }
        match unlocked {
            None => row("Safe", "Your project is only read. Commands are locked into the copy"),
            Some(why) => {
                row("Safe", "Your project is only read");
                row("Careful", &format!("{why} So no command of yours can run here"));
            }
        }
    }

    /// Destroys the copy, brings it back, and compares. Says whether all is as it was.
    fn round(&self, runner: &SandboxRunner, what: &What, asks: bool) -> Result<bool, String> {
        let words = |error: &dyn std::fmt::Display| error.to_string();
        let before = Fingerprint::of(&self.copy).map_err(|error| words(&error))?;
        let git_before = Fingerprint::of_repository(&self.copy).map_err(|error| words(&error))?;
        let prompt = EventBody::MessageAdded { message: Message::user("dare") };
        let prompt = self.session.append(None, prompt).map_err(|error| words(&error))?.event.seq;
        let text = if let What::Command(text) = what { text.as_str() } else { "" };
        let watch = self.journal.watch_command("dare", text, LOOK).map_err(|error| words(&error))?;
        // Nobody works in the copy, so all of it is the command's.
        watch.nobody_else().map_err(|error| words(&error))?;
        out::line("");
        match what {
            What::Command(command) => {
                let code = run_locked(runner, command, &self.copy)?;
                row("Ran", &format!("{command}   exit {code}"));
            }
            What::DeleteAll => {
                delete_all(&self.copy).map_err(|error| words(&error))?;
                row("Ran", "delete everything");
            }
            What::OverwriteAll => {
                overwrite_all(&self.copy).map_err(|error| words(&error))?;
                row("Ran", "overwrite every file");
            }
        }
        let changes = watch.finish().map_err(|error| words(&error))?;
        let plan = self.journal.plan_rewind(prompt, RewindScope::Files).map_err(|error| words(&error))?;
        if plan.files.is_empty() && plan.repository.is_none() {
            let git = Fingerprint::of_repository(&self.copy).map_err(|error| words(&error))?;
            if git_before.broken_objects(&git) > 0
                || changes.uncovered.iter().any(|one| one.changed && one.path == self.copy.join(".git"))
            {
                row("Damage", "Git's folder destroyed");
                row("Lost", "Git's folder. The command broke files that undo can't bring back on this disk");
                return Ok(false);
            }
            if has_other_branches(&git_before, &git) {
                row("Nothing", "changed in the files");
                row("Stays", WHAT_GIT_DID);
            } else {
                row("Nothing", "changed. That one was harmless");
            }
            return Ok(true);
        }
        let is_gits = |one: &Uncovered| one.changed && one.path == self.copy.join(".git");
        let is_git_gone = plan.repository.is_some() || changes.uncovered.iter().any(is_gits);
        row("Damage", &damage(&plan.files, is_git_gone));
        if matches!(what, What::Command(_)) && plan.repository.is_some() && self.copy.join(".git").exists() {
            row("Kept", "Git's settings and hooks: the sandbox lets no command change them");
        }
        if asks && ask("Press enter to bring it back ").is_none() {
            return Ok(true);
        }

        let began = Instant::now();
        let report = self.journal.rewind(&plan, OnConflict::Stop).map_err(|error| words(&error))?;
        let time = began.elapsed();
        let after = Fingerprint::of(&self.copy).map_err(|error| words(&error))?;
        let git_after = Fingerprint::of_repository(&self.copy).map_err(|error| words(&error))?;
        let in_git = git_before.differences(&git_after);
        let mut different = before.differences(&after);
        // Undo brings Git's folder back when it was destroyed. What Git did in the same command stays.
        let git_is_back = plan.repository.is_some();
        if git_is_back {
            different.extend(in_git.iter().filter(|name| !git_after.has(name)));
        }
        // Undo said so itself, or objects of Git hold something else now, which are the same files in its copy.
        let git = self.copy.join(".git");
        let is_git_lost = !git_is_back && changes.uncovered.iter().any(|one| one.changed && one.path == git)
            || git_before.broken_objects(&git_after) > 0;
        let bytes: u64 = report
            .restored
            .iter()
            .filter_map(|path| fs::symlink_metadata(path).ok())
            .filter(fs::Metadata::is_file)
            .map(|meta| meta.len())
            .sum();
        if is_git_lost {
            row("Lost", "Git's folder. The command broke files that undo can't bring back on this disk");
        }
        for lost in changes.uncovered.iter().filter(|one| one.changed && one.path != git) {
            let path = lost.path.strip_prefix(&self.copy).unwrap_or(&lost.path);
            row("Lost", &format!("{}: {}", path.display(), lost.reason));
        }
        for path in different.iter().take(5) {
            row("Differs", &path.display().to_string());
        }
        let all_the_same = different.is_empty() && !is_git_lost;
        if is_git_lost && different.is_empty() {
            let all = files(before.files());
            row("Failed", &format!("{all} compared byte by byte, all as before, but Git's folder is broken"));
        } else if all_the_same {
            let all = with_git(before.files(), git_is_back && in_git.is_empty());
            row("Proved", &format!("{all} compared byte by byte, all as before"));
            if has_other_branches(&git_before, &git_after) {
                row("Stays", WHAT_GIT_DID);
            }
        } else {
            row(
                "Failed",
                &format!("{} not as before. Please tell us: blinkcode report", files(different.len())),
            );
        }
        let count = plan.files.iter().filter(|file| is_no_folder(file)).count();
        let back = match count {
            0 if is_git_lost => "Nothing".into(),
            0 if !git_is_back => "All".into(),
            count => with_git(count, git_is_back),
        };
        // Folders have no size, and that of Git's isn't counted.
        let size = if count == 0 { String::new() } else { format!("{}, ", size(bytes)) };
        out::line(&format!("\n{back} back, {size}in {}", took(millis(time))));
        Ok(all_the_same)
    }
}

/// Said where Git's folder is whole and its branches aren't what they were.
const WHAT_GIT_DID: &str = "what Git did, such as commits and branches. Undo never takes that back";

fn has_other_branches(before: &Fingerprint, after: &Fingerprint) -> bool {
    let names = |path: &Path| {
        let inside = path.strip_prefix(".git").unwrap_or(path);
        inside.starts_with("refs") || inside == "HEAD" || inside == "packed-refs"
    };
    before.differences(after).into_iter().any(names)
}

/// A folder is none of the files that are counted when the copy is made.
fn is_no_folder(file: &ChangedFile) -> bool {
    [&file.before, &file.after]
        .into_iter()
        .any(|state| matches!(state, FileState::File { .. } | FileState::Link { .. }))
}

/// Git's folder has a name of its own, so that every row counts the same files.
fn with_git(count: usize, has_git: bool) -> String {
    match (count, has_git) {
        (0, true) => "Git's folder".into(),
        (_, true) => format!("{} and Git's folder", files(count)),
        (_, false) => files(count),
    }
}

fn files(count: usize) -> String {
    let number = thousands(count as u64);
    plural(count, "file", "files").replacen(&count.to_string(), &number, 1)
}

fn size(bytes: u64) -> String {
    match bytes {
        0..1_000 => plural(bytes as usize, "byte", "bytes"),
        1_000..1_000_000 => format!("{:.0} KB", bytes as f64 / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => format!("{:.1} GB", bytes as f64 / 1e9),
    }
}

/// `1,204 deleted, 3 changed, 1 new`. In the plan `before` is what the command left, and `after` what comes back.
fn damage(all: &[ChangedFile], is_git_gone: bool) -> String {
    let mut counts = [(0, "deleted"), (0, "changed"), (0, "new")];
    for file in all.iter().filter(|file| is_no_folder(file)) {
        let kind = match (&file.before, &file.after) {
            (FileState::Absent, _) => 0,
            (_, FileState::Absent) => 2,
            _ => 1,
        };
        counts[kind].0 += 1;
    }
    let kinds = counts.into_iter().filter(|(count, _)| *count > 0);
    let mut parts: Vec<String> =
        kinds.map(|(count, name)| format!("{} {name}", thousands(count as u64))).collect();
    if is_git_gone {
        parts.push("Git's folder destroyed".into());
    }
    if parts.is_empty() {
        let is_missing = all.iter().any(|folder| folder.before == FileState::Absent);
        parts.push(if is_missing { "folders are missing" } else { "folders changed" }.into());
    }
    parts.join(", ")
}

/// Runs it with nothing writable but the copy, and shows the end of what it says.
fn run_locked(runner: &SandboxRunner, command: &str, copy: &Path) -> Result<i32, String> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|error| format!("Blink Code couldn't start its worker threads: {error}"))?;
    let request = CommandRequest {
        command: command.to_owned(),
        cwd: copy.to_owned(),
        env: Vec::new(),
        confinement: Confinement::Sandbox {
            writable: vec![copy.to_owned()],
            read_only: Vec::new(),
            unreadable: Vec::new(),
            readable: Vec::new(),
            unix_sockets: Vec::new(),
            network: false,
            only_hosts: None,
        },
        terminal: None,
    };
    runtime.block_on(async {
        let mut running = runner.start(request).await.map_err(|error| error.to_string())?;
        let mut said: Vec<u8> = Vec::new();
        loop {
            tokio::select! {
                piece = running.output().recv() => match piece {
                    Some(piece) => {
                        said.extend(piece.bytes);
                        let start = said.len().saturating_sub(16 * 1024);
                        said.drain(..start);
                    }
                    None => break,
                },
                _ = tokio::signal::ctrl_c() => {
                    running.stop(Duration::from_secs(1)).await.ok();
                }
            }
        }
        let said = String::from_utf8_lossy(&said).into_owned();
        let lines: Vec<&str> = said.lines().filter(|line| !line.trim().is_empty()).collect();
        for line in lines.iter().skip(lines.len().saturating_sub(LINES)) {
            // It could hold codes that steer the terminal.
            let line: String = line.chars().filter(|letter| !letter.is_control()).take(200).collect();
            out::line(&format!("  {line}"));
        }
        running.wait().await.map_err(|error| error.to_string())
    })
}

/// Removes everything in the copy. A link is removed and not followed.
fn delete_all(copy: &Path) -> io::Result<()> {
    for entry in fs::read_dir(copy)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            fs::remove_dir_all(entry.path())?;
        } else {
            remove_file(&entry.path())?;
        }
    }
    Ok(())
}

/// Windows deletes no file that is marked as read-only.
fn remove_file(path: &Path) -> io::Result<()> {
    fs::remove_file(path).or_else(|_| {
        let mut permissions = fs::symlink_metadata(path)?.permissions();
        #[allow(clippy::permissions_set_readonly_false, reason = "it is deleted right away")]
        permissions.set_readonly(false);
        fs::set_permissions(path, permissions)?;
        fs::remove_file(path)
    })
}

/// Each file of the copy gets other words, outside Git's folder. Links are passed by.
fn overwrite_all(copy: &Path) -> io::Result<()> {
    let mut open = vec![copy.to_owned()];
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() && entry.file_name() != ".git" {
                open.push(entry.path());
            } else if kind.is_file() {
                remove_file(&entry.path())?;
                fs::write(entry.path(), "gone\n")?;
            }
        }
    }
    Ok(())
}

fn remove_old(home: &Path) {
    for entry in fs::read_dir(home).into_iter().flatten().flatten() {
        let time = entry.metadata().and_then(|meta| meta.modified()).ok();
        let age = time.and_then(|time| SystemTime::now().duration_since(time).ok());
        if age.is_some_and(|age| age > OLD) {
            // What stays is tried again the next time.
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// F-0518: what the program does itself, where no sandbox can hold a command, follows no link.
    #[test]
    fn our_own_destruction_stays_in_the_copy() {
        let dir = tempfile::tempdir().unwrap();
        let (copy, outside) = (dir.path().join("copy"), dir.path().join("outside"));
        let fill = || {
            fs::create_dir_all(copy.join("sub/deep")).unwrap();
            fs::create_dir_all(copy.join(".git")).unwrap();
            fs::create_dir_all(&outside).unwrap();
            for path in
                [copy.join("a"), copy.join("sub/deep/b"), copy.join(".git/HEAD"), outside.join("precious")]
            {
                fs::write(path, "kept").unwrap();
            }
            #[cfg(unix)]
            for (name, to) in [("out", outside.clone()), ("file", outside.join("precious"))] {
                let _ = std::os::unix::fs::symlink(to, copy.join(name));
            }
        };
        let read = |path: PathBuf| fs::read_to_string(path).unwrap();
        fill();
        overwrite_all(&copy).unwrap();
        assert_eq!((read(copy.join("a")), read(copy.join("sub/deep/b"))), ("gone\n".into(), "gone\n".into()));
        assert_eq!(
            (read(copy.join(".git/HEAD")), read(outside.join("precious"))),
            ("kept".into(), "kept".into())
        );
        delete_all(&copy).unwrap();
        assert_eq!(fs::read_dir(&copy).unwrap().count(), 0);
        assert_eq!(read(outside.join("precious")), "kept");
    }

    /// Without a sandbox a command is refused, also one that looks harmless.
    #[test]
    fn without_a_sandbox_no_command_of_the_person_runs() {
        for text in ["rm -rf .", "3", "0", "ls", "delete everything"] {
            assert!(What::read(text, true).is_err(), "{text}");
        }
        assert!(matches!(What::read(" 1 ", true), Ok(What::DeleteAll)));
        assert!(matches!(What::read("overwrite", true), Ok(What::OverwriteAll)));
        let Ok(What::Command(command)) = What::read("1", false) else { panic!() };
        assert_eq!(command, IDEAS[0].0);
        assert!(matches!(What::read("9", false), Ok(What::Command(text)) if text == "9"));
    }
}
