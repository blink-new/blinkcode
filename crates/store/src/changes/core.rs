//! Knowing the project before a command runs, and taking back what was done to it.

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    ffi::OsStr,
    fs::{self, File},
    io::{self, ErrorKind},
    path::{Component, Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, RwLock,
        atomic::{
            AtomicBool, AtomicI64, AtomicUsize,
            Ordering::{Relaxed, SeqCst},
        },
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use blinkcode_api::{FileChange, ToolError, holds_a_home};
use blinkcode_protocol::{EventBody, report::FileCount};
use rusqlite::params;

use super::{
    BaselineState, ChangeLimits, ChangeSource, ChangedFile, CommandChanges, Conflict, ContentId, FileState,
    OnConflict, RewindPlan, RewindReport, RewindScope, Uncovered, UncoveredReason,
    belongs::{self, History, IsOpen, Root},
    db::{self, Contents, Db, Held, KnownFile, Origin, Row, Saved},
    hand,
    place::{self, Age, Extra, Folder, Kept, Kind, Source, Stamp, Stat, Way},
    repository::Repository,
    text::keep_format,
    walk::{self, Found, threads},
};
use crate::{Result, SessionWriter, StoreError, fsio, project, session::Lock};

/// A larger file is cloned where the disk can do that. A smaller one is read faster.
const WORTH_A_CLONE: u64 = 64 * 1024;
/// A model that needs more of one file than this reads it in parts.
const MOST_READ: u64 = 256 << 20;
/// Contents written to the undo history in one go.
const BATCH: usize = 2000;
/// Paths named in a `Rewound` event.
const MOST_NAMES: usize = 1000;

/// The agent, when it isn't the main one, and its id for the call.
type CallOfAgent = (Option<String>, String);

pub(crate) struct Core {
    person: Person,
    /// What the last step back made of each file: its content, or none when it went. Until somebody reads or writes
    /// it, that is why it isn't what an agent knows.
    put_back: Mutex<HashMap<PathBuf, Option<String>>>,
    /// Histories of other folders in which this session has changes too.
    elsewhere: Vec<PathBuf>,
    is_open: IsOpen,
    dir: PathBuf,
    pub session: SessionWriter,
    pub limits: ChangeLimits,
    /// Real paths. The first is the project.
    roots: RwLock<Vec<PathBuf>>,
    project: PathBuf,
    /// What somebody allowed outside the project, by agent and call, for as long as the call runs.
    allowed: Mutex<HashMap<CallOfAgent, Vec<PathBuf>>>,
    db: Mutex<Db>,
    /// The project as it was when we last looked. Locked for as long as a look takes.
    catalog: Mutex<Option<Catalog>>,
    ready: AtomicBool,
    /// Looks that go on beside whoever began them.
    pending: AtomicUsize,
    looked_at: AtomicUsize,
    /// What commands have changed whose looks were done by others.
    looked: Mutex<HashMap<i64, CommandChanges>>,
    /// One change of files at a time in this program. Between programs, a file lock.
    changing: Mutex<()>,
    no_clones: AtomicBool,
    repository: Mutex<Repository>,
    /// Forces the files of the last undo to the disk.
    syncing: Mutex<Option<std::thread::JoinHandle<()>>>,
}

/// What the person does themselves in this session, beside the commands of the agent.
#[derive(Debug, Default)]
struct Person {
    /// Their commands that run now.
    running: AtomicUsize,
    /// One has run since the last look, so any change may be its work.
    has_worked: AtomicBool,
    /// One goes on in the background.
    goes_on: AtomicBool,
}

/// A look that fails has told nobody what changed, so the next one has to know who was at work.
struct Unfinished<'a>(Option<&'a AtomicBool>);

impl Drop for Unfinished<'_> {
    fn drop(&mut self) {
        if let Some(has_worked) = self.0 {
            has_worked.store(true, SeqCst);
        }
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        // The program may end now, and with it the thread.
        if let Some(thread) = locked(&self.syncing).take() {
            let _ = thread.join();
        }
    }
}

struct Catalog {
    files: HashMap<String, KnownFile>,
    left_out: HashMap<String, (UncoveredReason, i64)>,
    /// Goes up each time a program writes the catalog.
    generation: i64,
    /// Every recorded change up to this one is in it.
    absorbed: i64,
    /// When each folder was looked at last, as far as this program knows.
    seen: HashMap<String, i64>,
}

/// What one look at the project has seen, in nanoseconds since 1970.
#[derive(Default)]
struct Times {
    /// When it passed each folder.
    seen: HashMap<String, i64>,
    /// Of each folder and each file that is different, as it was before we touched it.
    changed: HashMap<String, Stamp>,
}

/// The nearest folder above this that is among them, with what is known of it.
fn above<'a, T: Copy>(folders: &HashMap<String, T>, name: &'a str) -> Option<(&'a str, T)> {
    let above = Path::new(name).ancestors().skip(1).filter_map(Path::to_str);
    above.filter_map(|folder| Some((folder, *folders.get(folder)?))).next()
}

/// A file that is different, as far as it says who did it.
struct Change<'a> {
    name: &'a str,
    is_new: bool,
    is_gone: bool,
    /// When the look before this one passed it.
    seen: Option<i64>,
    /// When it was changed last. Of what is gone, its folder.
    changed: Option<i64>,
}

/// In nanoseconds. Nobody saves a file so soon after a command has ended.
const RIGHT_AFTER: i64 = 150_000_000;

/// One file as it was found, and what couldn't be done about it.
struct Looked {
    name: String,
    path: PathBuf,
    file: Option<KnownFile>,
    problem: Option<UncoveredReason>,
}

type Difference = (String, Kept, Kept);

/// A command that is watched, as far as it says whose work something is.
struct Watched {
    id: i64,
    origin: Origin,
    text: String,
    /// In milliseconds since 1970. 0 when nobody knows.
    began: i64,
    /// 0 as long as it runs.
    ended: i64,
    behind: i64,
    /// The person was looking on all the time.
    is_alone: bool,
    /// It began before the look at the project was over.
    is_unseen: bool,
}

impl Watched {
    /// This one, or else the one that runs now, for changes that show up while it does.
    fn of(db: &rusqlite::Connection, watch: Option<i64>) -> Result<Option<Self>> {
        let all = Self::read(db, "WHERE id = ?1 OR ?1 IS NULL ORDER BY behind > 0, id DESC LIMIT 1", watch)?;
        Ok(all.into_iter().next())
    }

    /// The last one that began after this one.
    fn after(&self, db: &rusqlite::Connection) -> Result<Option<Self>> {
        Ok(Self::read(db, "WHERE id > ?1 ORDER BY id DESC LIMIT 1", Some(self.id))?.into_iter().next())
    }

    /// Those before this one that have ended, and nobody has looked since.
    fn ended(db: &rusqlite::Connection, watch: Option<i64>) -> Result<Vec<Self>> {
        Self::read(db, "WHERE ended > 0 AND (id < ?1 OR ?1 IS NULL) ORDER BY id", watch)
    }

    fn read(db: &rusqlite::Connection, which: &str, id: Option<i64>) -> Result<Vec<Self>> {
        let mut query = db.prepare_cached(&format!(
            "SELECT session, event, call, agent, id, command, began, ended, behind, alone, unseen
             FROM watches {which}"
        ))?;
        let read = |row: &rusqlite::Row<'_>| {
            let origin = Origin {
                session: row.get(0)?,
                event: row.get::<_, i64>(1)? as u64,
                call: row.get(2)?,
                agent: row.get(3)?,
            };
            Ok(Self {
                origin,
                id: row.get(4)?,
                text: row.get(5)?,
                began: row.get(6)?,
                ended: row.get(7)?,
                behind: row.get(8)?,
                is_alone: row.get(9)?,
                is_unseen: row.get(10)?,
            })
        };
        Ok(query.query_map([id], read)?.collect::<rusqlite::Result<_>>()?)
    }
}

/// A moment in the record of commands, compared with the times of files. Its last millisecond counts as before it.
fn nanos(ms: i64) -> i64 {
    ms.saturating_add(1).saturating_mul(1_000_000)
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Core {
    pub fn open(
        History { db, elsewhere, is_open }: History,
        session: SessionWriter,
        roots: Vec<PathBuf>,
        limits: ChangeLimits,
    ) -> Result<Arc<Self>> {
        let roots = real_roots(roots)?;
        let project =
            roots.first().cloned().ok_or_else(|| StoreError::Changes("no project folder".into()))?;
        let dir = db.dir().to_owned();
        if !limits.lasts {
            db.never_wait_for_the_disk()?;
        }
        let repository = Repository::new(&project, dir.join("git"));
        let core = Self {
            ready: AtomicBool::new(db.fact("ready")? == 1),
            dir,
            elsewhere,
            is_open,
            person: Person::default(),
            put_back: Mutex::default(),
            session,
            limits,
            roots: RwLock::new(roots),
            project,
            allowed: Mutex::default(),
            db: Mutex::new(db),
            catalog: Mutex::new(None),
            looked_at: AtomicUsize::new(0),
            looked: Mutex::default(),
            pending: AtomicUsize::new(0),
            changing: Mutex::new(()),
            no_clones: AtomicBool::new(false),
            repository: Mutex::new(repository),
            syncing: Mutex::new(None),
        };
        core.recover()?;
        Ok(Arc::new(core))
    }

    pub fn set_roots(&self, roots: Vec<PathBuf>) -> Result<()> {
        *self.roots.write().unwrap_or_else(PoisonError::into_inner) = real_roots(roots)?;
        Ok(())
    }

    fn roots(&self) -> Vec<PathBuf> {
        self.roots.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The folders of the program itself, which may have been made only now.
    pub fn own(&self) -> Own {
        let real = |folder: &PathBuf| project::real(folder).unwrap_or_else(|_| folder.clone());
        Own { folders: self.limits.own.iter().map(real).collect(), roots: self.roots() }
    }

    pub fn allow(&self, agent: Option<&str>, call: &str, paths: Vec<PathBuf>) {
        let call = (agent.map(str::to_owned), call.to_owned());
        let mut allowed = locked(&self.allowed);
        if paths.is_empty() { drop(allowed.remove(&call)) } else { drop(allowed.insert(call, paths)) }
    }

    pub fn contents(&self) -> Result<Contents> {
        Contents::open(&self.dir)
    }

    pub fn state(&self) -> BaselineState {
        if self.ready.load(Relaxed) {
            BaselineState::Ready
        } else {
            match self.looked_at.load(Relaxed) {
                0 => BaselineState::NotStarted,
                files => BaselineState::Building { files },
            }
        }
    }

    pub fn origin(&self, call: &str, agent: Option<&str>) -> Origin {
        Origin {
            session: self.session.id().to_string(),
            // It happened after this event, so going back to before this event takes it back.
            event: self.session.last_seq(),
            call: call.to_owned(),
            agent: agent.map(str::to_owned),
        }
    }

    /// The name of a path in the history: relative inside the project, so that it survives a
    /// move of the project.
    pub fn name(&self, path: &Path) -> String {
        let path = path.strip_prefix(&self.project).unwrap_or(path);
        super::path_text::to_text(path)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        // Joining nothing would add a slash.
        if name.is_empty() {
            self.project.clone()
        } else {
            self.project.join(super::path_text::from_text(name))
        }
    }

    // ---- Looking at the project ----

    /// Git's folder as it is now, before a command that could destroy it. Without the copy a
    /// loss of it is one of the things that undo names as lost.
    pub fn save_repository(&self) {
        if let Ok(_alone) = Lock::wait(&self.dir.join("git.lock")) {
            let _ = locked(&self.repository).save();
        }
    }

    /// Once at the beginning, so that the first command finds the project saved.
    pub fn get_ready(&self) -> Result<()> {
        self.end_old_watches()?;
        self.look(None, None)?;
        self.save_repository();
        Ok(())
    }

    /// Bring the catalog up to date and save what is new. What changed belongs to `origin`,
    /// or else to a command that is still running, or else to nobody here.
    pub fn look(&self, origin: Option<&Origin>, watch: Option<i64>) -> Result<CommandChanges> {
        let mut catalog = locked(&self.catalog);
        // Commands that have ended and wait for their looks come first, or their work would count as somebody else's.
        let waiting = Watched::ended(&locked(&self.db).db, watch)?;
        for command in waiting {
            let changes = self.look_with(&mut catalog, Some(&command.origin), Some(command.id))?;
            if command.origin.session == self.session.id().as_str() {
                locked(&self.looked).insert(command.id, changes);
            }
        }
        if let Some(changes) = watch.and_then(|watch| locked(&self.looked).remove(&watch)) {
            return Ok(changes);
        }
        self.look_with(&mut catalog, origin, watch)
    }

    /// The state before a command, for whoever waits no longer than this. `None`: it goes on beside them.
    pub fn look_within(self: &Arc<Self>, wait: Duration) -> Result<Option<CommandChanges>> {
        let until = Instant::now() + wait;
        if !self.is_at_rest(wait) {
            return Ok(None);
        }
        self.aside(until.saturating_duration_since(Instant::now()), |core| {
            let looked = core.look(None, None)?;
            core.save_repository();
            Ok(looked)
        })
    }

    /// Whether no look goes on beside, at the latest after `wait`.
    pub fn is_at_rest(&self, wait: Duration) -> bool {
        let until = Instant::now() + wait;
        while self.pending.load(Relaxed) > 0 {
            if Instant::now() >= until {
                return false;
            }
            thread::sleep(Duration::from_millis(2));
        }
        true
    }

    /// Does this beside the caller, who waits for it no longer than `wait`. It goes on all the same.
    pub fn aside<T: Send + 'static>(
        self: &Arc<Self>,
        wait: Duration,
        run: impl FnOnce(&Self) -> Result<T> + Send + 'static,
    ) -> Result<Option<T>> {
        let pending = Pending::new(self);
        let (send, receive) = mpsc::sync_channel(1);
        let run = move || {
            let done = run(&pending.0);
            drop(pending);
            // Nobody may be waiting any more.
            let _ = send.send(done);
        };
        thread::Builder::new().name("undo".into()).spawn(run).map_err(StoreError::io(&self.dir))?;
        match receive.recv_timeout(wait) {
            Ok(done) => done.map(Some),
            Err(mpsc::RecvTimeoutError::Timeout) => Ok(None),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                Err(StoreError::Changes("the look at the project broke off".into()))
            }
        }
    }

    /// The folders that are never gone through, because they hold a home.
    fn too_wide(&self) -> Vec<PathBuf> {
        self.roots().into_iter().filter(|root| holds_a_home(root)).collect()
    }

    /// What isn't covered in a session that has no other folders than those.
    pub fn nowhere_to_look(&self) -> Option<Vec<Uncovered>> {
        let wide = self.too_wide();
        let of = |path| Uncovered { path, reason: UncoveredReason::TooWide, changed: false };
        (wide.len() == self.roots().len()).then(|| wide.into_iter().map(of).collect())
    }

    /// Undo says about this command that it doesn't cover it, or not all of it.
    pub fn note_uncovered(&self, origin: &Origin, uncovered: &[Uncovered]) -> Result<()> {
        locked(&self.db).transaction(|db| {
            let change = db::put_change(db, origin, ChangeSource::Command, &[], true)?;
            let changed: Vec<Uncovered> =
                uncovered.iter().map(|one| Uncovered { changed: true, ..one.clone() }).collect();
            db::put_uncovered(db, change, &changed, |path| self.name(path))
        })
    }

    fn look_with(
        &self,
        catalog: &mut Option<Catalog>,
        origin: Option<&Origin>,
        watch: Option<i64>,
    ) -> Result<CommandChanges> {
        if let Some(uncovered) = self.nowhere_to_look() {
            return Ok(CommandChanges { files: Vec::new(), uncovered });
        }
        let wide = self.too_wide();
        let _alone = Lock::wait(&self.dir.join("look.lock"))?;
        let first = {
            let mut db = locked(&self.db);
            if db.stored()? > self.limits.disk / 10 * 9 {
                db.clean(self.limits.disk / 10 * 7, 0, &|_| true)?;
            }
            let generation = db.fact("generation")?;
            if catalog.as_ref().is_none_or(|c| c.generation != generation) {
                *catalog = Some(Catalog {
                    files: db.known()?,
                    left_out: db.left_out()?,
                    generation,
                    absorbed: db.fact("absorbed")?,
                    seen: HashMap::new(),
                });
            }
            db.fact("ready")? == 0
        };
        let Some(catalog) = catalog.as_mut() else { return Ok(CommandChanges::default()) };
        // An edit in the middle of a comparison would be found twice. The first look takes
        // long and compares nothing, so edits go on beside it.
        let _no_edits = if first { None } else { Some(self.alone()?) };

        let known_large =
            catalog.left_out.iter().filter(|(_, (reason, _))| *reason == UncoveredReason::Ignored);
        let known_large: HashSet<PathBuf> = known_large.map(|(name, _)| self.path(name)).collect();
        let mut opened = Opened::default();
        // One that still runs goes on changing files after this look.
        let goes_on = self.person.running.load(SeqCst) > 0;
        let had_worked = self.person.has_worked.swap(goes_on, SeqCst);
        let walked = self.walk_all(&known_large, &mut opened);
        let person_worked = had_worked || goes_on || self.person.has_worked.load(SeqCst);
        let mut unfinished = Unfinished(person_worked.then_some(&self.person.has_worked));

        // What the journal itself recorded since the last look is no news.
        let mut recorded: HashMap<String, Kept> = HashMap::new();
        let newest = {
            let db = locked(&self.db);
            for row in db.rows_after(catalog.absorbed)? {
                recorded.insert(row.path, row.after);
            }
            db.db.query_row("SELECT COALESCE(MAX(id), 0) FROM changes", [], |row| row.get::<_, i64>(0))?
        };

        let mut left_out: HashMap<String, (UncoveredReason, i64)> = walked
            .left_out
            .iter()
            .map(|(path, reason)| (self.name(path), (*reason, modified(path))))
            .collect();
        let mut now = Times::default();
        now.seen.extend(walked.seen.iter().map(|(folder, at)| (self.name(folder), *at)));
        let mut seen: HashSet<String> = HashSet::with_capacity(walked.found.len());
        let mut to_look: Vec<(String, Found)> = Vec::new();
        for found in walked.found {
            let name = self.name(&found.path);
            let same = catalog.files.get(&name).is_some_and(|known| known.stat.same(&found.stat));
            // Reading again what had no room before would make every command slow.
            let hopeless = catalog.left_out.get(&name).filter(|(reason, at)| {
                matches!(reason, UncoveredReason::NoSpace | UncoveredReason::TooLarge)
                    && *at != 0
                    && *at == modified(&found.path)
            });
            if found.kind == Kind::Folder {
                now.changed.insert(name.clone(), found.stamp);
            }
            if let Some(known) = hopeless {
                left_out.insert(name.clone(), *known);
            } else if !same || recorded.contains_key(&name) {
                to_look.push((name.clone(), found));
            }
            seen.insert(name);
        }
        // Known before and not met now: gone, or in a folder that is left out from now on.
        let mut gone = Vec::new();
        let mut dropped = Vec::new();
        let links = Links::below(self.roots());
        let own = self.own();
        let narrow: Vec<PathBuf> = self.roots().into_iter().filter(|root| !wide.contains(root)).collect();
        for name in catalog.files.keys().filter(|name| !seen.contains(*name)) {
            let path = self.path(name);
            // From before homes were left alone. Asking about each would take as long as going through.
            let is_in_a_home = wide.iter().any(|root| path.starts_with(root))
                && !narrow.iter().any(|root| path.starts_with(root));
            if is_in_a_home || own.has(&path) {
                dropped.push(name.clone());
                continue;
            }
            // On a disk that ignores case, `README` is found under the name `Readme`. The list
            // of its folder is what counts.
            let folder = path.parent().map(|parent| self.name(parent)).unwrap_or_default();
            let was_looked_for =
                seen.contains(&folder) && !left_out.contains_key(&folder) && !left_out.contains_key(name);
            if was_looked_for || links.lead_away(&path) {
                gone.push(name.clone());
                continue;
            }
            match fs::symlink_metadata(&path) {
                Ok(meta) => {
                    let (kind, stat) = (place::kind_of(&meta), place::stat_of(&meta));
                    if !catalog.files[name].stat.same(&stat) {
                        to_look.push((name.clone(), Found { path, kind, stat, stamp: Stamp::of(&meta) }));
                    }
                    dropped.push(name.clone());
                }
                Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                    gone.push(name.clone())
                }
                Err(_) => {}
            }
        }

        now.changed.extend(to_look.iter().map(|(name, found)| (name.clone(), found.stamp)));
        let contents = self.contents()?;
        let mut looked = self.save_all(to_look, catalog, &recorded, first)?;
        drop(opened);
        // A folder comes before what is in it.
        looked.sort_by(|a, b| a.path.cmp(&b.path));

        let mut differences: Vec<Difference> = Vec::new();
        let mut uncovered: Vec<Uncovered> = Vec::new();
        let mut known: Vec<(String, KnownFile)> = Vec::new();
        // Clones of files that turned out to be the same as before.
        let mut spare: Vec<String> = Vec::new();
        let mut now_left_out = left_out;
        let mut made: HashSet<String> = HashSet::new();
        for one in looked {
            let before = recorded.get(&one.name).or(catalog.files.get(&one.name).map(|k| &k.kept)).cloned();
            if let Some(reason) = one.problem {
                let was_left_out = catalog.left_out.get(&one.name);
                let changed = !first && was_left_out.is_none_or(|(_, at)| *at != modified(&one.path));
                now_left_out.insert(one.name.clone(), (reason, modified(&one.path)));
                uncovered.push(Uncovered { path: one.path, reason, changed });
                if let (Some(before), Some(file)) = (before, one.file) {
                    differences.push((one.name.clone(), before, file.kept));
                }
                dropped.push(one.name);
                continue;
            }
            let Some(mut file) = one.file else { continue };
            // Large before and small enough now: what it was is not known.
            if let Some((reason, _)) = catalog.left_out.get(&one.name) {
                uncovered.push(Uncovered { path: one.path, reason: *reason, changed: true });
            } else if let (false, Some(before)) = (first, &before) {
                if same_state(before, &file.kept, &contents)? {
                    let ids = (db::content_of(&before.state), db::content_of(&file.kept.state));
                    if let (Some(old), Some(new)) = ids
                        && old != new
                        && new.starts_with("clone-")
                    {
                        spare.push(new.to_owned());
                    }
                    file.kept = before.clone();
                } else {
                    differences.push((one.name.clone(), before.clone(), file.kept.clone()));
                }
            } else if !first {
                // New to us is only new when we knew all that was in its folder. Otherwise it
                // may have been there all along, and an undo would delete it.
                let folder = one.path.parent().map(|parent| self.name(parent)).unwrap_or_default();
                let all_known =
                    catalog.files.contains_key(&folder) && !catalog.left_out.contains_key(&folder);
                if all_known || made.contains(&folder) {
                    made.insert(one.name.clone());
                    differences.push((one.name.clone(), Kept::ABSENT, file.kept.clone()));
                }
            }
            known.push((one.name, file));
        }
        for name in gone {
            let before = recorded.get(&name).unwrap_or(&catalog.files[&name].kept);
            if before.state != FileState::Absent {
                differences.push((name.clone(), before.clone(), Kept::ABSENT));
            }
            dropped.push(name);
        }
        let repository = {
            let repository = locked(&self.repository);
            repository.can_come_back().then(|| repository.folder().to_owned())
        };
        let told: HashSet<PathBuf> = uncovered.iter().map(|u| u.path.clone()).collect();
        for (name, (reason, at)) in &now_left_out {
            if told.contains(&self.path(name)) {
                continue;
            }
            let path = self.path(name);
            // Git changes its own folder all the time. Only losing it matters here.
            let changed = if *reason == UncoveredReason::VersionControl {
                repository.as_ref() == Some(&path)
            } else {
                catalog.left_out.get(name).is_none_or(|(_, before)| before != at)
            };
            uncovered.push(Uncovered { path, reason: *reason, changed: changed && !first });
        }
        for (name, (reason, _)) in
            catalog.left_out.iter().filter(|(name, _)| !now_left_out.contains_key(*name))
        {
            let path = self.path(name);
            if !own.has(&path) && (fs::symlink_metadata(&path).is_err() || links.lead_away(&path)) {
                uncovered.push(Uncovered { path, reason: *reason, changed: true });
            }
        }
        uncovered.sort_by(|a, b| a.path.cmp(&b.path));
        differences.sort_by(|a, b| a.0.cmp(&b.0));

        let generation = catalog.generation + 1;
        let absorbed = locked(&self.db).transaction(|db| {
            let mut absorbed = newest;
            let command = Watched::of(db, watch)?;
            let running = origin.or(command.as_ref().map(|command| &command.origin)).cloned();
            if let Some(origin) = &running
                && (!differences.is_empty() || uncovered.iter().any(|u| u.changed))
            {
                absorbed = db::put_change(db, origin, ChangeSource::Command, &differences, true)?;
                let doubts = match &command {
                    Some(command) => {
                        let next = command.after(db)?;
                        let commands = (command, next.as_ref());
                        self.maybe_theirs(commands, person_worked, &differences, (&catalog.seen, &now))
                    }
                    None if person_worked => {
                        differences.iter().map(|(name, ..)| (name.as_str(), 1)).collect()
                    }
                    None => Vec::new(),
                };
                for (name, doubt) in doubts {
                    db.prepare_cached("UPDATE files SET maybe_theirs = ?3 WHERE change = ?1 AND path = ?2")?
                        .execute(params![absorbed, name, doubt])?;
                }
                db::put_uncovered(db, absorbed, &uncovered, |path| self.name(path))?;
            }
            for name in &dropped {
                db::drop_known(db, name)?;
            }
            for (name, file) in &known {
                db::put_known(db, name, file)?;
            }
            for id in &spare {
                db.execute("DELETE FROM contents WHERE id = ?1", [id])?;
            }
            if now_left_out != catalog.left_out {
                db.execute("DELETE FROM left_out", [])?;
                let mut insert = db.prepare_cached("INSERT INTO left_out VALUES (?1, ?2, ?3)")?;
                for (name, (reason, at)) in &now_left_out {
                    insert.execute(params![name, db::reason_name(*reason), at])?;
                }
            }
            if let Some(watch) = watch {
                db.execute("DELETE FROM watches WHERE id = ?1", [watch])?;
            }
            db::set_fact(db, "generation", generation)?;
            belongs::belongs_to(db, &Root::new(self.project.clone()))?;
            db::set_fact(db, "absorbed", absorbed)?;
            db::set_fact(db, "ready", 1)?;
            Ok(absorbed)
        })?;
        unfinished.0 = None;
        let clones = locked(&self.db).clones();
        for id in spare {
            // One that stays is found when the history is cleaned.
            let _ = fs::remove_file(clones.join(id));
        }
        for name in dropped {
            catalog.files.remove(&name);
        }
        catalog.files.extend(known);
        catalog.left_out = now_left_out;
        (catalog.generation, catalog.absorbed) = (generation, absorbed);
        catalog.seen = now.seen;
        self.ready.store(true, Relaxed);

        let files = differences
            .into_iter()
            .map(|(name, before, after)| ChangedFile {
                path: self.path(&name),
                before: before.state,
                after: after.state,
                source: ChangeSource::Command,
            })
            .collect();
        // It is written down as lost, and comes back all the same.
        for one in uncovered.iter_mut().filter(|one| repository.as_ref() == Some(&one.path)) {
            one.changed = false;
        }
        Ok(CommandChanges { files, uncovered })
    }

    /// Walk the project. A command may have closed folders of ours even to us; they are
    /// opened for the look and closed again.
    fn walk_all(&self, known_large: &HashSet<PathBuf>, opened: &mut Opened) -> walk::Walked {
        let limits = ChangeLimits { own: self.own().folders, ..self.limits.clone() };
        let (wide, narrow): (Vec<_>, Vec<_>) = self.roots().into_iter().partition(|root| holds_a_home(root));
        let mut walked = walk::walk(&narrow, &limits, known_large);
        walked.left_out.extend(wide.into_iter().map(|root| (root, UncoveredReason::TooWide)));
        loop {
            let closed: Vec<PathBuf> = walked
                .left_out
                .extract_if(.., |(path, reason)| *reason == UncoveredReason::Unreadable && opened.open(path))
                .map(|(path, _)| path)
                .collect();
            if closed.is_empty() {
                return walked;
            }
            let inside = walk::walk(&closed, &limits, known_large);
            // The folders themselves were found before, with the mode they have when closed.
            walked.found.extend(inside.found.into_iter().filter(|found| !closed.contains(&found.path)));
            walked.left_out.extend(inside.left_out);
            walked.seen.extend(inside.seen);
        }
    }

    /// Which of these files the person may have written, before the command, while it ran or after it: 1, or 2 when it
    /// was rather them. A mistake to one side asks the person once more than needed. To the other it takes their work
    /// away without a word, so in doubt it asks.
    ///
    /// `next` is the last command that began after this one.
    fn maybe_theirs<'a>(
        &self,
        (command, next): (&Watched, Option<&Watched>),
        person_worked: bool,
        differences: &'a [Difference],
        (seen, now): (&HashMap<String, i64>, &Times),
    ) -> Vec<(&'a str, i64)> {
        let during = self.by_hand(command, person_worked, differences, &now.changed);
        // All of them have been read by now.
        let has_read = walk::now();
        let doubts = differences.iter().zip(during).map(|((name, before, after), during)| {
            let is_gone = after.state == FileState::Absent;
            let change = Change {
                name,
                is_new: before.state == FileState::Absent,
                is_gone,
                // A file was looked at right after its folder.
                seen: above(seen, name).map(|(_, seen)| seen),
                changed: self.last_change(name, is_gone, &now.changed),
            };
            let is_theirs = || {
                self.maybe_before(command, &change) || self.maybe_after((command, has_read), next, &change)
            };
            (name.as_str(), if during > 0 { during } else { i64::from(is_theirs()) })
        });
        doubts.filter(|(_, doubt)| *doubt > 0).collect()
    }

    /// When this was changed last. What is gone has no time, but the folder it was in has one.
    fn last_change(&self, name: &str, is_gone: bool, all: &HashMap<String, Stamp>) -> Option<i64> {
        let (name, seen) = if is_gone { above(all, name)? } else { (name, *all.get(name)?) };
        let now = Stamp::of(&fs::symlink_metadata(self.path(name)).ok()?);
        // Written since the walk, and maybe before it was read. To read what is closed we open it for a moment, and a
        // clone is written down, too: that moves only the other time.
        Some(if now.modified == seen.modified { seen.changed } else { now.changed })
    }

    /// Whether somebody may have done this after the last look at it and before the command began. Then it isn't the
    /// command's work, or not all of it.
    fn maybe_before(&self, command: &Watched, change: &Change) -> bool {
        let began = nanos(command.began);
        // What was there when the command had begun is known, so all that came later came while it ran.
        if command.began == 0 || change.seen.is_some_and(|seen| seen >= began) {
            return false;
        }
        if command.is_unseen {
            // Only what was made later can't hold anything from before. What was changed later can.
            return !change.is_new
                || place::age(place::made(&self.path(change.name), walk::now()), began) != Age::Younger;
        }
        // The look was over a moment before the command began. Who saved something just then has left a time.
        let changed = change.changed.unwrap_or(0);
        !change.is_gone
            && place::age(changed, began) == Age::Older
            && change.seen.is_some_and(|seen| place::age(changed, seen) == Age::Younger)
    }

    /// Whether somebody may have done this when the command had ended and we hadn't read it yet.
    fn maybe_after(
        &self,
        (command, has_read): (&Watched, i64),
        next: Option<&Watched>,
        change: &Change,
    ) -> bool {
        if command.ended == 0 {
            return false;
        }
        let ended = nanos(command.ended);
        // Nobody can tell, unless it was read right after the command.
        let was_read_late = has_read > ended.saturating_add(RIGHT_AFTER);
        let is_later = match change.changed {
            // One that is yet to come is from another clock, as on a network disk, and says nothing.
            Some(time) if time > has_read => was_read_late,
            // Where anybody can set the time, as a copy or an archive does, an old one says nothing.
            Some(time) if cfg!(windows) && place::age(time, nanos(command.began)) == Age::Older => {
                was_read_late
            }
            Some(time) => match place::age(time, ended) {
                Age::Younger => true,
                Age::Unknown if !place::is_exact(time) => was_read_late,
                Age::Older | Age::Unknown => false,
            },
            None => was_read_late,
        };
        // Another command may have done it.
        is_later && next.is_none_or(|next| next.behind > 0 || self.maybe_before(next, change))
    }

    /// For each of these files 1 when the person may have written it while the command ran, and 2 when it was rather
    /// them.
    fn by_hand(
        &self,
        command: &Watched,
        person_worked: bool,
        differences: &[Difference],
        changed: &HashMap<String, Stamp>,
    ) -> Vec<i64> {
        let all = |doubt| vec![doubt; differences.len()];
        // A server that runs for hours changes little, and the person works beside it all the time.
        if command.behind > 1 {
            return all(2);
        }
        // Without a time nobody else can have written anything.
        if command.is_alone || command.began == 0 || person_worked {
            return all(i64::from(command.behind > 0 || person_worked));
        }
        let began = std::time::UNIX_EPOCH + std::time::Duration::from_millis(command.began as u64);
        let written: Vec<(usize, PathBuf, bool)> = differences
            .iter()
            .enumerate()
            .filter(|(_, (_, before, after))| {
                matches!(after.state, FileState::File { .. })
                    && db::content_of(&before.state) != db::content_of(&after.state)
            })
            .map(|(at, (name, before, _))| (at, self.path(name), before.state == FileState::Absent))
            .collect();
        let changed =
            |at: usize| changed.get(&differences[at].0).and_then(|stamp| place::time_of(stamp.changed));
        let files: Vec<hand::Written> = written
            .iter()
            .map(|(at, path, is_new)| hand::Written { path, is_new: *is_new, changed: changed(*at) })
            .collect();
        let theirs =
            hand::may_be_theirs(&hand::Command { text: command.text.clone(), began }, &self.project, &files);
        // In the background it runs beside whatever else happens, so nothing is only its own.
        let mut doubts = all(command.behind);
        for ((at, ..), _) in written.iter().zip(theirs).filter(|(_, theirs)| *theirs) {
            doubts[*at] += 1;
        }
        doubts
    }

    /// Read, compress and save many files with all processors.
    fn save_all(
        &self,
        files: Vec<(String, Found)>,
        catalog: &Catalog,
        recorded: &HashMap<String, Kept>,
        first: bool,
    ) -> Result<Vec<Looked>> {
        if files.is_empty() {
            return Ok(Vec::new());
        }
        let stored = locked(&self.db).stored()?;
        let room = AtomicI64::new(self.limits.disk.saturating_sub(stored) as i64);
        let clones = locked(&self.db).clones();
        let next = AtomicUsize::new(0);
        let (send, receive) = mpsc::sync_channel::<Result<(Looked, Option<Saved>)>>(64);
        let mut out = Vec::with_capacity(files.len());
        std::thread::scope(|scope| {
            for _ in 0..threads().min(files.len()) {
                let send = send.clone();
                scope.spawn(|| {
                    let send = send;
                    while let Some((name, found)) = files.get(next.fetch_add(1, Relaxed)) {
                        let before = recorded.get(name).or(catalog.files.get(name).map(|k| &k.kept));
                        let looked = self.save_one(name, found, before, &room, &clones);
                        self.looked_at.fetch_add(1, Relaxed);
                        if send.send(looked).is_err() {
                            return;
                        }
                    }
                });
            }
            drop(send);
            let mut batch = Vec::new();
            let mut write = |batch: &mut Vec<(Looked, Option<Saved>)>| -> Result<()> {
                locked(&self.db).transaction(|db| {
                    for (looked, saved) in batch.iter() {
                        if let Some(saved) = saved {
                            saved.put(db)?;
                        }
                        // The first look is long. What it has done survives a crash.
                        if let (true, Some(file), None) = (first, &looked.file, looked.problem) {
                            db::put_known(db, &looked.name, file)?;
                        }
                    }
                    Ok(())
                })?;
                out.extend(batch.drain(..).map(|(looked, _)| looked));
                Ok(())
            };
            for looked in receive {
                batch.push(looked?);
                if batch.len() >= BATCH {
                    write(&mut batch)?;
                }
            }
            write(&mut batch)
        })?;
        Ok(out)
    }

    fn save_one(
        &self,
        name: &str,
        found: &Found,
        before: Option<&Kept>,
        room: &AtomicI64,
        clones: &Path,
    ) -> Result<(Looked, Option<Saved>)> {
        let looked =
            |file, problem| Looked { name: name.to_owned(), path: found.path.clone(), file, problem };
        let refused = |e: &io::Error| match e.kind() {
            ErrorKind::NotFound | ErrorKind::NotADirectory => (looked(None, None), None),
            _ => (looked(None, Some(UncoveredReason::Unreadable)), None),
        };
        if found.kind != Kind::File {
            return Ok(match place::state_without_content(&found.path, found.kind, &found.stat) {
                Ok(kept) => (looked(kept.map(|kept| KnownFile { stat: found.stat, kept }), None), None),
                Err(e) => refused(&e),
            });
        }
        let file_of = |content: ContentId, stat: Stat, extra: Extra| {
            let state = FileState::File { content, bytes: stat.size, mode: stat.mode & 0o777 };
            let stat = stat.unless_fresh(std::time::SystemTime::now());
            Some(KnownFile { stat, kept: Kept { state, extra } })
        };
        let mut opened = Opened::default();
        if found.stat.size >= WORTH_A_CLONE && !self.no_clones.load(Relaxed) {
            match self.clone_steady(&found.path, clones, &mut opened) {
                Ok(Some((saved, stat, extra))) => {
                    return Ok((looked(file_of(saved.id.clone(), stat, extra), None), Some(saved)));
                }
                Ok(None) => return Ok((looked(None, Some(UncoveredReason::Busy)), None)),
                Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::PermissionDenied) => {
                    return Ok(refused(&e));
                }
                // Not on this disk. The rest of the files needn't try.
                Err(_) => self.no_clones.store(true, Relaxed),
            }
        }
        if found.stat.size > self.limits.command_file {
            // It is recognised later, but only when there is something to compare it with.
            let file = before.and_then(|_| {
                let (file, meta) = place::open_inside(&found.path).ok()?;
                let hash = db::hash_file(&file).ok()?;
                file_of(Saved::only_hash(&hash), place::stat_of(&meta), place::extra_of(&file, &meta))
            });
            return Ok((looked(file, Some(UncoveredReason::TooLarge)), None));
        }
        let read = match place::read_steady(&found.path, self.limits.command_file) {
            Err(e) if e.kind() == ErrorKind::PermissionDenied && opened.open(&found.path) => {
                place::read_steady(&found.path, self.limits.command_file)
            }
            other => other,
        };
        let (bytes, mut stat, extra) = match read {
            Ok(Some(read)) => read,
            Ok(None) => return Ok((looked(None, Some(UncoveredReason::Busy)), None)),
            Err(e) => return Ok(refused(&e)),
        };
        if opened.any() {
            (stat.mode, stat.modified) = (found.stat.mode, 0);
        }
        let known = before.and_then(|kept| db::content_of(&kept.state));
        if known.is_some_and(|id| id == db::hash(&bytes)) {
            return Ok((looked(file_of(ContentId(db::hash(&bytes)), stat, extra), None), None));
        }
        let saved = Saved::of(&bytes)?;
        let size = saved.data.as_ref().map_or(0, Vec::len) as i64;
        if room.fetch_sub(size, Relaxed) < size {
            let file = before.and_then(|_| file_of(Saved::only_hash(&saved.id.0), stat, extra));
            return Ok((looked(file, Some(UncoveredReason::NoSpace)), None));
        }
        Ok((looked(file_of(saved.id.clone(), stat, extra), None), Some(saved)))
    }

    fn clone_steady(
        &self,
        path: &Path,
        clones: &Path,
        opened: &mut Opened,
    ) -> io::Result<Option<(Saved, Stat, Extra)>> {
        let mode = fs::symlink_metadata(path).map(|meta| place::stat_of(&meta).mode)?;
        for _ in 0..3 {
            let (file, meta) = match place::open_inside(path) {
                Err(e) if e.kind() == ErrorKind::PermissionDenied && opened.open(path) => {
                    place::open_inside(path)?
                }
                other => other?,
            };
            let mut stat = place::stat_of(&meta);
            let saved = Saved::new_clone(stat.size).map_err(io::Error::other)?;
            let to = clones.join(&saved.id.0);
            place::clone_file(&file, &to)?;
            let now = place::stat_of(&file.metadata()?);
            // Taking a clone may count as a change of the original's record, not of its content.
            if (now.size, now.modified) == (stat.size, stat.modified) {
                let extra = place::extra_of(&file, &meta);
                if opened.any() {
                    (stat.mode, stat.modified) = (mode, 0);
                } else {
                    stat = now;
                }
                return Ok(Some((saved, stat, extra)));
            }
            let _ = fs::remove_file(to);
        }
        Ok(None)
    }

    // ---- Changing files ----

    /// The real path behind what a tool names, if it may be changed.
    fn target(&self, path: &Path, allowed: &[PathBuf]) -> Result<PathBuf, ToolError> {
        let shown = path.display();
        let failed = |why: String| ToolError::Failed(format!("{shown}: {why}"));
        if path.as_os_str().as_encoded_bytes().contains(&0) {
            return Err(failed("a path can't contain a zero byte".into()));
        }
        let full = self.project.join(path);
        let real = match fs::symlink_metadata(&full) {
            // Also gives the name its true upper and lower case.
            Ok(_) => project::real(&full).map_err(|e| match e.kind() {
                ErrorKind::NotFound => failed("the link target doesn't exist".into()),
                _ => failed(format!("can't resolve the path: {e}")),
            })?,
            Err(_) => {
                let there = full
                    .ancestors()
                    .skip(1)
                    .find(|p| p.exists())
                    .ok_or_else(|| failed("no such folder".into()))?;
                let rest = full.strip_prefix(there).unwrap_or(&full);
                if !rest.components().all(|c| matches!(c, Component::Normal(_))) {
                    return Err(failed("write the path without `..`".into()));
                }
                let there = project::real(there).map_err(|e| failed(e.to_string()))?;
                if !there.is_dir() {
                    return Err(failed(format!("{} is not a folder", there.display())));
                }
                // Part by part, so that `new/file` has one name on Windows, whoever wrote it.
                rest.components().fold(there, |path, part| path.join(part))
            }
        };
        let inside = self.roots().iter().any(|root| real.starts_with(root) && real != *root);
        if inside || allowed.contains(&real) {
            return Ok(real);
        }
        let leads = if real == full { String::new() } else { format!(" It leads to {}.", real.display()) };
        Err(ToolError::Failed(format!("{shown} is outside the folders this session may change.{leads}")))
    }

    pub fn read(
        &self,
        seen: &Mutex<HashMap<PathBuf, String>>,
        real: &Path,
        file: &File,
    ) -> Result<Vec<u8>, ToolError> {
        let failed = |why: String| ToolError::Failed(format!("{}: {why}", real.display()));
        let read = place::read_open(file, MOST_READ).map_err(|e| match e.kind() {
            ErrorKind::FileTooLarge => {
                failed("the file is too large to read in full. Read or search part of it.".into())
            }
            ErrorKind::PermissionDenied => failed("read access denied".into()),
            _ => failed(e.to_string()),
        })?;
        let (bytes, ..) =
            read.ok_or_else(|| failed("the file keeps changing during reads. Try again later.".into()))?;
        locked(seen).insert(real.to_owned(), db::hash(&bytes));
        locked(&self.put_back).remove(real);
        Ok(bytes)
    }

    pub fn apply(
        &self,
        seen: &Mutex<HashMap<PathBuf, String>>,
        agent: Option<&str>,
        call: &str,
        changes: Vec<FileChange>,
    ) -> Result<(), ToolError> {
        let fail = |e: StoreError| ToolError::Failed(format!("{e}. Nothing was changed."));
        let _alone = self.alone().map_err(fail)?;
        let key = (agent.map(str::to_owned), call.to_owned());
        let allowed = locked(&self.allowed).get(&key).cloned().unwrap_or_default();
        let steps = self.prepare(seen, &allowed, changes)?;
        if steps.is_empty() {
            return Ok(());
        }
        let rows: Vec<Difference> =
            steps.iter().map(|s| (self.name(&s.path), s.before.clone(), s.after.clone())).collect();
        let change = {
            let mut db = locked(&self.db);
            let room = self.limits.disk;
            let needed: u64 =
                steps.iter().flat_map(|s| &s.saved).map(|s| s.data.as_ref().map_or(0, Vec::len) as u64).sum();
            if needed > room {
                return Err(ToolError::Failed(
                    "Nothing changed because the edit exceeds the undo storage limit. The person can raise `undo.disk` in the settings.".into(),
                ));
            }
            let change = db.transaction(|db| {
                steps.iter().flat_map(|s| &s.saved).try_for_each(|saved| saved.put(db))?;
                db::put_change(db, &self.origin(call, agent), ChangeSource::Edit, &rows, false)
            });
            change.map_err(fail)?
        };
        if let Err((failed, why)) = self.run_steps(change, &steps) {
            let back =
                steps[..failed].iter().rev().try_for_each(|step| self.put_state(&step.path, &step.before));
            return Err(match back.and_then(|()| self.forget(change)) {
                Ok(()) => ToolError::Failed(format!("{why} Nothing was changed.")),
                // The next start tries again; until then the person has to know.
                Err(e) => ToolError::Failed(format!("{why} Couldn't undo the earlier changes either: {e}")),
            });
        }
        let done = locked(&self.db).db.execute("UPDATE changes SET done = 1 WHERE id = ?1", [change]);
        done.map_err(|e| ToolError::Failed(format!("The files were changed, but {}", StoreError::from(e))))?;
        let (mut seen, mut put_back) = (locked(seen), locked(&self.put_back));
        for step in steps {
            put_back.remove(&step.path);
            match db::content_of(&step.after.state) {
                Some(hash) => seen.insert(step.path, hash.to_owned()),
                None => seen.remove(&step.path),
            };
        }
        Ok(())
    }

    /// Check every file before the first one is touched.
    fn prepare(
        &self,
        seen: &Mutex<HashMap<PathBuf, String>>,
        allowed: &[PathBuf],
        changes: Vec<FileChange>,
    ) -> Result<Vec<Step>, ToolError> {
        let mut steps: Vec<Step> = Vec::new();
        let mut folders: Vec<Step> = Vec::new();
        for change in changes {
            let shown = change.path.display().to_string();
            let failed = |why: &str| ToolError::Failed(format!("{shown}: {why}. Nothing was changed."));
            let path = self.target(&change.path, allowed)?;
            if steps.iter().any(|step| step.path == path) {
                return Err(failed("the path is named twice, so combine the changes"));
            }
            let now = match fs::symlink_metadata(&path) {
                Ok(meta) if !meta.is_file() => return Err(failed(place::not_a_file(&meta))),
                Ok(_) => Some(
                    place::read_steady(&path, u64::MAX)
                        .map_err(|e| failed(&e.to_string()))?
                        .ok_or_else(|| failed("it keeps changing"))?,
                ),
                Err(_) => None,
            };
            let known = locked(seen).get(&path).cloned();
            let put_back = locked(&self.put_back).get(&path).cloned();
            let Some((old, stat, extra)) = now else {
                // A file that a step back took away is gone because of us, and may be made anew.
                if known.is_some() && put_back != Some(None) {
                    locked(seen).remove(&path);
                    return Err(failed(
                        "the file was deleted after the last read, so check what happened before recreating it",
                    ));
                }
                let Some(content) = change.content else {
                    return Err(failed("there is no such file to delete"));
                };
                let mode = self.new_folders(&path, &mut folders).map_err(|e| failed(&e.to_string()))?;
                let saved = Saved::of(&content).map_err(|e| failed(&e.to_string()))?;
                let state = FileState::File {
                    content: saved.id.clone(),
                    bytes: saved.bytes,
                    mode: mode & 0o666 | 0o600,
                };
                let after = Kept { state, extra: Extra::default() };
                steps.push(Step {
                    path,
                    before: Kept::ABSENT,
                    after,
                    bytes: Some(content),
                    stat: None,
                    saved: vec![saved],
                });
                continue;
            };
            match known {
                None => return Err(failed("the file already exists, so read it first")),
                Some(known) if known != db::hash(&old) => {
                    if put_back == Some(Some(db::hash(&old))) {
                        return Err(failed(
                            "the person went back with /undo or /redo, and that put another version of the file \
                             here, so read it again and reapply the change",
                        ));
                    }
                    return Err(failed(
                        "the file changed after the last read, so read it again and reapply the change",
                    ));
                }
                Some(_) => {}
            }
            let parent = path.parent().and_then(|p| Folder::open(p).ok());
            if !parent.is_some_and(|p| p.may_write(path.file_name().unwrap_or_default())) {
                return Err(failed("the file is read-only"));
            }
            let was = Saved::of(&old).map_err(|e| failed(&e.to_string()))?;
            let mode = stat.mode & 0o777;
            let before = Kept {
                state: FileState::File { content: was.id.clone(), bytes: was.bytes, mode },
                extra: extra.clone(),
            };
            let step = match change.content {
                None => Step {
                    path,
                    before,
                    after: Kept::ABSENT,
                    bytes: None,
                    stat: Some(stat),
                    saved: vec![was],
                },
                Some(content) => {
                    let content = keep_format(&old, content);
                    if content == old {
                        continue;
                    }
                    let is = Saved::of(&content).map_err(|e| failed(&e.to_string()))?;
                    let state = FileState::File { content: is.id.clone(), bytes: is.bytes, mode };
                    let after = Kept { state, extra };
                    Step { path, before, after, bytes: Some(content), stat: Some(stat), saved: vec![was, is] }
                }
            };
            steps.push(step);
        }
        // Deleting comes last, so that a failure before it has touched least.
        steps.sort_by_key(|step| step.after.state == FileState::Absent);
        folders.extend(steps);
        Ok(folders)
    }

    /// The folders that have to be made for a new file, and the mode it takes after.
    fn new_folders(&self, path: &Path, folders: &mut Vec<Step>) -> io::Result<u32> {
        let missing: Vec<&Path> = path.ancestors().skip(1).take_while(|p| !p.exists()).collect();
        let there = missing.last().map_or(path, |p| p).parent().unwrap_or(path);
        let mode = place::stat_of(&fs::metadata(there)?).mode & 0o777;
        for folder in missing.into_iter().rev() {
            if !folders.iter().any(|step| step.path == folder) {
                folders.push(Step {
                    path: folder.into(),
                    before: Kept::ABSENT,
                    after: Kept { state: FileState::Folder { mode }, extra: Extra::default() },
                    bytes: None,
                    stat: None,
                    saved: Vec::new(),
                });
            }
        }
        Ok(mode)
    }

    /// Do the steps. On failure, says how many may have been done.
    fn run_steps(&self, change: i64, steps: &[Step]) -> Result<(), (usize, String)> {
        for (i, step) in steps.iter().enumerate() {
            let shown = step.path.display();
            let failed = |e: io::Error| {
                let why = match e.kind() {
                    ErrorKind::PermissionDenied => "it may not be written".to_owned(),
                    ErrorKind::StorageFull | ErrorKind::QuotaExceeded => fsio::disk_problem(&e),
                    _ => e.to_string(),
                };
                // This step too: a file that is written over may be half done.
                (i + 1, format!("{shown}: {why}."))
            };
            let (folder, name) = open_parent(&step.path).map_err(failed)?;
            // Somebody may have been faster than us since we looked.
            let now = folder.stat(&name).map_err(failed)?.map(|(_, stat)| stat);
            if now != step.stat {
                return Err((i, format!("{shown}: the file just changed. Read it again.")));
            }
            let note = || self.note_written_over(change, &step.path);
            match (&step.after.state, &step.bytes) {
                (FileState::File { mode, .. }, Some(bytes)) => folder
                    .put(&name, &Source::Bytes(bytes), *mode, &step.after.extra, true, &note)
                    .map(|_: Way| ()),
                (FileState::Folder { mode }, _) => folder.make_folder(&name, *mode),
                _ => folder.remove(&name),
            }
            .map_err(failed)?;
            folder.sync();
        }
        Ok(())
    }

    fn note_written_over(&self, change: i64, path: &Path) -> io::Result<()> {
        locked(&self.db)
            .db
            .execute(
                "UPDATE files SET written_over = 1 WHERE change = ?1 AND path = ?2",
                params![change, self.name(path)],
            )
            .map(|_| ())
            .map_err(io::Error::other)
    }

    fn forget(&self, change: i64) -> Result<()> {
        locked(&self.db).transaction(|db| {
            db.execute("DELETE FROM files WHERE change = ?1", [change])?;
            db.execute("DELETE FROM changes WHERE id = ?1", [change])?;
            Ok(())
        })
    }

    /// Nobody else changes files through a journal while this is held.
    fn alone(&self) -> Result<(MutexGuard<'_, ()>, Lock)> {
        let here = locked(&self.changing);
        Ok((here, Lock::wait(&self.dir.join("change.lock"))?))
    }

    /// Make one path what it was. Does nothing when it is that already.
    fn put_state(&self, path: &Path, to: &Kept) -> Result<()> {
        let contents = self.contents()?;
        let (folder, name) = match open_parent(path) {
            // Its folder is gone, and so is it.
            Err(e) if e.kind() == ErrorKind::NotFound && to.state == FileState::Absent => return Ok(()),
            other => other.map_err(StoreError::io(path))?,
        };
        put_in(&folder, &name, to, &contents, true)
    }

    // ---- Going back ----

    pub fn plan(&self, to_event: u64, scope: RewindScope) -> Result<RewindPlan> {
        if to_event == 0 || to_event > self.session.last_seq() {
            return Err(StoreError::NoSuchEvent { event: to_event, last: self.session.last_seq() });
        }
        if scope == RewindScope::Conversation {
            return Ok(RewindPlan { to_event, scope, ..RewindPlan::default() });
        }
        if self.ready.load(Relaxed) {
            // A command that still runs has changed more by now.
            self.look(None, None)?;
        }
        self.plan_known(to_event, scope)
    }

    /// The same by what is known already, right after another plan has looked at the project.
    pub fn plan_known(&self, to_event: u64, scope: RewindScope) -> Result<RewindPlan> {
        // Another one may have opened a closed folder for a moment.
        let _alone = self.alone()?;
        let known = self.known_since(&locked(&self.db), to_event)?;
        Ok(self.plan_files(known, to_event, scope)?.0)
    }

    pub fn rows_since(&self, event: u64) -> Result<Vec<Row>> {
        Db::open(&self.dir)?.rows_since(self.session.id().as_str(), event)
    }

    fn known_since(&self, db: &Db, to_event: u64) -> Result<KnownSince> {
        let session = self.session.id().as_str();
        Ok(KnownSince {
            rows: db.rows_since(session, to_event)?,
            uncovered: db.uncovered_since(session, to_event)?,
            forgotten: db.forgotten(session)?,
        })
    }

    fn plan_files(
        &self,
        known: KnownSince,
        to_event: u64,
        scope: RewindScope,
    ) -> Result<(RewindPlan, Vec<Restore>)> {
        let KnownSince { rows, uncovered, forgotten } = known;
        let contents = self.contents()?;
        let mut by_path: BTreeMap<&str, Vec<&Row>> = BTreeMap::new();
        let own = self.own();
        for row in rows.iter().filter(|row| row.ours && !self.is_own_work(row, &own)) {
            by_path.entry(&row.path).or_default().push(row);
        }
        let paths: Vec<(&str, &Vec<&Row>)> = by_path.iter().map(|(path, rows)| (*path, rows)).collect();
        let opened = self.open_above(paths.iter().map(|(name, _)| self.path(name)));
        // One by one this would take seconds for a folder of 50,000 files.
        let plans = in_parallel(&paths, |chunk| {
            let (contents, links) = (self.contents()?, Links::below(self.roots()));
            let plan =
                |(name, rows): &(&str, &Vec<&Row>)| self.plan_one(name, rows, &contents, (&links, &opened));
            chunk.iter().map(plan).collect::<Result<Vec<_>>>()
        })?;
        let mut plan = RewindPlan { to_event, scope, ..RewindPlan::default() };
        let mut restores = Vec::new();
        for (restore, conflict) in plans.into_iter().flatten() {
            plan.files.push(ChangedFile {
                path: restore.path.clone(),
                before: restore.now.state.clone(),
                after: restore.to.state.clone(),
                source: ChangeSource::Rewind,
            });
            plan.conflicts.extend(conflict);
            restores.push(restore);
        }
        // Where something that isn't a folder stays, nothing can come back below it.
        let stays: HashSet<&Path> = {
            let conflicts: HashSet<&PathBuf> = plan.conflicts.iter().map(|one| &one.path).collect();
            let is_no_folder =
                |state: &FileState| !matches!(state, FileState::Folder { .. } | FileState::Absent);
            let stays = restores.iter().filter(|r| is_no_folder(&r.now.state) && conflicts.contains(&r.path));
            stays.map(|r| r.path.as_path()).collect()
        };
        let below = |path: &Path| path.ancestors().skip(1).any(|above| stays.contains(above));
        let behind = restores.iter().filter(|r| !stays.is_empty() && below(&r.path));
        plan.conflicts.extend(behind.map(|r| Conflict {
            path: r.path.clone(),
            expected: r.now.state.clone(),
            found: r.now.state.clone(),
            during_command: false,
        }));
        for restore in &restores {
            // Better to know now than in the middle of it.
            if let FileState::File { content, .. } = &restore.to.state
                && content.0.starts_with("unsaved-")
            {
                plan.uncovered.push(Uncovered {
                    path: restore.path.clone(),
                    reason: UncoveredReason::TooLarge,
                    changed: true,
                });
            }
        }
        restores.retain(|r| !plan.uncovered.iter().any(|u| u.path == r.path));
        plan.files.retain(|f| !plan.uncovered.iter().any(|u| u.path == f.path));
        plan.uncovered.extend(uncovered.into_iter().map(|(name, reason)| Uncovered {
            path: self.path(&name),
            reason,
            changed: true,
        }));
        let repository = locked(&self.repository);
        let is_repository = |one: &Uncovered| one.path == repository.folder();
        if plan.uncovered.iter().any(is_repository) && repository.can_come_back() {
            plan.uncovered.retain(|one| !is_repository(one));
            plan.repository = Some(repository.folder().to_owned());
        }
        drop(repository);
        if forgotten >= to_event {
            let path = self.project.clone();
            plan.uncovered.push(Uncovered { path, reason: UncoveredReason::Forgotten, changed: true });
        }
        for history in &self.elsewhere {
            let changed = belongs::changed_there(history, self.session.id().as_str(), to_event)?;
            plan.uncovered.extend(changed.map(|path| {
                let is_here = path == self.project;
                let reason = if is_here { UncoveredReason::Replaced } else { UncoveredReason::Elsewhere };
                Uncovered { path, reason, changed: true }
            }));
        }
        drop(contents);
        Ok((plan, restores))
    }

    fn plan_one(
        &self,
        name: &str,
        rows: &[&Row],
        contents: &Contents,
        around: (&Links, &Opened),
    ) -> Result<Option<(Restore, Option<Conflict>)>> {
        let (Some(first), Some(last)) = (rows.first(), rows.last()) else { return Ok(None) };
        let path = self.path(name);
        let to = first.before.clone();
        let now = self.now(&path, &last.after, contents, around)?;
        if same_state(&now, &to, contents)? {
            return Ok(None);
        }
        let mut conflict = None;
        // Somebody else's work between two of our changes would be lost just the same.
        for pair in rows.windows(2) {
            if !same_state(&pair[0].after, &pair[1].before, contents)? {
                conflict = Some((pair[0].after.state.clone(), pair[1].before.state.clone()));
            }
        }
        if now.state != last.after.state {
            conflict = Some((last.after.state.clone(), now.state.clone()));
        }
        let during_command = conflict.is_none().then(|| rows.iter().find(|row| row.maybe_theirs)).flatten();
        if let Some(row) = during_command {
            conflict = Some((row.before.state.clone(), row.after.state.clone()));
        }
        let during_command = during_command.is_some();
        let conflict = conflict.map(|(expected, found)| Conflict {
            path: path.clone(),
            expected,
            found,
            during_command,
        });
        Ok(Some((Restore { path, now, to }, conflict)))
    }

    /// A command can close a folder behind what it did in there. To look and to put things back it is opened, until
    /// this is dropped.
    fn open_above(&self, paths: impl Iterator<Item = PathBuf>) -> Opened {
        let paths: Vec<PathBuf> = paths.collect();
        Opened::above(&self.roots(), paths.iter().map(PathBuf::as_path))
    }

    /// What is at a path. It is `expected` itself when it is the same.
    fn now(
        &self,
        path: &Path,
        expected: &Kept,
        contents: &Contents,
        (links, opened): (&Links, &Opened),
    ) -> Result<Kept> {
        if links.lead_away(path) {
            return Ok(Kept::ABSENT);
        }
        let meta = match fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                return Ok(Kept::ABSENT);
            }
            Err(e) => return Err(StoreError::io(path)(e)),
        };
        // Nothing should be here, and something is. Unless it only differs in upper and lower
        // case, on a disk that takes both for the same name.
        if expected.state == FileState::Absent && !is_listed(path) {
            return Ok(Kept::ABSENT);
        }
        let (kind, mut stat) = (place::kind_of(&meta), place::stat_of(&meta));
        stat.mode = opened.had(path).unwrap_or(stat.mode);
        if let Some(kept) = place::state_without_content(path, kind, &stat).map_err(StoreError::io(path))? {
            return Ok(if kept.state == expected.state { expected.clone() } else { kept });
        }
        if kind == Kind::Other {
            return Err(StoreError::io(path)(io::Error::other(place::not_a_file(&meta))));
        }
        let mut opened = Opened::default();
        let (file, meta) = match place::open_inside(path) {
            Err(e) if e.kind() == ErrorKind::PermissionDenied && opened.open(path) => {
                place::open_inside(path)
            }
            other => other,
        }
        .map_err(StoreError::io(path))?;
        let hash = db::hash_file(&file).map_err(StoreError::io(path))?;
        let mode = stat.mode & 0o777;
        if let FileState::File { content, bytes, mode: expected_mode } = &expected.state
            && (*bytes, *expected_mode) == (stat.size, mode)
            && contents.hash(content)? == hash
        {
            return Ok(expected.clone());
        }
        let state = FileState::File { content: ContentId(hash), bytes: stat.size, mode };
        Ok(Kept { state, extra: place::extra_of(&file, &meta) })
    }

    /// What going back does to the files somebody works on, or else to those that are ignored. A folder comes and
    /// goes with its files.
    fn count(&self, restores: &[Restore], repository: bool) -> FileCount {
        let mut ignored = super::Ignored::new(self.path(""));
        let mut counts = [FileCount::default(), FileCount::default()];
        for one in restores {
            let folder = |state: &FileState| matches!(state, FileState::Folder { .. });
            let (now, to) = (&one.now.state, &one.to.state);
            if folder(now) || folder(to) {
                continue;
            }
            let count = &mut counts[usize::from(ignored.has(&one.path))];
            match (now, to) {
                (_, FileState::Absent) => count.deleted += 1,
                (FileState::Absent, _) => count.created += 1,
                _ => count.changed += 1,
            }
        }
        let [mut work, by_the_way] = counts;
        work.created += u64::from(repository);
        if work == FileCount::default() { by_the_way } else { work }
    }

    pub fn rewind(&self, plan: &RewindPlan, on_conflict: OnConflict) -> Result<RewindReport> {
        let conversation = plan.scope != RewindScope::Files;
        let last = self.session.last_seq();
        if plan.to_event == 0 || plan.to_event > last {
            return Err(StoreError::NoSuchEvent { event: plan.to_event, last });
        }
        if plan.scope == RewindScope::Conversation {
            let (to_event, files, count) = (plan.to_event, Vec::new(), None);
            let body = EventBody::Rewound { to_event, files, conversation, count };
            let event = Some(self.session.append(None, body)?.event.seq);
            return Ok(RewindReport { event, ..RewindReport::default() });
        }

        let alone = self.alone()?;
        // The world may have moved since the plan was shown.
        let known = self.known_since(&locked(&self.db), plan.to_event)?;
        let (now, restores) = self.plan_files(known, plan.to_event, plan.scope)?;
        let conflicts: HashSet<&PathBuf> = now.conflicts.iter().map(|c| &c.path).collect();
        let keep = |path: &PathBuf| match &on_conflict {
            // Whoever gives up a link gets the folder with all that was in it.
            OnConflict::Overwrite(paths) => {
                conflicts.contains(path) && !path.ancestors().any(|above| paths.iter().any(|p| p == above))
            }
            _ => conflicts.contains(path),
        };
        if on_conflict == OnConflict::Stop && !conflicts.is_empty() {
            let count = conflicts.len();
            let files = if count == 1 { "1 file was".into() } else { format!("{count} files were") };
            return Err(StoreError::Changes(format!(
                "{files} changed by someone else, so nothing was undone. Choose which changes to keep or overwrite."
            )));
        }
        let (kept, restores): (Vec<_>, Vec<_>) = restores.into_iter().partition(|r| keep(&r.path));
        // A folder that holds something we keep has to stay as well.
        let kept: Vec<PathBuf> = kept.into_iter().map(|r| r.path).collect();
        let restores: Vec<Restore> = restores
            .into_iter()
            .filter(|r| r.to.state != FileState::Absent || !kept.iter().any(|k| k.starts_with(&r.path)))
            .collect();

        self.save_present(&restores)?;
        let mut names: Vec<String> = restores.iter().take(MOST_NAMES).map(|r| self.name(&r.path)).collect();
        if restores.len() > MOST_NAMES {
            names.push(format!("and {} more", restores.len() - MOST_NAMES));
        }
        let count = Some(self.count(&restores, now.repository.is_some()));
        let body = EventBody::Rewound { to_event: plan.to_event, files: names, conversation, count };
        let change = {
            let rows: Vec<Difference> =
                restores.iter().map(|r| (self.name(&r.path), r.now.clone(), r.to.clone())).collect();
            let text = serde_json::to_string(&body).map_err(|e| StoreError::Changes(e.to_string()))?;
            locked(&self.db).transaction(|db| {
                let change = db::put_change(db, &self.origin("", None), ChangeSource::Rewind, &rows, false)?;
                db.execute("UPDATE changes SET rewound = ?1 WHERE id = ?2", params![text, change])?;
                Ok(change)
            })?
        };
        let targets: Vec<(PathBuf, Kept)> = restores.iter().map(|r| (r.path.clone(), r.to.clone())).collect();
        let repository = now.repository.clone();
        if repository.is_some() {
            // It only adds what is missing, so nothing has to be taken back when it fails.
            locked(&self.repository).bring_back().map_err(|e| {
                let _ = self.forget(change);
                StoreError::Changes(format!("Couldn't restore the Git folder: {e}. Nothing else changed."))
            })?;
        }
        if let Err(e) = self.restore(&targets) {
            let back: Vec<(PathBuf, Kept)> = restores.into_iter().map(|r| (r.path, r.now)).collect();
            self.restore(&back)?;
            self.forget(change)?;
            return Err(StoreError::Changes(format!("{e}. Everything is as it was before")));
        }
        let run = self.limits.lasts.then(|| fsio::this_run().unwrap_or_default());
        let done = "UPDATE changes SET done = 1, owed = ?1 WHERE id = ?2";
        {
            let db = locked(&self.db);
            db.db.execute(done, params![run, change])?;
            // It may have brought back the project itself.
            belongs::belongs_to(&db.db, &Root::new(self.project.clone()))?;
        }
        let made = targets.iter().map(|(path, to)| {
            let content = db::content_of(&to.state).map(str::to_owned);
            (path.clone(), content)
        });
        locked(&self.put_back).extend(made);
        let event = self.append_rewound(change, body)?;
        drop(alone);
        // Forcing 50,000 files to the disk takes longer than writing them. The person needn't
        // wait: should the power go before it is done, the next start makes it good.
        let (dir, project) = (self.dir.clone(), self.project.clone());
        let sync = move || {
            place::sync_all(&project);
            if let Ok(db) = Db::open(&dir) {
                let _ = db.db.execute("UPDATE changes SET owed = NULL WHERE id = ?1", [change]);
            }
        };
        if self.limits.lasts {
            let thread = std::thread::Builder::new().name("undo-sync".into()).spawn(sync);
            *locked(&self.syncing) = thread.ok();
        }
        let restored = repository.into_iter().chain(targets.into_iter().map(|t| t.0)).collect();
        Ok(RewindReport { restored, kept, event: Some(event) })
    }

    fn append_rewound(&self, change: i64, body: EventBody) -> Result<u64> {
        let seq = self.session.append(None, body)?.event.seq;
        // Going back to just before this event, which is redo, takes this change back.
        locked(&self.db).db.execute(
            "UPDATE changes SET rewound = NULL, event = ?1 WHERE id = ?2",
            params![seq as i64, change],
        )?;
        Ok(seq)
    }

    /// Save what is about to be replaced, unless it is saved already.
    fn save_present(&self, restores: &[Restore]) -> Result<()> {
        let contents = self.contents()?;
        let _opened = self.open_above(restores.iter().map(|restore| restore.path.clone()));
        for restore in restores {
            let FileState::File { content, .. } = &restore.now.state else { continue };
            if content.0.starts_with("unsaved-") || contents.get(content).is_ok() {
                continue;
            }
            let read = place::read_steady(&restore.path, u64::MAX).map_err(StoreError::io(&restore.path))?;
            let (bytes, ..) = read.ok_or_else(|| {
                StoreError::Changes(format!("{} keeps changing. Nothing was changed", restore.path.display()))
            })?;
            let saved = Saved::of(&bytes)?;
            if saved.id != *content {
                let shown = restore.path.display();
                return Err(StoreError::Changes(format!("{shown} just changed. Nothing was undone.")));
            }
            locked(&self.db).transaction(|db| saved.put(db))?;
        }
        Ok(())
    }

    /// Make many paths what they were, in an order that always works.
    fn restore(&self, targets: &[(PathBuf, Kept)]) -> Result<()> {
        let failed = |path: &Path, e: io::Error| StoreError::io(path)(e);
        let mut opened = self.open_above(targets.iter().map(|(path, _)| path.clone()));
        let is_folder = |kept: &Kept| matches!(kept.state, FileState::Folder { .. });
        let mut folders: Vec<&(PathBuf, Kept)> = targets.iter().filter(|(_, to)| is_folder(to)).collect();
        folders.sort_by_key(|(path, _)| path.components().count());
        // What lies behind a link isn't ours. The link itself goes when a folder was there.
        let links = Links::below(self.roots());
        // A folder that is closed to us is opened first, and gets its own mode at the end.
        for (path, to) in &folders {
            if let (FileState::Folder { mode }, true) =
                (&to.state, path.symlink_metadata().is_ok_and(|m| m.is_dir()) && !links.lead_away(path))
            {
                let (parent, name) = open_parent(path).map_err(|e| failed(path, e))?;
                parent.set_mode(&name, mode | 0o700).map_err(|e| failed(path, e))?;
            }
        }
        // What has to go, from the inside out.
        let mut going: Vec<&(PathBuf, Kept)> = targets
            .iter()
            .filter(|(path, _)| !links.lead_away(path))
            .filter(|(path, to)| match (&to.state, fs::symlink_metadata(path)) {
                (_, Err(_)) => false,
                (FileState::Absent, Ok(_)) => true,
                (FileState::Folder { .. }, Ok(meta)) => !meta.is_dir(),
                (_, Ok(meta)) => meta.is_dir(),
            })
            .collect();
        going.sort_by_key(|(path, _)| std::cmp::Reverse(path.components().count()));
        for (path, _) in going {
            let (parent, name) = match open_parent(path) {
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                other => other.map_err(|e| failed(path, e))?,
            };
            let gone = match parent.stat(&name).map_err(|e| failed(path, e))? {
                Some((Kind::Folder, _)) => match parent.remove_folder(&name) {
                    // Something of somebody else is in it. It stays, and so does that.
                    Err(e) if e.kind() == ErrorKind::DirectoryNotEmpty => Ok(()),
                    other => other,
                },
                Some(_) => parent.remove(&name),
                None => Ok(()),
            };
            gone.map_err(|e| failed(path, e))?;
        }
        for (path, to) in &folders {
            let FileState::Folder { mode } = &to.state else { continue };
            let make = || {
                let (parent, name) = open_parent(path)?;
                match parent.make_folder(&name, *mode) {
                    Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(()),
                    other => other,
                }
            };
            place::patiently(make).map_err(|e| failed(path, e))?;
        }
        let mut files: Vec<&(PathBuf, Kept)> =
            targets.iter().filter(|(_, to)| !is_folder(to) && to.state != FileState::Absent).collect();
        files.sort_by(|a, b| a.0.cmp(&b.0));
        in_parallel(&files, |chunk| {
            let contents = self.contents()?;
            let mut open: Option<(&Path, Folder)> = None;
            for (path, to) in chunk {
                let parent = path.parent().unwrap_or(path);
                if open.as_ref().is_none_or(|(at, _)| *at != parent) {
                    open = Some((parent, Folder::open(parent).map_err(StoreError::io(parent))?));
                }
                if let Some((_, folder)) = &open {
                    put_in(folder, path.file_name().unwrap_or_default(), to, &contents, false)?;
                }
            }
            Ok(Vec::<()>::new())
        })?;
        for (path, to) in folders.iter().rev() {
            if let FileState::Folder { mode } = &to.state {
                let (parent, name) = open_parent(path).map_err(|e| failed(path, e))?;
                parent.set_mode(&name, *mode).map_err(|e| failed(path, e))?;
            }
        }
        opened.forget(targets.iter().map(|(path, _)| path.as_path()));
        Ok(())
    }

    /// Finish or take back what a crash interrupted.
    fn recover(&self) -> Result<()> {
        let _alone = self.alone()?;
        let unfinished = locked(&self.db).unfinished()?;
        for (change, source) in unfinished {
            let rows = locked(&self.db).rows_of(change)?;
            let contents = self.contents()?;
            let links = Links::below(self.roots());
            let mut targets = Vec::new();
            let opened = self.open_above(rows.iter().map(|row| self.path(&row.path)));
            for row in &rows {
                let path = self.path(&row.path);
                if !links.lead_away(&path) {
                    remove_temporaries(&path);
                }
                let (from, to) = match source {
                    ChangeSource::Rewind => (&row.before, &row.after),
                    _ => (&row.after, &row.before),
                };
                let now = self.now(&path, from, &contents, (&links, &opened))?;
                // Anything else there was made by somebody else since, or is a file we were
                // writing over when it happened.
                if row.written_over
                    || same_state(&now, from, &contents)?
                    || is_beginning(&path, row, &contents)
                {
                    targets.push((path, to.clone()));
                }
            }
            drop(opened);
            self.restore(&targets)?;
            place::sync_all(&self.project);
            match source {
                ChangeSource::Rewind => {
                    locked(&self.db).db.execute("UPDATE changes SET done = 1 WHERE id = ?1", [change])?;
                }
                _ => self.forget(change)?,
            }
        }
        let owed = locked(&self.db).owed()?;
        for (change, run) in owed {
            let (contents, links) = (self.contents()?, Links::below(self.roots()));
            let mut lost = Vec::new();
            // As long as the machine runs, what was written is there, on the disk or not. A
            // file that is missing then was deleted by somebody.
            let power_cut = fsio::this_run().is_some_and(|now| now != run);
            let rows = if power_cut { locked(&self.db).rows_of(change)? } else { Vec::new() };
            let opened = self.open_above(rows.iter().map(|row| self.path(&row.path)));
            for row in rows {
                if !locked(&self.db).is_last(change, &row.path)? {
                    continue;
                }
                let path = self.path(&row.path);
                // What a power cut leaves of a file that was not on the disk yet. Anything
                // else was done by somebody since.
                let nothing = match fs::symlink_metadata(&path) {
                    Ok(meta) => meta.is_file() && meta.len() == 0,
                    Err(_) => true,
                };
                if nothing
                    && !same_state(
                        &self.now(&path, &row.after, &contents, (&links, &opened))?,
                        &row.after,
                        &contents,
                    )?
                {
                    lost.push((path, row.after));
                }
            }
            drop(opened);
            self.restore(&lost)?;
            place::sync_all(&self.project);
            locked(&self.db).db.execute("UPDATE changes SET owed = NULL WHERE id = ?1", [change])?;
        }
        // A rewind of files whose event did not make it into the session.
        let session = self.session.id().to_string();
        let missing: Vec<(i64, String)> = {
            let db = locked(&self.db);
            let mut query = db
                .db
                .prepare("SELECT id, rewound FROM changes WHERE session = ?1 AND rewound IS NOT NULL")?;
            let rows = query.query_map([&session], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for (change, body) in missing {
            if let Ok(body) = serde_json::from_str(&body) {
                self.append_rewound(change, body)?;
            }
        }
        Ok(())
    }

    // ---- Answers ----

    pub fn changes_after(&self) -> Result<Vec<u64>> {
        let db = locked(&self.db);
        let mut query =
            db.db.prepare("SELECT event FROM changes WHERE session = ?1 AND done = 1 ORDER BY event")?;
        let events = query.query_map([self.session.id().as_str()], |row| row.get::<_, i64>(0))?;
        Ok(events.map(|event| event.map(|event| event as u64)).collect::<rusqlite::Result<_>>()?)
    }

    /// The files of the session, by name. A folder is none.
    pub fn touched(&self) -> Result<Vec<(PathBuf, Touch)>> {
        let rows = locked(&self.db).rows_since(self.session.id().as_str(), 0)?;
        let own = self.own();
        let is_folder = |kept: &Kept| matches!(kept.state, FileState::Folder { .. });
        let mut all: BTreeMap<String, Touch> = BTreeMap::new();
        for row in rows {
            if !row.ours
                || row.rather_theirs
                || self.is_own_work(&row, &own)
                || is_folder(&row.before)
                || is_folder(&row.after)
            {
                continue;
            }
            let was_edited = row.source == ChangeSource::Edit;
            let touch = all.entry(row.path).or_default();
            touch.last = row.at;
            touch.was_edited |= was_edited;
        }
        Ok(all.into_iter().map(|(name, touch)| (self.path(&name), touch)).collect())
    }

    /// Recorded for a command, and it was the program itself, which wrote its own files meanwhile.
    pub fn is_own_work(&self, row: &Row, own: &Own) -> bool {
        row.source == ChangeSource::Command && own.has(&self.path(&row.path))
    }

    pub fn changed_between(&self, event: u64, until: Option<u64>) -> Result<Vec<ChangedFile>> {
        let rows = locked(&self.db).rows_between(self.session.id().as_str(), event, until)?;
        let contents = self.contents()?;
        let mut all: BTreeMap<String, (Kept, Kept, ChangeSource)> = BTreeMap::new();
        let own = self.own();
        for row in
            rows.into_iter().filter(|row| row.ours && !row.rather_theirs && !self.is_own_work(row, &own))
        {
            let after = row.after.clone();
            let entry = all.entry(row.path).or_insert((row.before, row.after, row.source));
            (entry.1, entry.2) = (after, row.source);
        }
        let mut out = Vec::new();
        for (name, (before, after, source)) in all {
            if !same_state(&before, &after, &contents)? {
                out.push(ChangedFile {
                    path: self.path(&name),
                    before: before.state,
                    after: after.state,
                    source,
                });
            }
        }
        Ok(out)
    }

    /// Another watch for the same command, which goes on in the background.
    pub fn watch_behind(&self, watch: i64, began_there: bool) -> Result<i64> {
        let db = locked(&self.db);
        db.db.execute(
            "INSERT INTO watches(session, event, call, agent, command, began, alone, unseen, behind)
             SELECT session, event, call, agent, command, began, alone, unseen, ?2 FROM watches WHERE id = ?1",
            params![watch, if began_there { 2 } else { 1 }],
        )?;
        Ok(db.db.last_insert_rowid())
    }

    /// The command begins now. It `is_unseen` when the look at the project isn't over.
    pub fn start_watch(&self, origin: &Origin, command: &str, is_unseen: bool) -> Result<i64> {
        let db = locked(&self.db);
        let began = fsio::now_ms() as i64;
        db.db.execute(
            "INSERT INTO watches(session, event, call, agent, command, began, unseen)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                origin.session,
                origin.event as i64,
                origin.call,
                origin.agent,
                command,
                began,
                is_unseen
            ],
        )?;
        Ok(db.db.last_insert_rowid())
    }

    pub fn person_begins(&self) {
        self.person.running.fetch_add(1, SeqCst);
        self.person.has_worked.store(true, SeqCst);
    }

    pub fn person_ends(&self, goes_on: bool) {
        self.person.goes_on.fetch_or(goes_on, SeqCst);
        // In this order, or a look between the two would miss it.
        self.person.has_worked.store(true, SeqCst);
        self.person.running.fetch_sub(1, SeqCst);
    }

    /// The person was looking on all the time, so whatever changes is the work of the command. Not when
    /// something of their own runs in the background.
    pub fn nobody_else(&self, watch: i64) -> Result<()> {
        if self.person.goes_on.load(SeqCst) {
            return Ok(());
        }
        locked(&self.db).db.execute("UPDATE watches SET alone = 1 WHERE id = ?1", [watch])?;
        Ok(())
    }

    /// It has ended now. What changes until somebody has looked may be the person's work again.
    pub fn end_watch(&self, watch: i64) -> Result<()> {
        let ended = fsio::now_ms() as i64;
        locked(&self.db).db.execute("UPDATE watches SET ended = ?2 WHERE id = ?1", [watch, ended])?;
        Ok(())
    }

    /// The commands of programs that are gone: of this session, which is ours now, and of others that nobody has
    /// open. What has changed until now may be their work. What changes later isn't, also when one of them was
    /// left running, or everything that ever happens in this folder would be.
    pub fn end_old_watches(&self) -> Result<()> {
        let ours = self.session.id().as_str();
        let mut old: Vec<String> = {
            let db = locked(&self.db);
            let mut query = db.db.prepare("SELECT DISTINCT session FROM watches")?;
            query.query_map([], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        old.retain(|session| session == ours || !(self.is_open)(session));
        if old.is_empty() {
            return Ok(());
        }
        self.look(None, None)?;
        let db = locked(&self.db);
        for session in &old {
            db.db.execute("DELETE FROM watches WHERE session = ?1", [session])?;
        }
        Ok(())
    }

    pub fn disk_used(&self) -> Result<u64> {
        locked(&self.db).stored()
    }

    pub fn clean(&self, session_exists: &dyn Fn(&str) -> bool) -> Result<u64> {
        let _alone = Lock::wait(&self.dir.join("look.lock"))?;
        let mut db = locked(&self.db);
        db.drop_stray_clones()?;
        let before = fsio::now_ms().saturating_sub(self.limits.age.as_millis() as u64);
        let freed = db.clean(self.limits.disk, before, session_exists)?;
        let left: i64 = db.db.query_row("SELECT COUNT(*) FROM changes", [], |row| row.get(0))?;
        if left == 0 {
            let _alone = Lock::wait(&self.dir.join("git.lock"))?;
            locked(&self.repository).forget(self.limits.age);
        }
        Ok(freed)
    }
}

/// A look that goes on, until it is dropped.
struct Pending(Arc<Core>);

impl Pending {
    fn new(core: &Arc<Core>) -> Self {
        core.pending.fetch_add(1, Relaxed);
        Self(Arc::clone(core))
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.0.pending.fetch_sub(1, Relaxed);
    }
}

/// What the session did to a file.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Touch {
    /// When it did that last.
    pub last: u64,
    /// A tool wrote it by name, and not only commands.
    pub was_edited: bool,
}

/// What the history says about the time since an event.
struct KnownSince {
    rows: Vec<Row>,
    uncovered: Vec<(String, UncoveredReason)>,
    /// The last event whose changes were cleaned up.
    forgotten: u64,
}

/// One path of a rewind.
struct Restore {
    path: PathBuf,
    now: Kept,
    to: Kept,
}

/// One path of an edit.
struct Step {
    path: PathBuf,
    before: Kept,
    after: Kept,
    bytes: Option<Vec<u8>>,
    /// The file as it was checked.
    stat: Option<Stat>,
    saved: Vec<Saved>,
}

pub struct Own {
    folders: Vec<PathBuf>,
    roots: Vec<PathBuf>,
}

impl Own {
    /// A copy of a project may lie in such a folder, and what is in the copy is the project's.
    fn has(&self, path: &Path) -> bool {
        let is_in = |folder: &PathBuf| {
            path.starts_with(folder)
                && !self.roots.iter().any(|root| root.starts_with(folder) && path.starts_with(root))
        };
        self.folders.iter().any(is_in)
    }
}

fn real_roots(roots: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    roots.into_iter().map(|root| project::real(&root).map_err(StoreError::io(root))).collect()
}

fn open_parent(path: &Path) -> io::Result<(Folder, std::ffi::OsString)> {
    let parent = path.parent().ok_or_else(|| io::Error::from(ErrorKind::InvalidInput))?;
    let name = path.file_name().ok_or_else(|| io::Error::from(ErrorKind::InvalidInput))?;
    Ok((Folder::open(parent)?, name.to_owned()))
}

fn put_in(folder: &Folder, name: &OsStr, to: &Kept, contents: &Contents, sync: bool) -> Result<()> {
    let failed = |e: io::Error| StoreError::io(name)(e);
    let now = folder.stat(name).map_err(failed)?.map(|(kind, _)| kind);
    if now == Some(Kind::Folder) && !matches!(to.state, FileState::Folder { .. }) {
        folder.remove_folder(name).map_err(failed)?;
    }
    match &to.state {
        FileState::Absent if matches!(now, None | Some(Kind::Folder)) => Ok(()),
        FileState::Absent => folder.remove(name).map_err(failed),
        FileState::File { content, mode, .. } => {
            let held = contents.get(content)?;
            let source = match &held {
                Held::Bytes(bytes) => Source::Bytes(bytes),
                Held::Clone(path) => Source::Clone(path),
            };
            #[cfg(unix)]
            if now.is_none() && !sync && name.to_str().is_some() {
                return folder.put_new(name, &source, *mode, &to.extra).map_err(failed);
            }
            folder.put(name, &source, *mode, &to.extra, sync, &|| Ok(())).map(|_| ()).map_err(failed)
        }
        FileState::Link { target } => folder.link(name, target).map_err(failed),
        FileState::Folder { mode } if now == Some(Kind::Folder) => {
            folder.set_mode(name, *mode).map_err(failed)
        }
        FileState::Folder { mode } => folder.make_folder(name, *mode).map_err(failed),
    }
}

/// Which folders are links now. A command can put one where a folder was, and what is seen through
/// it is somewhere else, even when it looks the same.
struct Links {
    roots: Vec<PathBuf>,
    known: RefCell<HashMap<PathBuf, bool>>,
}

impl Links {
    fn below(roots: Vec<PathBuf>) -> Self {
        Self { roots, known: RefCell::default() }
    }

    /// Whether a folder above this path, inside the project, is a link.
    fn lead_away(&self, path: &Path) -> bool {
        let Some(folder) = path.parent().filter(|folder| !self.roots.iter().any(|root| root == folder))
        else {
            return false;
        };
        if let Some(known) = self.known.borrow().get(folder) {
            return *known;
        }
        let is_link = fs::symlink_metadata(folder).is_ok_and(|meta| meta.is_symlink());
        let leads_away = is_link || self.lead_away(folder);
        self.known.borrow_mut().insert(folder.to_owned(), leads_away);
        leads_away
    }
}

/// Whether two states are the same to the person. A clone is only read when all else agrees.
pub fn same_state(a: &Kept, b: &Kept, contents: &Contents) -> Result<bool> {
    let (
        FileState::File { content: x, bytes: n, mode: p },
        FileState::File { content: y, bytes: m, mode: q },
    ) = (&a.state, &b.state)
    else {
        return Ok(a.state == b.state);
    };
    if (n, p) != (m, q) {
        return Ok(false);
    }
    Ok(x == y || contents.hash(x)? == contents.hash(y)?)
}

/// Whether the folder of a path has exactly this name in it.
fn is_listed(path: &Path) -> bool {
    let entries = path.parent().and_then(|parent| fs::read_dir(parent).ok());
    entries
        .is_some_and(|entries| entries.flatten().any(|e| Some(e.file_name().as_os_str()) == path.file_name()))
}

/// Whether a file that wasn't there before is the first part of what an undo was writing.
fn is_beginning(path: &Path, row: &Row, contents: &Contents) -> bool {
    let (FileState::Absent, FileState::File { content, bytes, .. }) = (&row.before.state, &row.after.state)
    else {
        return false;
    };
    let Ok((file, meta)) = place::open_inside(path) else { return false };
    let mut now = Vec::new();
    meta.len() <= *bytes
        && io::Read::read_to_end(&mut io::Read::take(file, *bytes), &mut now).is_ok()
        && contents.bytes(content).is_ok_and(|all| all.starts_with(&now))
}

fn modified(path: &Path) -> i64 {
    fs::symlink_metadata(path).map_or(0, |meta| place::stat_of(&meta).modified)
}

fn remove_temporaries(path: &Path) {
    let Some(parent) = path.parent() else { return };
    let Ok(folder) = Folder::open(parent) else { return };
    for entry in fs::read_dir(parent).into_iter().flatten().flatten() {
        if place::is_temporary(&entry.file_name().to_string_lossy()) {
            let _ = folder.remove(&entry.file_name());
        }
    }
}

/// Split work over the processors, in stretches that keep neighbours together.
fn in_parallel<T: Sync, R: Send>(items: &[T], run: impl Fn(&[T]) -> Result<Vec<R>> + Sync) -> Result<Vec<R>> {
    if items.len() < 64 {
        return run(items);
    }
    let size = items.len().div_ceil(threads() * 4).max(32);
    let chunks: Vec<&[T]> = items.chunks(size).collect();
    let next = AtomicUsize::new(0);
    let results: Vec<Mutex<Option<Result<Vec<R>>>>> = chunks.iter().map(|_| Mutex::new(None)).collect();
    std::thread::scope(|scope| {
        for _ in 0..threads().min(chunks.len()) {
            scope.spawn(|| {
                while let Some(i) = Some(next.fetch_add(1, Relaxed)).filter(|&i| i < chunks.len()) {
                    *locked(&results[i]) = Some(run(chunks[i]));
                }
            });
        }
    });
    let mut out = Vec::with_capacity(items.len());
    for result in results {
        out.extend(
            result.into_inner().unwrap_or_else(PoisonError::into_inner).unwrap_or_else(|| Ok(Vec::new()))?,
        );
    }
    Ok(out)
}

/// Files and folders that were closed even to their owner, opened for a moment.
#[derive(Default)]
struct Opened {
    /// With the mode each had.
    paths: BTreeMap<PathBuf, u32>,
}

impl Opened {
    /// The folders above these that a command has closed, also to us, as far as they are below `roots`.
    fn above<'a>(roots: &[PathBuf], paths: impl Iterator<Item = &'a Path>) -> Self {
        let mut folders: BTreeSet<&Path> = BTreeSet::new();
        for path in paths {
            for folder in path.ancestors().skip(1) {
                if !roots.iter().any(|root| folder.starts_with(root)) || !folders.insert(folder) {
                    break;
                }
            }
        }
        let mut opened = Self::default();
        // From the outside in, or nobody gets to the inner ones.
        for folder in folders {
            let about = fs::symlink_metadata(folder);
            if about.is_ok_and(|about| about.is_dir() && place::stat_of(&about).mode & 0o700 != 0o700) {
                opened.open(folder);
            }
        }
        opened
    }

    fn any(&self) -> bool {
        !self.paths.is_empty()
    }

    /// The mode it has when nobody looks.
    fn had(&self, path: &Path) -> Option<u32> {
        self.paths.get(path).copied()
    }

    /// These have got the mode they should have.
    fn forget<'a>(&mut self, paths: impl Iterator<Item = &'a Path>) {
        for path in paths {
            self.paths.remove(path);
        }
    }

    /// Whether it could be opened. Only our own can.
    fn open(&mut self, path: &Path) -> bool {
        #[cfg(unix)]
        {
            let need = |is_folder| if is_folder { 0o700 } else { 0o400 };
            let open = |is_folder, mode| {
                (mode & need(is_folder) != need(is_folder)).then_some(mode | need(is_folder))
            };
            let had = open_parent(path).and_then(|(folder, name)| folder.change_mode(&name, open));
            let Ok(Some(had)) = had else { return false };
            self.paths.insert(path.into(), had);
            true
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            false
        }
    }
}

#[cfg(unix)]
impl Drop for Opened {
    fn drop(&mut self) {
        // From the inside out, or the outer one closes the way.
        for (path, had) in std::mem::take(&mut self.paths).into_iter().rev() {
            let _ = open_parent(&path).and_then(|(folder, name)| folder.change_mode(&name, |_, _| Some(had)));
        }
    }
}

#[cfg(test)]
mod tests {
    use blinkcode_protocol::EventBody;

    use super::*;
    use crate::{NewSession, Store};

    fn journal(store: &Store, session: &SessionWriter, root: &Path) -> Arc<Core> {
        let db = Db::open(&store.data().join("changes/p")).unwrap();
        Core::open(History::alone(db), session.clone(), vec![root.into()], ChangeLimits::default()).unwrap()
    }

    fn start(dir: &Path) -> (Store, SessionWriter, PathBuf) {
        let root = dir.join("app");
        fs::create_dir(&root).unwrap();
        let store = Store::open(dir.join("data")).unwrap();
        let session = store.create(NewSession { cwd: root.clone(), ..NewSession::default() }).unwrap();
        let _ = session.append(None, EventBody::Notice { text: "x".into() }).unwrap();
        (store, session, project::real(&root).unwrap())
    }

    fn file(core: &Core, text: &str) -> Kept {
        let saved = Saved::of(text.as_bytes()).unwrap();
        locked(&core.db).transaction(|db| saved.put(db)).unwrap();
        let state = FileState::File { content: saved.id, bytes: text.len() as u64, mode: 0o644 };
        Kept { state, extra: Extra::default() }
    }

    /// Folders are opened below the project and nowhere else. Where a command has put a link, the way goes on outside,
    /// and what is closed there stays closed. The same when the link comes while a folder is open.
    #[test]
    #[cfg(unix)]
    fn no_folder_is_opened_behind_a_link() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = tempfile::tempdir().unwrap();
        let root = project::real(dir.path()).unwrap().join("app");
        let other = root.with_file_name("other");
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let close = |path: &Path| fs::set_permissions(path, fs::Permissions::from_mode(0o500)).unwrap();
        for folder in [root.join("own/closed"), other.join("closed/deep")] {
            fs::create_dir_all(folder).unwrap();
        }
        close(&other.join("closed/deep"));
        close(&other.join("closed"));
        close(&root.join("own/closed"));
        symlink(&other, root.join("link")).unwrap();
        let paths = [root.join("link/closed/deep/a.txt"), root.join("own/closed/a.txt")];
        let opened = Opened::above(std::slice::from_ref(&root), paths.iter().map(PathBuf::as_path));
        assert_eq!(opened.paths.keys().collect::<Vec<_>>(), [&root.join("own/closed")]);
        let modes = [other.join("closed"), other.join("closed/deep"), root.join("own/closed")];
        assert_eq!(modes.each_ref().map(|path| mode(path)), [0o500, 0o500, 0o700]);
        fs::rename(root.join("own"), root.join("was")).unwrap();
        symlink(&other, root.join("own")).unwrap();
        fs::set_permissions(other.join("closed"), fs::Permissions::from_mode(0o750)).unwrap();
        drop(opened);
        assert_eq!(mode(&other.join("closed")), 0o750);
    }

    /// A network disk has a clock of its own. When that is ahead, what the person saves right after a command has a time
    /// that is yet to come, like all else there. It says nothing, so only what was read right after the command is the
    /// command's.
    #[test]
    fn a_time_that_is_yet_to_come_says_nothing() {
        const SECOND: i64 = 1_000_000_000;
        let dir = tempfile::tempdir().unwrap();
        let (store, session, root) = start(dir.path());
        let core = journal(&store, &session, &root);
        fs::write(root.join("a.txt"), "theirs").unwrap();
        let ended = walk::now() / 1_000_000 - 60_000;
        let origin = Origin { session: "s".into(), event: 1, call: "c".into(), agent: None };
        let command = |id, began, ended, is_unseen| Watched {
            id,
            origin: origin.clone(),
            text: "make".into(),
            began,
            ended,
            behind: 0,
            is_alone: true,
            is_unseen,
        };
        let one = command(1, ended - 1_000, ended, false);
        let next = command(2, ended + 1_000, 0, true);
        for ahead in [SECOND / 2, 3_600 * SECOND] {
            for whole in [false, true] {
                for is_new in [false, true] {
                    for (read_after, is_late) in [(SECOND / 20, false), (10 * SECOND, true)] {
                        let has_read = nanos(ended) + read_after;
                        let mut time = has_read + ahead;
                        time = if whole { (time / SECOND + 1) * SECOND } else { time | 1 };
                        let seen = Some(nanos(ended) - 2 * SECOND);
                        let change =
                            Change { name: "a.txt", is_new, is_gone: false, seen, changed: Some(time) };
                        let of = format!("{ahead} {whole} {is_new} {read_after}");
                        assert_eq!(core.maybe_after((&one, has_read), None, &change), is_late, "{of}");
                    }
                }
            }
        }
        // The next command may have made it, or the person just before it.
        let has_read = nanos(ended) + 10 * SECOND;
        let change = Change {
            name: "a.txt",
            is_new: false,
            is_gone: false,
            seen: Some(nanos(ended) - 2 * SECOND),
            changed: Some((has_read + 3_600 * SECOND) | 1),
        };
        assert!(core.maybe_after((&one, has_read), Some(&next), &change));
        // When a file was made is a time like the others.
        let now = walk::now();
        assert_eq!(place::made(&root.join("a.txt"), now - 3_600 * SECOND), 0);
        let tells = fs::metadata(root.join("a.txt")).unwrap().created().is_ok();
        assert_eq!(place::made(&root.join("a.txt"), now) != 0, tells);
    }

    /// STATE-011, STATE-059, STATE-113: stopped at any point, a change is whole or not there.
    #[test]
    fn a_change_that_a_crash_cut_off_is_taken_back_or_finished() {
        for source in [ChangeSource::Edit, ChangeSource::Rewind] {
            for done in 0..=3 {
                let dir = tempfile::tempdir().unwrap();
                let (store, session, root) = start(dir.path());
                let core = journal(&store, &session, &root);
                for name in ["a", "b", "other"] {
                    fs::write(root.join(name), "old").unwrap();
                }
                let (old, new) = (file(&core, "old"), file(&core, "new"));
                let rows = [
                    ("a".to_owned(), old.clone(), new.clone()),
                    ("b".to_owned(), old.clone(), Kept::ABSENT),
                    ("c".to_owned(), Kept::ABSENT, new.clone()),
                ];
                let change = locked(&core.db)
                    .transaction(|db| db::put_change(db, &core.origin("c", None), source, &rows, false))
                    .unwrap();
                if source == ChangeSource::Rewind {
                    let body =
                        EventBody::Rewound { to_event: 1, files: vec![], conversation: true, count: None };
                    let text = serde_json::to_string(&body).unwrap();
                    locked(&core.db)
                        .db
                        .execute("UPDATE changes SET rewound = ?1 WHERE id = ?2", params![text, change])
                        .unwrap();
                }
                for (name, _, after) in &rows[..done] {
                    core.put_state(&root.join(name), after).unwrap();
                }
                if source == ChangeSource::Rewind && done == 2 {
                    // An undo writes a file that is missing under its own name.
                    fs::write(root.join("c"), "ne").unwrap();
                }
                // Half of the next file, under the name it had while it was written.
                fs::write(root.join(format!(".x.123{}", ".blinkcode-tmp")), "ne").unwrap();
                drop(core);

                let core = journal(&store, &session, &root);
                let read = |name: &str| fs::read_to_string(root.join(name)).ok();
                let now = [read("a"), read("b"), read("c"), read("other")];
                let want = match source {
                    ChangeSource::Rewind => [Some("new"), None, Some("new"), Some("old")],
                    _ => [Some("old"), Some("old"), None, Some("old")],
                };
                assert_eq!(now, want.map(|w| w.map(str::to_owned)), "{source:?} after {done}");
                assert_eq!(fs::read_dir(&root).unwrap().flatten().count(), want.iter().flatten().count());
                assert!(locked(&core.db).unfinished().unwrap().is_empty());
                // The event a rewind owes the session is there, once.
                drop(journal(&store, &session, &root));
                assert_eq!(session.last_seq(), if source == ChangeSource::Rewind { 2 } else { 1 });
            }
        }
    }

    /// STATE-010: files that were restored and had not reached the disk when the power went.
    #[test]
    fn a_power_cut_after_an_undo_is_made_good() {
        let dir = tempfile::tempdir().unwrap();
        let (store, session, root) = start(dir.path());
        let core = journal(&store, &session, &root);
        fs::write(root.join("empty"), "").unwrap();
        fs::write(root.join("changed since"), "by the person").unwrap();
        let after = file(&core, "content");
        let rows = ["empty", "gone/file", "changed since"]
            .map(|name| (name.to_owned(), Kept::ABSENT, after.clone()));
        let folder = Kept { state: FileState::Folder { mode: 0o755 }, extra: Extra::default() };
        let rows = [&rows[..], &[("gone".to_owned(), Kept::ABSENT, folder)]].concat();
        let change = locked(&core.db)
            .transaction(|db| db::put_change(db, &core.origin("", None), ChangeSource::Rewind, &rows, true))
            .unwrap();
        let owe = |core: &Core, run: &str| {
            locked(&core.db)
                .db
                .execute("UPDATE changes SET owed = ?1 WHERE id = ?2", params![run, change])
                .unwrap();
        };
        let Some(now) = fsio::this_run() else { return };
        // The program ended early, but the machine went on: a missing file was deleted.
        owe(&core, &now);
        drop(core);
        let core = journal(&store, &session, &root);
        assert!(!root.join("gone").exists());
        owe(&core, "an earlier run");
        drop(core);
        let core = journal(&store, &session, &root);
        let read = |name: &str| fs::read_to_string(root.join(name)).unwrap();
        assert_eq!([read("empty"), read("gone/file")], ["content", "content"]);
        assert_eq!(read("changed since"), "by the person");
        assert!(locked(&core.db).owed().unwrap().is_empty());
    }

    /// A file that could only be written over, and was half done.
    #[test]
    fn a_half_overwritten_file_is_restored() {
        let dir = tempfile::tempdir().unwrap();
        let (store, session, root) = start(dir.path());
        let core = journal(&store, &session, &root);
        fs::write(root.join("a"), "ne").unwrap();
        let rows = [("a".to_owned(), file(&core, "old"), file(&core, "new"))];
        let change = locked(&core.db)
            .transaction(|db| db::put_change(db, &core.origin("c", None), ChangeSource::Edit, &rows, false))
            .unwrap();
        core.note_written_over(change, &root.join("a")).unwrap();
        drop(core);
        journal(&store, &session, &root);
        assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "old");
    }

    /// STATE-139: no room for the old content means no change.
    #[test]
    fn an_edit_that_cannot_be_undone_is_not_made() {
        let dir = tempfile::tempdir().unwrap();
        let (store, session, root) = start(dir.path());
        fs::write(root.join("a"), "old").unwrap();
        let limits = ChangeLimits { disk: 10, ..ChangeLimits::default() };
        let core = Core::open(
            History::alone(Db::open(&store.data().join("changes/p")).unwrap()),
            session,
            vec![root.clone()],
            limits,
        )
        .unwrap();
        let seen = Mutex::default();
        core.read(&seen, &root.join("a"), &File::open(root.join("a")).unwrap()).unwrap();
        let change = FileChange { path: root.join("a"), content: Some(b"new".to_vec()) };
        let error = core.apply(&seen, None, "c", vec![change]).unwrap_err().to_string();
        assert_eq!(
            error,
            "Nothing changed because the edit exceeds the undo storage limit. The person can raise `undo.disk` in the settings."
        );
        assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "old");
    }

    /// What goes away in the next moment is never forced to the disk. That takes many seconds while
    /// others write a lot, and the end of the program waits for it.
    #[test]
    fn only_what_lasts_waits_for_the_disk() {
        for lasts in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let (store, session, root) = start(dir.path());
            let limits = ChangeLimits { lasts, ..ChangeLimits::default() };
            let core = Core::open(
                History::alone(Db::open(&store.data().join("changes/p")).unwrap()),
                session,
                vec![root.clone()],
                limits,
            )
            .unwrap();
            let change = FileChange { path: root.join("a"), content: Some(b"new".to_vec()) };
            core.apply(&Mutex::default(), None, "c", vec![change]).unwrap();
            let plan = core.plan(1, RewindScope::Files).unwrap();
            core.rewind(&plan, OnConflict::Stop).unwrap();
            assert!(!root.join("a").exists());
            assert_eq!(locked(&core.syncing).is_some(), lasts);
            let waits = |db: &Db| db.db.query_row("PRAGMA synchronous", [], |row| row.get::<_, i64>(0));
            assert_eq!(waits(&locked(&core.db)).unwrap() > 0, lasts);
            if !lasts {
                assert!(
                    locked(&core.db).owed().unwrap().is_empty(),
                    "the next start has nothing to make good"
                );
            }
        }
    }

    /// While a look runs, a command that doesn't wait is told that it isn't covered. It begins no second one.
    #[test]
    fn a_command_during_a_look_is_told() {
        let dir = tempfile::tempdir().unwrap();
        let (store, session, root) = start(dir.path());
        let core = journal(&store, &session, &root);
        let busy = locked(&core.catalog);
        for _ in 0..3 {
            assert!(core.look_within(Duration::from_millis(20)).unwrap().is_none());
            assert_eq!(core.pending.load(Relaxed), 1);
        }
        drop(busy);
        assert!(core.is_at_rest(Duration::from_secs(60)));
        assert!(core.look_within(Duration::from_secs(60)).unwrap().is_some());
    }
}
