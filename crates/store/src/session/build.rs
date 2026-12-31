//! Writing a whole session at once, from events that already have their time: an import.

use std::{
    fs::{self, File},
    io::{self, BufWriter, Write},
    path::PathBuf,
};

use blinkcode_protocol::{Event, EventBody};
use serde_json::Value;

use super::{Header, Paths, line, pack};
use crate::{Result, StoreError, fsio};

/// The session appears when it is finished, and not at all when something fails before.
pub(crate) struct Builder {
    paths: Paths,
    temporary: PathBuf,
    log: BufWriter<File>,
    pack: File,
    pack_end: u64,
    seen: pack::Seen,
    last_seq: u64,
    last_at: u64,
    finished: bool,
}

impl Builder {
    pub fn new(paths: Paths, header: &Header) -> Result<Self> {
        let failed = || StoreError::io(paths.log());
        fsio::private_dir(paths.dir()).map_err(failed())?;
        let temporary = fsio::temporary_beside(&paths.log()).map_err(failed())?;
        let mut log = BufWriter::new(
            fsio::private_file().write(true).create_new(true).open(&temporary).map_err(failed())?,
        );
        serde_json::to_writer(&mut log, header).map_err(|e| failed()(e.into()))?;
        log.write_all(b"\n").map_err(failed())?;
        let pack = fsio::private_file().write(true).create_new(true).open(paths.pack()).map_err(failed())?;
        let seen = pack::Seen::default();
        Ok(Self { paths, temporary, log, pack, pack_end: 0, seen, last_seq: 0, last_at: 0, finished: false })
    }

    /// Add what happened at `at`. Returns its number.
    pub fn add(&mut self, at: u64, agent_id: Option<&str>, body: EventBody) -> Result<u64> {
        let seq = self.last_seq + 1;
        let event = Event { seq, at: at.max(self.last_at), agent_id: agent_id.map(str::to_owned), body };
        let value = serde_json::to_value(&event).map_err(|e| StoreError::io(self.paths.log())(e.into()))?;
        self.add_as_is(value, seq, event.at)?;
        Ok(seq)
    }

    /// Add an event of a session file, known to this version or not.
    pub fn add_as_is(&mut self, event: Value, seq: u64, at: u64) -> Result<()> {
        let mut pack = Vec::new();
        let write = || {
            let line = line::write_value(event, &mut pack, self.pack_end, &mut self.seen)?;
            fsio::write_at(&self.pack, &pack, self.pack_end)?;
            self.log.write_all(&line)
        };
        write().map_err(StoreError::io(self.paths.log()))?;
        self.pack_end += pack.len() as u64;
        (self.last_seq, self.last_at) = (seq, at.max(self.last_at));
        Ok(())
    }

    pub fn finish(mut self) -> Result<Paths> {
        self.add(self.last_at, None, EventBody::BroughtIn)?;
        let mut finish = || -> io::Result<()> {
            self.pack.sync_all()?;
            self.log.flush()?;
            self.log.get_ref().sync_all()?;
            fs::rename(&self.temporary, self.paths.log())
        };
        finish().map_err(StoreError::io(self.paths.log()))?;
        self.finished = true;
        fsio::sync_dir(&self.paths.log());
        Ok(self.paths.clone())
    }
}

impl Drop for Builder {
    fn drop(&mut self) {
        if !self.finished {
            let _ = fs::remove_file(&self.temporary);
            let _ = fs::remove_file(self.paths.pack());
        }
    }
}
