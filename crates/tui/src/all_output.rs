//! All of a long output, as the file has it that its command wrote. The conversation keeps only its beginning and
//! its end.

use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
};

use crate::text;

/// More than this nobody scrolls through, and it would take the room of everything else. Of a longer one the page
/// has the beginning and the end.
pub const MOST_BYTES: u64 = 8 * 1024 * 1024;
pub const MOST_LINES: usize = 200_000;

/// The end of what a command has printed until now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct End {
    pub text: String,
    /// Nothing stands before it in the file.
    pub is_all: bool,
}

impl End {
    /// Not more than `most` bytes. `hide` takes out keys.
    pub fn read(mut file: File, most: u64, hide: &dyn Fn(String) -> String) -> io::Result<Self> {
        let bytes = file.metadata()?.len();
        let is_all = bytes <= most;
        file.seek(SeekFrom::Start(bytes.saturating_sub(most)))?;
        let mut text = piece(&mut file, most)?;
        if !is_all {
            // Nobody knows half a key, so what was cut in two goes.
            let whole = text.find('\n').or_else(|| text.find(char::is_whitespace));
            text.drain(..whole.map_or(text.len(), |at| at + 1));
        }
        Ok(Self { text: text::output(&hide(text)).into_owned(), is_all })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AllOutput {
    pub start: String,
    /// Lines between the two that are only in the file. `None` when nothing is left out.
    pub missing: Option<usize>,
    pub end: String,
    /// Of the file, and how many lines it has.
    pub bytes: u64,
    pub lines: usize,
}

impl AllOutput {
    /// `hide` takes out keys, because the file has what was printed.
    pub fn read(mut file: File, hide: &dyn Fn(String) -> String) -> io::Result<Self> {
        let bytes = file.metadata()?.len();
        let mut whole = if bytes <= MOST_BYTES {
            let start = piece(&mut file, bytes)?;
            Self { lines: lines_in(&start), start, bytes, ..Self::default() }
        } else {
            Self::ends(&mut file, bytes)?
        };
        if whole.lines_here() > MOST_LINES {
            whole.leave_out_lines();
        }
        for text in [&mut whole.start, &mut whole.end] {
            *text = text::output(&hide(std::mem::take(text))).into_owned();
        }
        Ok(whole)
    }

    /// The beginning and the end of a file that is too large, both from line to line.
    fn ends(file: &mut File, bytes: u64) -> io::Result<Self> {
        let half = MOST_BYTES / 2;
        let mut start = piece(file, half)?;
        let cut = start.rfind('\n').map_or(start.len(), |at| at + 1);
        let mut between = usize::from(cut < start.len());
        start.truncate(cut);
        // What stands between them is only counted.
        let mut left = bytes - 2 * half;
        let mut buffer = vec![0; 256 * 1024];
        while left > 0 {
            let most = buffer.len().min(usize::try_from(left).unwrap_or(usize::MAX));
            let read = file.read(&mut buffer[..most])?;
            if read == 0 {
                break;
            }
            between += buffer[..read].iter().filter(|byte| **byte == b'\n').count();
            left -= read as u64;
        }
        file.seek(SeekFrom::Start(bytes - half))?;
        let mut end = piece(file, half)?;
        if let Some(at) = end.find('\n').filter(|at| at + 1 < end.len()) {
            end.drain(..=at);
        }
        let lines = lines_in(&start) + between + lines_in(&end);
        Ok(Self { start, missing: Some(between), end, bytes, lines })
    }

    fn lines_here(&self) -> usize {
        self.lines - self.missing.unwrap_or(0)
    }

    fn leave_out_lines(&mut self) {
        if self.missing.is_none() {
            // Both parts are cut out of the same text.
            self.end.clone_from(&self.start);
        }
        let half = MOST_LINES / 2;
        if let Some((at, _)) = self.start.match_indices('\n').nth(half - 1) {
            self.start.truncate(at + 1);
        }
        let last = self.end.trim_end_matches('\n').rmatch_indices('\n').nth(half - 1).map(|(at, _)| at);
        if let Some(at) = last {
            self.end.drain(..=at);
        }
        self.missing = Some(self.lines - lines_in(&self.start) - lines_in(&self.end));
    }
}

fn piece(file: &mut File, most: u64) -> io::Result<String> {
    let mut bytes = Vec::new();
    file.take(most).read_to_end(&mut bytes)?;
    Ok(String::from_utf8(bytes)
        .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned()))
}

fn lines_in(text: &str) -> usize {
    text.matches('\n').count() + usize::from(!text.is_empty() && !text.ends_with('\n'))
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn of_the_end_no_line_is_cut() {
        let end = |text: &str, most| {
            let mut file = tempfile::tempfile().unwrap();
            file.write_all(text.as_bytes()).unwrap();
            let end = End::read(file, most, &|text| text.replace("secret", "[hidden]")).unwrap();
            (end.text, end.is_all)
        };
        assert_eq!(end("one\ntwo\n", 100), ("one\ntwo\n".into(), true));
        assert_eq!(end("first\nsecond\nthird\n", 10), ("third\n".into(), false));
        assert_eq!(end("a secret key", 100), ("a [hidden] key".into(), true));
        assert_eq!(end("a secret key", 8), ("key".into(), false), "half of it isn't known");
        assert_eq!(end("secretsecret", 8), (String::new(), false));
        assert_eq!(end("", 8), (String::new(), true));
    }

    fn read(text: &str) -> AllOutput {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(text.as_bytes()).unwrap();
        file.rewind().unwrap();
        AllOutput::read(file, &|text| text.replace("secret", "[hidden]")).unwrap()
    }

    #[test]
    fn a_file_is_there_whole() {
        let whole = read("one\n\x1b[31mtwo\x1b[0m secret\nthree\n");
        assert_eq!(
            (whole.start.as_str(), whole.missing, whole.lines),
            ("one\ntwo [hidden]\nthree\n", None, 3)
        );
        assert_eq!(read("").lines, 0);
    }

    /// Nothing is lost in silence: what is there and what is left out are all the lines of the file.
    #[test]
    fn of_one_that_is_too_large_both_ends_are_there() {
        let many = |count: usize, more: &str| (1..=count).map(|n| format!("{n}{more}\n")).collect::<String>();
        for (text, count) in [
            (many(300_000, ""), 300_000),
            (many(150_000, &" word".repeat(20)), 150_000),
            (many(600_000, " 0123456789"), 600_000),
        ] {
            let whole = read(&text);
            let (start, end) = (lines_in(&whole.start), lines_in(&whole.end));
            assert_eq!((whole.lines, start + whole.missing.unwrap() + end), (count, count));
            assert!(start + end <= MOST_LINES && whole.start.len() + whole.end.len() <= MOST_BYTES as usize);
            let number =
                |line: Option<&str>| line.unwrap().split(' ').next().unwrap().parse::<usize>().unwrap();
            assert_eq!((number(whole.start.lines().next()), number(whole.start.lines().last())), (1, start));
            assert_eq!(
                (number(whole.end.lines().next()), number(whole.end.lines().last())),
                (count - end + 1, count)
            );
        }
        let one_line = read(&"x".repeat(MOST_BYTES as usize + 9));
        assert_eq!((one_line.missing, one_line.lines), (Some(0), 2));
    }
}
