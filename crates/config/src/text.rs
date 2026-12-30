//! Turns the bytes of a file that anybody may have written into text for the model and the
//! person: the same text for both, with nothing hidden in it.

use std::fmt::Write;

use crate::check::is_hidden;

/// The text, and what is worth telling about it. `Err` says why it isn't text.
pub(crate) fn decode(bytes: &[u8]) -> Result<(String, Vec<String>), String> {
    let mut notes = Vec::new();
    let text = if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        String::from_utf8_lossy(rest).into_owned()
    } else if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        utf16(rest, u16::from_le_bytes)
    } else if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        utf16(rest, u16::from_be_bytes)
    } else if bytes.contains(&0) {
        return Err("it is not a text file".into());
    } else {
        match std::str::from_utf8(bytes) {
            Ok(text) => text.to_owned(),
            Err(_) => {
                notes.push("It is not UTF-8, so some letters may be wrong. Please save it as UTF-8.".into());
                bytes.iter().map(|byte| char::from(*byte)).collect()
            }
        }
    };
    Ok((text.replace("\r\n", "\n").replace('\r', "\n"), notes))
}

fn utf16(bytes: &[u8], read: fn([u8; 2]) -> u16) -> String {
    let units = bytes.as_chunks::<2>().0.iter().map(|pair| read(*pair));
    char::decode_utf16(units).map(|letter| letter.unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
}

/// Cuts at the end of a line, so that neither a letter nor "NEVER push" is cut in two.
pub(crate) fn cut(bytes: &[u8]) -> &[u8] {
    match bytes.iter().rposition(|byte| *byte == b'\n') {
        Some(end) => &bytes[..=end],
        None => {
            let start = bytes.iter().rposition(|byte| byte & 0xC0 != 0x80).unwrap_or(0);
            &bytes[..start]
        }
    }
}

/// Writes characters nobody can see as `<U+200B>`, and says how many there were. Joiners inside
/// a word of another script or an emoji have a purpose and stay.
pub(crate) fn show_hidden(text: &str) -> (String, usize) {
    if text.bytes().all(|byte| matches!(byte, b'\n' | b'\t' | 0x20..=0x7E)) {
        return (text.to_owned(), 0);
    }
    let mut out = String::with_capacity(text.len());
    let mut count = 0;
    let mut letters = text.chars().peekable();
    let mut before = ' ';
    while let Some(letter) = letters.next() {
        let after = letters.peek().copied().unwrap_or(' ');
        let joins = matches!(letter, '\u{200c}' | '\u{200d}')
            && [before, after].iter().all(|near| !near.is_ascii() && (!is_hidden(*near)));
        if is_hidden(letter) && !matches!(letter, '\n' | '\t') && !joins {
            count += 1;
            // Writing to a String can't fail.
            let _ = write!(out, "<U+{:04X}>", letter as u32);
        } else {
            out.push(letter);
        }
        before = letter;
    }
    (out, count)
}

/// Which bytes of Markdown are code. Nothing in there is an import or a comment.
pub(crate) fn code_ranges(text: &str) -> Vec<std::ops::Range<usize>> {
    let mut ranges = Vec::new();
    let mut fence: Option<(usize, u8, usize)> = None;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let body = line.trim_start_matches(' ');
        let mark = body.bytes().next().unwrap_or(0);
        let run = body.bytes().take_while(|byte| *byte == mark).count();
        let is_fence = matches!(mark, b'`' | b'~') && run >= 3;
        match fence {
            Some((start, open, length)) => {
                if is_fence && mark == open && run >= length && body[run..].trim().is_empty() {
                    ranges.push(start..at + line.len());
                    fence = None;
                }
            }
            None if is_fence && !(mark == b'`' && body[run..].contains('`')) => fence = Some((at, mark, run)),
            None => spans(line, at, &mut ranges),
        }
        at += line.len();
    }
    if let Some((start, ..)) = fence {
        ranges.push(start..text.len());
    }
    ranges
}

fn spans(line: &str, offset: usize, ranges: &mut Vec<std::ops::Range<usize>>) {
    let bytes = line.as_bytes();
    let run_at = |at: usize| bytes[at..].iter().take_while(|byte| **byte == b'`').count();
    let mut at = 0;
    while at < bytes.len() {
        let run = run_at(at);
        if run == 0 {
            at += 1;
            continue;
        }
        let mut close = at + run;
        while close < bytes.len() && run_at(close) != run {
            close += run_at(close).max(1);
        }
        if close < bytes.len() {
            ranges.push(offset + at..offset + close + run);
            at = close + run;
        } else {
            at += run;
        }
    }
}

/// Takes `<!-- comments -->` out, except in code.
pub(crate) fn without_comments(text: &str) -> String {
    if !text.contains("<!--") {
        return text.to_owned();
    }
    let code = code_ranges(text);
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    let mut at = 0;
    while let Some(start) = text[at..].find("<!--").map(|start| at + start) {
        if let Some(range) = code.iter().find(|range| range.contains(&start)) {
            at = range.end;
            continue;
        }
        let Some(end) = text[start..].find("-->").map(|end| start + end + 3) else { break };
        out.push_str(&text[from..start]);
        // A comment on lines of its own leaves no empty line behind.
        let alone = out.is_empty() || out.ends_with('\n');
        from = if alone && text[end..].starts_with('\n') { end + 1 } else { end };
        at = from;
    }
    out.push_str(&text[from..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AGENT-306.
    #[test]
    fn every_encoding_becomes_text() {
        assert_eq!(decode(b"\xEF\xBB\xBFa\r\nb").unwrap(), ("a\nb".into(), vec![]));
        let wide: Vec<u8> = "\u{feff}é한\n".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(decode(&wide).unwrap().0, "é한\n");
        let (text, notes) = decode(b"caf\xE9").unwrap();
        assert_eq!((text.as_str(), notes.len()), ("café", 1));
        assert!(decode(b"\x89PNG\0\0").is_err());
    }

    /// AGENT-304.
    #[test]
    fn a_cut_is_at_a_line_end() {
        assert_eq!(cut("one\nNEVER push".as_bytes()), b"one\n");
        assert_eq!(cut(&"ab한".as_bytes()[..4]), b"ab");
    }

    /// AGENT-307, SAFE-118.
    #[test]
    fn hidden_characters_are_shown() {
        assert_eq!(show_hidden("a\u{200b}b\u{e0041}\u{202e}"), ("a<U+200B>b<U+E0041><U+202E>".into(), 3));
        for fine in ["👩\u{200d}💻", "می\u{200c}خواهم", "a\tb\n", "한글 é"] {
            assert_eq!(show_hidden(fine), (fine.into(), 0));
        }
    }

    #[test]
    fn comments_go_and_code_stays() {
        assert_eq!(without_comments("a\n<!-- x\ny -->\nb `<!-- c -->`\n"), "a\nb `<!-- c -->`\n");
        assert_eq!(without_comments("```\n<!-- a -->\n```\n<!-- open"), "```\n<!-- a -->\n```\n<!-- open");
    }
}
