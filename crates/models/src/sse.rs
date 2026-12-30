//! Server-sent events, from bytes cut anywhere.
//!
//! Follows https://html.spec.whatwg.org/multipage/server-sent-events.html with one
//! difference: an event at the very end without an empty line behind it is not thrown away,
//! because some servers leave that line out. Whether it is whole is for the reader of its JSON
//! to find out.

use memchr::memchr2;

/// The most bytes one event may have. Compressed or repeated data must not fill the memory.
pub const MAX_EVENT_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SseEvent {
    /// Empty when the server gave none.
    pub name: String,
    /// The `data:` lines, joined with `\n`. Bytes, so that broken UTF-8 is noticed by who
    /// reads it, instead of being replaced here.
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("one event of the answer is larger than {} MB", MAX_EVENT_BYTES / 1024 / 1024)]
pub struct EventTooLarge;

#[derive(Debug, Default)]
pub struct SseReader {
    /// The start of a line whose end has not come yet. Empty most of the time.
    line: Vec<u8>,
    event: SseEvent,
    has_data: bool,
    /// The last byte was a CR, so an LF right after it belongs to the same line end.
    after_cr: bool,
    /// The first line was seen, so no byte order mark can come any more.
    started: bool,
}

impl SseReader {
    /// Takes the next bytes and adds every event they complete to `events`.
    pub fn push(&mut self, mut bytes: &[u8], events: &mut Vec<SseEvent>) -> Result<(), EventTooLarge> {
        // An empty read says nothing, also not about what follows a CR.
        if bytes.is_empty() {
            return Ok(());
        }
        if std::mem::take(&mut self.after_cr) {
            bytes = bytes.strip_prefix(b"\n").unwrap_or(bytes);
        }
        while let Some(end) = memchr2(b'\n', b'\r', bytes) {
            self.check(end)?;
            if self.line.is_empty() {
                self.take_line(&bytes[..end], events);
            } else {
                let mut line = std::mem::take(&mut self.line);
                line.extend_from_slice(&bytes[..end]);
                self.take_line(&line, events);
                // Keep the room for the next long line, but not the room of a giant one.
                if line.capacity() <= 64 * 1024 {
                    line.clear();
                    self.line = line;
                }
            }
            let ended_with_cr = bytes[end] == b'\r';
            bytes = &bytes[end + 1..];
            if ended_with_cr {
                match bytes.first() {
                    Some(b'\n') => bytes = &bytes[1..],
                    Some(_) => {}
                    None => self.after_cr = true,
                }
            }
        }
        self.check(bytes.len())?;
        self.line.extend_from_slice(bytes);
        Ok(())
    }

    /// The body has ended. Gives the last event when nothing marked its end.
    pub fn finish(mut self) -> Option<SseEvent> {
        let mut events = Vec::new();
        if !self.line.is_empty() {
            let line = std::mem::take(&mut self.line);
            self.take_line(&line, &mut events);
        }
        self.end_event(&mut events);
        events.pop()
    }

    fn check(&self, more: usize) -> Result<(), EventTooLarge> {
        let size = self.line.len() + self.event.data.len() + more;
        if size > MAX_EVENT_BYTES { Err(EventTooLarge) } else { Ok(()) }
    }

    fn take_line(&mut self, mut line: &[u8], events: &mut Vec<SseEvent>) {
        if !std::mem::replace(&mut self.started, true) {
            line = line.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(line);
        }
        if line.is_empty() {
            return self.end_event(events);
        }
        let (field, value) = match memchr::memchr(b':', line) {
            Some(at) => (&line[..at], line[at + 1..].strip_prefix(b" ").unwrap_or(&line[at + 1..])),
            None => (line, &[][..]),
        };
        match field {
            b"data" => {
                if std::mem::replace(&mut self.has_data, true) {
                    self.event.data.push(b'\n');
                }
                self.event.data.extend_from_slice(value);
            }
            b"event" => self.event.name = String::from_utf8_lossy(value).into_owned(),
            // `id` and `retry` are for reconnecting, a line that starts with a colon is a
            // comment, and the standard says to ignore everything else.
            _ => {}
        }
    }

    fn end_event(&mut self, events: &mut Vec<SseEvent>) {
        let event = std::mem::take(&mut self.event);
        if std::mem::take(&mut self.has_data) {
            events.push(event);
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn read(pieces: &[&[u8]]) -> Vec<(String, String)> {
        let mut reader = SseReader::default();
        let mut events = Vec::new();
        for piece in pieces {
            reader.push(piece, &mut events).unwrap();
        }
        events.extend(reader.finish());
        events.into_iter().map(|e| (e.name, String::from_utf8(e.data).unwrap())).collect()
    }

    fn data(text: &str) -> Vec<String> {
        read(&[text.as_bytes()]).into_iter().map(|(_, data)| data).collect()
    }

    /// MODEL-007, MODEL-008
    #[test]
    fn every_line_end_and_every_space_gives_the_same() {
        for text in [
            "event: a\ndata: 1\n\ndata:2\n\n",
            "event: a\r\ndata: 1\r\n\r\ndata:2\r\n\r\n",
            "event: a\rdata: 1\r\rdata:2\r\r",
            "event:a\ndata:1\r\r\ndata: 2\n\r",
        ] {
            let expected = [("a".to_owned(), "1".to_owned()), (String::new(), "2".to_owned())];
            assert_eq!(read(&[text.as_bytes()]), expected, "{text:?}");
        }
        assert_eq!(data("data:  {}\n\n"), [" {}"]);
    }

    /// MODEL-006: found by `cuts_change_nothing`. The LF was taken for an empty line, which
    /// ended the event before its data and lost its name.
    #[test]
    fn an_empty_read_between_cr_and_lf_changes_nothing() {
        let named = [("x".to_owned(), "1".to_owned())];
        assert_eq!(read(&[b"event: x\r", b"", b"\ndata: 1\r", b"", b"", b"\n\r\n"]), named);

        let text = "\u{feff}\rdata:{\"a\":1}\r\ndata:{\"a\":1}\r\n\u{feff}\r\n\r\nevent: x\r\ndata: 銀行送金 🧑\u{200d}💻 é\n";
        let bytes = text.as_bytes();
        let whole = read(&[bytes]);
        assert_eq!(whole.last().map(|(name, _)| name.as_str()), Some("x"));
        for cut in 0..=bytes.len() {
            assert_eq!(read(&[&bytes[..cut], b"", &bytes[cut..]]), whole, "cut at {cut}");
        }
    }

    /// MODEL-009, MODEL-010, MODEL-011
    #[test]
    fn lines_are_joined_and_comments_are_nothing() {
        assert_eq!(data("data: a\ndata: b\n\n"), ["a\nb"]);
        assert_eq!(data("\u{FEFF}data: a\n\n"), ["a"]);
        assert_eq!(data(": still working\n\n\n\n:\n\ndata: a\n: hm\ndata: b\n\n\n"), ["a\nb"]);
        assert_eq!(data("event: ping\n\nid: 4\nretry: 5\n\nnonsense\n\n"), Vec::<String>::new());
        assert_eq!(data("data\n\n"), [""]);
    }

    /// MODEL-015
    #[test]
    fn the_last_event_needs_no_empty_line() {
        assert_eq!(data("data: a\n\ndata: b"), ["a", "b"]);
        assert_eq!(data("data: a\n\ndata: b\n"), ["a", "b"]);
        assert_eq!(data("data: a\n\n: bye"), ["a"]);
    }

    /// MODEL-018
    #[test]
    fn an_endless_line_ends_with_an_error() {
        let mut reader = SseReader::default();
        let megabyte = vec![b'a'; 1024 * 1024];
        let mut events = Vec::new();
        let taken = (0..200).take_while(|_| reader.push(&megabyte, &mut events).is_ok()).count();
        assert_eq!(taken, 64);
        let mut reader = SseReader::default();
        let line = [b"data: ".as_slice(), &megabyte, b"\n"].concat();
        assert!((0..200).any(|_| reader.push(&line, &mut events).is_err()));
    }

    /// MODEL-005: time grows with the size, not with its square.
    #[test]
    fn a_line_of_ten_megabytes_in_small_reads_is_quick() {
        let body = [b"data: ".as_slice(), &vec![b'x'; 10 * 1024 * 1024], b"\n\n"].concat();
        let started = std::time::Instant::now();
        let mut reader = SseReader::default();
        let mut events = Vec::new();
        body.chunks(1460).for_each(|piece| reader.push(piece, &mut events).unwrap());
        assert_eq!(events[0].data.len(), 10 * 1024 * 1024);
        assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
    }

    fn stream() -> impl Strategy<Value = String> {
        let word = prop_oneof![
            Just("data: 銀行送金 🧑‍💻 é".to_owned()),
            Just("data:{\"a\":1}".to_owned()),
            Just("event: x".to_owned()),
            Just(": comment".to_owned()),
            Just(String::new()),
            Just("\u{FEFF}".to_owned()),
            "[a-z:� ]{0,12}",
        ];
        let end = prop_oneof![Just("\n"), Just("\r\n"), Just("\r"), Just("\n\n"), Just("\r\n\r\n")];
        prop::collection::vec((word, end), 0..20)
            .prop_map(|lines| lines.into_iter().map(|(line, end)| line + end).collect())
    }

    proptest! {
        /// MODEL-001, MODEL-002, MODEL-005, MODEL-006
        #[test]
        fn cuts_change_nothing(text in stream(), cuts in prop::collection::vec(0_usize..400, 0..12)) {
            let whole = read(&[text.as_bytes()]);
            let mut cuts: Vec<usize> = cuts.into_iter().map(|cut| cut.min(text.len())).collect();
            cuts.extend([0, text.len()]);
            cuts.sort_unstable();
            let pieces: Vec<&[u8]> = cuts.windows(2).map(|w| &text.as_bytes()[w[0]..w[1]]).collect();
            prop_assert_eq!(&read(&pieces), &whole);
            let bytes: Vec<&[u8]> = text.as_bytes().chunks(1).collect();
            prop_assert_eq!(read(&bytes), whole);
        }

        #[test]
        fn garbage_never_panics(bytes in prop::collection::vec(any::<u8>(), 0..300)) {
            let mut reader = SseReader::default();
            reader.push(&bytes, &mut Vec::new()).unwrap();
            reader.finish();
        }
    }
}
