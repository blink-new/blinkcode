//! What a model gets to read of a long output: its start, its end, and where the whole is.

use std::{
    collections::VecDeque,
    fs::{File, OpenOptions},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};

use blinkcode_protocol::cut::{Errors, floor, gap, in_words};

use crate::RoomFor;

/// The file with the whole output stops growing here.
const LARGEST_FILE: u64 = 2 * 1024 * 1024 * 1024;
/// The most that is written before the disk is asked again.
const BETWEEN_LOOKS: u64 = 16 * 1024 * 1024;
const PIECE: usize = 1024;

/// The rule of [`cut`](blinkcode_protocol::cut) for an output that is still coming, and that can
/// be larger than the memory.
pub struct Output {
    limit: usize,
    head: String,
    head_full: bool,
    tail: VecDeque<String>,
    tail_bytes: usize,
    left_out_bytes: u64,
    left_out_lines: u64,
    /// The number of the next line that is shown, and those that report an error.
    lines: u64,
    errors: Errors,
    folder: Folder,
    file: WholeFile,
}

impl Output {
    /// `path` is written only when something has to be left out, or after [`save`](Self::save).
    pub fn new(limit: usize, path: PathBuf, room: RoomFor) -> Self {
        Self {
            limit,
            head: String::new(),
            head_full: false,
            tail: VecDeque::new(),
            tail_bytes: 0,
            left_out_bytes: 0,
            left_out_lines: 0,
            lines: 0,
            errors: Errors::new(limit),
            folder: Folder::default(),
            file: WholeFile {
                path,
                room,
                early: String::new(),
                state: FileState::Waiting,
                bytes: 0,
                next_look: 0,
                stopped: None,
            },
        }
    }

    pub fn line(&mut self, line: &str) {
        self.file.write(line, true, self.limit);
        if let Some(done) = self.folder.next(line) {
            self.show(&done);
        }
        // Repeats can be told in a few words. Dropped steps of a progress display can't.
        if self.folder.steps > 0 {
            self.save();
        }
    }

    /// Part of a line that is too long to hold.
    pub fn piece(&mut self, piece: &str) {
        self.settle();
        self.file.write(piece, false, self.limit);
        self.keep(piece);
    }

    /// Everything so far, as the model should see it. More may follow.
    pub fn text(&mut self) -> String {
        self.settle();
        let mut text = self.head.clone();
        if self.left_out_bytes > 0 {
            let start = text.rfind('\n').filter(|at| text.len() - at < 500).map_or(text.len(), |at| at + 1);
            text.truncate(start);
            let first = text.matches('\n').count() as u64;
            let errors = self.errors.between(first, first + self.left_out_lines);
            text.push('\n');
            text.push_str(&gap(self.left_out_lines, self.left_out_bytes, &self.file.note(), &errors));
            text.push('\n');
        }
        let mut tail: String = self.tail.iter().map(String::as_str).collect();
        if self.left_out_bytes > 0
            && let Some(at) = tail.find('\n').filter(|at| *at < 500)
        {
            tail.drain(..=at);
        }
        text.push_str(&tail);
        if self.left_out_bytes == 0 && self.folder.steps > 0 {
            text.push_str(&format!("[{} progress lines folded. {} ]\n", self.folder.steps, self.file.note()));
        }
        text
    }

    /// Write the file from now on, also while everything fits.
    pub fn save(&mut self) {
        if matches!(self.file.state, FileState::Waiting) {
            self.file.open();
        }
    }

    pub fn file(&self) -> Option<&Path> {
        matches!(self.file.state, FileState::Open(_)).then_some(&*self.file.path)
    }

    /// The file itself, for somebody who writes on in our place. Never by its name: commands may write to its
    /// folder, and could have put a link there that leads out of their sandbox.
    pub fn hand_on(&mut self) -> Option<File> {
        self.flush();
        match &self.file.state {
            FileState::Open(file) => file.get_ref().try_clone().ok(),
            FileState::Waiting | FileState::Failed(_) => None,
        }
    }

    pub fn flush(&mut self) {
        if let FileState::Open(file) = &mut self.file.state
            && let Err(error) = file.flush()
        {
            self.file.state = FileState::Failed(error.to_string());
        }
    }

    fn settle(&mut self) {
        if let Some(done) = self.folder.held.take() {
            self.show(&done);
        }
    }

    fn show(&mut self, held: &Held) {
        if self.head_full {
            self.errors.line(self.lines, &held.line);
        }
        self.keep(&held.line);
        self.keep("\n");
        match held.repeats {
            0 => {}
            // Nobody misses an empty line.
            _ if held.line.trim().is_empty() => {}
            1 => {
                self.keep(&held.line);
                self.keep("\n");
            }
            more => self.keep(&format!("[the line above {more} more times]\n")),
        }
    }

    fn keep(&mut self, mut text: &str) {
        self.lines += text.matches('\n').count() as u64;
        if !self.head_full {
            let room = self.limit / 3 - self.head.len();
            let end = floor(text, room);
            self.head.push_str(&text[..end]);
            text = &text[end..];
            self.head_full = !text.is_empty();
        }
        while !text.is_empty() {
            let end = floor(text, PIECE).max(text.chars().next().map_or(1, char::len_utf8));
            self.tail_bytes += end;
            // Lines are short: filling the last piece keeps the queue small.
            match self.tail.back_mut() {
                Some(last) if last.len() + end <= PIECE => last.push_str(&text[..end]),
                _ => self.tail.push_back(text[..end].to_owned()),
            }
            text = &text[end..];
        }
        while self.tail_bytes > self.limit * 2 / 3 {
            let Some(dropped) = self.tail.pop_front() else { break };
            self.tail_bytes -= dropped.len();
            self.left_out_bytes += dropped.len() as u64;
            self.left_out_lines += dropped.matches('\n').count() as u64;
        }
    }
}

struct WholeFile {
    path: PathBuf,
    room: RoomFor,
    /// What came before we knew that a file is needed.
    early: String,
    state: FileState,
    bytes: u64,
    next_look: u64,
    /// Why nothing more is written.
    stopped: Option<String>,
}

enum FileState {
    Waiting,
    Open(BufWriter<File>),
    Failed(String),
}

impl WholeFile {
    fn write(&mut self, text: &str, line_end: bool, limit: usize) {
        if matches!(self.state, FileState::Waiting) {
            self.early.push_str(text);
            if line_end {
                self.early.push('\n');
            }
            if self.early.len() > limit {
                self.open();
            }
            return;
        }
        if self.stopped.is_none() {
            self.append(text);
            if line_end {
                self.append("\n");
            }
        }
    }

    fn open(&mut self) {
        let made = (self.room)(&self.path).map_err(std::io::Error::other);
        self.state = match made.and_then(|room| new_file(&self.path).map(|made| (room, made))) {
            Ok((room, (path, file))) => {
                self.path = path;
                self.next_look = room.min(BETWEEN_LOOKS);
                FileState::Open(BufWriter::new(file))
            }
            Err(error) => FileState::Failed(error.to_string()),
        };
        let early = std::mem::take(&mut self.early);
        self.append(&early);
    }

    fn append(&mut self, text: &str) {
        if let FileState::Open(file) = &mut self.state {
            match file.write_all(text.as_bytes()) {
                Ok(()) => {
                    self.bytes += text.len() as u64;
                    if self.bytes >= LARGEST_FILE {
                        self.stopped = Some("a file grows no larger".into());
                    } else if self.bytes >= self.next_look {
                        // What waits in our buffer has to count.
                        let _ = file.flush();
                        match (self.room)(&self.path) {
                            Ok(room) => self.next_look = self.bytes + room.min(BETWEEN_LOOKS),
                            Err(why) => self.stopped = Some(why),
                        }
                    }
                }
                Err(error) => self.state = FileState::Failed(error.to_string()),
            }
        }
    }

    fn note(&self) -> String {
        match &self.state {
            FileState::Open(_) | FileState::Waiting => match &self.stopped {
                None => format!("The whole output is in {}", self.path.display()),
                Some(why) => {
                    format!(
                        "Only the first {} are saved ({why}), in {}",
                        in_words(self.bytes),
                        self.path.display()
                    )
                }
            },
            FileState::Failed(reason) => format!("The whole output could not be saved: {reason}"),
        }
    }
}

/// Makes a file that was not there before, under this name or one like it. Commands may write to
/// the folder too, so a link one of them left there must not lead us to another file.
pub fn new_file(wanted: &Path) -> std::io::Result<(PathBuf, File)> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    // Outputs hold secrets. Only the person may read them.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    if let Some(folder) = wanted.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let taken = |error: &std::io::Error| error.kind() == std::io::ErrorKind::AlreadyExists;
    match options.open(wanted) {
        Err(error) if taken(&error) => {
            let (name, ending) = (wanted.file_stem(), wanted.extension());
            let part = |part: Option<&std::ffi::OsStr>| part.unwrap_or_default().display().to_string();
            let other = format!("{}-{:016x}.{}", part(name), super::random(), part(ending));
            let path = wanted.with_file_name(other);
            options.open(&path).map(|file| (path, file))
        }
        opened => opened.map(|file| (wanted.to_owned(), file)),
    }
}

/// Folds what a person would skip: equal lines in a row, and a progress display that prints
/// a new line for every step.
#[derive(Default)]
struct Folder {
    held: Option<Held>,
    /// Lines of a progress display that were dropped.
    steps: u64,
}

struct Held {
    line: String,
    /// The line without its numbers and bars, when it shows progress.
    shape: Option<String>,
    repeats: u64,
}

impl Folder {
    /// Take in a line, and give the one before it when that is finished.
    fn next(&mut self, line: &str) -> Option<Held> {
        if let Some(held) = &mut self.held
            && held.line == line
        {
            held.repeats += 1;
            return None;
        }
        let shape = progress_shape(line);
        if let Some(held) = &mut self.held
            && shape.is_some()
            && held.shape == shape
        {
            line.clone_into(&mut held.line);
            self.steps += 1;
            return None;
        }
        self.held.replace(Held { line: line.to_owned(), shape, repeats: 0 })
    }
}

/// `Downloading 12% [==>   ]` and `Downloading 97% [=====>]` have one shape. A list of
/// numbers has none: it is data, not progress.
fn progress_shape(line: &str) -> Option<String> {
    // Most lines have none of these signs, and there can be millions of them.
    if !line.contains(['%', '=', '#', '█', '━', '.']) {
        return None;
    }
    let has_percent = line.bytes().zip(line.bytes().skip(1)).any(|(a, b)| a.is_ascii_digit() && b == b'%');
    let has_bar = ["===", "###", "███", "━━━", "...."].iter().any(|bar| line.contains(bar))
        && line.bytes().any(|b| b.is_ascii_digit());
    let words: String = line
        .chars()
        .filter(|c| c.is_alphabetic() && !matches!(c, 'k' | 'K' | 'M' | 'G' | 'B' | 'i' | 's'))
        .collect();
    (has_bar || (has_percent && !words.is_empty())).then_some(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(limit: usize) -> (tempfile::TempDir, Output) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("deep/out.txt");
        (folder, Output::new(limit, path, std::sync::Arc::new(|_| Ok(u64::MAX))))
    }

    #[test]
    fn a_short_output_is_whole_and_touches_no_disk() {
        let (folder, mut output) = output(300);
        output.line("one");
        output.line("two");
        assert_eq!(output.text(), "one\ntwo\n");
        output.line("three");
        assert_eq!(output.text(), "one\ntwo\nthree\n");
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
    }

    /// CC-252, CX-126: one third from the start, two thirds from the end, the whole in a file.
    #[test]
    fn a_long_output_keeps_start_and_end() {
        let (_folder, mut output) = output(30_000);
        for n in 0..200_000 {
            output.line(&format!("line {n}"));
        }
        let text = output.text();
        assert!(text.len() < 30_500, "{}", text.len());
        assert!(text.starts_with("line 0\n") && text.ends_with("line 199999\n"));
        let gap = text.find("[…").unwrap();
        assert!((9_000..=10_001).contains(&gap), "{gap}");
        output.flush();
        let whole = std::fs::read_to_string(output.file().unwrap()).unwrap();
        assert_eq!(whole.lines().count(), 200_000);
        assert!(text.contains(output.file().unwrap().to_str().unwrap()));
        let shown = text.lines().filter(|l| l.starts_with("line ")).count();
        let left_out: usize = text.split("[… ").nth(1).unwrap().split(' ').next().unwrap().parse().unwrap();
        assert!(shown + left_out <= 200_001 && shown + left_out > 199_990, "{shown} + {left_out}");
    }

    #[test]
    fn a_line_without_end_is_cut_like_the_rest() {
        let (_folder, mut output) = output(3_000);
        for _ in 0..100 {
            output.piece(&"é".repeat(5_000));
        }
        let text = output.text();
        assert!(text.len() < 3_300);
        output.flush();
        assert_eq!(std::fs::metadata(output.file().unwrap()).unwrap().len(), 1_000_000);
    }

    #[test]
    fn repeats_and_progress_are_folded_but_data_is_not() {
        let (_folder, mut output) = output(30_000);
        output.line("start");
        for n in 0..=100 {
            output.line(&format!("Downloading {n}% of 12.{n}MB"));
        }
        for _ in 0..50 {
            output.line("retrying");
        }
        for n in 0..20 {
            output.line(&format!("{n}%"));
        }
        let text = output.text();
        assert!(
            text.contains(
                "start\nDownloading 100% of 12.100MB\nretrying\n[the line above 49 more times]\n0%\n1%\n"
            ),
            "{text}"
        );
        assert!(text.contains("\n19%\n[100 progress lines folded. The whole output is in "), "{text}");
    }

    /// A command may write to the folder of the outputs, and can leave a link there.
    #[cfg(unix)]
    #[test]
    fn a_link_in_the_way_leads_nowhere() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let precious = folder.path().join("precious");
        std::fs::write(&precious, "mine").unwrap();
        std::os::unix::fs::symlink(&precious, folder.path().join("out.txt")).unwrap();
        let mut output =
            Output::new(30, folder.path().join("out.txt"), std::sync::Arc::new(|_| Ok(u64::MAX)));
        output.line(&"x".repeat(100));
        output.flush();
        let file = output.file().unwrap().to_owned();
        assert!(output.text().contains(file.to_str().unwrap()), "the name it really has is told");
        assert_eq!(std::fs::read_to_string(&precious).unwrap(), "mine");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), format!("{}\n", "x".repeat(100)));
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    }

    /// SAFE-167: a full or read-only disk costs the file, never the result.
    #[test]
    fn a_disk_that_refuses_is_said_and_survived() {
        let folder = tempfile::tempdir().unwrap();
        let in_the_way = folder.path().join("file");
        std::fs::write(&in_the_way, "").unwrap();
        let mut output = Output::new(300, in_the_way.join("out.txt"), std::sync::Arc::new(|_| Ok(u64::MAX)));
        for n in 0..1000 {
            output.line(&format!("line {n}"));
        }
        let text = output.text();
        assert!(text.contains("could not be saved") && text.ends_with("line 999\n"));
        assert!(output.file().is_none());
    }
}
