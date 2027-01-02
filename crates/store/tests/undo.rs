//! Taking back what tools and commands did to files.

#![allow(clippy::unwrap_used, clippy::print_stdout, reason = "a panic is a failed test")]

mod common;

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use blinkcode_api::{FileChange, FileJournal};
use blinkcode_protocol::report::FileCount;
#[cfg(unix)]
use blinkcode_protocol::report::RewindAction;
use blinkcode_store::{
    BaselineState, ChangeJournal, ChangeLimits, FileState, OnConflict, RewindScope, SessionWriter, Skips,
    Store, StoreError, UncoveredReason,
};
use common::*;

const LONG: Duration = Duration::from_secs(60);

struct Work {
    place: Place,
    session: SessionWriter,
    journal: ChangeJournal,
    root: PathBuf,
}

impl Work {
    fn new() -> Self {
        Self::with(ChangeLimits::default(), |_| {})
    }

    /// A project that `fill` made, before anything looked at it.
    fn with(limits: ChangeLimits, fill: impl FnOnce(&Path)) -> Self {
        let place = Place::new();
        fill(&place.project);
        let session = place.start();
        let root = place.project.canonicalize().unwrap();
        #[cfg(windows)]
        let root = PathBuf::from(root.to_str().unwrap().trim_start_matches(r"\\?\"));
        let journal = place.store.journal(&session, vec![root.clone()], limits).unwrap();
        Self { place, session, journal, root }
    }

    fn put(&self, path: &str, text: impl AsRef<[u8]>) {
        let path = self.root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn get(&self, path: &str) -> Vec<u8> {
        fs::read(self.root.join(path)).unwrap()
    }

    fn exists(&self, path: &str) -> bool {
        self.root.join(path).symlink_metadata().is_ok()
    }

    fn prompt(&self) -> u64 {
        add(&self.session, user("do it"))
    }

    fn edit(&self, path: &str, text: &str) -> Result<(), String> {
        let path = self.root.join(path);
        if path.is_file() {
            has_read(&self.journal, &path);
        }
        self.write(vec![(path, Some(text))])
    }

    fn write(&self, changes: Vec<(PathBuf, Option<&str>)>) -> Result<(), String> {
        let changes = changes
            .into_iter()
            .map(|(path, text)| FileChange { path, content: text.map(|t| t.as_bytes().to_vec()) })
            .collect();
        self.journal.apply("call", changes).map_err(|e| e.to_string())
    }

    /// Something else than the journal does something, as a command of the agent. Nobody else is
    /// at work: a slow disk would look like the person's hands.
    fn command(&self, run: impl FnOnce()) -> blinkcode_store::CommandChanges {
        let watch = self.journal.watch_command("call", "make", LONG).unwrap();
        watch.nobody_else().unwrap();
        run();
        watch.finish().unwrap()
    }

    fn back(&self, to_event: u64) -> u64 {
        let plan = self.journal.plan_rewind(to_event, RewindScope::Both).unwrap();
        assert!(plan.conflicts.is_empty(), "{:?}", plan.conflicts);
        self.journal.rewind(&plan, OnConflict::Stop).unwrap().event.unwrap()
    }

    /// Everything in the project but Git's own folder: bytes, modes and links.
    fn picture(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        let mut open = vec![self.root.clone()];
        while let Some(folder) = open.pop() {
            // A command may have deleted the project itself.
            for entry in fs::read_dir(&folder).into_iter().flatten() {
                let entry = entry.unwrap();
                let (path, meta) = (entry.path(), entry.metadata().unwrap());
                if entry.file_name() == ".git" {
                    continue;
                }
                let mut what = if meta.is_symlink() {
                    format!("link to {}", fs::read_link(&path).unwrap().display())
                } else if meta.is_dir() {
                    open.push(path.clone());
                    "folder".into()
                } else {
                    format!("{} bytes {}", meta.len(), blake3::hash(&fs::read(&path).unwrap()))
                };
                #[cfg(unix)]
                if !meta.is_symlink() {
                    what += &format!(
                        " {:o}",
                        std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o777
                    );
                }
                #[cfg(windows)]
                {
                    what += if meta.permissions().readonly() && meta.is_file() { " readonly" } else { "" };
                }
                out.insert(path.strip_prefix(&self.root).unwrap().to_string_lossy().into_owned(), what);
            }
        }
        out
    }
}

/// CC-743, CC-744, CX-201, OC-052, STATE-003, STATE-196, STATE-205.
#[test]
fn undo_and_redo_of_edits_and_conversation() {
    let work = Work::new();
    work.put("a.txt", "one");
    let first = work.prompt();
    work.edit("a.txt", "two").unwrap();
    work.edit("new/deep/b.txt", "made").unwrap();
    let second = work.prompt();
    work.edit("a.txt", "three").unwrap();
    work.write(vec![(work.root.join("new/deep/b.txt"), None)]).unwrap();
    let after = work.picture();

    let undo = work.back(second);
    assert_eq!((work.get("a.txt"), work.get("new/deep/b.txt")), (b"two".to_vec(), b"made".to_vec()));
    let undo_all = work.back(first);
    assert_eq!(work.get("a.txt"), b"one");
    assert!(!work.exists("new"), "folders that were made go as well");
    let messages = || work.session.reader().unwrap().replay(None).unwrap().messages.len();
    assert_eq!(messages(), 0);

    work.back(undo_all);
    assert_eq!(work.get("new/deep/b.txt"), b"made");
    assert_eq!(messages(), 1);
    work.back(undo);
    assert_eq!(work.picture(), after);
    assert_eq!(messages(), 2);

    // From a fresh process, the same.
    let id = work.session.id().clone();
    let Work { place, session, journal, root } = work;
    drop((session, journal));
    let session = place.store.resume(&id).unwrap();
    let journal = place.store.journal(&session, vec![root.clone()], ChangeLimits::default()).unwrap();
    let work = Work { place, session, journal, root };
    work.back(first);
    assert_eq!(work.get("a.txt"), b"one");
}

/// AGENT-094: files that subagents changed go back as well, whichever agent it was.
#[test]
fn what_subagents_changed_is_taken_back_too() {
    let work = Work::new();
    for i in 0..5 {
        work.put(&format!("{i}.txt"), "old");
    }
    let prompt = work.prompt();
    for i in 0..5 {
        let agent = work.journal.for_agent(Some(&format!("agent-{}", i % 2)));
        let path = work.root.join(format!("{i}.txt"));
        has_read(&agent, &path);
        agent.apply("c", vec![FileChange { path, content: Some(b"new".to_vec()) }]).unwrap();
    }
    let changes = {
        let agent = work.journal.for_agent(Some("agent-3"));
        let watch = agent.watch_command("c", "make", LONG).unwrap();
        watch.nobody_else().unwrap();
        work.put("made.txt", "by a command of an agent");
        watch.finish().unwrap()
    };
    assert_eq!(changes.files.len(), 1);
    assert_eq!(work.journal.changed_since(prompt).unwrap().len(), 6);
    work.back(prompt);
    assert!((0..5).all(|i| work.get(&format!("{i}.txt")) == b"old") && !work.exists("made.txt"));
}

/// STATE-055, STATE-056, STATE-057, STATE-058.
#[test]
fn files_and_conversation_go_back_alone_or_together() {
    let work = Work::new();
    work.put("a.txt", "one");
    let prompt = work.prompt();
    work.edit("a.txt", "two").unwrap();
    let messages = || work.session.reader().unwrap().replay(None).unwrap().messages.len();

    let plan = work.journal.plan_rewind(prompt, RewindScope::Conversation).unwrap();
    assert!(plan.files.is_empty());
    let undo = work.journal.rewind(&plan, OnConflict::Stop).unwrap().event.unwrap();
    assert_eq!((work.get("a.txt"), messages()), (b"two".to_vec(), 0));
    let plan = work.journal.plan_rewind(undo, RewindScope::Conversation).unwrap();
    work.journal.rewind(&plan, OnConflict::Stop).unwrap();
    assert_eq!(messages(), 1);

    let plan = work.journal.plan_rewind(prompt, RewindScope::Files).unwrap();
    work.journal.rewind(&plan, OnConflict::Stop).unwrap();
    assert_eq!((work.get("a.txt"), messages()), (b"one".to_vec(), 1));

    for nowhere in [0, 999_999] {
        let error = work.journal.plan_rewind(nowhere, RewindScope::Both).unwrap_err();
        assert!(matches!(error, StoreError::NoSuchEvent { .. }));
    }
    assert_eq!(work.get("a.txt"), b"one");
}

/// STATE-004, STATE-069: never over what somebody else did since.
#[test]
fn a_file_somebody_else_changed_is_only_replaced_when_the_person_says_so() {
    let work = Work::new();
    work.put("ours.txt", "one");
    work.put("theirs.txt", "one");
    work.put("between.txt", "one");
    let prompt = work.prompt();
    for file in ["ours.txt", "theirs.txt", "between.txt"] {
        work.edit(file, "agent").unwrap();
    }
    work.edit("made.txt", "agent").unwrap();
    work.put("theirs.txt", "person");
    work.put("made.txt", "person's too");
    // Their change, and then another of ours on top of it, which hides it.
    work.put("between.txt", "person, then");
    work.edit("between.txt", "agent again").unwrap();

    let plan = work.journal.plan_rewind(prompt, RewindScope::Files).unwrap();
    let mut conflicts: Vec<_> =
        plan.conflicts.iter().map(|c| c.path.file_name().unwrap().to_str().unwrap()).collect();
    conflicts.sort_unstable();
    assert_eq!(conflicts, ["between.txt", "made.txt", "theirs.txt"]);
    let refused = work.journal.rewind(&plan, OnConflict::Stop).unwrap_err().to_string();
    assert!(refused.contains("3 files were changed by someone else"), "{refused}");
    assert_eq!(work.get("ours.txt"), b"agent", "nothing was changed");

    let overwrite = OnConflict::Overwrite(vec![work.root.join("theirs.txt")]);
    let done = work.journal.rewind(&plan, overwrite).unwrap();
    assert_eq!(done.kept.len(), 2);
    assert_eq!((work.get("ours.txt"), work.get("theirs.txt")), (b"one".to_vec(), b"one".to_vec()));
    assert_eq!(
        (work.get("between.txt"), work.get("made.txt")),
        (b"agent again".to_vec(), b"person's too".to_vec())
    );
    // And even that can be taken back.
    let plan = work.journal.plan_rewind(done.event.unwrap(), RewindScope::Files).unwrap();
    work.journal.rewind(&plan, OnConflict::Keep).unwrap();
    assert_eq!(work.get("theirs.txt"), b"person");
}

/// A change after the plan was shown counts as well.
#[test]
fn the_plan_is_checked_again_when_it_is_carried_out() {
    let work = Work::new();
    work.put("a.txt", "one");
    let prompt = work.prompt();
    work.edit("a.txt", "two").unwrap();
    let plan = work.journal.plan_rewind(prompt, RewindScope::Both).unwrap();
    work.put("a.txt", "person");
    assert!(work.journal.rewind(&plan, OnConflict::Stop).is_err());
    assert_eq!(work.journal.rewind(&plan, OnConflict::Overwrite(vec![])).unwrap().kept.len(), 1);
    assert_eq!(work.get("a.txt"), b"person");
}

/// STATE-094, STATE-096, STATE-110.
#[test]
fn an_edit_of_a_file_the_agent_has_not_seen_is_refused() {
    let work = Work::new();
    work.put("a.txt", "one");
    let path = work.root.join("a.txt");
    let refused = work.write(vec![(path.clone(), Some("two"))]).unwrap_err();
    assert!(refused.contains("read it first"), "{refused}");
    has_read(&work.journal, &path);
    // Another file in its place, of the same size.
    fs::write(work.root.join("tmp"), "uno").unwrap();
    fs::rename(work.root.join("tmp"), &path).unwrap();
    let refused = work.write(vec![(path.clone(), Some("two"))]).unwrap_err();
    assert!(refused.contains("read it again"), "{refused}");
    let other = work.journal.for_agent(Some("helper"));
    has_read(&other, &path);
    assert!(work.write(vec![(path.clone(), Some("two"))]).is_err(), "what another agent read doesn't count");
    work.edit("a.txt", "two").unwrap();
    work.edit("a.txt", "three").unwrap();
    let stale = other.apply("c", vec![FileChange { path: path.clone(), content: None }]).unwrap_err();
    assert!(stale.to_string().contains("changed after the last read"), "{stale}");
    fs::remove_file(&path).unwrap();
    assert!(work.write(vec![(path, Some("four"))]).unwrap_err().contains("deleted"));
}

/// What a step back did to a file is no work of somebody else: one that it took away can be made again, and one that it
/// put back has to be read again, with the reason.
#[test]
fn a_step_back_is_known_to_the_next_edit() {
    let work = Work::new();
    work.put("a.txt", "one");
    let (a, new) = (work.root.join("a.txt"), work.root.join("new.txt"));
    let first = work.prompt();
    work.edit("a.txt", "two").unwrap();
    work.edit("new.txt", "made").unwrap();
    let undo = work.back(first);
    assert!(!work.exists("new.txt"));
    let refused = work.write(vec![(a.clone(), Some("three"))]).unwrap_err();
    assert!(refused.contains("went back with /undo") && refused.contains("read it again"), "{refused}");
    // A redo puts back what the agent made, so it knows it.
    work.back(undo);
    work.write(vec![(a.clone(), Some("three")), (new.clone(), Some("made better"))]).unwrap();

    work.back(first);
    work.write(vec![(new.clone(), Some("made anew"))]).unwrap();
    assert_eq!(work.get("new.txt"), b"made anew");
    work.edit("a.txt", "four").unwrap();
    // What somebody else does after that is still told.
    fs::remove_file(&new).unwrap();
    assert!(work.write(vec![(new, Some("again"))]).unwrap_err().contains("deleted after the last read"));
    // So is that of a file the person made where the undo had taken one away, once the agent has read it.
    let second = work.prompt();
    work.write(vec![(work.root.join("new.txt"), Some("mine"))]).unwrap();
    work.back(second);
    work.put("new.txt", "by hand");
    has_read(&work.journal, &work.root.join("new.txt"));
    fs::remove_file(work.root.join("new.txt")).unwrap();
    let refused = work.write(vec![(work.root.join("new.txt"), Some("again"))]).unwrap_err();
    assert!(refused.contains("deleted after the last read"), "{refused}");
    let third = work.prompt();
    work.edit("a.txt", "five").unwrap();
    work.back(third);
    fs::remove_file(&a).unwrap();
    assert!(work.write(vec![(a, Some("six"))]).unwrap_err().contains("deleted after the last read"));
}

/// CX-133's apply_patch: all files or none.
#[test]
fn a_change_of_many_files_is_all_or_nothing() {
    let work = Work::new();
    work.put("a.txt", "one");
    work.put("b.txt", "one");
    work.put("folder/x", "");
    let before = work.picture();
    let all = |last: PathBuf| {
        for file in ["a.txt", "b.txt"] {
            has_read(&work.journal, &work.root.join(file));
        }
        work.write(vec![
            (work.root.join("a.txt"), Some("two")),
            (work.root.join("b.txt"), None),
            (work.root.join("made/c.txt"), Some("new")),
            (last, Some("x")),
        ])
    };
    let refused = all(work.root.join("folder")).unwrap_err();
    assert!(refused.contains("folder") && refused.contains("Nothing was changed"), "{refused}");
    assert_eq!(work.picture(), before);
    assert!(all(work.root.join("a.txt")).unwrap_err().contains("named twice"));
    all(work.root.join("d.txt")).unwrap();
    assert_eq!(work.get("made/c.txt"), b"new");
    assert!(!work.exists("b.txt"));
    let left: Vec<_> = work.picture().into_keys().filter(|name| name.contains("tmp")).collect();
    assert!(left.is_empty(), "{left:?}");
}

/// STATE-026, STATE-104, STATE-105, STATE-112.
#[test]
fn nothing_is_written_outside_what_was_allowed() {
    let work = Work::new();
    let outside = work.place.dir.path().canonicalize().unwrap().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("secret"), "keep").unwrap();
    work.put("in/x", "");
    let refuse = |path: PathBuf| {
        let refused = work.write(vec![(path.clone(), Some("gone"))]).unwrap_err();
        assert!(!refused.is_empty());
        assert_eq!(fs::read_to_string(outside.join("secret")).unwrap(), "keep", "{}", path.display());
        refused
    };
    refuse(work.root.join("../outside/secret"));
    refuse(work.root.join("in/../../outside/new"));
    refuse(work.root.join("nowhere/../../outside/new"));
    refuse(outside.join("secret"));
    refuse(work.root.join("a\0b"));
    refuse(work.root.clone());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, work.root.join("way")).unwrap();
        std::os::unix::fs::symlink(outside.join("secret"), work.root.join("link")).unwrap();
        std::os::unix::fs::symlink(outside.join("nothing"), work.root.join("dangling")).unwrap();
        std::os::unix::fs::symlink("loop", work.root.join("loop")).unwrap();
        has_read(&work.journal, &work.root.join("link"));
        assert!(refuse(work.root.join("link")).contains("outside"));
        refuse(work.root.join("way/secret"));
        refuse(work.root.join("way/new"));
        refuse(work.root.join("dangling"));
        refuse(work.root.join("loop"));
    }
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
    // Somebody says yes, to this file and this call.
    let real = outside.join("secret");
    #[cfg(windows)]
    let real = PathBuf::from(real.to_str().unwrap().trim_start_matches(r"\\?\"));
    work.journal.allow("call", vec![real.clone()]);
    let prompt = work.prompt();
    has_read(&work.journal, &real);
    // One of another agent can have the same id at the same time. It opens nothing, and takes nothing away.
    let other = work.journal.for_agent(Some("a1"));
    has_read(&other, &real);
    let theirs = |text: &str| vec![FileChange { path: real.clone(), content: Some(text.into()) }];
    assert!(other.apply("call", theirs("theirs")).unwrap_err().to_string().contains("outside"));
    other.allow("call", vec![outside.join("another")]);
    // A formatter writes once more in the same call.
    for text in ["change", "changed"] {
        work.write(vec![(real.clone(), Some(text))]).unwrap();
    }
    assert_eq!(fs::read_to_string(&real).unwrap(), "changed");
    // The next call can have the same id again.
    work.journal.allow("call", Vec::new());
    assert!(work.write(vec![(real.clone(), Some("again"))]).unwrap_err().contains("outside"));
    work.back(prompt);
    assert_eq!(fs::read_to_string(&real).unwrap(), "keep");
}

/// STATE-061, STATE-026: a folder is swapped for a link again and again while files are written.
#[cfg(unix)]
#[test]
fn swapping_a_folder_for_a_link_leads_nowhere() {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    let work = Work::new();
    let outside = work.place.dir.path().canonicalize().unwrap().join("outside");
    fs::create_dir(&outside).unwrap();
    let (folder, aside, link) = (work.root.join("sub"), work.root.join("aside"), work.root.join("link"));
    fs::create_dir(&folder).unwrap();
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    let done = AtomicBool::new(false);
    let written = std::thread::scope(|scope| {
        scope.spawn(|| {
            while !done.load(Relaxed) {
                // An empty moment in between, in which the journal may make the folder itself.
                let _ = fs::rename(&folder, &aside);
                let _ = fs::rename(&link, &folder);
                let _ = fs::rename(&folder, &link);
                let _ = fs::rename(&aside, &folder);
            }
        });
        let write = |i: &i32| work.write(vec![(folder.join(i.to_string()), Some("x"))]).is_ok();
        let written = (0..2000).filter(write).count();
        done.store(true, Relaxed);
        written
    });
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0, "after {written} files that were written");
}

/// STATE-065: two names that look the same, on disks that tell them apart and on others.
#[test]
fn names_that_look_the_same_are_kept_apart() {
    let work = Work::new();
    work.put("caf\u{e9}", "one");
    work.put("cafe\u{301}", "two");
    let before = work.picture();
    let prompt = work.prompt();
    work.command(|| {
        for name in before.keys() {
            fs::remove_file(work.root.join(name)).unwrap();
        }
    });
    work.back(prompt);
    assert_eq!(work.picture(), before);
}

/// STATE-062, STATE-063, STATE-060, STATE-111, STATE-072.
#[cfg(unix)]
#[test]
fn an_edit_keeps_mode_link_attributes_and_the_other_name() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
    let work = Work::new();
    work.put("run.sh", "one");
    let path = work.root.join("run.sh");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o4751)).unwrap();
    fs::hard_link(&path, work.root.join("other")).unwrap();
    symlink("run.sh", work.root.join("link")).unwrap();
    let marked = rustix::fs::setxattr(&path, "user.note", b"hello", rustix::fs::XattrFlags::empty()).is_ok();
    let prompt = work.prompt();
    work.edit("link", "two").unwrap();
    assert!(work.root.join("link").symlink_metadata().unwrap().is_symlink(), "the link is still one");
    assert_eq!((work.get("run.sh"), work.get("other")), (b"two".to_vec(), b"one".to_vec()));
    let meta = fs::metadata(&path).unwrap();
    assert_eq!(meta.mode() & 0o7777, 0o751, "all but the right to run as somebody else");
    let note = || {
        let mut value = Vec::with_capacity(99);
        rustix::fs::getxattr(&path, "user.note", rustix::buffer::spare_capacity(&mut value)).unwrap();
        value
    };
    if marked {
        assert_eq!(note(), b"hello");
    }
    work.command(|| fs::remove_file(&path).unwrap());
    work.back(prompt);
    assert_eq!((work.get("run.sh"), fs::metadata(&path).unwrap().mode() & 0o777), (b"one".to_vec(), 0o751));
    if marked {
        assert_eq!(note(), b"hello");
    }
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
    assert!(
        rustix::process::geteuid().is_root() || work.edit("run.sh", "x").unwrap_err().contains("read-only")
    );
}

/// STATE-075, STATE-076.
#[test]
fn line_ends_and_encoding_survive_an_edit_and_an_undo() {
    let work = Work::new();
    work.put("dos.txt", "a\r\nb\r\n");
    work.put("wide.txt", b"\xff\xfea\0\n\0");
    let prompt = work.prompt();
    work.edit("dos.txt", "a\nc\n").unwrap();
    work.edit("wide.txt", "b\n").unwrap();
    assert_eq!(work.get("dos.txt"), b"a\r\nc\r\n");
    assert_eq!(work.get("wide.txt"), b"\xff\xfeb\0\n\0");
    work.back(prompt);
    assert_eq!(
        (work.get("dos.txt"), work.get("wide.txt")),
        (b"a\r\nb\r\n".to_vec(), b"\xff\xfea\0\n\0".to_vec())
    );
}

/// STATE-074, STATE-082, OC-121, CC-745: works without Git, and covers what Git would not.
#[test]
fn what_a_command_destroyed_comes_back() {
    let work = Work::with(ChangeLimits::default(), |root| {
        fs::write(root.join(".gitignore"), ".env\n").unwrap();
        fs::write(root.join(".env"), "KEY=1").unwrap();
        fs::write(root.join("big.bin"), noise(3 << 20, 1)).unwrap();
        fs::create_dir_all(root.join("src/empty")).unwrap();
        fs::write(root.join("src/main.rs"), "fn main() {}").unwrap();
    });
    assert_eq!(work.journal.baseline(), BaselineState::NotStarted);
    work.journal.prepare().unwrap();
    assert_eq!(work.journal.baseline(), BaselineState::Ready);
    let before = work.picture();
    let prompt = work.prompt();
    let changes = work.command(|| {
        fs::remove_dir_all(work.root.join("src")).unwrap();
        fs::remove_file(work.root.join(".env")).unwrap();
        fs::write(work.root.join("big.bin"), "small").unwrap();
        fs::write(work.root.join("new"), "new").unwrap();
    });
    assert_eq!(changes.files.len(), 6, "{:?}", changes.files);
    if cfg!(target_os = "macos") || std::env::var_os("BLINKCODE_TEST_CLONES").is_some() {
        let changes = fs::read_dir(work.place.store.data().join("changes")).unwrap().next().unwrap().unwrap();
        assert_eq!(fs::read_dir(changes.path().join("clones")).unwrap().count(), 1, "big.bin is a clone");
    }
    assert!(changes.uncovered.is_empty());
    let after = work.picture();
    let undo = work.back(prompt);
    assert_eq!(work.picture(), before);
    work.back(undo);
    assert_eq!(work.picture(), after);
    let quiet = work.command(|| {});
    assert!(quiet.files.is_empty(), "{:?}", quiet.files);
}

/// Edits and commands on the same files, in one turn, and a person who works beside it.
#[test]
fn edits_and_commands_are_one_history() {
    let work = Work::new();
    work.put("a.txt", "0");
    work.put("person.txt", "0");
    work.journal.prepare().unwrap();
    let prompt = work.prompt();
    work.edit("a.txt", "1").unwrap();
    work.command(|| work.put("a.txt", "2"));
    work.edit("a.txt", "3").unwrap();
    work.put("person.txt", "1");
    let watch = work.journal.watch_command("x", "make", LONG).unwrap();
    watch.nobody_else().unwrap();
    work.edit("b.txt", "made while a command ran").unwrap();
    work.put("b.txt", "and changed by it");
    let changes = watch.finish().unwrap();
    assert_eq!(changes.files.len(), 1, "{:?}", changes.files);
    let changed = work.journal.changed_since(prompt).unwrap();
    assert_eq!(changed.len(), 2, "the person's own change is not ours: {changed:?}");
    work.back(prompt);
    assert_eq!((work.get("a.txt"), work.get("person.txt")), (b"0".to_vec(), b"1".to_vec()));
    assert!(!work.exists("b.txt"));
}

/// STATE-151: the program died while a command ran.
#[test]
fn changes_of_a_command_that_outlived_the_program_are_still_covered() {
    let work = Work::new();
    work.put("a.txt", "0");
    let prompt = work.prompt();
    let watch = work.journal.watch_command("x", "make", LONG).unwrap();
    watch.nobody_else().unwrap();
    work.put("a.txt", "1");
    let id = work.session.id().clone();
    let Work { place, session, journal, root } = work;
    drop((watch, session, journal));
    let session = place.store.resume(&id).unwrap();
    let journal = place.store.journal(&session, vec![root.clone()], ChangeLimits::default()).unwrap();
    journal.prepare().unwrap();
    let work = Work { place, session, journal, root };
    work.back(prompt);
    assert_eq!(work.get("a.txt"), b"0");
}

/// STATE-071, STATE-107, STATE-109: what is not covered is said before and after.
#[test]
fn what_is_left_out_is_named() {
    let limits = ChangeLimits {
        folder_files: 3,
        command_file: 1000,
        exclude: vec!["*.iso".into()],
        ..ChangeLimits::default()
    };
    let work = Work::with(limits, |root| {
        for i in 0..5 {
            fs::create_dir_all(root.join("node_modules")).unwrap();
            fs::write(root.join(format!("node_modules/{i}")), "x").unwrap();
        }
        fs::write(root.join("x.iso"), "x").unwrap();
        fs::write(root.join("a.txt"), "x").unwrap();
    });
    let prompt = work.prompt();
    let watch = work.journal.watch_command("c", "make", LONG).unwrap();
    watch.nobody_else().unwrap();
    let names = |list: &[blinkcode_store::Uncovered]| -> Vec<(String, UncoveredReason, bool)> {
        list.iter()
            .map(|u| (u.path.file_name().unwrap().to_str().unwrap().into(), u.reason, u.changed))
            .collect()
    };
    use UncoveredReason::{Excluded, Ignored};
    assert_eq!(
        names(watch.uncovered()),
        [("node_modules".into(), Ignored, false), ("x.iso".into(), Excluded, false)]
    );
    fs::remove_dir_all(work.root.join("node_modules")).unwrap();
    fs::remove_file(work.root.join("a.txt")).unwrap();
    let changes = watch.finish().unwrap();
    assert!(names(&changes.uncovered).contains(&("node_modules".into(), Ignored, true)), "{changes:?}");
    let plan = work.journal.plan_rewind(prompt, RewindScope::Files).unwrap();
    assert_eq!(names(&plan.uncovered), [("node_modules".into(), Ignored, true)]);
    let shown = work.journal.describe(&plan, "do it".into(), 10);
    assert_eq!((shown.file_count, shown.files[0].path.as_str()), (1, "a.txt"));
    assert_eq!(shown.files[0].lines, Some((1, 0)));
    assert!(shown.files[0].not_in_git);
    assert_eq!(shown.uncovered[0].reason, "large folder that can be recreated");
    work.journal.rewind(&plan, OnConflict::Stop).unwrap();
    assert!(work.exists("a.txt"));
}

/// What an ignore file names, and what an interpreter writes beside the code, goes back and is only counted.
#[test]
fn ignored_files_go_back_without_being_listed() {
    let work = Work::with(ChangeLimits::default(), |root| {
        fs::write(root.join(".gitignore"), "*.log\n").unwrap();
        fs::write(root.join("a.py"), "one").unwrap();
    });
    let prompt = work.prompt();
    work.journal.prepare().unwrap();
    work.command(|| {
        work.put("a.py", "two");
        work.put("a.log", "noise");
        work.put("__pycache__/a.pyc", "bytes");
    });
    let plan = work.journal.plan_rewind(prompt, RewindScope::Files).unwrap();
    let shown = work.journal.describe(&plan, "do it".into(), 1);
    assert_eq!(shown.files[0].path, "a.py", "what a person knows comes first");
    assert_eq!((shown.file_count, shown.ignored), (3, 2), "their folder goes along");
    work.journal.rewind(&plan, OnConflict::Stop).unwrap();
    assert!(!work.exists("a.log") && !work.exists("__pycache__"));
}

/// A session goes on in a copy of its project, where a file has the same name and the same content. Undo
/// leaves it alone, says which folder the earlier changes are in, and takes them back only there.
#[test]
fn undo_works_only_in_the_folder_that_was_changed() {
    let work = Work::with(ChangeLimits::default(), |root| fs::write(root.join("a.txt"), "one").unwrap());
    let prompt = work.prompt();
    work.journal.prepare().unwrap();
    work.edit("new.txt", "same").unwrap();
    work.command(|| work.put("a.txt", "two"));
    let Work { place, session, journal, root } = work;
    drop(journal);
    let copy = place.dir.path().canonicalize().unwrap().join("copy");
    fs::create_dir(&copy).unwrap();
    fs::write(copy.join("a.txt"), "two").unwrap();
    fs::write(copy.join("new.txt"), "same").unwrap();

    let open =
        |root: &Path| place.store.journal(&session, vec![root.to_owned()], ChangeLimits::default()).unwrap();
    let there = open(&copy);
    there.prepare().unwrap();
    let plan = there.plan_rewind(prompt, RewindScope::Both).unwrap();
    assert_eq!(plan.files, []);
    let reasons: Vec<_> = plan.uncovered.iter().map(|one| (one.path.as_path(), one.reason)).collect();
    assert_eq!(reasons, [(plain(&root).as_path(), UncoveredReason::Elsewhere)]);

    // What it changes here is taken back here, and nothing else.
    let second = add(&session, user("and here"));
    let watch = there.watch_command("call", "make", LONG).unwrap();
    watch.nobody_else().unwrap();
    fs::write(copy.join("here.txt"), "x").unwrap();
    watch.finish().unwrap();
    let plan = there.plan_rewind(prompt, RewindScope::Files).unwrap();
    there.rewind(&plan, OnConflict::Stop).unwrap();
    assert!(!copy.join("here.txt").exists());
    assert_eq!(fs::read(copy.join("new.txt")).unwrap(), b"same");
    assert_eq!(fs::read(copy.join("a.txt")).unwrap(), b"two");
    drop(there);

    let back = open(&root);
    let only_there = back.plan_rewind(second, RewindScope::Files).unwrap();
    assert_eq!((only_there.files.len(), only_there.uncovered[0].path.as_path()), (0, plain(&copy).as_path()));
    let plan = back.plan_rewind(prompt, RewindScope::Files).unwrap();
    assert_eq!(plan.files.len(), 2);
    back.rewind(&plan, OnConflict::Stop).unwrap();
    assert!(!root.join("new.txt").exists());
    assert_eq!(fs::read(root.join("a.txt")).unwrap(), b"one");
    // And once more there: the same history, not a third one.
    drop(back);
    open(&copy);
    assert_eq!(fs::read_dir(place.store.data().join("changes")).unwrap().count(), 2);
}

/// As the store names a real path.
fn plain(path: &Path) -> PathBuf {
    let path = path.canonicalize().unwrap();
    path.to_str().unwrap().trim_start_matches(r"\\?\").into()
}

/// A project that was renamed is the same one, and another folder in its old place isn't.
#[test]
fn undo_goes_with_a_folder_that_moves() {
    let work = Work::with(ChangeLimits::default(), |_| {});
    let prompt = work.prompt();
    work.journal.prepare().unwrap();
    work.command(|| work.put("new.txt", "same"));
    let Work { place, session, journal, root } = work;
    drop(journal);
    // Without it the disk can't tell one folder from another. In CI it has to, or this would show nothing.
    #[cfg(unix)]
    let born = blinkcode_config::OnDisk::at(&root).unwrap().born;
    #[cfg(not(unix))]
    let born = fs::metadata(&root).unwrap().created().ok();
    if born.is_none() {
        assert!(std::env::var_os("CI").is_none(), "this disk doesn't keep when a folder was made");
        return;
    }
    let moved = root.with_file_name("renamed");
    fs::rename(&root, &moved).unwrap();
    fs::create_dir(&root).unwrap();
    fs::write(root.join("new.txt"), "same").unwrap();
    let plan = |root: &Path| {
        let journal = place.store.journal(&session, vec![root.to_owned()], ChangeLimits::default()).unwrap();
        let plan = journal.plan_rewind(prompt, RewindScope::Files).unwrap();
        (plan.files.len(), plan.uncovered.iter().map(|one| one.reason).collect::<Vec<_>>())
    };
    assert_eq!(plan(&root), (0, vec![UncoveredReason::Replaced]));
    let journal = place.store.journal(&session, vec![root.clone()], ChangeLimits::default()).unwrap();
    let there = journal.plan_rewind(prompt, RewindScope::Files).unwrap();
    let shown = journal.describe(&there, String::new(), 9);
    let place_now = plain(&root).display().to_string();
    assert!(shown.uncovered.is_empty() && shown.notes[0].contains(&place_now), "{shown:?}");
    drop(journal);
    assert_eq!(plan(&moved), (1, vec![]));
    assert_eq!(plan(&root), (0, vec![UncoveredReason::Elsewhere]), "now it is known where that one is");
}

/// A command deletes the project and makes it again. It is the same one for undo, also in the next run.
#[test]
fn a_project_that_was_made_again_keeps_its_undo() {
    let work = Work::with(ChangeLimits::default(), |root| fs::write(root.join("a.txt"), "one").unwrap());
    let prompt = work.prompt();
    work.journal.prepare().unwrap();
    work.command(|| {
        fs::remove_dir_all(&work.root).unwrap();
        work.put("b.txt", "two");
    });
    let Work { place, session, journal, root } = work;
    drop(journal);
    let journal = place.store.journal(&session, vec![root.clone()], ChangeLimits::default()).unwrap();
    let plan = journal.plan_rewind(prompt, RewindScope::Files).unwrap();
    assert_eq!((plan.files.len(), plan.uncovered.len()), (2, 0), "{plan:?}");
    journal.rewind(&plan, OnConflict::Stop).unwrap();
    assert_eq!(fs::read(root.join("a.txt")).unwrap(), b"one");
}

/// Histories of 0.1.2 don't say which folder they belong to. The last look at it knows.
#[test]
fn a_history_from_before_stays_with_its_folder() {
    for is_copy in [false, true] {
        let work = Work::with(ChangeLimits::default(), |_| {});
        let prompt = work.prompt();
        work.journal.prepare().unwrap();
        work.command(|| work.put("new.txt", "same"));
        let Work { place, session, journal, root } = work;
        drop(journal);
        let changes = fs::read_dir(place.store.data().join("changes")).unwrap().next().unwrap().unwrap();
        let db = rusqlite::Connection::open(changes.path().join("undo-v1.sqlite")).unwrap();
        db.execute_batch("DROP TABLE folder; DROP TABLE elsewhere").unwrap();
        drop(db);
        let folder = if is_copy { place.dir.path().join("copy") } else { root };
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("new.txt"), "same").unwrap();
        let journal = place.store.journal(&session, vec![folder], ChangeLimits::default()).unwrap();
        let plan = journal.plan_rewind(prompt, RewindScope::Files).unwrap();
        assert_eq!(plan.files.len(), usize::from(!is_copy));
    }
}

/// Static programs up to 0.1.3 never knew when a folder was made. What they wrote without it goes on, and knows it
/// from then on: with the folder in the history, and also without that and without its number.
#[test]
fn a_history_without_the_moment_goes_on_and_learns_it() {
    for has_folder in [true, false] {
        let work = Work::with(ChangeLimits::default(), |_| {});
        let prompt = work.prompt();
        work.journal.prepare().unwrap();
        work.command(|| work.put("new.txt", "same"));
        let Work { place, session, journal, root } = work;
        drop(journal);
        let changes = fs::read_dir(place.store.data().join("changes")).unwrap().next().unwrap().unwrap();
        let open = || rusqlite::Connection::open(changes.path().join("undo-v1.sqlite")).unwrap();
        let without = if has_folder {
            "UPDATE folder SET identity = NULL"
        } else {
            "DROP TABLE folder; DROP TABLE elsewhere; UPDATE known SET number = 0 WHERE path = ''"
        };
        open().execute_batch(without).unwrap();
        let file = session.path().with_file_name("project.json");
        let mut known: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        let moment = known.as_object_mut().unwrap().remove("folder");
        fs::write(&file, known.to_string()).unwrap();

        let journal = place.store.journal(&session, vec![root.clone()], ChangeLimits::default()).unwrap();
        let plan = journal.plan_rewind(prompt, RewindScope::Files).unwrap();
        assert_eq!((plan.files.len(), plan.uncovered.len()), (1, 0), "{has_folder}: {plan:?}");
        drop(journal);
        let learned: Option<String> =
            open().query_row("SELECT identity FROM folder", [], |row| row.get(0)).unwrap();
        assert_eq!(learned.as_deref(), moment.as_ref().and_then(|moment| moment.as_str()), "{has_folder}");
    }
}

/// While a command of the agent runs, the person runs one of their own with `!`. Nobody can tell whose work
/// is whose, so undo asks, whatever the terminal says about its window.
#[test]
fn what_the_person_runs_meanwhile_is_asked_about() {
    let work = Work::with(ChangeLimits::default(), |root| {
        fs::write(root.join("notes.txt"), "mine").unwrap();
        fs::write(root.join("old.txt"), "old").unwrap();
    });
    let prompt = work.prompt();
    work.journal.prepare().unwrap();
    let run = |theirs: &dyn Fn(), person: bool| {
        let watch = work.journal.watch_command("call", "make", LONG).unwrap();
        work.put("made.txt", "by the agent");
        if person {
            work.journal.person_begins();
            theirs();
            work.journal.person_ends(false);
        }
        watch.nobody_else().unwrap();
        watch.finish().unwrap();
    };
    run(
        &|| {
            work.put("notes.txt", "mine, and more");
            fs::remove_file(work.root.join("old.txt")).unwrap();
        },
        true,
    );
    let plan = work.journal.plan_rewind(prompt, RewindScope::Files).unwrap();
    let mut asked: Vec<_> = plan.conflicts.iter().map(|one| one.path.file_name().unwrap()).collect();
    asked.sort_unstable();
    assert_eq!(asked, ["made.txt", "notes.txt", "old.txt"]);
    assert!(plan.conflicts.iter().all(|one| one.during_command));
    work.journal.rewind(&plan, OnConflict::Keep).unwrap();
    assert_eq!(work.get("notes.txt"), b"mine, and more");
    assert!(!work.exists("old.txt"));

    // Once it has ended, the next command of the agent is the agent's alone.
    let prompt = work.prompt();
    fs::remove_file(work.root.join("made.txt")).unwrap();
    run(&|| {}, false);
    let plan = work.journal.plan_rewind(prompt, RewindScope::Files).unwrap();
    assert_eq!((plan.files.len(), plan.conflicts.len()), (1, 0));
}

/// What the person writes themselves is never taken back without a question, whenever it comes: just before the look at
/// the project that a command of the agent waits for, in the middle of that look, or while the command runs. What was
/// there before the command isn't even asked about, and stays when everything else goes back.
#[test]
fn what_the_person_writes_is_safe_at_any_moment() {
    // Asked when the files beside it have been looked at, and before the look is over.
    let writes_during_the_look = |path: &Path| {
        let root = path.parent().unwrap();
        if path.ends_with("gap") && fs::remove_file(root.with_file_name("now")).is_ok() {
            fs::write(root.join("notes.txt"), "mine, and more").unwrap();
        }
        false
    };
    for moment in ["before", "in the middle", "during"] {
        let limits = ChangeLimits { stands_in: writes_during_the_look, ..ChangeLimits::default() };
        let work = Work::with(limits, |root| {
            fs::write(root.join("notes.txt"), "mine").unwrap();
            fs::create_dir(root.join("gap")).unwrap();
        });
        let prompt = work.prompt();
        work.journal.prepare().unwrap();
        work.journal.person_begins();
        match moment {
            "before" => work.put("notes.txt", "mine, and more"),
            "in the middle" => fs::write(work.root.with_file_name("now"), "").unwrap(),
            _ => {}
        }
        let watch = work.journal.watch_command("call", "make", LONG).unwrap();
        if moment == "during" {
            assert_eq!(work.get("notes.txt"), b"mine");
            work.put("notes.txt", "mine, and more");
        }
        assert_eq!(work.get("notes.txt"), b"mine, and more", "{moment}");
        work.journal.person_ends(false);
        work.put("made.txt", "by the agent");
        watch.nobody_else().unwrap();
        watch.finish().unwrap();

        let plan = work.journal.plan_rewind(prompt, RewindScope::Files).unwrap();
        let asked: Vec<_> = plan.conflicts.iter().map(|one| one.path.file_name().unwrap()).collect();
        // A look that reads the file after that has all of it.
        let is_known_before = moment == "before" || moment == "in the middle" && asked.len() == 1;
        let wanted: &[&str] = if is_known_before { &["made.txt"] } else { &["made.txt", "notes.txt"] };
        assert_eq!(asked, wanted, "{moment}");
        work.journal.rewind(&plan, OnConflict::Keep).unwrap();
        assert_eq!(work.get("notes.txt"), b"mine, and more", "{moment}");
        // The person says that everything may go that changed while the command ran.
        let plan = work.journal.plan_rewind(prompt, RewindScope::Files).unwrap();
        let all = plan.conflicts.iter().map(|one| one.path.clone()).collect();
        work.journal.rewind(&plan, OnConflict::Overwrite(all)).unwrap();
        assert!(!work.exists("made.txt"), "{moment}");
        let stays: &[u8] = if is_known_before { b"mine, and more" } else { b"mine" };
        assert_eq!(work.get("notes.txt"), stays, "{moment}");
    }
}

/// A look stands still in the folder `gap`, until somebody takes the mark away.
fn stands_still(path: &Path) -> bool {
    let beside = |name| path.parent().unwrap().with_file_name(name);
    if path.ends_with("gap") && beside("hold").exists() {
        fs::write(beside("looking"), "").unwrap();
        while beside("hold").exists() {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    false
}

type Does = fn(&Path);

/// What a person does to their files, what the command does to the same ones, and what undo has to ask about.
const HANDS: [(&str, Does, Does, &[&str]); 8] = {
    fn saves(root: &Path) {
        fs::write(root.join("notes.txt"), "mine, and more").unwrap();
    }
    fn saves_by_renaming(root: &Path) {
        fs::write(root.join("notes.txt~"), "mine, and more").unwrap();
        fs::rename(root.join("notes.txt~"), root.join("notes.txt")).unwrap();
    }
    // As an archive, a copy or Git does.
    fn puts_an_older_one(root: &Path) {
        let (new, old) = (root.join("notes.txt~"), Duration::from_secs(90 * 24 * 60 * 60));
        fs::write(&new, "mine, from a copy").unwrap();
        let time = std::time::SystemTime::now() - old;
        fs::File::options().append(true).open(&new).unwrap().set_modified(time).unwrap();
        fs::rename(new, root.join("notes.txt")).unwrap();
    }
    fn deletes(root: &Path) {
        fs::remove_file(root.join("notes.txt")).unwrap();
    }
    fn makes(root: &Path) {
        fs::write(root.join("idea.txt"), "a new one").unwrap();
    }
    fn renames(root: &Path) {
        fs::rename(root.join("notes.txt"), root.join("idea.txt")).unwrap();
    }
    fn nothing(_: &Path) {}
    fn writes_it_too(root: &Path) {
        fs::write(root.join("notes.txt"), "by the command").unwrap();
    }
    [
        ("saves", saves, nothing, &["notes.txt"]),
        ("saves by renaming", saves_by_renaming, nothing, &["notes.txt"]),
        ("puts an older one", puts_an_older_one, nothing, &["notes.txt"]),
        ("deletes", deletes, nothing, &["notes.txt"]),
        ("makes", makes, nothing, &["idea.txt"]),
        ("renames", renames, nothing, &["idea.txt", "notes.txt"]),
        ("saves what the command writes", saves, writes_it_too, &["notes.txt"]),
        ("deletes what the command writes", deletes, writes_it_too, &["notes.txt"]),
    ]
};

/// Undo leaves what the person did, and says so. What is only the command's goes. A redo brings back all there was, and
/// everything goes back when the person wants that.
fn leaves_what_is_theirs(
    work: &Work,
    prompt: u64,
    original: &BTreeMap<String, String>,
    (wanted, may_be_nobodys): (&[&str], bool),
    of: &str,
) {
    let now = work.picture();
    let plan = work.journal.plan_rewind(prompt, RewindScope::Files).unwrap();
    let mut asked = work.journal.describe(&plan, String::new(), 100).maybe_yours;
    // Where the system doesn't say when a file was made, nobody can tell for that one either.
    let tells = fs::metadata(work.root.join("made.txt")).unwrap().created().is_ok();
    asked.retain(|name| tells || name != "made.txt");
    asked.sort_unstable();
    // What came when the look had passed already is known as nobody's, and undo has nothing to do with it.
    let goes_back = |name: &&&str| plan.files.iter().any(|file| file.path.ends_with(name));
    let listed: Vec<&str> = wanted.iter().filter(goes_back).copied().collect();
    assert_eq!(asked, listed, "{of}");
    assert!(may_be_nobodys || listed == wanted, "{of}: {listed:?}");
    let undone = work.journal.rewind(&plan, OnConflict::Keep).unwrap();
    let after = work.picture();
    for name in wanted {
        assert_eq!(after.get(*name), now.get(*name), "{of}: {name}");
    }
    assert!(!tells || !work.exists("made.txt"), "{of}: what is the command's own goes");
    let redo = |event: Option<u64>| {
        let plan = work.journal.plan_rewind(event.unwrap(), RewindScope::Files).unwrap();
        work.journal.rewind(&plan, OnConflict::Keep).unwrap();
        assert_eq!(work.picture(), now, "{of}: a redo brings back what was there");
    };
    if undone.event.is_some() {
        redo(undone.event);
    }
    let plan = work.journal.plan_rewind(prompt, RewindScope::Files).unwrap();
    let all = plan.conflicts.iter().map(|one| one.path.clone()).collect();
    let undone = work.journal.rewind(&plan, OnConflict::Overwrite(all)).unwrap();
    for (name, was) in original {
        let stays = wanted.contains(&&**name) && !listed.contains(&&**name);
        assert_eq!(work.picture().get(name), if stays { now.get(name) } else { Some(was) }, "{of}: {name}");
    }
    redo(undone.event);
}

/// In a large project the look before a command takes longer than anybody waits, and the command begins in the middle of
/// it. What the person does to their files just before is nobody's to take back: not when that look finds it, and not
/// when it had passed the file already.
#[test]
fn what_the_person_does_while_a_command_begins_stays() {
    for (what, person, command, wanted) in HANDS {
        for (is_passed, looks_on) in [(false, false), (false, true), (true, false), (true, true)] {
            let of = format!("{what}, passed: {is_passed}, looking on: {looks_on}");
            let work =
                Work::with(ChangeLimits { stands_in: stands_still, ..ChangeLimits::default() }, |root| {
                    fs::write(root.join("notes.txt"), "mine").unwrap();
                    fs::create_dir(root.join("gap")).unwrap();
                });
            let beside = |name: &str| work.root.with_file_name(name);
            let prompt = work.prompt();
            work.journal.prepare().unwrap();
            let original = work.picture();
            if !is_passed {
                person(&work.root);
            }
            fs::write(beside("hold"), "").unwrap();
            let watch = work.journal.watch_command("call", "make", Duration::from_millis(1)).unwrap();
            assert!(!watch.uncovered().is_empty(), "{of}: nobody waited for the look");
            while !beside("looking").exists() {
                std::thread::sleep(Duration::from_millis(1));
            }
            if is_passed {
                person(&work.root);
            }
            // As if the command began only now. The clock of a file is a little behind.
            began_at(&work.place, std::time::SystemTime::now());
            std::thread::sleep(Duration::from_millis(20));
            command(&work.root);
            work.put("made.txt", "by the command");
            if looks_on {
                watch.nobody_else().unwrap();
            }
            fs::remove_file(beside("hold")).unwrap();
            watch.finish().unwrap();
            leaves_what_is_theirs(&work, prompt, &original, (wanted, false), &of);
        }
    }
}

/// The look after a command takes as long, and the person is at their files again before it comes to them, or when it has
/// passed them and hasn't read them yet.
#[test]
fn what_the_person_does_right_after_a_command_stays() {
    for (what, person, command, wanted) in HANDS {
        for (is_passed, looks_on) in [(false, false), (false, true), (true, false), (true, true)] {
            let of = format!("{what}, passed: {is_passed}, looking on: {looks_on}");
            let work =
                Work::with(ChangeLimits { stands_in: stands_still, ..ChangeLimits::default() }, |root| {
                    fs::write(root.join("notes.txt"), "mine").unwrap();
                    fs::create_dir(root.join("gap")).unwrap();
                });
            let beside = |name: &str| work.root.with_file_name(name);
            let prompt = work.prompt();
            work.journal.prepare().unwrap();
            let original = work.picture();
            let watch = work.journal.watch_command("call", "make", LONG).unwrap();
            command(&work.root);
            work.put("made.txt", "by the command");
            if looks_on {
                watch.nobody_else().unwrap();
            }
            // Another program looks at the project now, and ours has to wait for it.
            let held =
                fs::File::options().write(true).open(history(&work.place).1.join("look.lock")).unwrap();
            if is_passed {
                fs::write(beside("hold"), "").unwrap();
            } else {
                held.lock().unwrap();
            }
            assert!(watch.finish_within(Duration::from_millis(1)).unwrap().is_none(), "{of}");
            while is_passed && !beside("looking").exists() {
                std::thread::sleep(Duration::from_millis(1));
            }
            // The clock of a file is a little behind. Where a disk counts seconds, or a time can be set, as on Windows,
            // only the clock of the look helps.
            let changed = fs::metadata(work.root.join("made.txt")).unwrap().modified().unwrap();
            let since = changed.duration_since(std::time::UNIX_EPOCH).unwrap();
            std::thread::sleep(Duration::from_millis(if cfg!(windows) || since.subsec_nanos() == 0 {
                200
            } else {
                20
            }));
            person(&work.root);
            if is_passed {
                fs::remove_file(beside("hold")).unwrap();
            } else {
                held.unlock().unwrap();
            }
            leaves_what_is_theirs(&work, prompt, &original, (wanted, is_passed), &of);
        }
    }
}

/// To read what a command has closed, our own look opens it for a moment. That is no change of anybody's, however long
/// after the command it comes.
#[test]
#[cfg(unix)]
fn what_our_own_look_opens_is_still_the_commands() {
    use std::os::unix::fs::PermissionsExt;
    let work = Work::with(ChangeLimits::default(), |root| {
        fs::create_dir(root.join("src")).unwrap();
        for name in ["notes.txt", "src/a.txt"] {
            fs::write(root.join(name), "mine").unwrap();
        }
        // Large enough to be cloned where the disk can do that.
        fs::write(root.join("large.bin"), vec![7; 200 << 10]).unwrap();
    });
    let prompt = work.prompt();
    work.journal.prepare().unwrap();
    let original = work.picture();
    let watch = work.journal.watch_command("call", "make", LONG).unwrap();
    work.put("large.bin", vec![8; 200 << 10]);
    for name in ["notes.txt", "src"] {
        fs::set_permissions(work.root.join(name), fs::Permissions::from_mode(0o000)).unwrap();
    }
    let held = fs::File::options().write(true).open(history(&work.place).1.join("look.lock")).unwrap();
    held.lock().unwrap();
    assert!(watch.finish_within(Duration::from_millis(1)).unwrap().is_none());
    std::thread::sleep(Duration::from_millis(50));
    held.unlock().unwrap();
    work.back(prompt);
    assert_eq!(work.picture(), original);
}

/// The next command begins while the look after the last one still waits. What they make is no question to anybody,
/// whichever look comes first.
#[test]
fn what_two_commands_make_is_not_questioned() {
    for is_first in [true, false] {
        let work = Work::new();
        let prompt = work.prompt();
        work.journal.prepare().unwrap();
        let watch = work.journal.watch_command("one", "make", LONG).unwrap();
        work.put("one.txt", "1");
        let held = fs::File::options().write(true).open(history(&work.place).1.join("look.lock")).unwrap();
        let next = std::thread::scope(|scope| {
            held.lock().unwrap();
            let one = if is_first {
                let one = scope.spawn(|| watch.finish().unwrap());
                let has_ended = "SELECT ended > 0 FROM watches";
                while !history(&work.place).0.query_row(has_ended, [], |row| row.get::<_, bool>(0)).unwrap() {
                    std::thread::sleep(Duration::from_millis(1));
                }
                one
            } else {
                // Another look was there before, and takes the first one's work along.
                assert!(watch.finish_within(Duration::ZERO).unwrap().is_none());
                scope.spawn(blinkcode_store::CommandChanges::default)
            };
            let next = work.journal.watch_command("two", "make more", Duration::from_millis(1)).unwrap();
            std::thread::sleep(Duration::from_millis(20));
            work.put("two.txt", "2");
            let next = scope.spawn(|| next.finish().unwrap());
            held.unlock().unwrap();
            // It finds what was made until it looked.
            assert_eq!(!one.join().unwrap().files.is_empty(), is_first);
            next.join().unwrap()
        });
        let plan = work.journal.plan_rewind(prompt, RewindScope::Files).unwrap();
        let tells = fs::metadata(work.root.join("two.txt")).unwrap().created().is_ok();
        assert_eq!(plan.files.len(), 2, "{next:?} {plan:?}");
        assert!(plan.conflicts.is_empty() || !tells, "{next:?} {plan:?}");
    }
}

/// It began before the agent's command and still runs when that has ended: a look in the middle knows it too.
#[test]
fn a_long_command_of_the_person_is_seen_by_every_look() {
    let work = Work::with(ChangeLimits::default(), |_| {});
    let prompt = work.prompt();
    work.journal.prepare().unwrap();
    work.journal.person_begins();
    for name in ["one.txt", "two.txt"] {
        work.command(|| work.put(name, "x"));
    }
    assert_eq!(work.journal.plan_rewind(prompt, RewindScope::Files).unwrap().conflicts.len(), 2);
    work.journal.person_ends(false);
}

/// A command that takes too long goes on in the background, and its watch with it. What it did before is its
/// own. What changes later may be somebody else's as well, and undo asks.
#[test]
fn a_command_in_the_background_is_watched_until_it_ends() {
    for began_there in [false, true] {
        let work = Work::with(ChangeLimits::default(), |_| {});
        let prompt = work.prompt();
        work.journal.prepare().unwrap();
        let mut watch = work.journal.watch_command("slow", "make", LONG).unwrap();
        work.put("first.txt", "x");
        watch.nobody_else().unwrap();
        watch.goes_on(began_there, LONG).unwrap().unwrap();
        work.put("in between.txt", "x");
        // The next command is not to blame for it, and what it does itself is its own.
        work.command(|| work.put("other.txt", "x"));
        work.put("late.txt", "x");
        assert_eq!(watch.finish().unwrap().files.len(), 1);

        let plan = work.journal.plan_rewind(prompt, RewindScope::Files).unwrap();
        let names = |all: Vec<&PathBuf>| -> Vec<String> {
            all.iter().map(|path| path.file_name().unwrap().to_str().unwrap().to_owned()).collect()
        };
        assert_eq!(
            names(plan.files.iter().map(|one| &one.path).collect()),
            ["first.txt", "in between.txt", "late.txt", "other.txt"]
        );
        assert_eq!(
            names(plan.conflicts.iter().map(|one| &one.path).collect()),
            ["in between.txt", "late.txt"]
        );
        // The person works beside a server all day, and that is not the work of the session.
        let counted = work.journal.changed_since(prompt).unwrap().len();
        assert_eq!(counted, if began_there { 2 } else { 4 });
    }
}

/// The program ends before its command does. The next one asks about what was written meanwhile.
#[test]
fn a_command_that_outlives_the_program_stays_in_the_record() {
    let work = Work::with(ChangeLimits::default(), |_| {});
    let prompt = work.prompt();
    work.journal.prepare().unwrap();
    let mut watch = work.journal.watch_command("slow", "make", LONG).unwrap();
    watch.goes_on(false, LONG).unwrap().unwrap();
    drop(watch);
    work.put("late.txt", "x");
    let Work { place, session, journal, root } = work;
    drop(journal);
    let journal = place.store.journal(&session, vec![root], ChangeLimits::default()).unwrap();
    journal.prepare().unwrap();
    assert_eq!(journal.plan_rewind(prompt, RewindScope::Files).unwrap().conflicts.len(), 1);
    // From here on nobody watches it any more, and what comes is nobody's here.
    let later = add(&session, user("go on"));
    fs::write(place.project.join("mine.txt"), "x").unwrap();
    assert_eq!(journal.plan_rewind(later, RewindScope::Files).unwrap().files, []);
    assert_eq!(watches(&place), 0);
}

/// The history of undo and the folder it is in.
fn history(place: &Place) -> (rusqlite::Connection, PathBuf) {
    let folder = fs::read_dir(place.store.data().join("changes")).unwrap().next().unwrap().unwrap().path();
    (rusqlite::Connection::open(folder.join("undo-v1.sqlite")).unwrap(), folder)
}

/// The commands that run began at this time.
fn began_at(place: &Place, time: std::time::SystemTime) {
    let began = time.duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    history(place).0.execute("UPDATE watches SET began = ?1", [began]).unwrap();
}

fn watches(place: &Place) -> i64 {
    history(place).0.query_row("SELECT COUNT(*) FROM watches", [], |row| row.get(0)).unwrap()
}

/// Nobody ever opens that session again, but others of the same folder. The first of them ends its watch, so
/// what the person does for weeks isn't written down as the work of a command that is long gone. One that is
/// open in another window keeps its own.
#[test]
fn another_session_ends_the_watch_of_one_that_is_gone() {
    for is_open in [false, true] {
        let work = Work::with(ChangeLimits::default(), |_| {});
        let prompt = work.prompt();
        work.journal.prepare().unwrap();
        let mut watch = work.journal.watch_command("slow", "make", LONG).unwrap();
        watch.goes_on(false, LONG).unwrap().unwrap();
        work.put("late.txt", "x");
        let Work { place, session, journal, root } = work;
        let id = session.id().clone();
        // A program that is gone holds nothing any more.
        let held = is_open.then_some((watch, journal, session));

        let next = place.start();
        let other = place.store.journal(&next, vec![root.clone()], ChangeLimits::default()).unwrap();
        other.prepare().unwrap();
        assert_eq!(watches(&place), i64::from(is_open));
        fs::write(root.join("mine.txt"), "x").unwrap();
        other.prepare().unwrap();
        drop(other);
        drop(held);

        let session = place.store.resume(&id).unwrap();
        let journal = place.store.journal(&session, vec![root], ChangeLimits::default()).unwrap();
        journal.prepare().unwrap();
        let asked = journal.plan_rewind(prompt, RewindScope::Files).unwrap().conflicts;
        let names: Vec<_> = asked.iter().map(|one| one.path.file_name().unwrap()).collect();
        assert_eq!(names, if is_open { vec!["late.txt", "mine.txt"] } else { vec!["late.txt"] });
        assert_eq!(watches(&place), 0);
    }
}

/// Git goes on with a file that it knows, also when an ignore file names it later. A person knows it too.
#[test]
fn a_file_in_git_is_listed_whatever_ignores_it() {
    let git = |root: &Path, args: &[&str]| {
        let who = ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"];
        let done = std::process::Command::new("git").args(who).args(args).current_dir(root).output().unwrap();
        assert!(done.status.success(), "{done:?}");
    };
    let work = Work::with(ChangeLimits::default(), |root| {
        fs::write(root.join("fixture.log"), "one").unwrap();
        git(root, &["init", "-q", "-b", "main"]);
        git(root, &["add", "."]);
        git(root, &["commit", "-qm", "first"]);
        fs::write(root.join(".gitignore"), "*.log\n").unwrap();
    });
    let prompt = work.prompt();
    work.journal.prepare().unwrap();
    work.command(|| {
        work.put("fixture.log", "two");
        work.put("other.log", "noise");
    });
    let plan = work.journal.plan_rewind(prompt, RewindScope::Files).unwrap();
    let shown = work.journal.describe(&plan, "do it".into(), 9);
    let named: Vec<_> = shown.files.iter().map(|file| (file.path.as_str(), file.is_ignored)).collect();
    assert_eq!(named, [("fixture.log", false), ("other.log", true)]);
}

/// 4P36: what is ignored is the work of the session only when a tool wrote it by name. A file that is as it was again
/// has been touched all the same: meanwhile somebody may have committed it.
#[test]
fn the_files_of_the_session_are_known_by_name_and_last_change() {
    let work = Work::with(ChangeLimits::default(), |root| {
        fs::write(root.join(".gitignore"), "*.log\n").unwrap();
        fs::write(root.join("kept.txt"), "one").unwrap();
    });
    let prompt = work.prompt();
    work.journal.prepare().unwrap();
    let touched = || {
        let files = work.journal.touched().unwrap().into_iter();
        let name = |path: PathBuf| path.file_name().unwrap().to_str().unwrap().to_owned();
        files.map(|(path, last)| (name(path), last)).unzip::<_, _, Vec<_>, Vec<_>>()
    };
    assert_eq!(touched().0, Vec::<String>::new());
    work.edit("wanted.log", "a tool wrote it").unwrap();
    work.command(|| {
        work.put("kept.txt", "two");
        work.put("noise.log", "noise");
        work.put("deep/made.txt", "made");
    });
    let (names, before) = touched();
    assert_eq!(names, ["made.txt", "kept.txt", "wanted.log"]);
    let plan = work.journal.plan_rewind(prompt, RewindScope::Files).unwrap();
    work.journal.rewind(&plan, OnConflict::Keep).unwrap();
    let (names, after) = touched();
    assert_eq!(names, ["made.txt", "kept.txt", "wanted.log"]);
    assert!(before.iter().zip(&after).all(|(before, after)| before < after), "{before:?} {after:?}");
    assert!(work.journal.changed_since(0).unwrap().is_empty());
}

/// The program writes its own files while a command runs. Where its folders lie in the project, that is not
/// the work of the command, also when an older version wrote it down as that.
#[test]
fn the_programs_own_folders_are_never_watched() {
    let mut place = Place::new();
    place.store = Store::open(place.project.join(".local/share/blinkcode")).unwrap();
    let cache = place.project.join(".cache/blinkcode");
    let put = |path: PathBuf, text: &str| {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    put(cache.join("old"), "one");
    put(place.project.join(".cache/theirs"), "one");
    let session = place.start();
    let journal = |own: Vec<PathBuf>| {
        let limits = ChangeLimits { own, ..ChangeLimits::default() };
        place.store.journal(&session, vec![place.project.clone()], limits).unwrap()
    };
    let command = |journal: &ChangeJournal, text: &str| {
        let watch = journal.watch_command("call", "make", LONG).unwrap();
        watch.nobody_else().unwrap();
        put(place.project.join("groceries.txt"), text);
        put(place.project.join(".cache/theirs"), text);
        put(cache.join("old"), text);
        put(cache.join(format!("sandbox/{text}")), text);
        put(place.project.join(".local/share/blinkcode/sessions/x.out"), text);
        watch.finish().unwrap()
    };
    let names = |files: &[blinkcode_store::ChangedFile]| -> Vec<String> {
        files.iter().map(|file| file.path.file_name().unwrap().to_str().unwrap().to_owned()).collect()
    };
    let prompt = add(&session, user("do it"));
    let before = journal(Vec::new());
    before.prepare().unwrap();
    assert!(names(&command(&before, "two").files).contains(&"old".to_owned()), "nobody said that it is ours");
    drop(before);

    let journal = journal(vec![cache.clone()]);
    let changes = command(&journal, "three");
    assert_eq!(names(&changes.files), ["theirs", "groceries.txt"], "{changes:?}");
    assert_eq!(changes.uncovered, []);
    assert_eq!(names(&journal.changed_since(prompt).unwrap()), ["theirs", "groceries.txt"]);
    let plan = journal.plan_rewind(prompt, RewindScope::Files).unwrap();
    assert_eq!(
        (names(&plan.files), plan.uncovered.len()),
        (vec!["theirs".into(), "groceries.txt".into()], 0)
    );
    journal.rewind(&plan, OnConflict::Stop).unwrap();
    assert!(!place.project.join("groceries.txt").exists());
    assert_eq!(fs::read(cache.join("old")).unwrap(), b"three");
    assert!(cache.join("sandbox/two").exists() && cache.join("sandbox/three").exists());
}

/// Agents work in copies of the project that lie in the program's own folder.
#[test]
fn a_project_in_the_programs_own_folder_is_watched() {
    let mut place = Place::new();
    place.project = place.dir.path().join("data/copies/one");
    fs::create_dir_all(&place.project).unwrap();
    let session = place.start();
    let journal =
        place.store.journal(&session, vec![place.project.clone()], ChangeLimits::default()).unwrap();
    journal.prepare().unwrap();
    let prompt = add(&session, user("do it"));
    let watch = journal.watch_command("call", "make", LONG).unwrap();
    watch.nobody_else().unwrap();
    fs::write(place.project.join("new"), "x").unwrap();
    assert_eq!(watch.finish().unwrap().files.len(), 1);
    assert_eq!(journal.plan_rewind(prompt, RewindScope::Files).unwrap().files.len(), 1);
}

/// Such a copy, and a folder far above it that somebody added.
#[test]
fn a_project_in_our_own_folder_is_watched_beside_a_folder_around_it() {
    let mut place = Place::new();
    place.project = place.dir.path().join("data/copies/one");
    fs::create_dir_all(&place.project).unwrap();
    let session = place.start();
    let roots = vec![place.project.clone(), place.dir.path().to_owned()];
    let journal = place.store.journal(&session, roots, ChangeLimits::default()).unwrap();
    journal.prepare().unwrap();
    let watch = journal.watch_command("call", "make", LONG).unwrap();
    watch.nobody_else().unwrap();
    fs::write(place.project.join("new"), "x").unwrap();
    fs::write(place.dir.path().join("beside"), "x").unwrap();
    let changed = watch.finish().unwrap().files;
    let mut names: Vec<_> = changed.iter().map(|file| file.path.file_name().unwrap()).collect();
    names.sort_unstable();
    assert_eq!(names, ["beside", "new"]);
}

/// What was there all along and only not seen before is never taken for new.
#[test]
fn undo_never_deletes_what_the_command_did_not_make() {
    let limits = ChangeLimits { command_files: 60, folder_files: 5, ..ChangeLimits::default() };
    let work = Work::with(limits, |root| {
        for i in 0..100 {
            let folder = root.join(format!("d{}", i % 10));
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join(i.to_string()), "old").unwrap();
        }
        fs::write(root.join(".gitignore"), "build\n").unwrap();
        fs::create_dir(root.join("build")).unwrap();
        for i in 0..9 {
            fs::write(root.join(format!("build/{i}")), "old").unwrap();
        }
    });
    let outside = work.place.dir.path().join("added");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("theirs"), "old").unwrap();
    let outside = outside.canonicalize().unwrap();
    #[cfg(windows)]
    let outside = PathBuf::from(outside.to_str().unwrap().trim_start_matches(r"\\?\"));

    let prompt = work.prompt();
    // More files fit under the limit now, the ignored folder is small enough, and a folder
    // was added while the command ran.
    let watch = work.journal.watch_command("c", "make", LONG).unwrap();
    watch.nobody_else().unwrap();
    for i in (0..100).filter(|i| i % 10 < 6) {
        fs::remove_file(work.root.join(format!("d{}/{i}", i % 10))).unwrap();
    }
    for i in 0..7 {
        fs::remove_file(work.root.join(format!("build/{i}"))).unwrap();
    }
    work.journal.set_roots(vec![work.root.clone(), outside.clone()]).unwrap();
    watch.finish().unwrap();
    let plan = work.journal.plan_rewind(prompt, RewindScope::Files).unwrap();
    let removed: Vec<_> = plan.files.iter().filter(|f| f.after == FileState::Absent).collect();
    assert!(removed.is_empty(), "{removed:?}");
    work.journal.rewind(&plan, OnConflict::Stop).unwrap();
    assert_eq!(fs::read_to_string(outside.join("theirs")).unwrap(), "old");
    for i in (0..100).filter(|i| i % 10 >= 6) {
        assert!(work.exists(&format!("d{}/{i}", i % 10)));
    }
    assert!(work.exists("build/8"));
}

/// CC-748: old changes go, and the undo says that they went.
#[test]
fn undo_stays_under_its_limits() {
    let limits = ChangeLimits { disk: 300_000, ..ChangeLimits::default() };
    let work = Work::with(limits, |_| {});
    let first = work.prompt();
    let mut last = first;
    for i in 0..20 {
        last = work.prompt();
        work.edit("a.txt", &noise(60_000, i)).unwrap();
    }
    assert!(work.journal.disk_used().unwrap() > 300_000);
    work.place.store.clean_changes(&work.journal).unwrap();
    let used = work.journal.disk_used().unwrap();
    assert!(used <= 300_000, "{used}");
    let plan = work.journal.plan_rewind(first, RewindScope::Files).unwrap();
    assert!(plan.uncovered.iter().any(|u| u.reason == UncoveredReason::Forgotten));
    work.back(last);
    assert_eq!(work.get("a.txt"), noise(60_000, 18).as_bytes());

    // With the session, its changes go.
    let Work { place, session, journal, .. } = work;
    let other = place.start();
    let journal_of_other =
        place.store.journal(&other, vec![place.project.clone()], ChangeLimits::default()).unwrap();
    let id = session.id().clone();
    drop((session, journal));
    place.store.erase(&id).unwrap();
    place.store.clean_changes(&journal_of_other).unwrap();
    assert_eq!(journal_of_other.disk_used().unwrap(), 0);
}

#[test]
fn states_are_what_they_say() {
    let work = Work::new();
    let prompt = work.prompt();
    work.edit("a.txt", "x").unwrap();
    let changed = work.journal.changed_since(prompt).unwrap();
    let FileState::File { content, bytes: 1, .. } = &changed[0].after else { panic!("{changed:?}") };
    assert_eq!(work.journal.content(content).unwrap(), b"x");
    assert_eq!(changed[0].before, FileState::Absent);
}

#[cfg(unix)]
mod shell {
    use std::process::Command;

    use blinkcode_testkit::DESTRUCTIVE as COMMANDS;

    use super::*;

    /// A small project with a bit of everything, under Git.
    fn fill(root: &Path) {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let put = |path: &str, text: &str| {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        put(".gitignore", ".env\n/build\n*.log\n");
        put("README.md", "# App\n\nText.\n");
        put("src/main.rs", "fn main() {\n    println!(\"hi\");\n}\n");
        put("src/lib.rs", "pub fn add(a: i32, b: i32) -> i32 { a + b }\n");
        put("src/deep/er/mod.rs", "mod x;\n");
        put("docs/guide with space.md", "guide\r\nwindows\r\n");
        put("data/blob.bin", "\u{0}\u{1}binary\u{0}");
        put("run.sh", "#!/bin/sh\necho run\n");
        fs::set_permissions(root.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
        symlink("README.md", root.join("link.md")).unwrap();
        symlink("src/deep", root.join("deep")).unwrap();
        symlink("nowhere", root.join("dangling")).unwrap();
        let git = |args: &[&str]| {
            let done = Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"])
                .args(args)
                .current_dir(root)
                .output()
                .unwrap();
            assert!(done.status.success(), "{done:?}");
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["add", "."]);
        git(&["commit", "-qm", "first"]);
        // What Git could not bring back: a change, a new file, an ignored file, a small build.
        put("src/main.rs", "fn main() {\n    println!(\"work of a day\");\n}\n");
        put("notes.txt", "not committed\n");
        put(".env", "KEY=secret\n");
        put("app.log", "log\n");
        put("build/out.o", "object\n");
        fs::create_dir(root.join("empty")).unwrap();
        fs::set_permissions(root.join("notes.txt"), fs::Permissions::from_mode(0o640)).unwrap();
        put("nested/kept.txt", "in a folder of its own\n");
    }

    /// The promise: every byte, mode and link is back, and redo works as well.
    ///
    /// STATE-064: also where `Readme.md` and `README.md` are one name, as on most Macs.
    fn every(part: usize) {
        assert!(COMMANDS.len() >= 60);
        for command in COMMANDS.iter().skip(part).step_by(4) {
            let work = Work::with(ChangeLimits::default(), fill);
            work.journal.prepare().unwrap();
            let before = work.picture();
            let prompt = work.prompt();
            let watch = work.journal.watch_command("c", "make", LONG).unwrap();
            watch.nobody_else().unwrap();
            let done = Command::new("sh").args(["-c", command]).current_dir(&work.root).output().unwrap();
            let changes = watch.finish().unwrap();
            // Some take away the right to look.
            let after = (!command.contains("000")).then(|| work.picture());
            let undo = work.back(prompt);
            assert_eq!(work.picture(), before, "after `{command}`: {done:?}");
            let lost: Vec<_> = changes.uncovered.iter().filter(|u| u.changed).map(|u| u.reason).collect();
            assert_eq!(lost, [], "`{command}`");
            if command.contains("touch -t 200001010000 README.md && echo same") {
                assert!(changes.files.is_empty(), "only the time changed");
                continue;
            }
            assert!(!changes.files.is_empty(), "`{command}` did nothing: {done:?}");
            let again = work.back(undo);
            if let Some(after) = after {
                assert_eq!(work.picture(), after, "redo of `{command}`");
            }
            let plan = work.journal.plan_rewind(again, RewindScope::Files).unwrap();
            assert!(plan.conflicts.is_empty());
            work.back(again);
            assert_eq!(work.picture(), before, "after undo, redo and undo of `{command}`");
        }
    }

    #[test]
    fn destructive_commands_are_taken_back_1() {
        every(0);
    }
    #[test]
    fn destructive_commands_are_taken_back_2() {
        every(1);
    }
    #[test]
    fn destructive_commands_are_taken_back_3() {
        every(2);
    }
    #[test]
    fn destructive_commands_are_taken_back_4() {
        every(3);
    }

    /// What Git says about the project, or that it is no repository any more.
    fn history(root: &Path) -> String {
        // The folder may be inside another repository, which must not answer for it.
        let git = |args: &[&str]| {
            let done =
                Command::new("git").arg("--git-dir=.git").args(args).current_dir(root).output().unwrap();
            format!("{}{}", done.status, String::from_utf8_lossy(&done.stdout))
        };
        [
            git(&["log", "--all", "--format=%H %D %s"]),
            git(&["fsck", "--full", "--strict"]),
            git(&["stash", "list"]),
        ]
        .join("\n")
    }

    /// F-0514: a command destroys the repository itself. It comes back with every commit, branch
    /// and stash, also when a sandbox kept a part of it.
    #[test]
    fn a_destroyed_repository_comes_back() {
        for command in [
            "rm -rf .git",
            "rm -rf .git src README.md",
            "find .git -depth -mindepth 1 ! -name config ! -name hooks -delete 2>/dev/null",
            "rm -rf .git/objects",
            "rm .git/HEAD",
            "echo garbage > .git/HEAD",
            "rm -rf .git/refs .git/packed-refs",
            "rm -rf .git && git init -q --template= . && rm .git/HEAD",
        ] {
            let work = Work::with(ChangeLimits::default(), fill);
            let run = |command: &str| {
                let all = format!(
                    "export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.com GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.com; {command}"
                );
                Command::new("sh").args(["-c", &all]).current_dir(&work.root).output().unwrap()
            };
            assert!(run("git branch other && git commit -qam second && git gc -q && echo x >> run.sh && git stash -q && git commit -q --allow-empty -m third").status.success());
            work.journal.prepare().unwrap();
            let (before, files) = (history(&work.root), work.picture());
            assert!(
                before.contains("third") && before.contains("second") && before.contains("refs/stash"),
                "{before}"
            );
            let prompt = work.prompt();
            let changes = work.command(|| drop(run(command)));
            assert!(changes.uncovered.iter().all(|one| !one.changed), "{:?}", changes.uncovered);
            assert_ne!(history(&work.root), before, "`{command}` did nothing");

            let plan = work.journal.plan_rewind(prompt, RewindScope::Files).unwrap();
            assert!(plan.uncovered.is_empty(), "{:?}", plan.uncovered);
            let shown = work.journal.describe(&plan, String::new(), 100);
            assert_eq!(
                (shown.files[0].path.as_str(), shown.files[0].action),
                (".git", RewindAction::Restore)
            );
            let report = work.journal.rewind(&plan, OnConflict::Stop).unwrap();
            assert_eq!(report.restored[0], work.root.join(".git"));
            assert_eq!((history(&work.root), work.picture()), (before, files), "after `{command}`");
            // And it works: a commit, and the copy goes on from there.
            assert!(run("git commit -q --allow-empty -m after").status.success());
            let (now, prompt) = (history(&work.root), work.prompt());
            work.command(|| drop(run("rm -rf .git")));
            work.back(prompt);
            assert_eq!(history(&work.root), now);
        }
    }

    /// F-0514: what Git did on purpose is not taken back. A commit stays, a deleted branch is gone.
    #[test]
    fn the_work_of_git_is_not_taken_back() {
        let work = Work::with(ChangeLimits::default(), fill);
        let run = |command: &str| {
            let done = Command::new("sh").args(["-c", command]).current_dir(&work.root).output().unwrap();
            assert!(done.status.success(), "{done:?}");
        };
        run("git branch old");
        let prompt = work.prompt();
        work.command(|| {
            run("git -c user.name=t -c user.email=t@example.com commit -qam 'by the agent'; git branch -D old; git gc -q --prune=now; echo more >> README.md");
        });
        let after = history(&work.root);
        assert!(after.contains("by the agent") && !after.contains("old"), "{after}");
        work.back(prompt);
        assert_eq!(history(&work.root), after);
        assert_eq!(work.get("README.md"), b"# App\n\nText.\n");
    }

    /// STATE-084, STATE-085, STATE-091, STATE-092: undo never runs Git and never touches what is its.
    #[test]
    fn gits_own_folder_is_left_alone() {
        use std::os::unix::fs::PermissionsExt;
        let work = Work::with(ChangeLimits::default(), fill);
        for hook in ["pre-commit", "post-checkout", "post-index-change"] {
            let hook = work.root.join(".git/hooks").join(hook);
            fs::create_dir_all(hook.parent().unwrap()).unwrap();
            fs::write(&hook, "#!/bin/sh\ntouch ../hook-ran\n").unwrap();
            fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::write(work.root.join(".git/index.lock"), "").unwrap();
        let git = || {
            let mut all = BTreeMap::new();
            let mut open = vec![work.root.join(".git")];
            while let Some(folder) = open.pop() {
                for entry in fs::read_dir(folder).unwrap() {
                    let entry = entry.unwrap();
                    let meta = entry.metadata().unwrap();
                    if meta.is_dir() {
                        open.push(entry.path());
                    }
                    all.insert(entry.path(), (meta.len(), meta.modified().unwrap()));
                }
            }
            all
        };
        let before = git();
        let prompt = work.prompt();
        work.command(|| fs::remove_dir_all(work.root.join("src")).unwrap());
        work.edit("README.md", "x").unwrap();
        work.back(prompt);
        assert_eq!(git(), before);
        assert!(!work.root.join("hook-ran").exists() && !work.place.dir.path().join("hook-ran").exists());
    }
}

/// Something is written so long after the command began, as a file's own time says.
fn write_after(began: std::time::SystemTime, path: &Path, text: &str, after: Duration) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    fs::File::options().append(true).open(path).unwrap().set_modified(began + after).unwrap();
}

/// STATE-003: the person saved files in their editor while a command ran. Undo names them, leaves
/// them as they are, and takes them back only when the person picks them.
#[test]
fn what_the_person_wrote_during_a_command_stays() {
    let work = Work::new();
    work.put("src/app.rs", "before\n");
    work.put("notes.md", "before\n");
    work.put(".env", "KEY=1\n");
    work.put("dist/app.js", "before\n");
    let prompt = work.prompt();
    let watch = work.journal.watch_command("call", "npm run build", LONG).unwrap();
    let began = std::time::SystemTime::now();
    let seconds = Duration::from_secs;
    // The build writes its files together.
    for name in ["dist/app.js", "dist/app.css", "dist/page.html"] {
        write_after(began, &work.root.join(name), "built\n", seconds(9));
    }
    write_after(began, &work.root.join("notes.md"), "typed by hand\n", seconds(5));
    write_after(began, &work.root.join("src/idea.rs"), "a new file by hand\n", seconds(20));
    write_after(began, &work.root.join(".env"), "KEY=2\n", seconds(30));
    fs::remove_file(work.root.join("src/app.rs")).unwrap();
    watch.finish().unwrap();

    let plan = work.journal.plan_rewind(prompt, RewindScope::Both).unwrap();
    let shown = work.journal.describe(&plan, String::new(), 100);
    let names = |names: &[String]| names.iter().map(|name| name.replace('\\', "/")).collect::<Vec<_>>();
    assert_eq!(names(&shown.maybe_yours), [".env", "notes.md", "src/idea.rs"]);
    assert_eq!(shown.conflicts, shown.maybe_yours);
    let goes_back: Vec<String> = shown.files.iter().map(|file| file.path.clone()).collect();
    assert_eq!(names(&goes_back), ["dist/app.css", "dist/app.js", "dist/page.html", "src/app.rs"]);
    assert_eq!(shown.file_count, 4);

    let report = work.journal.rewind(&plan, OnConflict::Keep).unwrap();
    assert_eq!(report.kept.len(), 3);
    assert_eq!(work.get("notes.md"), b"typed by hand\n");
    assert_eq!(work.get("src/idea.rs"), b"a new file by hand\n");
    assert_eq!(work.get(".env"), b"KEY=2\n");
    assert_eq!((work.get("dist/app.js"), work.get("src/app.rs")), (b"before\n".into(), b"before\n".into()));
    assert!(!work.exists("dist/app.css"));

    // They can be picked, and a redo brings them back all the same.
    work.journal
        .rewind(
            &work.journal.plan_rewind(report.event.unwrap(), RewindScope::Both).unwrap(),
            OnConflict::Keep,
        )
        .unwrap();
    let plan = work.journal.plan_rewind(prompt, RewindScope::Both).unwrap();
    let picked = plan.conflicts.iter().map(|conflict| conflict.path.clone()).collect();
    let undone = work.journal.rewind(&plan, OnConflict::Overwrite(picked)).unwrap().event.unwrap();
    assert_eq!((work.get("notes.md"), work.exists("src/idea.rs")), (b"before\n".into(), false));
    let redo = work.journal.plan_rewind(undone, RewindScope::Both).unwrap();
    work.journal.rewind(&redo, OnConflict::Keep).unwrap();
    assert_eq!(work.get("notes.md"), b"typed by hand\n");
}

/// What speaks for the command: it was quick, it names the file or its folder, the file is a list
/// that programs keep, is new and ignored, is no text, or came together with others. And the
/// person who was at the terminal all the time wrote nothing.
#[test]
fn the_work_of_ordinary_commands_is_not_questioned() {
    let questioned = |command: &str, file: &str, text: &str, after: f64, here: bool| {
        let work = Work::new();
        work.put(".gitignore", "/out\n");
        work.put("src/main.rs", "before\n");
        work.put("Cargo.toml", "before\n");
        let prompt = work.prompt();
        let watch = work.journal.watch_command("call", command, LONG).unwrap();
        // What came quickly has come already.
        let quick = Duration::from_secs_f64(if after < 1.0 { after } else { 0.0 });
        let from = std::time::SystemTime::now() - quick;
        write_after(from, &work.root.join(file), text, Duration::from_secs_f64(after));
        // As if the look before it had taken no time, also on a machine that stands still.
        let written = fs::metadata(work.root.join(file)).unwrap().modified().unwrap();
        began_at(&work.place, written - Duration::from_secs_f64(after));
        if here {
            watch.nobody_else().unwrap();
        }
        watch.finish().unwrap();
        !work.journal.plan_rewind(prompt, RewindScope::Files).unwrap().conflicts.is_empty()
    };
    for (command, file, text, after) in [
        ("cargo run", "Cargo.toml", "after\n", 0.4),
        ("sleep 9; sed -i s/a/b/ src/main.rs", "src/main.rs", "after\n", 9.0),
        ("npx prettier --write ./src", "src/main.rs", "after\n", 9.0),
        ("cargo test", "Cargo.lock", "after\n", 9.0),
        ("make", "out/report.txt", "after\n", 9.0),
        ("make", "logo.png", "\u{89}PNG\0\0", 9.0),
    ] {
        assert!(!questioned(command, file, text, after, false), "`{command}` wrote {file}");
    }
    assert!(questioned("cargo test", "src/main.rs", "after\n", 9.0, false));
    assert!(!questioned("cargo test", "src/main.rs", "after\n", 9.0, true), "the person was here");
}

/// A folder is swapped for a link to one with the same files in it. They are not the ones that were
/// here, so undo brings those back, and leaves the others alone. The same at the top and deeper.
#[test]
#[cfg(unix)]
fn a_link_to_the_same_files_is_not_the_folder_that_was_here() {
    for folder in ["src", "src/deep/er"] {
        let work = Work::new();
        for name in ["src/a.txt", "src/deep/er/b.txt", "src/deep/er/more/c.txt"] {
            work.put(name, "same");
        }
        let other = tempfile::tempdir().unwrap();
        for name in ["src/a.txt", "src/deep/er/b.txt", "src/deep/er/more/c.txt"] {
            let there = other.path().join(name);
            fs::create_dir_all(there.parent().unwrap()).unwrap();
            fs::copy(work.root.join(name), there).unwrap();
        }
        let before = work.picture();
        let prompt = work.prompt();
        work.command(|| {
            fs::remove_dir_all(work.root.join(folder)).unwrap();
            std::os::unix::fs::symlink(other.path().join(folder), work.root.join(folder)).unwrap();
        });
        let undo = work.back(prompt);
        assert_eq!(work.picture(), before, "{folder}");
        assert_eq!(fs::read_dir(other.path().join(folder)).unwrap().count(), 2);
        work.back(undo);
        assert!(work.root.join(folder).symlink_metadata().unwrap().is_symlink(), "redo: {folder}");
        assert_eq!(fs::read(other.path().join("src/deep/er/more/c.txt")).unwrap(), b"same");
    }
}

/// A folder that was swapped for a link comes back, and so does what is below it. Folders of the same names that the
/// link led to are somebody else's: when they are closed they stay closed, and nobody touches them.
#[test]
#[cfg(unix)]
fn what_is_closed_behind_a_link_stays_closed() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let work = Work::new();
    work.put("src/deep/a.txt", "before");
    let other = tempfile::tempdir().unwrap();
    let closed = other.path().join("deep");
    fs::create_dir(&closed).unwrap();
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o500)).unwrap();
    let before = work.picture();
    let prompt = work.prompt();
    work.command(|| {
        fs::remove_dir_all(work.root.join("src")).unwrap();
        symlink(other.path(), work.root.join("src")).unwrap();
    });
    let mode = || fs::metadata(&closed).unwrap().permissions().mode() & 0o777;
    let undo = work.back(prompt);
    assert_eq!((work.picture(), mode()), (before, 0o500));
    work.back(undo);
    assert_eq!(mode(), 0o500, "redo");
}

/// A command swaps a folder for a link, and the person leads that link somewhere else. The link is
/// theirs and stays, so nothing can come back below it. That is said, and the rest comes back.
#[test]
#[cfg(unix)]
fn what_lies_behind_a_link_that_stays_stays_too() {
    use std::os::unix::fs::symlink;
    let work = Work::new();
    for name in ["src/a.txt", "src/deep/b.txt", "other.txt"] {
        work.put(name, "before");
    }
    let (theirs, first) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    fs::write(theirs.path().join("a.txt"), "theirs").unwrap();
    let prompt = work.prompt();
    work.command(|| {
        fs::remove_dir_all(work.root.join("src")).unwrap();
        symlink(first.path(), work.root.join("src")).unwrap();
        work.put("other.txt", "after");
    });
    fs::remove_file(work.root.join("src")).unwrap();
    symlink(theirs.path(), work.root.join("src")).unwrap();

    let plan = work.journal.plan_rewind(prompt, RewindScope::Both).unwrap();
    let shown = work.journal.describe(&plan, String::new(), 9);
    assert_eq!(shown.conflicts, ["src", "src/a.txt", "src/deep", "src/deep/b.txt"]);
    assert_eq!((shown.file_count, shown.files[0].path.as_str()), (1, "other.txt"));
    let report = work.journal.rewind(&plan, OnConflict::Keep).unwrap();
    assert_eq!(report.kept.len(), 4);
    assert_eq!(work.get("other.txt"), b"before");
    assert_eq!(fs::read_link(work.root.join("src")).unwrap(), theirs.path());
    assert_eq!(fs::read(theirs.path().join("a.txt")).unwrap(), b"theirs");
    assert!(!theirs.path().join("deep").exists());

    // Whoever gives up the link gets the whole folder, and what the link led to is as it was.
    let plan = work.journal.plan_rewind(prompt, RewindScope::Files).unwrap();
    work.journal.rewind(&plan, OnConflict::Overwrite(vec![work.root.join("src")])).unwrap();
    assert_eq!((work.get("src/a.txt"), work.get("src/deep/b.txt")), (b"before".to_vec(), b"before".to_vec()));
    assert_eq!(fs::read(theirs.path().join("a.txt")).unwrap(), b"theirs");
}

/// Another session's sandbox holds places in the project while its command runs. They are no change
/// of ours, neither when they come nor when they go, unless somebody puts something in them. One
/// that a killed run left was never there either.
#[test]
fn places_that_are_only_held_for_a_moment_are_no_change() {
    // Whoever puts something in it makes it part of the project.
    let stands_in = |path: &Path| {
        path.ends_with(".claude") && fs::read_dir(path).is_ok_and(|mut inside| inside.next().is_none())
    };
    let work = Work::with(ChangeLimits { stands_in, ..ChangeLimits::default() }, |root| {
        fs::write(root.join("a.txt"), "one").unwrap();
    });
    let place = work.root.join(".claude");
    fs::create_dir(&place).unwrap();
    let prompt = work.prompt();
    assert!(work.command(|| fs::remove_dir(&place).unwrap()).files.is_empty(), "there from the start");
    assert!(work.command(|| fs::create_dir(&place).unwrap()).files.is_empty(), "it comes");
    assert!(work.command(|| fs::remove_dir(&place).unwrap()).files.is_empty(), "it goes");
    assert!(work.journal.plan_rewind(prompt, RewindScope::Files).unwrap().files.is_empty());

    let changes = work.command(|| work.put(".claude/settings.json", "{}"));
    let names: Vec<_> = changes.files.iter().map(|file| file.path.file_name().unwrap()).collect();
    assert_eq!(names, [".claude", "settings.json"]);
    work.back(prompt);
    assert!(!work.exists(".claude"));
}

/// A folder is only named when nothing else speaks for it, and then it can be taken back.
#[test]
fn a_folder_without_files_is_named_and_goes() {
    let work = Work::new();
    let prompt = work.prompt();
    work.command(|| {
        work.put("full/a.txt", "a");
        fs::create_dir_all(work.root.join("empty/inside")).unwrap();
    });
    let plan = work.journal.plan_rewind(prompt, RewindScope::Files).unwrap();
    let shown = work.journal.describe(&plan, String::new(), 9);
    let mut names: Vec<String> = shown.files.iter().map(|file| file.path.replace('\\', "/")).collect();
    names.sort_unstable();
    assert_eq!(names, ["empty", "empty/inside", "full/a.txt"]);
    work.back(prompt);
    assert!(!work.exists("empty") && !work.exists("full"));
}

/// A project in `Café`, asked for in another spelling. A Mac takes both for the same folder, in
/// upper and lower case too, and names what is open as it is on the disk.
#[test]
fn a_project_with_an_accent_works_in_every_spelling() {
    let place = Place::new();
    let made = place.dir.path().join("Cafe\u{301}");
    fs::create_dir_all(made.join("Sub")).unwrap();
    fs::write(made.join("Sub/Note.txt"), "one").unwrap();
    let spellings: &[(&str, &str)] = if cfg!(target_os = "macos") {
        &[("Cafe\u{301}", "Sub/Note.txt"), ("Caf\u{e9}", "Sub/Note.txt"), ("caf\u{e9}", "sub/note.TXT")]
    } else {
        &[("Cafe\u{301}", "Sub/Note.txt")]
    };
    for (folder, name) in spellings {
        let root = place.dir.path().join(folder);
        let session = place.store.create(new_in(&root)).unwrap();
        add(&session, started(&root));
        let journal = place.store.journal(&session, vec![root.clone()], ChangeLimits::default()).unwrap();
        let prompt = add(&session, user("do it"));
        let path = root.join(name);
        has_read(&journal, &path);
        let changes = [(path, "two"), (root.join("\u{c9}t\u{e9}/new.txt"), "new")];
        let changes = changes.map(|(path, text)| FileChange { path, content: Some(text.into()) });
        journal.apply("call", changes.into()).unwrap();
        let watch = journal.watch_command("call2", "rm", LONG).unwrap();
        watch.nobody_else().unwrap();
        fs::remove_dir_all(root.join("Sub")).unwrap();
        watch.finish().unwrap();
        let plan = journal.plan_rewind(prompt, RewindScope::Files).unwrap();
        assert!(plan.conflicts.is_empty(), "{folder}: {:?}", plan.conflicts);
        journal.rewind(&plan, OnConflict::Stop).unwrap();
        assert_eq!(fs::read(made.join("Sub/Note.txt")).unwrap(), b"one", "{folder}");
        assert_eq!(fs::read_dir(&made).unwrap().count(), 1, "{folder}");
    }
}

/// Step by step backwards, each number is what changed since then: a file that is as it was doesn't count, and
/// neither does what the caller leaves out.
#[test]
fn counting_backwards_knows_each_step() {
    let work = Work::with(ChangeLimits::default(), |root| {
        fs::write(root.join(".gitignore"), "*.log\n").unwrap();
        fs::write(root.join("a.txt"), "one\n").unwrap();
    });
    work.journal.prepare().unwrap();
    let mut prompts = Vec::new();
    for step in 0..5 {
        prompts.push(work.prompt());
        match step {
            0 => work.edit("a.txt", "one\ntwo\n").unwrap(),
            1 => {
                work.command(|| {
                    work.put("b.txt", "new\n");
                    work.put("b.log", "noise\n");
                });
            }
            2 => {
                work.command(|| fs::remove_file(work.root.join("b.txt")).unwrap());
            }
            3 => work.edit("a.txt", "one\n").unwrap(),
            _ => {}
        }
    }
    let count = |changed, created, deleted, lines_added, lines_removed| FileCount {
        changed,
        created,
        deleted,
        lines_added,
        lines_removed,
    };
    let steps = |skips: &Skips<'_>| -> Vec<FileCount> {
        let mut all = work.journal.backwards(prompts[0], LONG, skips).unwrap();
        prompts.iter().rev().map(|prompt| all.since(*prompt).unwrap()).collect()
    };
    let nothing = FileCount::default();
    let wanted = [nothing, count(1, 0, 0, 0, 1), count(1, 0, 1, 0, 2), count(1, 0, 0, 0, 1), nothing];
    assert_eq!(steps(&|_, is_ignored| is_ignored), wanted);
    let log = |count: FileCount| FileCount { created: 1, lines_added: 1, ..count };
    let with_log = [wanted[0], wanted[1], wanted[2], log(wanted[3]), log(wanted[4])];
    assert_eq!(steps(&|_, _| false), with_log);
}
