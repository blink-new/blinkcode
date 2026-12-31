use std::{
    fs::{File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::JoinHandle,
    time::{Duration, Instant},
};

use blinkcode_protocol::{Event, EventBody, Role};

use super::{Header, Paths, Record, SessionId, SessionReader, line, lock::Lock, log, pack};
use crate::{
    Result, StoreError, fsio,
    index::{Index, IndexState},
};

/// What is not urgent reaches the disk itself at least this often.
const SYNC_WITHIN: Duration = Duration::from_secs(1);
/// How often a disk that refused is asked again.
const RETRY_AFTER: Duration = Duration::from_secs(1);
/// How long lists and search may be behind.
const INDEX_WITHIN: Duration = Duration::from_secs(1);

/// Adds events to one session. Cheap to clone; every clone writes the same session.
///
/// When `append` returns, the event is with the operating system: killing this program
/// loses nothing. It is forced to the disk itself at once for a prompt, a permission, the
/// start and end of a tool and the end of a turn, and within a second for the rest, so
/// that a power cut loses no more than that.
///
/// The session belongs to this program until the last clone is dropped.
#[derive(Clone)]
pub struct SessionWriter {
    inner: Arc<Owner>,
}

/// The event as it was recorded, with its number and time.
#[derive(Debug, Clone, PartialEq)]
#[must_use = "`unsaved` has to reach the person"]
pub struct Appended {
    pub event: Event,
    /// Set while the disk refuses. Nothing is lost while the program runs: unsaved events
    /// are kept in memory and written first as soon as the disk takes them.
    pub unsaved: Option<SaveProblem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveProblem {
    /// Events that are only in memory.
    pub events: usize,
    /// For the person, such as `the disk is full`.
    pub reason: String,
}

/// Ends the background thread and lets the session go when the last clone is dropped.
struct Owner {
    shared: Arc<Shared>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

struct Shared {
    paths: Paths,
    /// Lists and search follow what is written, a moment later.
    index: Option<Arc<Index>>,
    state: Mutex<State>,
    /// There is something to force to the disk, or the writer closes.
    wake: Condvar,
    /// Something was forced to the disk, or that failed.
    synced: Condvar,
}

struct State {
    header: Header,
    files: Option<Files>,
    /// Length of the session file as we know it. Another length means another writer.
    end: u64,
    /// The file ends inside a line, which has to be closed before the next one.
    open_end: bool,
    /// A write failed half way, and what it left is still there.
    torn: bool,
    last_seq: u64,
    last_at: u64,
    held: Vec<Event>,
    seen: pack::Seen,
    offsets: Vec<u8>,
    problem: Option<(io::ErrorKind, String)>,
    tried: Option<Instant>,
    /// Nothing can be added any more.
    ended: Option<Ended>,
    sync_at: Option<Instant>,
    /// When the index is brought up to date next.
    index_at: Option<Instant>,
    synced_end: u64,
    synced_pack: u64,
    sync_failed: bool,
    closing: bool,
}

#[derive(Clone, Copy)]
enum Ended {
    WrittenByOther,
    Discarded,
    /// Somebody broke while an event was written.
    Broken,
}

struct Files {
    _lock: Lock,
    log: Arc<Disk>,
    pack: Arc<Disk>,
    pack_end: u64,
    offsets: Option<File>,
}

/// A file we add to. Tests make it fail.
#[derive(Debug)]
struct Disk {
    file: File,
    #[cfg(test)]
    faults: Arc<faults::Faults>,
}

impl Disk {
    fn append(&self, bytes: &[u8], at: u64) -> io::Result<()> {
        #[cfg(test)]
        if let Some(allowed) = self.faults.on_write(bytes.len()) {
            fsio::write_at(&self.file, &bytes[..allowed.0], at)?;
            return Err(allowed.1);
        }
        // On Unix the file is open for appending, so not even a second writer that slipped
        // past the lock could be overwritten.
        fsio::write_at(&self.file, bytes, at)
    }

    fn sync(&self) -> io::Result<()> {
        #[cfg(test)]
        self.faults.on_sync()?;
        self.file.sync_data()
    }

    fn cut(&self, len: u64) -> io::Result<()> {
        #[cfg(test)]
        self.faults.on_cut()?;
        self.file.set_len(len)
    }

    fn len(&self) -> io::Result<u64> {
        Ok(self.file.metadata()?.len())
    }
}

fn appending() -> OpenOptions {
    let mut options = fsio::private_file();
    options.read(true);
    #[cfg(unix)]
    options.append(true);
    #[cfg(not(unix))]
    options.write(true);
    options
}

impl SessionWriter {
    /// A new session. Its files are made with the first event.
    pub(crate) fn create(paths: Paths, header: Header, index: Option<Arc<Index>>) -> Result<Self> {
        Self::start(paths, State::new(header), index)
    }

    /// Go on with a session.
    pub(crate) fn resume(paths: Paths, index: Option<Arc<Index>>) -> Result<Self> {
        let locked = Lock::take_after_a_moment(&paths.lock());
        Self::resume_locked(paths, locked, index)
    }

    /// The same for whoever has the lock already.
    pub(crate) fn resume_locked(
        paths: Paths,
        locked: Result<Lock>,
        index: Option<Arc<Index>>,
    ) -> Result<Self> {
        let locked = match locked {
            Err(e) if !matches!(e, StoreError::Io { .. }) => return Err(e),
            other => other,
        };
        let reader = SessionReader::open(paths.clone())?;
        let header = reader.header().clone();
        if header.blinkcode_session > line::FORMAT {
            let found = header.blinkcode_session;
            return Err(StoreError::NewerFormat { found, known: line::FORMAT, readable: true });
        }
        let last = reader.records(reader.len().saturating_sub(1)..reader.len())?;
        let mut state = State::new(header);
        (_, state.open_end) = reader.end();
        state.last_seq = reader.last_seq();
        state.last_at = last.first().map_or(0, |r| r.at);
        let path = paths.log();
        state.end = std::fs::metadata(&path).map_err(StoreError::io(&path))?.len();
        state.synced_end = state.end;
        // A disk that can't be written to still lets the person go on; events stay in memory.
        let opened = locked.and_then(|lock| state.open(&paths, lock, Some(&reader)));
        match opened {
            Ok(()) => {}
            Err(StoreError::Io { source, .. }) => state.refused(&source),
            Err(e) => return Err(e),
        }
        Self::start(paths, state, index)
    }

    fn start(paths: Paths, state: State, index: Option<Arc<Index>>) -> Result<Self> {
        let path = paths.log();
        let shared = Arc::new(Shared {
            paths,
            index,
            state: Mutex::new(state),
            wake: Condvar::new(),
            synced: Condvar::new(),
        });
        let thread = std::thread::Builder::new()
            .name("session-sync".into())
            .spawn({
                let shared = Arc::clone(&shared);
                move || shared.sync_when_asked()
            })
            .map_err(StoreError::io(path))?;
        Ok(Self { inner: Arc::new(Owner { shared, thread: Mutex::new(Some(thread)) }) })
    }

    pub fn id(&self) -> &SessionId {
        self.inner.shared.paths.id()
    }

    /// The session file, for hooks that read it. It is there from the first event on.
    pub fn path(&self) -> PathBuf {
        self.paths().log()
    }

    /// Where long outputs of tools go. Deleted with the session. Made by whoever writes first.
    pub fn output_folder(&self) -> PathBuf {
        self.paths().outputs()
    }

    pub(crate) fn paths(&self) -> &Paths {
        &self.inner.shared.paths
    }

    /// Give the event its number and time, and write it. A live piece (see
    /// [`EventBody::is_recorded`]) gets the number of the event before it and is not written.
    ///
    /// Fails only when this session can never take the event: it is full, or another
    /// program wrote to it. A disk that is full or gone is reported in [`Appended`].
    pub fn append(&self, agent_id: Option<&str>, mut body: EventBody) -> Result<Appended> {
        let shared = &self.inner.shared;
        let mut state = shared.lock();
        let at = fsio::now_ms().max(state.last_at);
        let agent_id = agent_id.map(str::to_owned);
        if !body.is_recorded() {
            return Ok(Appended {
                event: Event { seq: state.last_seq, at, agent_id, body },
                unsaved: state.unsaved(),
            });
        }
        if let Some(ended) = state.ended {
            return Err(ended.into());
        }
        let seq = state.last_seq.checked_add(1).ok_or(StoreError::Full)?;
        clean(&mut body);
        let urgent = is_urgent(&body);
        let event = Event { seq, at, agent_id, body };
        (state.last_seq, state.last_at) = (seq, at);
        state.held.push(event.clone());
        state.save(&shared.paths, false);
        if let Some(ended) = state.ended {
            return Err(ended.into());
        }
        if state.held.is_empty() {
            state.index_at = state.index_at.or(Some(Instant::now() + INDEX_WITHIN));
            shared.ask_for_sync(&mut state, if urgent { Duration::ZERO } else { SYNC_WITHIN });
        }
        Ok(Appended { event, unsaved: state.unsaved() })
    }

    /// The number of the last event, or 0. The first event is 1.
    pub fn last_seq(&self) -> u64 {
        self.inner.shared.lock().last_seq
    }

    /// Wait until everything so far is on the disk itself. Tries again at once when the disk
    /// refused before.
    pub fn sync(&self) -> Result<()> {
        let shared = &self.inner.shared;
        let failed = |state: &State| {
            let (kind, reason) = state.problem.clone().unwrap_or((io::ErrorKind::Other, "not saved".into()));
            StoreError::io(shared.paths.log())(io::Error::new(kind, reason))
        };
        let mut state = shared.lock();
        state.save(&shared.paths, true);
        if let Some(ended) = state.ended {
            return Err(ended.into());
        }
        if state.problem.is_some() {
            return Err(failed(&state));
        }
        let target = state.end;
        while state.synced_end < target {
            shared.ask_for_sync(&mut state, Duration::ZERO);
            state = shared.synced.wait(state).unwrap_or_else(PoisonError::into_inner);
            if let Some(ended) = state.ended {
                return Err(ended.into());
            }
            if state.sync_failed {
                return Err(failed(&state));
            }
        }
        Ok(())
    }

    /// Nobody wanted this session after all: its files go now, for good. It doesn't matter who else still
    /// holds it, because it takes nothing from anybody any more.
    pub fn discard(&self) -> Result<()> {
        let shared = &self.inner.shared;
        let mut state = shared.lock();
        let files = state.files.take();
        // As if nothing had ever been written, so that nothing is brought up to date either.
        *state = State {
            ended: Some(Ended::Discarded),
            closing: state.closing,
            last_seq: state.last_seq,
            last_at: state.last_at,
            ..State::new(state.header.clone())
        };
        // Whoever waits for the disk waits for nothing now.
        shared.synced.notify_all();
        // Without files there is no lock of ours, and nothing that we wrote.
        let Some(Files { _lock: ours, .. }) = files else { return Ok(()) };
        remove(&shared.paths, shared.index.as_deref())?;
        drop(ours);
        let _ = std::fs::remove_file(shared.paths.lock());
        Ok(())
    }

    /// What is not saved right now. Also asks the disk again, at most once a second.
    pub fn unsaved(&self) -> Option<SaveProblem> {
        let shared = &self.inner.shared;
        let mut state = shared.lock();
        state.save(&shared.paths, false);
        state.unsaved()
    }

    /// A file for the complete output of a tool. Its path can be given to the model.
    pub fn output_file(&self, call_id: &str) -> Result<OutputFile> {
        // Held until the file is there, so that none is made beside a session that goes.
        let _state = self.wanted()?;
        let dir = self.paths().outputs();
        fsio::private_dir(&dir).map_err(StoreError::io(&dir))?;
        // The id comes from a model, and some give every call the same one.
        let name: String =
            call_id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(40).collect();
        let unique = fsio::hex(&fsio::random::<4>().map_err(StoreError::io(&dir))?);
        let path = dir.join(format!("{name}-{unique}.txt"));
        let file = fsio::open_ours(&path, fsio::private_file().write(true).create_new(true))
            .map_err(StoreError::io(&path))?;
        Ok(OutputFile { path, file })
    }

    /// Keeps a text that left the conversation, in a file the model can read. The same text has
    /// the same file, so whoever replays the session finds it again.
    pub fn keep_text(&self, text: &str) -> Result<PathBuf> {
        let _state = self.wanted()?;
        let dir = self.paths().outputs();
        fsio::private_dir(&dir).map_err(StoreError::io(&dir))?;
        let path = self.paths().kept_text(text);
        match fsio::open_ours(&path, fsio::private_file().write(true).create_new(true)) {
            Ok(mut file) => {
                std::io::Write::write_all(&mut file, text.as_bytes()).map_err(|error| {
                    // Half of it must not pass for all of it.
                    std::fs::remove_file(&path).ok();
                    StoreError::io(&path)(error)
                })?;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(StoreError::io(&path)(error)),
        }
        Ok(path)
    }

    fn wanted(&self) -> Result<MutexGuard<'_, State>> {
        let state = self.inner.shared.lock();
        match state.ended {
            Some(Ended::Discarded) => Err(StoreError::Discarded),
            _ => Ok(state),
        }
    }

    /// Read this session, unsaved events included.
    pub fn reader(&self) -> Result<SessionReader> {
        let shared = &self.inner.shared;
        let (header, unsaved) = {
            let mut state = shared.lock();
            state.write_offsets();
            (state.header.clone(), state.held.iter().cloned().map(Record::from).collect())
        };
        let reader = match SessionReader::open(shared.paths.clone()) {
            Err(StoreError::NoSuchSession(_)) => SessionReader::empty(shared.paths.clone(), header),
            other => other?,
        };
        Ok(reader.with_unsaved(unsaved))
    }
}

/// Removes the files of a session. Whoever calls this holds its lock, and removes that file last.
pub(crate) fn remove(paths: &Paths, index: Option<&Index>) -> Result<()> {
    // The session itself first: what a crash leaves behind then is no session any more.
    let gone = |path: PathBuf, result: io::Result<()>| match result {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(StoreError::io(path)(e)),
        _ => Ok(()),
    };
    for path in [paths.log(), paths.meta(), paths.pack(), paths.offsets()] {
        gone(path.clone(), std::fs::remove_file(&path))?;
    }
    // A fork may still name the files in there. They go when the last fork is gone.
    if index.is_none_or(|index| !index.has_forks(paths.id())) {
        gone(paths.outputs(), std::fs::remove_dir_all(paths.outputs()))?;
    }
    match index.map(|index| (index.remove(paths.id()), index)) {
        Some((Err(e), index)) if index.state() != IndexState::Unavailable => Err(e),
        _ => Ok(()),
    }
}
const BROKEN: &str = "a mistake in Blink Code broke it off";

impl From<Ended> for StoreError {
    fn from(ended: Ended) -> Self {
        match ended {
            Ended::WrittenByOther => Self::WrittenByOther,
            Ended::Discarded => Self::Discarded,
            Ended::Broken => Self::Changes(BROKEN.into()),
        }
    }
}

/// Values JSON can't hold would make the whole line unreadable.
fn clean(body: &mut EventBody) {
    if let EventBody::UsageUpdated { cost, .. } = body
        && cost.is_some_and(|c| !c.usd.is_finite() || c.usd < 0.0)
    {
        *cost = None;
    }
}

/// What must not be forgotten by a power cut: words of the person, and what was let loose on
/// their machine.
fn is_urgent(body: &EventBody) -> bool {
    match body {
        EventBody::MessageAdded { message } => message.role == Role::User,
        EventBody::PermissionResolved { .. }
        | EventBody::ToolStarted { .. }
        | EventBody::ToolFinished { .. }
        | EventBody::Compacted { .. }
        | EventBody::Rewound { .. }
        | EventBody::Swarm(_)
        | EventBody::TurnFinished { .. } => true,
        _ => false,
    }
}

impl State {
    fn new(header: Header) -> Self {
        Self {
            header,
            files: None,
            end: 0,
            open_end: false,
            torn: false,
            last_seq: 0,
            last_at: 0,
            held: Vec::new(),
            seen: pack::Seen::default(),
            offsets: Vec::new(),
            problem: None,
            tried: None,
            ended: None,
            sync_at: None,
            index_at: None,
            synced_end: 0,
            synced_pack: 0,
            sync_failed: false,
            closing: false,
        }
    }

    fn unsaved(&self) -> Option<SaveProblem> {
        if matches!(self.ended, Some(Ended::Broken)) {
            return Some(SaveProblem { events: self.held.len(), reason: BROKEN.into() });
        }
        let (_, reason) = self.problem.as_ref()?;
        Some(SaveProblem { events: self.held.len(), reason: reason.clone() })
    }

    fn refused(&mut self, error: &io::Error) {
        self.problem = Some((error.kind(), fsio::disk_problem(error)));
        self.tried = Some(Instant::now());
    }

    /// Write what is held. After a failure the disk is left alone for a while, unless `now`.
    fn save(&mut self, paths: &Paths, now: bool) {
        let waiting = self.tried.is_some_and(|t| t.elapsed() < RETRY_AFTER) && self.problem.is_some();
        if self.ended.is_some() || (self.held.is_empty() && !self.sync_failed) || (waiting && !now) {
            return;
        }
        match self.write_held(paths) {
            Ok(()) => self.problem = None,
            Err(StoreError::Io { source, .. }) => self.refused(&source),
            // Taken by another program while we had no disk: nothing here can continue it.
            Err(_) => self.ended = Some(Ended::WrittenByOther),
        }
    }

    /// Open the files. `reader` has read the session when it is an old one.
    fn open(&mut self, paths: &Paths, lock: Lock, reader: Option<&SessionReader>) -> Result<()> {
        let path = paths.log();
        let new = self.end == 0;
        let log = fsio::open_ours(&path, appending().create_new(new)).map_err(StoreError::io(&path))?;
        let pack_path = paths.pack();
        let pack = fsio::open_ours(&pack_path, fsio::private_file().read(true).write(true).create(true))
            .map_err(StoreError::io(&pack_path))?;
        let pack_end = pack.metadata().map_err(StoreError::io(&pack_path))?.len();
        fsio::sync_dir(&path);
        let log = Arc::new(Disk {
            file: log,
            #[cfg(test)]
            faults: faults::current(),
        });
        let pack = Arc::new(Disk {
            file: pack,
            #[cfg(test)]
            faults: faults::current(),
        });
        let offsets = reader.and_then(|reader| write_all_offsets(paths, reader));
        self.synced_pack = pack_end;
        self.files = Some(Files { _lock: lock, log, pack, pack_end, offsets });
        Ok(())
    }

    fn write_held(&mut self, paths: &Paths) -> Result<()> {
        let path = paths.log();
        if self.files.is_none() {
            fsio::private_dir(paths.dir()).map_err(StoreError::io(paths.dir()))?;
            let lock = Lock::take(&paths.lock())?;
            self.open(paths, lock, None)?;
        }
        if self.sync_failed {
            self.write_again(paths)?;
        }
        let Some(files) = &mut self.files else { return Ok(()) };
        if self.torn {
            if files.log.cut(self.end).is_err() {
                // It can't be taken away, so it becomes a broken line of its own.
                self.end = files.log.len().map_err(StoreError::io(&path))?;
                self.open_end = true;
            }
            self.torn = false;
        }
        if files.log.len().map_err(StoreError::io(&path))? != self.end {
            return Err(StoreError::WrittenByOther);
        }

        let mut lines = Vec::new();
        let mut entries = Vec::new();
        let mut pack = Vec::new();
        if self.end == 0 {
            lines = serde_json::to_vec(&self.header).map_err(|e| StoreError::io(&path)(e.into()))?;
            if files.offsets.is_none() {
                files.offsets = new_offsets(paths, &lines);
            }
            lines.push(b'\n');
        } else if self.open_end {
            lines.push(b'\n');
        }
        // After a resume, and only when there is a long text to look for.
        if self.seen.is_empty() && files.pack_end > 0 && self.held.iter().any(line::may_be_long) {
            self.seen.look_into(&files.pack.file);
        }
        for event in &self.held {
            let line = line::write(event, &mut pack, files.pack_end, &mut self.seen)
                .map_err(StoreError::io(&path))?;
            let kind = line::kind_of_body(&event.body, event.agent_id.is_some());
            entries.push(line::Entry {
                offset: self.end + lines.len() as u64,
                len: (line.len() - 1) as u32,
                seq: event.seq,
                kind,
                of_agent: event.agent_id.is_some(),
            });
            lines.extend_from_slice(&line);
        }
        // Long texts first: a line never points to something that isn't there.
        if !pack.is_empty()
            && let Err(e) = files.pack.append(&pack, files.pack_end)
        {
            self.seen.forget();
            return Err(StoreError::io(paths.pack())(e));
        }
        if let Err(e) = files.log.append(&lines, self.end) {
            self.seen.forget();
            self.torn = files.log.cut(self.end).is_err();
            return Err(StoreError::io(path)(e));
        }
        files.pack_end += pack.len() as u64;
        self.end += lines.len() as u64;
        self.open_end = false;
        self.held.clear();
        entries.iter().for_each(|entry| self.offsets.extend_from_slice(&log::index_entry(entry)));
        Ok(())
    }

    /// The disk did not confirm the last events. The system may have dropped them and call the
    /// next attempt a success, so they are written again, to the same place.
    fn write_again(&mut self, paths: &Paths) -> Result<()> {
        let Some(files) = &self.files else { return Ok(()) };
        for (disk, path, from, to) in [
            (&files.pack, paths.pack(), self.synced_pack, files.pack_end),
            (&files.log, paths.log(), self.synced_end, self.end),
        ] {
            let again = || {
                let mut bytes = vec![0; (to - from) as usize];
                fsio::read_at(&disk.file, &mut bytes, from)?;
                let file = fsio::open_ours(&path, fsio::private_file().write(true))?;
                fsio::write_at(&file, &bytes, from)?;
                disk.sync()
            };
            again().map_err(StoreError::io(&path))?;
        }
        (self.synced_pack, self.synced_end) = (files.pack_end, self.end);
        self.sync_failed = false;
        Ok(())
    }

    /// Only a help for the next start, so a failure is no problem: the file is scanned then.
    fn write_offsets(&mut self) {
        let Some(offsets) = self.files.as_mut().and_then(|files| files.offsets.as_mut()) else {
            self.offsets.clear();
            return;
        };
        if offsets.write_all(&self.offsets).is_err()
            && let Some(files) = &mut self.files
        {
            files.offsets = None;
        }
        self.offsets.clear();
    }
}

fn new_offsets(paths: &Paths, header_line: &[u8]) -> Option<File> {
    let path = paths.offsets();
    let mut file =
        fsio::open_ours(&path, fsio::private_file().write(true).create(true).truncate(true)).ok()?;
    file.write_all(&log::index_head(header_line)).ok()?;
    Some(file)
}

/// Start the offset file again from what was just read, which is right by definition.
fn write_all_offsets(paths: &Paths, reader: &SessionReader) -> Option<File> {
    let from = reader.header_line()?;
    let mut file = new_offsets(paths, &from)?;
    let bytes: Vec<u8> = reader.entries().iter().flat_map(log::index_entry).collect();
    file.write_all(&bytes).ok()?;
    Some(file)
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|broken| {
            let mut state = broken.into_inner();
            // Half an event may be in there, so nothing is written behind it.
            state.ended = state.ended.or(Some(Ended::Broken));
            state
        })
    }

    fn ask_for_sync(&self, state: &mut State, within: Duration) {
        let at = Instant::now() + within;
        if state.sync_at.is_none_or(|t| at < t) {
            state.sync_at = Some(at);
            self.wake.notify_one();
        }
    }

    /// The background thread. Forcing data to the disk takes milliseconds, so it happens here
    /// and nobody waits for it, and events that come meanwhile share the next one.
    fn sync_when_asked(&self) {
        let mut state = self.lock();
        while !state.closing {
            if state.index_at.is_some_and(|t| t <= Instant::now()) {
                state = self.update_index(state);
                continue;
            }
            let next = [state.sync_at, state.index_at].into_iter().flatten().min();
            if state.sync_at.is_some_and(|t| t <= Instant::now()) {
                state = self.sync(state);
                continue;
            }
            state = match next.map(|t| t.saturating_duration_since(Instant::now())) {
                Some(wait) => self.wake.wait_timeout(state, wait).unwrap_or_else(PoisonError::into_inner).0,
                None => self.wake.wait(state).unwrap_or_else(PoisonError::into_inner),
            };
        }
    }

    fn update_index<'a>(&'a self, mut state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        state.index_at = None;
        state.write_offsets();
        drop(state);
        if let Some(index) = &self.index {
            // The index is a help. What it misses now it finds at its next refresh.
            let _ = index.update(&self.paths);
        }
        let state = self.lock();
        if let (Some(Ended::Discarded), Some(index)) = (state.ended, &self.index) {
            // It was read just before it went.
            let _ = index.remove(self.paths.id());
        }
        state
    }

    fn sync<'a>(&'a self, mut state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        state.sync_at = None;
        state.write_offsets();
        let Some(files) = &state.files else { return state };
        let (log, pack) = (Arc::clone(&files.log), Arc::clone(&files.pack));
        let (end, pack_end) = (state.end, files.pack_end);
        let pack_grew = pack_end > state.synced_pack;
        drop(state);
        let result = if pack_grew { pack.sync() } else { Ok(()) }.and_then(|()| log.sync());
        let mut state = self.lock();
        match result {
            Ok(()) => {
                state.synced_end = state.synced_end.max(end);
                state.synced_pack = state.synced_pack.max(pack_end);
            }
            Err(e) => {
                state.sync_failed = true;
                state.refused(&e);
            }
        }
        self.synced.notify_all();
        state
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        self.shared.lock().closing = true;
        self.shared.wake.notify_all();
        if let Some(thread) = self.thread.lock().unwrap_or_else(PoisonError::into_inner).take() {
            // It only fails after a panic there, which was reported already.
            let _ = thread.join();
        }
        let mut state = self.shared.lock();
        state.save(&self.shared.paths, true);
        let state = self.shared.sync(state);
        if state.end > 0 {
            drop(self.shared.update_index(state));
        }
    }
}

/// The complete output of one tool call, beside the session. Deleted with it.
#[derive(Debug)]
pub struct OutputFile {
    path: PathBuf,
    file: File,
}

impl OutputFile {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Write for OutputFile {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.file.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

#[cfg(test)]
pub(crate) mod faults {
    //! A disk that fails when a test says so.

    use std::{
        cell::RefCell,
        io,
        sync::{
            Arc,
            atomic::{AtomicBool, AtomicI64, Ordering::SeqCst},
        },
    };

    #[derive(Debug)]
    pub(crate) struct Faults {
        /// Bytes until the disk is full.
        pub room: AtomicI64,
        pub kind: std::sync::Mutex<io::ErrorKind>,
        pub sync_fails: AtomicBool,
        pub cut_fails: AtomicBool,
    }

    impl Default for Faults {
        fn default() -> Self {
            Self {
                room: AtomicI64::new(i64::MAX),
                kind: std::sync::Mutex::new(io::ErrorKind::StorageFull),
                sync_fails: AtomicBool::new(false),
                cut_fails: AtomicBool::new(false),
            }
        }
    }

    thread_local! {
        static CURRENT: RefCell<Arc<Faults>> = RefCell::default();
    }

    /// The faults of every session this test thread opens from now on.
    pub(crate) fn current() -> Arc<Faults> {
        CURRENT.with(|c| Arc::clone(&c.borrow()))
    }

    impl Faults {
        fn error(&self) -> io::Error {
            (*self.kind.lock().unwrap()).into()
        }

        pub fn on_write(&self, bytes: usize) -> Option<(usize, io::Error)> {
            let room = self.room.load(SeqCst);
            if room >= bytes as i64 {
                self.room.store(room - bytes as i64, SeqCst);
                return None;
            }
            self.room.store(0, SeqCst);
            Some((room.max(0) as usize, self.error()))
        }

        pub fn on_sync(&self) -> io::Result<()> {
            if self.sync_fails.load(SeqCst) { Err(io::Error::other("I/O error")) } else { Ok(()) }
        }

        pub fn on_cut(&self) -> io::Result<()> {
            if self.cut_fails.load(SeqCst) { Err(self.error()) } else { Ok(()) }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering::SeqCst;

    use super::*;

    fn paths(dir: &Path) -> Paths {
        Paths::new(dir.join("p"), "s".parse().unwrap())
    }

    fn note(text: &str) -> EventBody {
        EventBody::Notice { text: text.into() }
    }

    fn numbers(paths: &Paths) -> Vec<u64> {
        let reader = SessionReader::open(paths.clone()).unwrap();
        assert!(reader.recovery().missing.is_empty(), "{:?}", reader.recovery());
        reader.records(0..reader.len()).unwrap().iter().map(|r| r.seq).collect()
    }

    /// Half an event may be there after a break, so nothing is written behind it, and the person
    /// hears why. What was saved can be read, and the next program goes on.
    #[test]
    fn nothing_is_written_after_a_break_in_the_writing() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths(dir.path());
        let writer = SessionWriter::create(paths.clone(), Header::unknown(paths.id()), None).unwrap();
        assert_eq!(writer.append(None, note("before")).unwrap().unsaved, None);
        let shared = Arc::clone(&writer.inner.shared);
        std::thread::spawn(move || {
            let _state = shared.state.lock().unwrap();
            panic!("on purpose");
        })
        .join()
        .unwrap_err();
        assert!(writer.append(None, note("after")).is_err());
        assert!(writer.unsaved().unwrap().reason.contains("a mistake in Blink Code"));
        drop(writer);
        assert_eq!(numbers(&paths), [1]);
        let next = SessionWriter::resume(paths.clone(), None).unwrap();
        assert_eq!(next.append(None, note("later")).unwrap().event.seq, 2);
    }

    /// STATE-017, STATE-139, STATE-140, STATE-141, STATE-142, STATE-163, STATE-192, AGENT-278: full at any byte, then free again.
    #[test]
    fn a_full_disk_loses_nothing() {
        let long = "x".repeat(pack::LONG + 1);
        // Each round forces data to the disk many times, which is slow on some.
        for room in (0..1200).step_by(if cfg!(windows) { 13 } else { 1 }) {
            let dir = tempfile::tempdir().unwrap();
            let paths = paths(dir.path());
            let faults = faults::current();
            *faults.kind.lock().unwrap() = [
                io::ErrorKind::StorageFull,
                io::ErrorKind::QuotaExceeded,
                io::ErrorKind::StaleNetworkFileHandle,
            ][room % 3];
            faults.cut_fails.store(room % 2 == 0, SeqCst);
            faults.room.store(room as i64, SeqCst);
            let session = SessionWriter::create(paths.clone(), Header::unknown(paths.id()), None).unwrap();
            let mut problem = None;
            for i in 0..8 {
                let done = session.append(None, note(if i == 3 { &long } else { "note" })).unwrap();
                assert_eq!(done.event.seq, i + 1);
                problem = problem.or(done.unsaved);
            }
            let problem = problem.expect("the disk was full");
            assert!(problem.events > 0 && !problem.reason.is_empty());
            // What is in memory can still be read and exported.
            let reader = session.reader().unwrap();
            let all: Vec<u64> = reader.records(0..99).unwrap().iter().map(|r| r.seq).collect();
            assert_eq!(all, [1, 2, 3, 4, 5, 6, 7, 8], "room for {room}");
            assert!(session.sync().is_err());

            faults.room.store(i64::MAX, SeqCst);
            session.sync().unwrap();
            assert_eq!(session.unsaved(), None);
            drop(session);
            assert_eq!(numbers(&paths), [1, 2, 3, 4, 5, 6, 7, 8], "room for {room}");
        }
    }

    /// STATE-141, STATE-163: a disk that refuses is not asked for every event.
    #[test]
    fn a_disk_that_refuses_is_left_alone_for_a_while() {
        let dir = tempfile::tempdir().unwrap();
        let faults = faults::current();
        faults.room.store(0, SeqCst);
        let session =
            SessionWriter::create(paths(dir.path()), Header::unknown(&"s".parse().unwrap()), None).unwrap();
        assert!(session.append(None, note("a")).unwrap().unsaved.is_some());
        faults.room.store(i64::MAX, SeqCst);
        let next = session.append(None, note("b")).unwrap();
        assert_eq!(next.unsaved.map(|p| p.events), Some(2), "not tried again yet");
        let tried = session.inner.shared.lock().tried.unwrap();
        session.inner.shared.lock().tried = tried.checked_sub(RETRY_AFTER);
        assert_eq!(session.append(None, note("c")).unwrap().unsaved, None);
    }

    /// STATE-009: a disk that doesn't confirm is never reported as a success.
    #[test]
    fn a_failed_sync_is_reported_and_written_again() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths(dir.path());
        let faults = faults::current();
        let session = SessionWriter::create(paths.clone(), Header::unknown(paths.id()), None).unwrap();
        assert_eq!(session.append(None, note("a")).unwrap().unsaved, None);
        session.sync().unwrap();
        faults.sync_fails.store(true, SeqCst);
        let _ = session.append(None, note("b")).unwrap();
        let error = session.sync().unwrap_err().to_string();
        assert!(error.contains("disk error"), "{error}");
        assert!(session.unsaved().is_some());
        faults.sync_fails.store(false, SeqCst);
        session.sync().unwrap();
        assert_eq!(session.unsaved(), None);
        drop(session);
        assert_eq!(numbers(&paths), [1, 2]);
    }

    /// STATE-016.
    #[test]
    fn the_last_number_is_an_error_not_a_wrap() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths(dir.path());
        let session = SessionWriter::create(paths.clone(), Header::unknown(paths.id()), None).unwrap();
        let _ = session.append(None, note("a")).unwrap();
        session.inner.shared.lock().last_seq = u64::MAX - 1;
        assert_eq!(session.append(None, note("b")).unwrap().event.seq, u64::MAX);
        assert!(matches!(session.append(None, note("c")), Err(StoreError::Full)));
        drop(session);
        assert_eq!(SessionReader::open(paths).unwrap().last_seq(), u64::MAX);
    }

    /// STATE-043, STATE-161: time never runs backwards inside a session.
    #[test]
    fn a_clock_set_back_does_not_reorder_events() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths(dir.path());
        let session = SessionWriter::create(paths.clone(), Header::unknown(paths.id()), None).unwrap();
        let ahead = fsio::now_ms() + 86_400_000;
        session.inner.shared.lock().last_at = ahead;
        assert_eq!(session.append(None, note("a")).unwrap().event.at, ahead);
        drop(session);
        let session = SessionWriter::resume(paths, None).unwrap();
        assert_eq!(session.append(None, note("b")).unwrap().event.at, ahead);
    }

    #[test]
    fn what_is_not_urgent_reaches_the_disk_within_a_second() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths(dir.path());
        let session = SessionWriter::create(paths.clone(), Header::unknown(paths.id()), None).unwrap();
        let _ = session.append(None, note("a")).unwrap();
        let shared = &session.inner.shared;
        let mut state = shared.lock();
        assert!(state.sync_at.is_some_and(|at| at > Instant::now()), "it waits for company");
        while state.synced_end < state.end {
            let (next, late) = shared.synced.wait_timeout(state, Duration::from_secs(10)).unwrap();
            assert!(!late.timed_out());
            state = next;
        }
    }
}
