use std::{
    collections::VecDeque,
    fs::File,
    io::{self, Write},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use blinkcode_api::{CommandError, CommandOutput, Stream};
use tokio::{
    sync::{
        mpsc::{self, Receiver, Sender, UnboundedSender},
        oneshot,
    },
    time,
};

pub(crate) const CHUNK_SIZE: usize = 64 * 1024;

#[derive(Debug)]
pub(crate) enum OutputMessage {
    Chunk(Stream, Vec<u8>),
    Eof(Stream),
}

#[derive(Debug)]
pub(crate) struct Capture {
    file: Mutex<File>,
    path: PathBuf,
    file_limit: u64,
    memory_limit: usize,
    written: u64,
    head: Vec<u8>,
    tail: VecDeque<(Stream, Vec<u8>)>,
    tail_bytes: usize,
    total: u64,
    file_truncated: bool,
    denial: Option<String>,
    public: UnboundedSender<CommandOutput>,
    public_head: usize,
    public_tail_pending: bool,
}

impl Capture {
    pub(crate) fn new(
        file: File,
        path: PathBuf,
        file_limit: u64,
        memory_limit: usize,
        public: UnboundedSender<CommandOutput>,
    ) -> Self {
        Self {
            file: Mutex::new(file),
            path,
            file_limit,
            memory_limit: memory_limit.max(2),
            written: 0,
            head: Vec::with_capacity(memory_limit / 2),
            tail: VecDeque::new(),
            tail_bytes: 0,
            total: 0,
            file_truncated: false,
            denial: None,
            public,
            public_head: 0,
            public_tail_pending: false,
        }
    }

    pub(crate) fn append(&mut self, stream: Stream, bytes: &[u8]) {
        self.total = self.total.saturating_add(bytes.len() as u64);
        if self.written < self.file_limit {
            let allowed = (self.file_limit - self.written).min(bytes.len() as u64) as usize;
            if allowed > 0 {
                let result = self
                    .file
                    .lock()
                    .map_err(|_| io::Error::other("output file lock poisoned"))
                    .and_then(|mut file| file.write_all(&bytes[..allowed]));
                if result.is_ok() {
                    self.written += allowed as u64;
                }
            }
            if bytes.len() as u64 > self.file_limit.saturating_sub(self.written) {
                self.file_truncated = true;
            }
        } else {
            self.file_truncated = true;
        }
        self.detect_denial(stream, bytes);

        let head_limit = self.memory_limit / 2;
        let tail_limit = self.memory_limit - head_limit;
        let mut at = 0;
        if self.head.len() < head_limit {
            let count = (head_limit - self.head.len()).min(bytes.len());
            self.head.extend_from_slice(&bytes[..count]);
            at = count;
            self.emit(stream, &bytes[..count]);
        }
        if at < bytes.len() {
            self.public_tail_pending = true;
            self.push_tail(stream, bytes[at..].to_vec(), tail_limit);
        }
    }

    fn emit(&mut self, stream: Stream, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        self.public_head += bytes.len();
        let _ = self.public.send(CommandOutput { stream, bytes: bytes.to_vec() });
    }

    fn push_tail(&mut self, stream: Stream, bytes: Vec<u8>, limit: usize) {
        let mut bytes = bytes;
        if bytes.len() > limit {
            bytes = bytes[bytes.len() - limit..].to_vec();
        }
        self.tail_bytes += bytes.len();
        self.tail.push_back((stream, bytes));
        while self.tail_bytes > limit {
            if let Some((_, old)) = self.tail.pop_front() {
                self.tail_bytes -= old.len();
            } else {
                break;
            }
        }
    }

    fn detect_denial(&mut self, stream: Stream, bytes: &[u8]) {
        if stream != Stream::Err || self.denial.is_some() {
            return;
        }
        let text = String::from_utf8_lossy(bytes);
        let lower = text.to_ascii_lowercase();
        for marker in [
            "operation not permitted",
            "permission denied",
            "read-only file system",
            "sandbox: deny",
            "sandbox-exec",
            "bwrap:",
            "seccomp",
            "not permitted",
        ] {
            if lower.contains(marker) {
                self.denial = Some(text.trim().to_owned());
                break;
            }
        }
    }

    pub(crate) fn finish(&mut self) -> CaptureSummary {
        if self.public_tail_pending {
            for (stream, bytes) in std::mem::take(&mut self.tail) {
                let _ = self.public.send(CommandOutput { stream, bytes });
            }
        }
        CaptureSummary {
            path: self.path.clone(),
            denial: self.denial.clone(),
            total: self.total,
            file_truncated: self.file_truncated,
            memory: self.head.len() + self.tail_bytes,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CaptureSummary {
    pub path: PathBuf,
    pub denial: Option<String>,
    pub total: u64,
    pub file_truncated: bool,
    pub memory: usize,
}

pub(crate) async fn process_output(
    mut input: Receiver<OutputMessage>,
    mut done: oneshot::Receiver<()>,
    readers: Vec<tokio::task::JoinHandle<()>>,
    capture: Arc<Mutex<Capture>>,
    summary: Arc<Mutex<Option<CaptureSummary>>>,
    drain_timeout: Duration,
) {
    let mut eof = [false, false];
    loop {
        tokio::select! {
            message = input.recv() => match message {
                Some(OutputMessage::Chunk(stream, bytes)) => append_capture(&capture, stream, &bytes),
                Some(OutputMessage::Eof(stream)) => eof[stream_index(stream)] = true,
                None => break,
            },
            result = &mut done => {
                let _ = result;
                if eof[0] && eof[1] { break; }
                let deadline = time::sleep(drain_timeout);
                tokio::pin!(deadline);
                loop {
                    tokio::select! {
                        message = input.recv() => match message {
                            Some(OutputMessage::Chunk(stream, bytes)) => append_capture(&capture, stream, &bytes),
                            Some(OutputMessage::Eof(stream)) => { eof[stream_index(stream)] = true; if eof[0] && eof[1] { break; } },
                            None => break,
                        },
                        _ = &mut deadline => break,
                    }
                }
                break;
            },
        }
    }
    for reader in readers {
        reader.abort();
    }
    let result = capture.lock().map(|mut capture| capture.finish()).unwrap_or_else(|_| CaptureSummary {
        path: PathBuf::new(),
        denial: Some("output capture lock poisoned".into()),
        total: 0,
        file_truncated: false,
        memory: 0,
    });
    if let Ok(mut slot) = summary.lock() {
        *slot = Some(result);
    }
}

fn append_capture(capture: &Arc<Mutex<Capture>>, stream: Stream, bytes: &[u8]) {
    if let Ok(mut capture) = capture.lock() {
        capture.append(stream, bytes);
    }
}
fn stream_index(stream: Stream) -> usize {
    match stream {
        Stream::Out => 0,
        Stream::Err => 1,
    }
}

pub(crate) fn output_file(path: &std::path::Path) -> Result<File, CommandError> {
    std::fs::OpenOptions::new().create_new(true).write(true).open(path).map_err(|error| {
        CommandError::Io(format!("could not create command output file {}: {error}", path.display()))
    })
}

pub(crate) fn internal_channel() -> (Sender<OutputMessage>, Receiver<OutputMessage>) {
    mpsc::channel(16)
}
