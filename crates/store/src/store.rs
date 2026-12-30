//! All sessions of this person.

use std::{
    fs,
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use crate::{
    ChangeJournal, ChangeLimits, ForkPoint, IndexState, ListQuery, NewSession, Page, Project, ProjectId,
    Result, SearchHit, SearchQuery, SessionId, SessionReader, SessionSummary, SessionWriter, StoreError,
    fsio, meta, project,
    session::{Header, Lock, Origin, Paths},
};

/// All sessions of this person. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Store {
    pub(crate) data: PathBuf,
}

impl Store {
    /// `data` is the data folder of the program. Makes nothing until there is something to
    /// save, and works read-only when the disk doesn't take writes.
    pub fn open(data: impl Into<PathBuf>) -> Result<Self> {
        Ok(Self { data: data.into() })
    }

    /// The data folder.
    pub fn data(&self) -> &Path {
        &self.data
    }

    fn sessions(&self) -> PathBuf {
        self.data.join("sessions")
    }

    /// Choose the place of a new session.
    fn place(&self, new: NewSession) -> Result<(Paths, Header)> {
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
            order: now,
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
        project::folders(&self.sessions())
            .into_iter()
            .map(|project| Paths::new(self.sessions().join(project.as_str()), id.clone()))
            .find(|paths| fs::symlink_metadata(paths.log()).is_ok_and(|meta| meta.is_file()))
            .ok_or_else(|| StoreError::NoSuchSession(id.to_string()))
    }

    fn change(&self, id: &SessionId, change: impl FnOnce(&mut meta::Meta)) -> Result<()> {
        meta::change(&self.locate(id)?, change).map(|_| ())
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
        SessionWriter::create(paths, header)
    }

    /// Go on with a session. [`StoreError::InUse`] when another program has it open.
    pub fn resume(&self, id: &SessionId) -> Result<SessionWriter> {
        let paths = self.locate(id)?;
        if meta::read(&paths).deleted_at.is_some() {
            return Err(StoreError::Deleted(id.to_string()));
        }
        SessionWriter::resume(paths)
    }

    /// Read a session without taking it.
    pub fn read(&self, id: &SessionId) -> Result<SessionReader> {
        SessionReader::open(self.locate(id)?)
    }

    /// The session of this project that was used last, for `--continue`.
    pub fn latest(&self, _project: &ProjectId) -> Result<Option<SessionSummary>> {
        Err(StoreError::Unfinished("lists"))
    }

    /// Find a session by its id, the beginning of its id, its name, or the path of its file.
    pub fn find(&self, _text: &str, _project: Option<&ProjectId>) -> Result<SessionId> {
        Err(StoreError::Unfinished("lists"))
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
        copy_long_texts(&from, &to)?;
        copy_events(&from, &reader, count, &header, &to)?;
        SessionWriter::resume(to)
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

    /// Bring a deleted session back.
    pub fn undelete(&self, id: &SessionId) -> Result<()> {
        self.change(id, |meta| meta.deleted_at = None)
    }

    /// Remove a session's files now. There is no way back.
    pub fn erase(&self, id: &SessionId) -> Result<()> {
        let paths = self.locate(id)?;
        let _ours = Lock::take(&paths.lock())?;
        // The session itself first: what a crash leaves behind then is no session any more.
        let gone = |path: PathBuf, result: io::Result<()>| match result {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(StoreError::io(path)(e)),
            _ => Ok(()),
        };
        for path in [paths.log(), paths.meta(), paths.pack(), paths.offsets()] {
            gone(path.clone(), fs::remove_file(&path))?;
        }
        gone(paths.outputs(), fs::remove_dir_all(paths.outputs()))?;
        // An open file can't be removed on Windows; `clean` takes the empty lock later.
        let _ = fs::remove_file(paths.lock());
        Ok(())
    }

    /// Remove what is past its time. Run it in the background after the first frame.
    pub fn clean(&self, _rules: &CleanRules) -> Result<CleanReport> {
        Err(StoreError::Unfinished("cleaning"))
    }

    pub fn list(&self, _query: &ListQuery) -> Result<Page> {
        Err(StoreError::Unfinished("lists"))
    }

    /// Sessions with these words in a title, a prompt or an answer, newest match first.
    pub fn search(&self, _query: &SearchQuery) -> Result<Vec<SearchHit>> {
        Err(StoreError::Unfinished("search"))
    }

    /// Bring the index up to date with the files, or make it again. Run it in the
    /// background after the first frame; lists and search work meanwhile.
    pub fn refresh_index(&self) -> Result<()> {
        Err(StoreError::Unfinished("the index"))
    }

    pub fn index_state(&self) -> IndexState {
        IndexState::Unavailable
    }

    /// Write a session as Markdown or JSON.
    pub fn export(&self, _id: &SessionId, _options: &ExportOptions, _to: &mut dyn Write) -> Result<()> {
        Err(StoreError::Unfinished("exporting"))
    }

    /// The same, into a new file. Never overwrites one, and leaves no half file behind.
    pub fn export_to(&self, _id: &SessionId, _options: &ExportOptions, _path: &Path) -> Result<()> {
        Err(StoreError::Unfinished("exporting"))
    }

    /// Bring in a JSON export, made here or on another machine, as a new session.
    pub fn import_export(&self, _path: &Path, _new: NewSession) -> Result<SessionWriter> {
        Err(StoreError::Unfinished("importing"))
    }

    /// The journal for the files of this session. `roots` are the folders it may write in:
    /// the project first, then folders the person added. Finishes or takes back what a crash
    /// interrupted.
    pub fn journal(
        &self,
        session: &SessionWriter,
        roots: Vec<PathBuf>,
        limits: ChangeLimits,
    ) -> Result<ChangeJournal> {
        let project = session.paths().dir().file_name().unwrap_or_default();
        ChangeJournal::open(self.data.join("changes").join(project), session.clone(), roots, limits)
    }

    /// Forget changes past their limits, and those of sessions that are gone. Returns the
    /// bytes that are free now. Run it in the background.
    pub fn clean_changes(&self, journal: &ChangeJournal) -> Result<u64> {
        journal.clean(&|id| id.parse().is_ok_and(|id| self.locate(&id).is_ok()))
    }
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ExportFormat {
    #[default]
    Markdown,
    /// Every event, complete. [`Store::import_export`] reads it.
    Json,
}

#[derive(Debug, Clone, Default)]
pub struct ExportOptions {
    pub format: ExportFormat,
    /// Leave out what was said, read and written; keep the shape, tools, times and cost.
    pub without_content: bool,
    /// Put the model's thinking into Markdown. JSON always has it.
    pub reasoning: bool,
}
