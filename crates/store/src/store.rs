//! All sessions of this person.

use std::{
    collections::HashSet,
    fs,
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::SeqCst},
    },
    time::{Duration, Instant, UNIX_EPOCH},
};

use crate::{
    ChangeJournal, ChangeLimits, ExportOptions, ForkPoint, IndexState, ListQuery, NewSession, Page, Project,
    ProjectId, Result, SearchHit, SearchQuery, SessionId, SessionReader, SessionSummary, SessionWriter,
    StoreError,
    changes::belongs::{Histories, History, Root},
    export, fsio,
    index::Index,
    meta, project,
    session::{self, Builder, Header, Imported, Lock, Origin, Paths},
};

/// How long a search waits for another program that reads all sessions for the first time.
const LONGEST_READING: Duration = Duration::from_secs(60);

/// All sessions of this person. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Store {
    data: PathBuf,
    index: Arc<Index>,
    /// A thread of ours makes the index right now.
    building: Arc<AtomicBool>,
}

impl Store {
    /// `data` is the data folder of the program. Makes nothing until there is something to
    /// save, and works read-only when the disk doesn't take writes.
    pub fn open(data: impl Into<PathBuf>) -> Result<Self> {
        let data = data.into();
        let index = Arc::new(Index::new(data.join("sessions")));
        Ok(Self { data, index, building: Arc::default() })
    }

    /// The data folder.
    pub fn data(&self) -> &Path {
        &self.data
    }

    pub(crate) fn sessions(&self) -> PathBuf {
        self.data.join("sessions")
    }

    /// Choose the place of a new session.
    pub(crate) fn place(&self, new: NewSession) -> Result<(Paths, Header)> {
        let project = self.project(&new.cwd)?;
        let id = match new.id {
            Some(id) if self.locate(&id).is_ok() => return Err(StoreError::SessionExists(id.to_string())),
            Some(id) => id,
            None => SessionId::new().map_err(StoreError::io(&self.data))?,
        };
        let now = fsio::now_ms();
        let header = Header {
            title: new.title.map(|t| meta::one_line(&t)).filter(|t| !t.is_empty()),
            cwd: project.path.to_string_lossy().into_owned(),
            created_at: now,
            order: self.index.next_order(),
            ..Header::unknown(&id)
        };
        // Without a disk the session lives in memory, and the project is remembered later.
        match project::remember(&self.sessions(), &project) {
            Err(e) if !matches!(e, StoreError::Io { .. }) => return Err(e),
            _ => {}
        }
        Ok((Paths::new(self.sessions().join(project.id.as_str()), id), header))
    }

    /// The files of a session, in whatever project it is.
    fn locate(&self, id: &SessionId) -> Result<Paths> {
        let place = |project: &ProjectId| Paths::new(self.sessions().join(project.as_str()), id.clone());
        // The index knows where to look first, and is not believed without looking.
        let first = self.index.project_of(id).map(|project| place(&project));
        first
            .into_iter()
            .chain(project::folders(&self.sessions()).iter().map(place))
            .find(|paths| fs::symlink_metadata(paths.log()).is_ok_and(|meta| meta.is_file()))
            .ok_or_else(|| StoreError::NoSuchSession(id.to_string()))
    }

    /// The copies that were made of a session, the last used first.
    pub fn forks(&self, id: &SessionId) -> Result<Vec<Fork>> {
        let query = ListQuery { forked_from: Some(id.clone()), limit: 200, ..ListQuery::default() };
        let forks = self.list(&query)?.sessions.into_iter().map(|session| {
            let origin = self.read(&session.id).ok().and_then(|reader| reader.header().forked_from.clone());
            Fork { at: origin.map_or(0, |origin| origin.seq), session }
        });
        Ok(forks.collect())
    }

    /// One session as lists show it.
    pub fn summary(&self, id: &SessionId) -> Result<SessionSummary> {
        self.index.summary(&self.locate(id)?).ok_or_else(|| StoreError::NoSuchSession(id.to_string()))
    }

    fn change(&self, id: &SessionId, change: impl FnOnce(&mut meta::Meta)) -> Result<()> {
        let paths = self.locate(id)?;
        meta::change(&paths, change)?;
        // A deleted session has to be gone from the search now, so this failure counts.
        match self.index.update(&paths) {
            Err(e) if self.index.state() != IndexState::Unavailable => Err(e),
            _ => Ok(()),
        }
    }

    /// The project of a folder: the folder itself, never one with the same name elsewhere.
    pub fn project(&self, folder: &Path) -> Result<Project> {
        project::find(&self.sessions(), folder)
    }

    /// The person says that `old` is now this folder.
    pub fn adopt(&self, old: &ProjectId, folder: &Path) -> Result<Project> {
        project::adopt(&self.sessions(), old, folder)
    }

    /// The folder a project was in when it was last used, which may be gone.
    pub fn project_path(&self, project: &ProjectId) -> Option<PathBuf> {
        project::path_of(&self.sessions(), project)
    }

    /// Start a session. Nothing is on the disk before its first event.
    pub fn create(&self, new: NewSession) -> Result<SessionWriter> {
        let (paths, header) = self.place(new)?;
        SessionWriter::create(paths, header, Some(Arc::clone(&self.index)))
    }

    /// Go on with a session. [`StoreError::InUse`] when another program has it open.
    pub fn resume(&self, id: &SessionId) -> Result<SessionWriter> {
        let paths = self.locate(id)?;
        if meta::read(&paths).deleted_at.is_some() {
            return Err(StoreError::Deleted(id.to_string()));
        }
        self.resume_at(paths)
    }

    /// A session that was brought in from the same place, when that hasn't changed since.
    pub(crate) fn imported_before(&self, from: &Imported) -> Option<SessionId> {
        self.index.imported(from).filter(|id| self.locate(id).is_ok())
    }

    pub(crate) fn resume_at(&self, paths: Paths) -> Result<SessionWriter> {
        SessionWriter::resume(paths, Some(Arc::clone(&self.index)))
    }

    /// Read a session without taking it.
    pub fn read(&self, id: &SessionId) -> Result<SessionReader> {
        SessionReader::open(self.locate(id)?)
    }

    /// The session of this project that was used last, for `--continue`. When that one can't be read now it is given
    /// all the same, [and says so](SessionSummary::is_unread): an earlier one in its place would be wrong.
    pub fn latest(&self, project: &ProjectId) -> Result<Option<SessionSummary>> {
        let query = ListQuery { project: Some(project.clone()), limit: 1, ..ListQuery::default() };
        let mut page = self.list(&query)?;
        if !page.is_whole {
            // What the index knows of it may be old. Its file has the time.
            page = self.index.list_files(&query, 1)?;
        }
        Ok(page.sessions.pop())
    }

    /// The same by the files alone, for numbers that have to be right. The index may lack a session,
    /// or know only its beginning, when a program was killed or another one was busy with it.
    pub fn latest_file(&self, project: &ProjectId) -> Option<SessionSummary> {
        let mut query = ListQuery { project: Some(project.clone()), ..ListQuery::default() };
        loop {
            let mut page = self.index.list_files(&query, 1).ok()?;
            let last = page.sessions.pop()?;
            // A list names one that can't be read. Its numbers are not zero but unknown.
            if !last.is_unread() {
                return Some(last);
            }
            query.after = Some(page.next?);
        }
    }

    /// Every session whose file changed since then, the archived and deleted ones too. By the files
    /// alone, like [`latest_file`](Self::latest_file). What can't be read is an error in its place:
    /// a session, or a folder with who knows how many.
    pub fn changed_since(
        &self,
        since: u64,
    ) -> Result<impl Iterator<Item = Result<(ProjectId, SessionReader)>>> {
        let sessions = self.sessions();
        entries(&sessions)?;
        // A disk may keep a time in steps of two seconds, and only whole files are left out here.
        let since = UNIX_EPOCH + Duration::from_millis(since.saturating_sub(60_000));
        let files = project::folders(&sessions).into_iter().flat_map(move |project| {
            let folder = sessions.join(project.as_str());
            let (names, unread) = match entries(&folder) {
                Ok(names) => (names, None),
                Err(error) => (Vec::new(), Some(Err(error))),
            };
            let ids = names.into_iter().filter_map(move |entry| {
                let id: SessionId = entry.file_name().to_str()?.strip_suffix(".jsonl")?.parse().ok()?;
                let changed = fsio::metadata_now(&entry).and_then(|meta| meta.modified());
                let wanted = changed.map_or(true, |changed| changed >= since);
                wanted.then(|| Ok((project.clone(), Paths::new(folder.clone(), id))))
            });
            ids.chain(unread)
        });
        // Somebody may have copied a whole folder. That is still one session.
        let mut seen = HashSet::new();
        Ok(files.filter_map(move |file| {
            let read = file.and_then(|(project, paths)| Ok((project, SessionReader::open(paths)?)));
            match &read {
                Ok((_, reader)) if !seen.insert(reader.id().clone()) => None,
                _ => Some(read),
            }
        }))
    }

    /// Find a session by its id, the beginning of its id, its name, or the path of its file.
    ///
    /// A name is looked for in `project` first, then everywhere.
    pub fn find(&self, text: &str, project: Option<&ProjectId>) -> Result<SessionId> {
        let text = text.trim();
        let path = Path::new(text);
        if path.extension().is_some_and(|e| e == "jsonl") {
            let id: SessionId = path.file_stem().unwrap_or_default().to_string_lossy().parse()?;
            let here = self.locate(&id)?.log();
            let same =
                path.components().count() == 1 || project::real(path).ok() == project::real(&here).ok();
            return if same { Ok(id) } else { Err(StoreError::NotASession(path.into())) };
        }
        if let Ok(id) = text.parse::<SessionId>()
            && self.locate(&id).is_ok()
        {
            return Ok(id);
        }
        let by_id =
            |s: &SessionSummary| text.len() >= 4 && s.id.as_str().starts_with(&text.to_ascii_lowercase());
        let by_name = |s: &SessionSummary| s.named && s.title.to_lowercase() == text.to_lowercase();
        for project in project.map(Some).into_iter().chain([None]) {
            if project.is_none() {
                // With an index that can't be written now, what it knows has to do.
                let _ = self.refresh_index();
            }
            let mut found = Vec::new();
            for archived in [false, true] {
                let mut query =
                    ListQuery { project: project.cloned(), archived, limit: 1000, ..ListQuery::default() };
                loop {
                    let page = self.list(&query)?;
                    found.extend(page.sessions.into_iter().filter(|s| by_id(s) || by_name(s)).map(|s| s.id));
                    query.after = page.next;
                    if query.after.is_none() {
                        break;
                    }
                }
            }
            match found.len() {
                0 => {}
                1 => return Ok(found.swap_remove(0)),
                _ => return Err(StoreError::AmbiguousName(text.into())),
            }
        }
        Err(StoreError::NoSuchSession(text.into()))
    }

    /// What a copy of this session is called: `the refund bug (fork)`, or `(fork 2)` when there is one.
    pub fn name_of_copy(&self, id: &SessionId) -> Result<String> {
        const LONGEST: usize = 60;
        let title = self.summary(id)?.title;
        let is_number = |text: &str| text.chars().all(|c| c.is_ascii_digit() || c == ' ');
        let first = title
            .rsplit_once(" (fork")
            .filter(|(_, rest)| rest.strip_suffix(')').is_some_and(is_number))
            .map_or(title.as_str(), |(first, _)| first);
        let mut name: String = first.chars().take(LONGEST).collect();
        if name.len() < first.len() {
            name.push('…');
        }
        let taken = |name: &str| {
            let query = ListQuery { title: Some(name.to_owned()), ..ListQuery::default() };
            self.list(&query).is_ok_and(|page| page.sessions.iter().any(|one| one.title == name))
        };
        let numbered = |number: u32| match number {
            1 => format!("{name} (fork)"),
            _ => format!("{name} (fork {number})"),
        };
        Ok((1..100).map(numbered).find(|name| !taken(name)).unwrap_or_else(|| numbered(1)))
    }

    /// Copy a session up to a point into a new one, which this program then holds. Works
    /// while another program writes the original, and never changes it.
    pub fn fork(&self, id: &SessionId, at: ForkPoint, new: NewSession) -> Result<SessionWriter> {
        let from = self.locate(id)?;
        let reader = SessionReader::open(from.clone())?;
        let count = match at {
            ForkPoint::End => reader.len(),
            ForkPoint::Before(event) => {
                let last = reader.last_seq();
                reader.position(event).ok_or(StoreError::NoSuchEvent { event, last })?
            }
        };
        let (to, mut header) = self.place(new)?;
        let seq = count.checked_sub(1).and_then(|last| reader.seq(last)).unwrap_or(0);
        header.forked_from = Some(Origin { id: id.clone(), seq });
        fsio::private_dir(to.dir()).map_err(StoreError::io(to.dir()))?;
        // Two copies can be made under one id at the same moment. The second finds the first one here.
        let taken = || StoreError::SessionExists(to.id().to_string());
        let lock = Lock::take(&to.lock()).map_err(|error| match error {
            StoreError::InUse { .. } => taken(),
            error => error,
        })?;
        if to.log().exists() {
            return Err(taken());
        }
        copy_long_texts(&from, &to)?;
        copy_events(&from, &reader, count, &header, &to)?;
        SessionWriter::resume_locked(to, Ok(lock), Some(Arc::clone(&self.index)))
    }

    /// Give a session a name of up to 200 characters. An empty one takes the name away.
    /// Works while another program has the session open.
    pub fn rename(&self, id: &SessionId, title: &str) -> Result<()> {
        let title = Some(meta::one_line(title)).filter(|t| !t.is_empty());
        self.change(id, |meta| meta.title = title)
    }

    /// Replace the tags of a session.
    pub fn set_tags(&self, id: &SessionId, tags: &[String]) -> Result<()> {
        let mut clean: Vec<String> = Vec::new();
        for tag in tags.iter().map(|t| meta::one_line(t)) {
            if !tag.is_empty() && !clean.contains(&tag) {
                clean.push(tag);
            }
        }
        self.change(id, |meta| meta.tags = clean)
    }

    /// Leave a session out of lists, or bring it back into them.
    pub fn set_archived(&self, id: &SessionId, archived: bool) -> Result<()> {
        self.change(id, |meta| meta.archived = archived)
    }

    /// Take a session out of lists and search now, and remove its files after 30 days.
    pub fn delete(&self, id: &SessionId) -> Result<()> {
        self.change(id, |meta| meta.deleted_at = meta.deleted_at.or(Some(fsio::now_ms())))
    }

    /// Every folder that has sessions, with the place it was in when it was last used.
    pub fn projects(&self) -> Vec<(ProjectId, PathBuf)> {
        let all = project::folders(&self.sessions()).into_iter();
        all.filter_map(|id| Some((id.clone(), self.project_path(&id)?))).collect()
    }

    /// The sessions of a project, the archived and deleted ones too, by their files.
    pub fn sessions_of(&self, project: &ProjectId) -> Vec<SessionId> {
        let entries = fs::read_dir(self.sessions().join(project.as_str())).into_iter().flatten().flatten();
        let names = entries.filter_map(|entry| entry.file_name().into_string().ok());
        names.filter_map(|name| name.strip_suffix(".jsonl")?.parse().ok()).collect()
    }

    /// The folders that sessions of a project have made outside of it, whatever is there now.
    pub fn made_by(&self, project: &ProjectId) -> Vec<PathBuf> {
        let dir = self.sessions().join(project.as_str());
        let metas = self.sessions_of(project).into_iter().map(|id| meta::read(&Paths::new(dir.clone(), id)));
        metas.flat_map(|meta| meta.made_folders).map(|made| made.path).collect()
    }

    /// The folders that hold something of a project now: its sessions, and what undo knows.
    pub fn files_of(&self, project: &ProjectId) -> Vec<PathBuf> {
        self.folders_of(project).into_iter().filter(|folder| folder.exists()).collect()
    }

    fn folders_of(&self, project: &ProjectId) -> Vec<PathBuf> {
        let changes = self.data.join("changes");
        let mut all = vec![self.sessions().join(project.as_str()), changes.join(project.as_str())];
        // `app-3f9a2c1b.2` is of another folder that was in the same place.
        let more = format!("{}.", project.as_str());
        let others = fs::read_dir(changes).into_iter().flatten().flatten().map(|entry| entry.path());
        let is_more = |path: &PathBuf| {
            path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with(&more))
        };
        all.extend(others.filter(is_more));
        all
    }

    /// Remove every session of a project and what undo knows about it, now and for good. A session
    /// that is open somewhere stops it before anything is removed.
    pub fn erase_project(&self, project: &ProjectId) -> Result<()> {
        let all = self.sessions_of(project);
        for id in &all {
            drop(Lock::take_after_a_moment(&self.locate(id)?.lock())?);
        }
        for id in &all {
            self.erase(id)?;
        }
        for folder in self.folders_of(project) {
            match fs::remove_dir_all(&folder) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(StoreError::io(folder)(e)),
                _ => {}
            }
        }
        Ok(())
    }

    /// Bring a deleted session back.
    pub fn undelete(&self, id: &SessionId) -> Result<()> {
        self.change(id, |meta| meta.deleted_at = None)
    }

    /// Remove a session's files now. There is no way back.
    pub fn erase(&self, id: &SessionId) -> Result<()> {
        let paths = self.locate(id)?;
        let _ours = Lock::take_after_a_moment(&paths.lock())?;
        session::remove(&paths, Some(&self.index))?;
        // Left by a program that was killed or ended too quickly. It names the project.
        let _ = fs::remove_dir_all(self.register().join(id.as_str()));
        // An open file can't be removed on Windows; `clean` takes the empty lock later.
        let _ = fs::remove_file(paths.lock());
        Ok(())
    }

    /// Remove what is past its time. Run it in the background after the first frame. Does
    /// nothing when the clock has jumped since the last time.
    pub fn clean(&self, rules: &CleanRules) -> Result<CleanReport> {
        let mut report = CleanReport::default();
        let now = fsio::now_ms();
        if !rules.dry_run && self.clock_jumped(now) {
            return Ok(report);
        }
        for project in project::folders(&self.sessions()) {
            let dir = self.sessions().join(project.as_str());
            for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
                let Ok(name) = entry.file_name().into_string() else { continue };
                let modified = fsio::metadata_now(&entry).and_then(|meta| meta.modified()).ok();
                let age = modified.and_then(|t| t.elapsed().ok()).unwrap_or_default();
                let Some(id) = name.strip_suffix(".jsonl").and_then(|id| id.parse::<SessionId>().ok()) else {
                    let old = age > Duration::from_secs(24 * 60 * 60);
                    if !rules.dry_run && old && self.is_left_over(&dir, &name) {
                        let _ = fs::remove_file(entry.path()).or_else(|_| fs::remove_dir_all(entry.path()));
                    }
                    continue;
                };
                let paths = Paths::new(dir.clone(), id.clone());
                let deleted =
                    meta::read(&paths).deleted_at.map(|at| Duration::from_millis(now.saturating_sub(at)));
                if deleted.is_some_and(|since| since > rules.keep_deleted) {
                    let bytes = paths.size();
                    // One that is open somewhere stays until next time.
                    if rules.dry_run || self.erase(&id).is_ok() {
                        report.erased.push(id);
                        report.bytes += bytes;
                    }
                } else if deleted.is_none() && rules.delete_unused_after.is_some_and(|limit| age > limit) {
                    if !rules.dry_run {
                        self.delete(&id)?;
                    }
                    report.deleted.push(id);
                }
            }
        }
        report.erased.sort();
        report.deleted.sort();
        Ok(report)
    }

    /// Whether more time seems to have passed since the last cleaning than is believable, or
    /// less than none. A clock that is wrong by a year must not delete anything. After a long
    /// holiday this only puts it off until the next time.
    fn clock_jumped(&self, now: u64) -> bool {
        const BELIEVABLE: u64 = 14 * 24 * 60 * 60 * 1000;
        let path = self.sessions().join(".cleaned");
        let last = fs::read_to_string(&path).ok().and_then(|text| text.trim().parse::<u64>().ok());
        // Not being able to write it down is no reason not to clean.
        let _ = fsio::replace(&path, now.to_string().as_bytes());
        last.is_some_and(|last| now < last || now - last > BELIEVABLE)
    }

    /// Whether a file is what a crash left of a session that is gone.
    fn is_left_over(&self, dir: &Path, name: &str) -> bool {
        if name.starts_with('.') {
            return name.ends_with(".tmp");
        }
        let Some((id, ending)) = name.split_once('.') else { return false };
        let Ok(id) = id.parse::<SessionId>() else { return false };
        ["meta.json", "big", "idx", "lock", "out"].contains(&ending)
            && !Paths::new(dir.into(), id.clone()).log().exists()
            && (ending != "out" || !self.index.has_forks(&id))
    }

    pub fn list(&self, query: &ListQuery) -> Result<Page> {
        self.build_index_if_missing();
        self.index.list(query)
    }

    /// Sessions with these words in a title, a prompt or an answer, newest match first. The first
    /// search of all waits until every session was read: to find nothing before that would be a lie.
    pub fn search(&self, query: &SearchQuery) -> Result<Vec<SearchHit>> {
        let start = Instant::now();
        while matches!(self.index.state(), IndexState::Building { .. }) {
            // It returns at once when another program does the reading.
            if self.index.refresh().is_err() || start.elapsed() > LONGEST_READING {
                break;
            }
            if matches!(self.index.state(), IndexState::Building { .. }) {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        self.index.search(query)
    }

    /// Lists work without waiting for it.
    fn build_index_if_missing(&self) {
        let missing = matches!(self.index.state(), IndexState::Building { .. });
        if !missing || self.building.swap(true, SeqCst) {
            return;
        }
        let (index, building) = (Arc::clone(&self.index), Arc::clone(&self.building));
        let build = move || {
            // It is tried again with the next list.
            let _ = index.refresh();
            building.store(false, SeqCst);
        };
        if std::thread::Builder::new().name("session-index".into()).spawn(build).is_err() {
            self.building.store(false, SeqCst);
        }
    }

    /// Bring the index up to date with the files, or make it again. Run it in the
    /// background after the first frame; lists work meanwhile.
    pub fn refresh_index(&self) -> Result<()> {
        self.index.refresh()
    }

    pub fn index_state(&self) -> IndexState {
        self.index.state()
    }

    /// Write a session as Markdown or JSON.
    pub fn export(&self, id: &SessionId, options: &ExportOptions, to: &mut dyn Write) -> Result<()> {
        let paths = self.locate(id)?;
        export::write(&SessionReader::open(paths.clone())?, &meta::read(&paths), options, to)
    }

    /// The same, into a new file. Never overwrites one, and leaves no half file behind.
    pub fn export_to(&self, id: &SessionId, options: &ExportOptions, path: &Path) -> Result<()> {
        let failed = |e: io::Error| StoreError::io(path)(e);
        // A link in its place counts as a file that exists.
        if fs::symlink_metadata(path).is_ok() {
            return Err(failed(io::ErrorKind::AlreadyExists.into()));
        }
        // Written among our own files first, where no command can put another folder in its way.
        let temporary =
            self.sessions().join(format!(".export-{}", fsio::hex(&fsio::random::<8>().map_err(failed)?)));
        let write = || {
            let file = fsio::private_file().write(true).create_new(true).open(&temporary).map_err(failed)?;
            let mut file = io::BufWriter::new(file);
            self.export(id, options, &mut file)?;
            file.flush().map_err(failed)?;
            drop(file);
            crate::changes::put_new_file(path, &temporary).map_err(failed)
        };
        let done = write();
        let _ = fs::remove_file(&temporary);
        done
    }

    /// Bring in a JSON export, made here or on another machine, as a new session.
    pub fn import_export(&self, path: &Path, new: NewSession) -> Result<SessionWriter> {
        let builder = export::read(path, |about| {
            let title = new.title.clone().or(about.title);
            let (paths, mut header) = self.place(NewSession { title, ..new })?;
            header.imported_from =
                Some(Imported { agent: "blinkcode".into(), id: about.id, used_at: about.created_at });
            Builder::new(paths, &header)
        })?;
        self.resume_at(builder.finish()?)
    }

    /// The journal for the files of this session. `roots` are the folders it may write in:
    /// the project first, then folders the person added. Finishes or takes back what a crash
    /// interrupted.
    pub fn journal(
        &self,
        session: &SessionWriter,
        roots: Vec<PathBuf>,
        mut limits: ChangeLimits,
    ) -> Result<ChangeJournal> {
        limits.own.push(self.data.clone());
        let first = roots.first().ok_or_else(|| StoreError::Changes("no project folder".into()))?;
        let real = project::real(first).map_err(StoreError::io(first))?;
        let usual = session.paths().dir().file_name().unwrap_or_default().to_string_lossy().into_owned();
        let histories = Histories {
            all: &self.data.join("changes"),
            root: &Root::new(real.clone()),
            was_here: &|name| project::was_at(&self.sessions(), name, &real),
        };
        let here = || {
            let project = self.project(&real)?;
            // So that the history is found with its project, also when no session ever begins here.
            project::remember(&self.sessions(), &project)?;
            Ok(project.id.as_str().to_owned())
        };
        let (db, elsewhere) = histories.of(session.id().as_str(), &usual, here)?;
        let store = self.clone();
        let is_open = move |id: &str| {
            let paths = id.parse().ok().and_then(|id| store.locate(&id).ok());
            paths.is_some_and(|paths| Lock::is_held(&paths.lock()))
        };
        let history = History { db, elsewhere, is_open: Box::new(is_open) };
        ChangeJournal::open(history, session.clone(), roots, limits)
    }

    /// Forget changes past their limits, and those of sessions that are gone. Returns the
    /// bytes that are free now. Run it in the background.
    pub fn clean_changes(&self, journal: &ChangeJournal) -> Result<u64> {
        journal.clean(&|id| id.parse().is_ok_and(|id| self.locate(&id).is_ok()))
    }
}

fn entries(folder: &Path) -> Result<Vec<fs::DirEntry>> {
    fsio::entries(folder).map_err(StoreError::io(folder))
}

fn copy_long_texts(from: &Paths, to: &Paths) -> Result<()> {
    let path = from.pack();
    let source = match fsio::open_ours(&path, fsio::private_file().read(true)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        other => other.map_err(StoreError::io(&path))?,
    };
    drop(source);
    // Shares the space on disks that can (APFS, Btrfs, XFS, ReFS).
    fs::copy(&path, to.pack()).map_err(StoreError::io(to.pack()))?;
    Ok(())
}

/// Copy the first `count` events byte for byte, behind a header of their own.
fn copy_events(
    from: &Paths,
    reader: &SessionReader,
    count: usize,
    header: &Header,
    to: &Paths,
) -> Result<()> {
    let path = to.log();
    let (start, end) = reader.bytes_of(count);
    let copy = |temporary: &Path| {
        let mut source = fsio::open_ours(&from.log(), fsio::private_file().read(true))?;
        source.seek(io::SeekFrom::Start(start))?;
        let mut file = fsio::private_file().write(true).create_new(true).open(temporary)?;
        file.write_all(&serde_json::to_vec(header)?)?;
        file.write_all(b"\n")?;
        if io::copy(&mut source.take(end - start), &mut file)? < end - start {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        file.sync_all()?;
        fs::rename(temporary, &path)
    };
    let temporary = fsio::temporary_beside(&path).map_err(StoreError::io(&path))?;
    copy(&temporary).map_err(|e| {
        let _ = fs::remove_file(&temporary);
        let _ = fs::remove_file(to.pack());
        StoreError::io(&path)(e)
    })?;
    fsio::sync_dir(&path);
    Ok(())
}

/// A copy of a session.
#[derive(Debug, Clone, PartialEq)]
pub struct Fork {
    pub session: SessionSummary,
    /// The last event of the original that it has.
    pub at: u64,
}

#[derive(Debug, Clone)]
pub struct CleanRules {
    /// How long a deleted session can be brought back.
    pub keep_deleted: Duration,
    /// Delete sessions nobody used for this long. `None`, the default, keeps them all.
    pub delete_unused_after: Option<Duration>,
    /// Only say what would go.
    pub dry_run: bool,
}

impl Default for CleanRules {
    fn default() -> Self {
        Self {
            keep_deleted: Duration::from_secs(30 * 24 * 60 * 60),
            delete_unused_after: None,
            dry_run: false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CleanReport {
    /// Files removed for good.
    pub erased: Vec<SessionId>,
    /// Newly deleted because nobody used them; they can be brought back.
    pub deleted: Vec<SessionId>,
    pub bytes: u64,
}
