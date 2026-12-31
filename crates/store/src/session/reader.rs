use std::{
    collections::{HashMap, hash_map},
    fs::File,
    ops::Range,
    path::{Path, PathBuf},
};

use blinkcode_protocol::{EventBody, SwarmStep, ToolCall};

use super::{
    EventKind, Header, LongText, Prompt, Record, RecordBody, Recovery, Replay, SessionId, line, line::Entry,
    log, pack, replay, said_by_person,
};
use crate::{Result, StoreError, fsio};

/// The files of one session.
#[derive(Debug, Clone)]
pub(crate) struct Paths {
    dir: PathBuf,
    id: SessionId,
}

impl Paths {
    pub fn new(dir: PathBuf, id: SessionId) -> Self {
        Self { dir, id }
    }

    pub fn id(&self) -> &SessionId {
        &self.id
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn file(&self, ending: &str) -> PathBuf {
        self.dir.join(format!("{}.{ending}", self.id))
    }

    pub fn log(&self) -> PathBuf {
        self.file("jsonl")
    }

    pub fn meta(&self) -> PathBuf {
        self.file("meta.json")
    }

    pub fn pack(&self) -> PathBuf {
        self.file("big")
    }

    pub fn offsets(&self) -> PathBuf {
        self.file("idx")
    }

    pub fn lock(&self) -> PathBuf {
        self.file("lock")
    }

    /// Bytes of all files of the session.
    pub fn size(&self) -> u64 {
        let outputs =
            std::fs::read_dir(self.outputs()).into_iter().flatten().flatten().map(|entry| entry.path());
        let files = [self.log(), self.meta(), self.pack(), self.offsets()].into_iter().chain(outputs);
        files.filter_map(|path| std::fs::metadata(path).ok()).map(|meta| meta.len()).sum()
    }

    pub fn outputs(&self) -> PathBuf {
        self.file("out")
    }

    /// Where a text is that left the conversation.
    pub fn kept_text(&self, text: &str) -> PathBuf {
        let name = &blake3::hash(text.as_bytes()).to_hex()[..16];
        self.outputs().join(format!("{name}.txt"))
    }
}

/// Reads one session. Opening it reads no events; each call reads what it returns.
///
/// Works while another program writes the session: [`refresh`](Self::refresh) picks up
/// what was added.
#[derive(Debug)]
pub struct SessionReader {
    paths: Paths,
    header: Header,
    file: Option<File>,
    pack: Option<File>,
    entries: Vec<Entry>,
    /// The numbers only ever go up, so an event can be found by halving.
    ordered: bool,
    /// Events the writer could not save yet. They come after `entries`.
    unsaved: Vec<Record>,
    recovery: Recovery,
    /// Where the first event starts.
    first: u64,
    end: u64,
    open_end: bool,
}

impl SessionReader {
    pub(crate) fn open(paths: Paths) -> Result<Self> {
        let path = paths.log();
        let file = match fsio::open_ours(&path, fsio::private_file().read(true)) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(StoreError::NoSuchSession(paths.id().to_string()));
            }
            Err(e) => return Err(StoreError::io(path)(e)),
        };
        let found = log::read_header(&file, &path)?;
        let intact = found.is_some();
        let (header, from) = found.unwrap_or_else(|| (Header::unknown(paths.id()), 0));
        let quick = || {
            let mut line = vec![0; from.checked_sub(1)? as usize];
            fsio::read_at(&file, &mut line, 0).ok()?;
            log::scan_with_index(&file, &paths.offsets(), &line, from)
        };
        let scan = match quick() {
            Some(scan) => scan,
            None => log::scan(&file, from).map_err(StoreError::io(&path))?,
        };
        if !intact && scan.entries.is_empty() && scan.end > 0 {
            return Err(StoreError::NotASession(path));
        }
        let pack = fsio::open_ours(&paths.pack(), fsio::private_file().read(true)).ok();
        let mut reader = Self {
            paths,
            header,
            file: Some(file),
            pack,
            entries: Vec::new(),
            ordered: true,
            unsaved: Vec::new(),
            recovery: Recovery::default(),
            first: from,
            end: from,
            open_end: false,
        };
        reader.take(scan);
        Ok(reader)
    }

    /// A session that has no file yet.
    pub(crate) fn kept_text(&self, text: &str) -> PathBuf {
        self.paths.kept_text(text)
    }

    pub(crate) fn empty(paths: Paths, header: Header) -> Self {
        Self {
            paths,
            header,
            file: None,
            pack: None,
            entries: Vec::new(),
            ordered: true,
            unsaved: Vec::new(),
            recovery: Recovery::default(),
            first: 0,
            end: 0,
            open_end: false,
        }
    }

    pub(crate) fn with_unsaved(mut self, mut unsaved: Vec<Record>) -> Self {
        // A write that was reported as failed may have reached the file all the same.
        let saved = self.entries.last().map_or(0, |e| e.seq);
        unsaved.retain(|record| record.seq > saved);
        self.unsaved = unsaved;
        self
    }

    fn take(&mut self, scan: log::Scan) {
        self.entries.extend(scan.entries);
        self.ordered = self.entries.is_sorted_by(|a, b| a.seq < b.seq);
        if !self.ordered {
            self.drop_repeats();
        }
        let mut broken = std::mem::take(&mut self.recovery.broken);
        // What was half a line at the end was read again now, and may be whole.
        broken.retain(|line| line.offset < self.end);
        self.end = scan.end;
        self.open_end = scan.open_end;
        broken.extend(scan.broken);
        self.recovery = log::recovery(&self.entries, broken);
    }

    /// A line that was written twice, because the first time was reported as failed, is one
    /// event. Two different events with one number are both kept.
    fn drop_repeats(&mut self) {
        let Some(file) = &self.file else { return };
        let read = |e: &Entry| {
            let mut line = vec![0; e.len as usize];
            fsio::read_at(file, &mut line, e.offset).ok().map(|()| line)
        };
        let mut first: HashMap<u64, Entry> = HashMap::new();
        self.entries.retain(|entry| match first.entry(entry.seq) {
            hash_map::Entry::Vacant(free) => {
                free.insert(*entry);
                true
            }
            hash_map::Entry::Occupied(known) => {
                known.get().len != entry.len || read(known.get()).is_none_or(|line| read(entry) != Some(line))
            }
        });
        self.ordered = self.entries.is_sorted_by(|a, b| a.seq < b.seq);
    }

    pub fn id(&self) -> &SessionId {
        self.paths.id()
    }

    /// The last event that was copied from another session. What it cost was counted there.
    pub fn copied(&self) -> u64 {
        self.header.copied()
    }

    /// Another program wrote it, and we took it over.
    pub fn is_imported(&self) -> bool {
        self.header().imported_from.is_some()
    }

    pub(crate) fn header(&self) -> &Header {
        &self.header
    }

    /// Where the good lines end, and whether something without a line break follows or ends
    /// them.
    pub(crate) fn end(&self) -> (u64, bool) {
        (self.end, self.open_end)
    }

    pub(crate) fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The first position that starts at or after this byte of the file.
    pub(crate) fn first_after(&self, offset: u64) -> usize {
        self.entries.partition_point(|entry| entry.offset < offset)
    }

    /// The number of the event at a position.
    pub(crate) fn seq(&self, position: usize) -> Option<u64> {
        match self.entries.get(position) {
            Some(entry) => Some(entry.seq),
            None => self.unsaved.get(position - self.entries.len()).map(|r| r.seq),
        }
    }

    /// The bytes of the first `count` events in the file.
    pub(crate) fn bytes_of(&self, count: usize) -> (u64, u64) {
        let last = count.min(self.entries.len()).checked_sub(1).map(|i| self.entries[i]);
        (self.first, last.map_or(self.first, |e| e.offset + u64::from(e.len)))
    }

    /// The first line as it is in the file, without the line break.
    pub(crate) fn header_line(&self) -> Option<Vec<u8>> {
        let mut line = vec![0; self.first.checked_sub(1)? as usize];
        fsio::read_at(self.file.as_ref()?, &mut line, 0).ok()?;
        Some(line)
    }

    /// How many events can be read. Positions run from 0 to this.
    pub fn len(&self) -> usize {
        self.entries.len() + self.unsaved.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The highest number of an event, or 0.
    pub fn last_seq(&self) -> u64 {
        let saved = self.entries.iter().map(|e| e.seq).max().unwrap_or(0);
        self.unsaved.last().map_or(saved, |r| r.seq.max(saved))
    }

    /// What was damaged, for a line to the person. Empty in a healthy session.
    pub fn recovery(&self) -> &Recovery {
        &self.recovery
    }

    /// What kind of event is at this position. Reads nothing from the disk.
    pub fn kind(&self, position: usize) -> Option<EventKind> {
        match self.entries.get(position) {
            Some(entry) => Some(entry.kind),
            None => self.unsaved.get(position - self.entries.len()).map(kind_of_record),
        }
    }

    /// Whether the event at this position belongs to a subagent.
    pub fn of_agent(&self, position: usize) -> bool {
        match self.entries.get(position) {
            Some(entry) => entry.of_agent,
            None => self.unsaved.get(position - self.entries.len()).is_some_and(|r| r.agent_id.is_some()),
        }
    }

    /// The position of an event, by its number. Reads nothing from the disk.
    pub fn position(&self, seq: u64) -> Option<usize> {
        let saved = if self.ordered {
            self.entries.binary_search_by_key(&seq, |e| e.seq).ok()
        } else {
            self.entries.iter().position(|e| e.seq == seq)
        };
        saved.or_else(|| Some(self.entries.len() + self.unsaved.iter().position(|r| r.seq == seq)?))
    }

    /// Read events by position. A range past the end is cut short.
    pub fn records(&self, range: Range<usize>) -> Result<Vec<Record>> {
        let range = range.start.min(self.len())..range.end.min(self.len());
        let mut out = Vec::with_capacity(range.len());
        let saved = self.entries.len();
        let mut entries = &self.entries[range.start.min(saved)..range.end.min(saved)];
        while let Some(first) = entries.first() {
            // Neighbours in one read, up to a size that is no burden.
            let near = |e: &Entry| e.offset + u64::from(e.len) - first.offset <= 4 << 20;
            let count = entries.partition_point(near).max(1);
            let (now, later) = entries.split_at(count);
            self.read_lines(now, &mut out)?;
            entries = later;
        }
        out.extend_from_slice(&self.unsaved[range.start.max(saved) - saved..range.end.max(saved) - saved]);
        Ok(out)
    }

    fn read_lines(&self, entries: &[Entry], out: &mut Vec<Record>) -> Result<()> {
        let (Some(file), Some(first), Some(last)) = (&self.file, entries.first(), entries.last()) else {
            return Ok(());
        };
        let mut bytes = vec![0; (last.offset + u64::from(last.len) - first.offset) as usize];
        fsio::read_at(file, &mut bytes, first.offset).map_err(StoreError::io(self.paths.log()))?;
        for entry in entries {
            let start = (entry.offset - first.offset) as usize;
            let line = &bytes[start..start + entry.len as usize];
            // Somebody changed the file under us. Say so in its place; the rest is fine.
            out.push(line::read(line).unwrap_or_else(|reason| Record {
                seq: entry.seq,
                at: 0,
                agent_id: None,
                body: RecordBody::Unknown(format!("can't be read any more: {reason}").into()),
                long: Vec::new(),
            }));
        }
        Ok(())
    }

    /// The event with all its long texts, for sending it to a model or copying it.
    pub fn whole(&self, record: &Record) -> Result<Record> {
        line::make_whole(record, self.pack.as_ref()).map_err(StoreError::io(self.paths.pack()))
    }

    /// A piece of one long text, by bytes. Cut to whole characters; reads only that piece.
    pub fn long_text(&self, text: &LongText, bytes: Range<u64>) -> Result<String> {
        let path = self.paths.pack();
        let missing = || StoreError::io(&path)(std::io::ErrorKind::NotFound.into());
        let pack = self.pack.as_ref().ok_or_else(missing)?;
        let piece = pack::read(pack, text.offset, text.bytes, bytes).map_err(StoreError::io(&path))?;
        // A character that began before the piece, and one that ends after it.
        let start = piece.iter().take(3).take_while(|&&b| b & 0xc0 == 0x80).count();
        let piece = &piece[start..];
        let whole = match std::str::from_utf8(piece) {
            Ok(text) => text,
            Err(e) => std::str::from_utf8(&piece[..e.valid_up_to()]).unwrap_or_default(),
        };
        Ok(whole.to_owned())
    }

    /// Pick up what was added since. Returns how many events came.
    pub fn refresh(&mut self) -> Result<usize> {
        let path = self.paths.log();
        let file = match self.file.take() {
            Some(file) => file,
            // The writer had no disk to write to when this reader was made.
            None => match fsio::open_ours(&path, fsio::private_file().read(true)) {
                Ok(file) => {
                    self.first = log::read_header(&file, &path)?.map_or(0, |(_, from)| from);
                    self.end = self.first;
                    file
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
                Err(e) => return Err(StoreError::io(path)(e)),
            },
        };
        let scan = log::scan(&file, self.end);
        self.file = Some(file);
        if self.pack.is_none() {
            self.pack = fsio::open_ours(&self.paths.pack(), fsio::private_file().read(true)).ok();
        }
        let before = self.len();
        self.take(scan.map_err(StoreError::io(path))?);
        let saved = self.entries.last().map_or(0, |e| e.seq);
        self.unsaved.retain(|record| record.seq > saved);
        Ok(self.len().saturating_sub(before))
    }

    /// The points to rewind to, oldest first: the prompts that are part of the conversation now,
    /// each time the result of a swarm was written into the project, and the beginning of each goal.
    pub fn prompts(&self) -> Result<Vec<Prompt>> {
        let mut prompts = Vec::new();
        let is_point =
            |p: &usize| matches!(self.kind(*p), Some(EventKind::Prompt | EventKind::Swarm | EventKind::Goal));
        for range in replay::visible(self, self.len())? {
            for position in range.filter(is_point) {
                for record in self.records(position..position + 1)? {
                    let text = match record.known() {
                        Some(EventBody::MessageAdded { message }) => said_by_person(message),
                        Some(EventBody::Swarm(SwarmStep::Applying)) => Some("/swarm apply".into()),
                        Some(EventBody::Goal { goal, begins: true }) => Some(goal.as_command()),
                        _ => None,
                    };
                    if let Some(text) = text {
                        prompts.push(Prompt { seq: record.seq, at: record.at, text });
                    }
                }
            }
        }
        Ok(prompts)
    }

    /// The folder it worked in last.
    pub fn folder(&self) -> Option<PathBuf> {
        let states = (0..self.len()).rev().filter(|&p| self.kind(p) == Some(EventKind::State));
        states.filter_map(|at| self.records(at..at + 1).ok()?.pop()).find_map(|record| {
            match record.known()? {
                EventBody::SessionStarted { cwd, .. } => Some(cwd.into()),
                _ => None,
            }
        })
    }

    /// Where the work for a prompt began. Commands in the text of a skill run before the prompt is
    /// written down, and whoever takes the prompt back means them too.
    pub fn beginning_of(&self, prompt: u64) -> Result<u64> {
        let mut beginning = prompt;
        let at = self.position(prompt).filter(|at| self.kind(*at) == Some(EventKind::Prompt)).unwrap_or(0);
        for before in (0..at).rev().filter(|before| !self.of_agent(*before)) {
            match self.kind(before) {
                Some(EventKind::ToolStarted) => {
                    let record = self.records(before..before + 1)?.pop();
                    let call = record.as_ref().and_then(|record| match record.known()? {
                        EventBody::ToolStarted { call, .. } => Some(&call.id),
                        _ => None,
                    });
                    if call.is_some_and(|id| id.starts_with(ToolCall::OF_SKILL)) {
                        beginning = self.seq(before).unwrap_or(beginning);
                    }
                }
                Some(
                    EventKind::Prompt | EventKind::Message | EventKind::TurnFinished | EventKind::Rewound,
                ) => {
                    break;
                }
                _ => {}
            }
        }
        Ok(beginning)
    }

    /// Everything needed to go on with this session, or with one of its subagents.
    pub fn replay(&self, agent_id: Option<&str>) -> Result<Replay> {
        replay::replay(self, self.len(), agent_id)
    }

    /// The same, as it was just before an event.
    pub fn replay_before(&self, event: u64, agent_id: Option<&str>) -> Result<Replay> {
        let last = self.last_seq();
        let position = self.position(event).ok_or(StoreError::NoSuchEvent { event, last })?;
        replay::replay(self, position, agent_id)
    }
}

fn kind_of_record(record: &Record) -> EventKind {
    let Some(body) = record.known() else { return EventKind::Other };
    line::kind_of_body(body, record.agent_id.is_some())
}
