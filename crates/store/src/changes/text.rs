//! Keeping a text file the way it was written: its encoding, byte order mark and line ends.

/// How a text is stored. Take it from the old content, change the text, and put it back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextFormat {
    pub encoding: Encoding,
    /// Starts with a byte order mark.
    pub mark: bool,
    pub line_end: LineEnd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf16Le,
    Utf16Be,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEnd {
    /// Also a text without any line break.
    Lf,
    CrLf,
    Mixed,
}

impl TextFormat {
    /// Read a text file: its text without a mark, with the line ends it has, and its format.
    /// `None` when it is not text in UTF-8 or UTF-16.
    pub fn read(bytes: &[u8]) -> Option<(String, Self)> {
        let (encoding, mark, text) = if let Some(rest) = bytes.strip_prefix(b"\xef\xbb\xbf") {
            (Encoding::Utf8, true, String::from_utf8(rest.to_vec()).ok()?)
        } else if let Some(rest) = bytes.strip_prefix(b"\xff\xfe") {
            (Encoding::Utf16Le, true, from_utf16(rest, u16::from_le_bytes)?)
        } else if let Some(rest) = bytes.strip_prefix(b"\xfe\xff") {
            (Encoding::Utf16Be, true, from_utf16(rest, u16::from_be_bytes)?)
        } else {
            (Encoding::Utf8, false, String::from_utf8(bytes.to_vec()).ok()?)
        };
        // Text has no zero bytes. A program or a picture may still be valid UTF-8.
        if text.contains('\0') {
            return None;
        }
        let line_end = LineEnd::of(&text);
        Some((text, Self { encoding, mark, line_end }))
    }

    /// The bytes of `text` in this format. Line ends are taken as they are in `text`.
    pub fn write(self, text: &str) -> Vec<u8> {
        let units = |bytes: fn(u16) -> [u8; 2]| text.encode_utf16().flat_map(bytes).collect::<Vec<u8>>();
        let (mark, body): (&[u8], Vec<u8>) = match self.encoding {
            Encoding::Utf8 => (b"\xef\xbb\xbf", text.as_bytes().to_vec()),
            Encoding::Utf16Le => (b"\xff\xfe", units(u16::to_le_bytes)),
            Encoding::Utf16Be => (b"\xfe\xff", units(u16::to_be_bytes)),
        };
        if self.mark { [mark, &body].concat() } else { body }
    }
}

fn from_utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> Option<String> {
    let (pairs, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    char::decode_utf16(pairs.iter().map(|&pair| unit(pair))).collect::<Result<_, _>>().ok()
}

impl LineEnd {
    pub fn of(text: &str) -> Self {
        let all = memchr::memchr_iter(b'\n', text.as_bytes()).count();
        let with_return = text.matches("\r\n").count();
        match with_return {
            0 => Self::Lf,
            n if n == all => Self::CrLf,
            _ => Self::Mixed,
        }
    }
}

/// `new` as the person would have saved it over `old`. Models write plain UTF-8 with `\n`
/// whatever the file had before; what they did not mean to change stays.
///
/// Content that already has the old form, and anything that is not text, is left alone.
pub(crate) fn keep_format(old: &[u8], new: Vec<u8>) -> Vec<u8> {
    let Some((old_text, format)) = TextFormat::read(old) else { return new };
    let Some((new_text, given)) = TextFormat::read(&new) else { return new };
    if old_text.is_empty() {
        return new;
    }
    let text = match format.line_end {
        // Somebody who writes `\r\n` on purpose means it.
        LineEnd::Lf => new_text,
        LineEnd::CrLf if given.line_end == LineEnd::Lf => new_text.replace('\n', "\r\n"),
        LineEnd::Mixed if given.line_end == LineEnd::Lf => keep_mixed(&old_text, &new_text),
        _ => new_text,
    };
    // A new mark is a wish too, but its absence is not.
    let format = if given.mark { given } else { format };
    format.write(&text)
}

/// Each line that is still there keeps its own end; new lines get the more common one.
fn keep_mixed(old: &str, new: &str) -> String {
    let split = |text: &'_ str| -> Vec<(String, bool)> {
        text.split_inclusive('\n')
            .map(|line| {
                let body = line.strip_suffix('\n').unwrap_or(line);
                let plain = body.strip_suffix('\r').filter(|_| line.ends_with('\n'));
                (plain.unwrap_or(body).to_owned(), plain.is_some())
            })
            .collect()
    };
    let (old, new) = (split(old), split(new));
    let same = |(a, b): &(&(String, bool), &(String, bool))| a.0 == b.0;
    let head = old.iter().zip(&new).take_while(same).count();
    let most = old.len().min(new.len()) - head;
    let tail = old.iter().rev().zip(new.iter().rev()).take(most).take_while(same).count();
    let usual = old.iter().filter(|line| line.1).count() * 2 > old.len();
    let last = new.len();
    let mut out = String::new();
    for (i, (line, _)) in new.iter().enumerate() {
        let with_return = if i < head {
            old[i].1
        } else if i >= last - tail {
            old[old.len() - (last - i)].1
        } else {
            usual
        };
        out.push_str(line);
        out.push_str(if with_return { "\r\n" } else { "\n" });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keep(old: &[u8], new: &str) -> Vec<u8> {
        keep_format(old, new.as_bytes().to_vec())
    }

    /// STATE-075, STATE-076, STATE-077, STATE-070.
    #[test]
    fn an_edit_keeps_the_form_of_the_file() {
        assert_eq!(keep(b"a\r\nb\r\n", "a\nc\n"), b"a\r\nc\r\n");
        assert_eq!(keep(b"a\nb\n", "a\r\nb\r\n"), b"a\r\nb\r\n", "asked for");
        assert_eq!(keep(b"\xef\xbb\xbfa\n", "b\n"), b"\xef\xbb\xbfb\n");
        assert_eq!(keep(b"\xef\xbb\xbfa\n", "\u{feff}b\n"), b"\xef\xbb\xbfb\n", "one mark, not two");
        assert_eq!(keep(b"\xff\xfea\0\r\0\n\0", "é\n"), b"\xff\xfe\xe9\0\r\0\n\0");
        assert_eq!(keep(b"\xfe\xff\0a", "b"), b"\xfe\xff\0b");
        assert_eq!(keep(b"a\0b\r\n", "x\n"), b"x\n", "not a text");
        assert_eq!(keep(b"\x89PNG\r\n\x1a\n", "x\n"), b"x\n");
        assert_eq!(keep(b"", "x\n"), b"x\n");
        assert_eq!(keep_format(b"a\r\n", vec![0xff, 0x00]), [0xff, 0x00]);
    }

    #[test]
    fn mixed_line_ends_stay_where_they_were() {
        let old = b"one\r\ntwo\nthree\r\nfour\r\nfive\n";
        assert_eq!(keep(old, "one\ntwo\nTHREE\nfour\nfive\n"), b"one\r\ntwo\nTHREE\r\nfour\r\nfive\n");
        assert_eq!(keep(old, "one\ntwo\n"), b"one\r\ntwo\n");
        assert_eq!(
            keep(old, "zero\none\ntwo\nthree\nfour\nfive"),
            b"zero\r\none\r\ntwo\nthree\r\nfour\r\nfive\n".to_vec()
        );
    }
}
