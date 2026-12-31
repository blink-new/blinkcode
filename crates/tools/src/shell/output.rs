//! What a model gets to read of a long output: its start, its end, and where the whole is.

use std::{
    collections::VecDeque,
    fs::{File, OpenOptions},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};

use crate::{
    RoomFor,
    tool::{floor, size},
};

/// The file with the whole output stops growing here.
const LARGEST_FILE: u64 = 2 * 1024 * 1024 * 1024;
/// The most that is written before the disk is asked again.
const BETWEEN_LOOKS: u64 = 16 * 1024 * 1024;
const PIECE: usize = 1024;

/// Keeps the first third and the last two thirds of `limit` bytes. Errors are at the end,
/// what was run is at the start, and the middle is rarely missed.
pub struct Output {
    limit: usize,
    head: String,
    head_full: bool,
    tail: VecDeque<String>,
    tail_bytes: usize,
    left_out_bytes: u64,
    /// As they were printed, and not as they were folded.
    left_out_lines: u64,
    /// Lines that a fold in `tail` stands for beside its own, and where it ends in all that went there.
    folded: VecDeque<(u64, u64)>,
    folder: Folder,
    file: WholeFile,
}

/// Where the middle is missing in a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gap {
    pub lines: u64,
    /// The first byte behind the sign that says so.
    pub end: usize,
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
            folded: VecDeque::new(),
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

    /// Everything so far, as the model should see it, and what is missing in it. More may follow.
    pub fn text(&mut self) -> (String, Option<Gap>) {
        self.settle();
        let mut text = self.head.clone();
        let mut tail: String = self.tail.iter().map(String::as_str).collect();
        let mut gap = None;
        if self.left_out_bytes > 0 {
            let mut lines = self.left_out_lines;
            if let Some(at) = tail.find('\n').filter(|at| *at < 500) {
                tail.drain(..=at);
                // The rest of a line whose beginning is missing, with all that it stands for.
                let end = self.left_out_bytes + at as u64 + 1;
                lines += 1 + self
                    .folded
                    .iter()
                    .filter(|(fold, _)| *fold <= end)
                    .map(|(_, more)| more)
                    .sum::<u64>();
            }
            let start = text.rfind('\n').filter(|at| text.len() - at < 500).map_or(text.len(), |at| at + 1);
            text.truncate(start);
            text.push_str(&format!(
                "\n[… {} lines, {} left out. {} …]\n\n",
                lines,
                size(self.left_out_bytes),
                self.file.note()
            ));
            gap = Some(Gap { lines, end: text.len() });
        }
        text.push_str(&tail);
        if self.left_out_bytes == 0 && self.folder.steps > 0 {
            text.push_str(&format!("[{} progress lines folded. {}]\n", self.folder.steps, self.file.note()));
        }
        (text, gap)
    }

    /// Write the file from now on, also while everything fits.
    pub fn save(&mut self) {
        if matches!(self.file.state, FileState::Waiting) {
            self.file.open();
        }
    }

    /// How much of what was printed is in the file, and whether that is all of it.
    pub fn saved(&self) -> (u64, bool) {
        (self.file.bytes, self.file.stopped.is_none())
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
        let shown = match held.repeats {
            0 => 1,
            _ if held.line.trim().is_empty() => 1,
            _ => 2,
        };
        let more = (1 + held.repeats + held.steps).saturating_sub(shown);
        if more > 0 && self.head_full {
            self.folded.push_back((self.left_out_bytes + self.tail_bytes as u64, more));
            self.count_folded();
        }
    }

    /// What a fold stands for is missing as soon as the fold itself is.
    fn count_folded(&mut self) {
        while let Some((_, more)) = self.folded.front().filter(|(end, _)| *end <= self.left_out_bytes) {
            self.left_out_lines += more;
            self.folded.pop_front();
        }
    }

    fn keep(&mut self, mut text: &str) {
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
        self.count_folded();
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
                        size(self.bytes),
                        self.path.display()
                    )
                }
            },
            FileState::Failed(reason) => format!("Couldn't save the full output: {reason}"),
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
    /// Steps of a progress display that this line stands for.
    steps: u64,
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
            // Those that were equal are steps like the others now.
            let more = 1 + std::mem::take(&mut held.repeats);
            self.steps += more;
            held.steps += more;
            return None;
        }
        self.held.replace(Held { line: line.to_owned(), shape, repeats: 0, steps: 0 })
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
        assert_eq!(output.text().0, "one\ntwo\n");
        output.line("three");
        assert_eq!(output.text().0, "one\ntwo\nthree\n");
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
    }

    /// CC-252, CX-126: one third from the start, two thirds from the end, the whole in a file.
    #[test]
    fn a_long_output_keeps_start_and_end() {
        let (_folder, mut output) = output(30_000);
        for n in 0..200_000 {
            output.line(&format!("line {n}"));
        }
        let text = output.text().0;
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
        assert_eq!(shown + left_out, 200_000);
        let gap = output.text().1.unwrap();
        assert_eq!(
            (gap.lines, text[gap.end..].lines().count()),
            (left_out as u64, shown - text[..gap.end].lines().filter(|l| l.starts_with("line ")).count())
        );
    }

    /// What was folded counts as it was printed, wherever the middle begins and ends.
    #[test]
    fn folded_lines_that_are_missing_are_counted_too() {
        let (_folder, mut output) = output(3_000);
        for n in 0..2_000 {
            for _ in 0..=n % 5 {
                output.line(&format!("row {n}"));
            }
            if n % 7 == 0 {
                (0..10).for_each(|part| output.line(&format!("Loading {part}0% of {n}")));
            }
        }
        let (text, gap) = output.text();
        let seen: u64 = text
            .lines()
            .map(|line| match line.strip_prefix("[the line above ") {
                Some(more) => more.split(' ').next().unwrap().parse::<u64>().unwrap(),
                None if line.starts_with("Loading") => 10,
                None => u64::from(line.starts_with("row ")),
            })
            .sum();
        let printed = 2_000 * 3 + 286 * 10;
        assert_eq!(seen + gap.unwrap().lines, printed, "{text}");
    }

    #[test]
    fn a_line_without_end_is_cut_like_the_rest() {
        let (_folder, mut output) = output(3_000);
        for _ in 0..100 {
            output.piece(&"é".repeat(5_000));
        }
        let text = output.text().0;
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
        let text = output.text().0;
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
        assert!(output.text().0.contains(file.to_str().unwrap()), "the name it really has is told");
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
        let text = output.text().0;
        assert!(text.contains("Couldn't save the full output") && text.ends_with("line 999\n"));
        assert!(output.file().is_none());
    }
}
