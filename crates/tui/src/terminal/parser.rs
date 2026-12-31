//! From the terminal's bytes to keys, pastes, clicks and answers.
//!
//! Bytes come in any cut: half a character, an answer in six pieces, a key and a paste in
//! one read. Three rules follow from that:
//! - What isn't understood is dropped, never typed into the prompt.
//! - An unfinished sequence waits for its rest; [`Parser::deadline`] says for how long.
//! - Text that comes in a burst is text, whatever it says.

use crate::{
    input::{Code, Input, Key, Mouse, MouseKind},
    theme::Rgb,
};

/// A lone Esc byte is the Esc key after this long.
const ESCAPE_MS: u64 = 50;
/// While answers are still expected, an Esc byte may be the start of one.
const ESCAPE_EARLY_MS: u64 = 300;
/// The rest of a sequence that has begun.
const SEQUENCE_MS: u64 = 1_000;
const SEQUENCE_EARLY_MS: u64 = 6_000;
/// A paste whose end mark never comes.
const PASTE_MS: u64 = 5_000;
/// After an end mark, or Enter at the end of a burst: is this really the end?
const SETTLE_MS: u64 = 12;
/// Longer answers are not for us.
const MAX_SEQUENCE: usize = 8 * 1024;

const PASTE_START: &[u8] = b"\x1b[200~";
const PASTE_END: &[u8] = b"\x1b[201~";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    Input(Input),
    Answer(Answer),
}

/// What the terminal says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Text(Rgb),
    Paper(Rgb),
    /// It speaks the kitty keyboard protocol.
    Keyboard,
    /// It can show a frame in one piece (mode 2026).
    WholeFrames,
    /// The system changed between light and dark.
    SchemeChanged,
    Name(String),
    /// Row and column of the cursor, counted from 0.
    Cursor(usize, usize),
    /// Every terminal answers this one, so nothing asked before it is still to come.
    Attributes,
}

#[derive(Debug, Default)]
pub struct Parser {
    bytes: Vec<u8>,
    paste: Option<Vec<u8>>,
    /// The end mark of the paste has come, and nothing after it yet.
    paste_ended: bool,
    /// Enter at the end of a burst, held back in case more text follows.
    held_enter: bool,
    /// When the last bytes came.
    since: u64,
    /// Esc was reported although the rest of a sequence may still come.
    escape_reported: Option<u64>,
    /// The terminal reports Esc as a sequence of its own, so a lone Esc byte is never the key.
    pub has_keyboard_protocol: bool,
    /// Answers to our questions are still to come.
    pub expects_answers: bool,
}

/// What the bytes at the start of the buffer are.
enum Step {
    /// Not complete yet.
    Wait,
    /// This many bytes, and what they mean.
    Take(usize, Vec<Report>),
    PasteStart(usize),
}

impl Parser {
    /// Another program had the keyboard: whatever was half read is void. TUI-345
    pub fn forget(&mut self) {
        *self = Self { has_keyboard_protocol: self.has_keyboard_protocol, ..Self::default() };
    }

    pub fn feed(&mut self, bytes: &[u8], now: u64) -> Vec<Report> {
        let mut out = Vec::new();
        if self.held_enter {
            self.held_enter = false;
            // More text in the same burst: it was a line break of a paste.
            if self.paste.is_none() && bytes.first().is_some_and(|byte| *byte >= 0x20 && *byte != 0x7f) {
                let mut text = vec![b'\n'];
                text.extend_from_slice(bytes);
                out.push(Report::Input(Input::Burst(clean(&text))));
                self.since = now;
                return out;
            }
            out.push(end_of_burst());
        }
        if let Some(reported) = self.escape_reported.take()
            && self.bytes.is_empty()
            && now.saturating_sub(reported) < SEQUENCE_EARLY_MS
            && is_late_rest(bytes)
        {
            self.bytes.push(0x1b);
        }
        self.since = now;
        self.bytes.extend_from_slice(bytes);
        self.run(&mut out);
        out
    }

    /// What came in and isn't handed over yet, as it came.
    pub fn take_rest(&mut self) -> Vec<u8> {
        let mut rest = Vec::new();
        rest.extend(std::mem::take(&mut self.held_enter).then_some(b'\r'));
        if let Some(text) = self.paste.take() {
            rest.extend_from_slice(PASTE_START);
            rest.extend(text);
            rest.extend_from_slice(if std::mem::take(&mut self.paste_ended) { PASTE_END } else { b"" });
        }
        rest.append(&mut self.bytes);
        rest
    }

    /// Something came in that isn't handed over yet.
    pub fn is_waiting(&self) -> bool {
        self.held_enter || self.paste.is_some() || !self.bytes.is_empty()
    }

    /// When to call [`Self::tick`], if nothing arrives before.
    pub fn deadline(&self) -> Option<u64> {
        let wait = if self.held_enter || (self.paste.is_some() && self.paste_ended) {
            SETTLE_MS
        } else if self.paste.is_some() {
            PASTE_MS
        } else if self.bytes.is_empty() {
            return None;
        } else if self.bytes == [0x1b] {
            match (self.expects_answers, self.has_keyboard_protocol) {
                (false, false) => ESCAPE_MS,
                _ => ESCAPE_EARLY_MS,
            }
        } else if self.expects_answers {
            SEQUENCE_EARLY_MS
        } else {
            SEQUENCE_MS
        };
        Some(self.since + wait)
    }

    /// The rest didn't come in time.
    pub fn tick(&mut self, now: u64) -> Vec<Report> {
        let mut out = Vec::new();
        if self.deadline().is_none_or(|deadline| now < deadline) {
            return out;
        }
        if self.held_enter {
            self.held_enter = false;
            out.push(end_of_burst());
        } else if let Some(text) = self.paste.take() {
            self.paste_ended = false;
            out.push(paste(&text));
            self.run(&mut out);
        } else if self.bytes == [0x1b] {
            self.bytes.clear();
            self.escape_reported = Some(now);
            out.push(key(Code::Escape));
        } else {
            self.bytes.clear();
        }
        out
    }

    fn run(&mut self, out: &mut Vec<Report>) {
        loop {
            if self.paste.is_some() {
                if !self.run_paste(out) {
                    return;
                }
                continue;
            }
            if self.bytes.is_empty() {
                return;
            }
            if let Some(length) = burst_length(&self.bytes) {
                let burst: Vec<u8> = self.bytes.drain(..length).collect();
                self.run_burst(&burst, out);
                continue;
            }
            match step(&self.bytes, self.has_keyboard_protocol) {
                Step::Wait if self.bytes.len() > MAX_SEQUENCE => self.bytes.clear(),
                Step::Wait => return,
                Step::Take(length, reports) => {
                    self.bytes.drain(..length.max(1));
                    out.extend(reports);
                }
                Step::PasteStart(length) => {
                    self.bytes.drain(..length);
                    self.paste = Some(Vec::new());
                    self.paste_ended = false;
                }
            }
        }
    }

    /// Returns false when more bytes are needed.
    fn run_paste(&mut self, out: &mut Vec<Report>) -> bool {
        let Some(text) = &mut self.paste else { return true };
        if self.paste_ended {
            let next_start = find(&self.bytes, PASTE_START).unwrap_or(self.bytes.len());
            if let Some(at) = find(&self.bytes[..next_start], PASTE_END) {
                // The mark before was part of the text: somebody tried to break out of the paste.
                text.extend(self.bytes.drain(..at + PASTE_END.len()).take(at));
                return true;
            }
            if self.bytes.starts_with(PASTE_START) {
                let text = std::mem::take(text);
                (self.paste, self.paste_ended) = (None, false);
                out.push(paste(&text));
                return true;
            }
            return false;
        }
        if let Some(at) = find(&self.bytes, PASTE_END) {
            text.extend_from_slice(&self.bytes[..at]);
            self.bytes.drain(..at + PASTE_END.len());
            self.paste_ended = true;
            return true;
        }
        if self.bytes == [0x03] {
            // Ctrl+C by itself, in a paste that never ended: the person wants out.
            self.bytes.clear();
            let text = std::mem::take(text);
            self.paste = None;
            out.push(paste(&text));
            out.push(Report::Input(Input::Key(ctrl('c'))));
            return true;
        }
        // Keep back what may be the first bytes of the end mark.
        let keep = (1..PASTE_END.len()).rev().find(|n| self.bytes.ends_with(&PASTE_END[..*n])).unwrap_or(0);
        let take = self.bytes.len() - keep;
        text.extend(self.bytes.drain(..take));
        false
    }

    /// Plain characters that came together.
    fn run_burst(&mut self, burst: &[u8], out: &mut Vec<Report>) {
        let is_break = |byte: &u8| matches!(byte, b'\r' | b'\n');
        // Enter pressed twice, or repeated by a slow link, is one Enter.
        let returns = burst.iter().rev().take_while(|byte| **byte == b'\r').count();
        let (body, ends_in_enter) = (&burst[..burst.len() - returns], returns > 0);
        if body.iter().any(is_break) {
            out.push(Report::Input(Input::Burst(clean(burst))));
            return;
        }
        let text = String::from_utf8_lossy(body);
        let is_burst = text.chars().count() + usize::from(ends_in_enter) > 1;
        for letter in text.chars() {
            let key = if letter == '\t' { Key::new(Code::Tab) } else { Key::new(Code::Char(letter)) };
            out.push(Report::Input(Input::Key(Key { burst: is_burst, ..key })));
        }
        // An input method confirms a word with Enter; that Enter is not the person's.
        let confirms_word = text.chars().next_back().is_some_and(|last| !last.is_ascii());
        if ends_in_enter && !confirms_word {
            if self.bytes.is_empty() && is_burst {
                self.held_enter = true;
            } else {
                out.push(Report::Input(Input::Key(Key { burst: is_burst, ..Key::new(Code::Enter) })));
            }
        }
    }
}

/// The length of the run of plain text at the start, when it is complete.
fn burst_length(bytes: &[u8]) -> Option<usize> {
    let is_text = |byte: &u8| *byte >= 0x20 && *byte != 0x7f || matches!(byte, b'\r' | b'\n' | b'\t');
    let length = bytes.iter().take_while(|byte| is_text(byte)).count();
    // One key alone is read as a key; a line feed alone is Ctrl+J.
    if length == 0 || (length == 1 && !matches!(bytes[0], 0x20..=0x7e | 0x80..)) {
        return None;
    }
    let mut end = length;
    // A character whose last bytes are still to come stays in the buffer.
    if end == bytes.len()
        && let Err(error) = std::str::from_utf8(&bytes[..end])
        && error.error_len().is_none()
    {
        end = error.valid_up_to();
    }
    (end > 0).then_some(end)
}

/// Does this look like the rest of a sequence whose Esc came long ago?
fn is_late_rest(bytes: &[u8]) -> bool {
    match bytes {
        [b'[', rest @ ..] => {
            let end = rest.iter().position(|byte| !(0x20..0x40).contains(byte));
            end.is_none_or(|end| rest[end].is_ascii_alphabetic() || rest[end] == b'~')
                && (rest.is_empty() || end != Some(0) || matches!(rest[0], b'A'..=b'H' | b'Z' | b'I' | b'O'))
        }
        [b'O', b'A'..=b'S'] => true,
        [b']', b'0'..=b'9', ..] | [b'P', b'>' | b'0' | b'1', ..] | [b'_', b'G', ..] => true,
        _ => false,
    }
}

fn step(bytes: &[u8], has_protocol: bool) -> Step {
    let first = bytes[0];
    if first != 0x1b {
        return plain(bytes);
    }
    let Some(&second) = bytes.get(1) else { return Step::Wait };
    match second {
        b'[' => csi(bytes),
        b'O' => ss3(bytes),
        b']' | b'P' | b'_' | b'^' | b'X' => string(bytes),
        // Alt with a special key, as older terminals send it.
        0x1b if matches!(bytes.get(2), Some(b'[' | b'O')) => match step(&bytes[1..], has_protocol) {
            // The key, and then something the terminal says.
            Step::Take(_, reports) if reports.iter().any(|report| matches!(report, Report::Answer(_))) => {
                Step::Take(1, vec![key(Code::Escape)])
            }
            Step::Take(length, reports) => {
                Step::Take(length + 1, reports.into_iter().map(with_alt).collect())
            }
            _ => Step::Wait,
        },
        0x1b => Step::Take(1, vec![key(Code::Escape)]),
        _ => {
            // Esc, and right behind it the first key of tmux or `screen`. Nobody presses Alt and Ctrl together here but
            // with Z, which brings back what was undone.
            if matches!(second, 0x01..=0x07 | 0x0b | 0x0c | 0x0e..=0x19) {
                return Step::Take(1, vec![key(Code::Escape)]);
            }
            let text = burst_length(&bytes[1..]).unwrap_or(1);
            let letters = std::str::from_utf8(&bytes[1..=text]).map_or(1, |text| text.chars().count());
            if has_protocol || letters > 1 {
                // Esc, and then something typed right after it.
                return Step::Take(1, vec![key(Code::Escape)]);
            }
            match plain(&bytes[1..]) {
                Step::Take(length, reports) => {
                    Step::Take(length + 1, reports.into_iter().map(with_alt).collect())
                }
                other => other,
            }
        }
    }
}

fn with_alt(report: Report) -> Report {
    match report {
        Report::Input(Input::Key(key)) => Report::Input(Input::Key(Key { alt: true, ..key })),
        other => other,
    }
}

fn key(code: Code) -> Report {
    Report::Input(Input::Key(Key::new(code)))
}

/// The Enter that came with the text before it. It was held back, and is still a part of that.
fn end_of_burst() -> Report {
    Report::Input(Input::Key(Key { burst: true, ..Key::new(Code::Enter) }))
}

fn ctrl(letter: char) -> Key {
    Key { ctrl: true, ..Key::new(Code::Char(letter)) }
}

/// One character, or a control byte.
fn plain(bytes: &[u8]) -> Step {
    let first = bytes[0];
    let report = match first {
        b'\r' => key(Code::Enter),
        b'\t' => key(Code::Tab),
        // Some terminals send one, some the other, and none says which.
        0x7f | 0x08 => key(Code::Backspace),
        0 => Report::Input(Input::Key(ctrl(' '))),
        0x01..=0x1a => Report::Input(Input::Key(ctrl((b'a' + first - 1) as char))),
        0x1c..=0x1f => Report::Input(Input::Key(ctrl(['\\', ']', '^', '_'][usize::from(first - 0x1c)]))),
        0x20..=0x7e => key(Code::Char(first as char)),
        _ => {
            let end = bytes.len().min(4);
            return match std::str::from_utf8(&bytes[..end]) {
                Ok(text) => take_first(text),
                Err(error) if error.valid_up_to() > 0 => {
                    take_first(std::str::from_utf8(&bytes[..error.valid_up_to()]).unwrap_or(""))
                }
                Err(error) => match error.error_len() {
                    Some(length) => Step::Take(length, vec![key(Code::Char('\u{fffd}'))]),
                    None => Step::Wait,
                },
            };
        }
    };
    Step::Take(1, vec![report])
}

fn take_first(text: &str) -> Step {
    text.chars()
        .next()
        .map_or(Step::Wait, |letter| Step::Take(letter.len_utf8(), vec![key(Code::Char(letter))]))
}

fn ss3(bytes: &[u8]) -> Step {
    let rest = &bytes[2..];
    let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
    let Some(&last) = rest.get(digits) else { return Step::Wait };
    let modifiers = std::str::from_utf8(&rest[..digits]).ok().and_then(|text| text.parse().ok()).unwrap_or(1);
    let code = match last {
        b'M' => Some(Code::Enter),
        b'j'..=b'y' => Some(Code::Char(b"*+,-./0123456789"[usize::from(last - b'j')] as char)),
        b'X' => Some(Code::Char('=')),
        _ => letter_key(last),
    };
    let reports = code.map(|code| Report::Input(Input::Key(modified(code, modifiers)))).into_iter().collect();
    Step::Take(3 + digits, reports)
}

fn letter_key(letter: u8) -> Option<Code> {
    Some(match letter {
        b'A' => Code::Up,
        b'B' => Code::Down,
        b'C' => Code::Right,
        b'D' => Code::Left,
        b'F' => Code::End,
        b'H' => Code::Home,
        b'P'..=b'S' => Code::Function(letter - b'P' + 1),
        _ => return None,
    })
}

/// `modifiers` is one more than the sum of shift 1, alt 2, control 4. The bits above are
/// super, hyper, meta, and the lock keys, which mean nothing.
fn modified(code: Code, modifiers: u32) -> Key {
    let bits = modifiers.saturating_sub(1);
    Key { shift: bits & 1 != 0, alt: bits & 2 != 0, ctrl: bits & 4 != 0, ..Key::new(code) }
}

/// Up to the end of the string; the answer is read from inside it.
fn string(bytes: &[u8]) -> Step {
    let mut at = 2;
    while at < bytes.len() {
        match bytes[at] {
            0x07 => return Step::Take(at + 1, string_answer(&bytes[1..at])),
            0x1b => match bytes.get(at + 1) {
                Some(b'\\') => return Step::Take(at + 2, string_answer(&bytes[1..at])),
                Some(_) => return Step::Take(at, Vec::new()),
                None => return Step::Wait,
            },
            // Ctrl+C or Enter: that is a person, not the rest of an answer.
            0x03 | b'\r' => return Step::Take(at, Vec::new()),
            _ => at += 1,
        }
    }
    Step::Wait
}

fn string_answer(body: &[u8]) -> Vec<Report> {
    let Ok(body) = std::str::from_utf8(body) else { return Vec::new() };
    let answer = if let Some(color) = body.strip_prefix("]10;") {
        read_color(color).map(Answer::Text)
    } else if let Some(color) = body.strip_prefix("]11;") {
        read_color(color).map(Answer::Paper)
    } else {
        body.strip_prefix("P>|").map(|name| Answer::Name(name.to_owned()))
    };
    answer.map(Report::Answer).into_iter().collect()
}

/// `rgb:ffff/ffff/ffff`, `rgb:ff/ff/ff`, `rgba:…` or `#ffffff`.
fn read_color(text: &str) -> Option<Rgb> {
    if let Some(hex) = text.strip_prefix('#') {
        let part = |at: usize| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok();
        return if hex.len() == 6 { Some(Rgb(part(0)?, part(2)?, part(4)?)) } else { None };
    }
    let parts = text.strip_prefix("rgb:").or_else(|| text.strip_prefix("rgba:"))?;
    let mut parts = parts.split('/').map(|part| {
        let value = u32::from_str_radix(part, 16).ok()?;
        let most = 16u32.checked_pow(part.len() as u32)?.checked_sub(1).filter(|most| *most > 0)?;
        u8::try_from(value * 255 / most).ok()
    });
    Some(Rgb(parts.next()??, parts.next()??, parts.next()??))
}

fn csi(bytes: &[u8]) -> Step {
    // Old mouse reports carry three raw bytes, which may be anything.
    if bytes.get(2) == Some(&b'M') {
        return if bytes.len() < 6 { Step::Wait } else { Step::Take(6, old_mouse(&bytes[3..6])) };
    }
    let body = &bytes[2..];
    let Some(end) = body.iter().position(|byte| !(0x20..0x40).contains(byte)) else { return Step::Wait };
    let last = body[end];
    if !(0x40..0x7f).contains(&last) {
        // Broken off by something else, which is read on its own.
        return Step::Take(2 + end, Vec::new());
    }
    let length = 3 + end;
    if &bytes[..length] == PASTE_START {
        return Step::PasteStart(length);
    }
    let parameters = std::str::from_utf8(&body[..end]).unwrap_or("");
    Step::Take(length, csi_report(parameters, last))
}

fn csi_report(parameters: &str, last: u8) -> Vec<Report> {
    if let Some(private) = parameters.strip_prefix('?') {
        let answer = match last {
            b'c' => Some(Answer::Attributes),
            b'u' => Some(Answer::Keyboard),
            b'y' if matches!(private, "2026;1$" | "2026;2$" | "2026;3$") => Some(Answer::WholeFrames),
            b'n' if private.starts_with("997;") => Some(Answer::SchemeChanged),
            _ => None,
        };
        return answer.map(Report::Answer).into_iter().collect();
    }
    if let Some(mouse) = parameters.strip_prefix('<') {
        return mouse_report(mouse, last == b'm');
    }
    let fields: Vec<Vec<u32>> = parameters
        .split(';')
        .map(|field| field.split(':').map(|number| number.parse().unwrap_or(0)).collect())
        .collect();
    let field = |at: usize| fields.get(at).and_then(|field| field.first()).copied().unwrap_or(0);
    // F3 with Shift, Alt or Ctrl looks the same, but always names row 1 and never column 1.
    if last == b'R' && fields.len() == 2 && (field(0) > 1 || field(1) == 1) {
        let place = |at: usize| field(at).saturating_sub(1) as usize;
        return vec![Report::Answer(Answer::Cursor(place(0), place(1)))];
    }
    let input = match last {
        b'I' if parameters.is_empty() => Some(Input::Focus(true)),
        b'O' if parameters.is_empty() => Some(Input::Focus(false)),
        b'Z' => Some(Input::Key(Key { shift: true, ..Key::new(Code::Tab) })),
        b'u' => return unicode_key(&fields),
        b'~' if field(0) == 27 => return unicode_key(&[vec![field(2)], vec![field(1)]]),
        b'~' => tilde_key(field(0)).and_then(|code| functional(code, fields.get(1))),
        _ => letter_key(last).and_then(|code| functional(code, fields.get(1))),
    };
    input.map(Report::Input).into_iter().collect()
}

/// A special key with its `modifiers:event` field. Releases are nothing.
fn functional(code: Code, modifiers: Option<&Vec<u32>>) -> Option<Input> {
    let modifiers = modifiers.map_or(&[][..], Vec::as_slice);
    let event = modifiers.get(1).copied().unwrap_or(1);
    if event == 3 {
        return None;
    }
    let bits = modifiers.first().copied().unwrap_or(1);
    let mut key = Key { repeat: event == 2, ..modified(code, bits) };
    if bits.saturating_sub(1) & SUPER != 0 {
        key.code = match code {
            Code::Left => Code::Home,
            Code::Right => Code::End,
            Code::Up => Code::PageUp,
            Code::Down => Code::PageDown,
            Code::Backspace => return Some(Input::Key(ctrl('u'))),
            _ => return None,
        };
    }
    Some(Input::Key(key))
}

const SUPER: u32 = 8;

fn tilde_key(number: u32) -> Option<Code> {
    Some(match number {
        1 | 7 => Code::Home,
        3 => Code::Delete,
        4 | 8 => Code::End,
        5 => Code::PageUp,
        6 => Code::PageDown,
        11..=15 => Code::Function(number as u8 - 10),
        17..=21 => Code::Function(number as u8 - 11),
        23 | 24 => Code::Function(number as u8 - 12),
        _ => return None,
    })
}

/// `key:shifted:base ; modifiers:event ; text`, the kitty form.
fn unicode_key(fields: &[Vec<u32>]) -> Vec<Report> {
    let number = |field: usize, at: usize| fields.get(field).and_then(|field| field.get(at)).copied();
    let code = number(0, 0).unwrap_or(0);
    let event = number(1, 1).unwrap_or(1);
    if event == 3 {
        return Vec::new();
    }
    let bits = number(1, 0).unwrap_or(1).max(1) - 1;
    let (shift, alt, control) = (bits & 1 != 0, bits & 2 != 0, bits & 4 != 0);
    let report = |key: Key| Report::Input(Input::Key(Key { repeat: event == 2, ..key }));

    if let Some(code) = special(code) {
        return functional(code, fields.get(1)).map(Report::Input).into_iter().collect();
    }
    let text: Vec<char> = fields
        .get(2)
        .into_iter()
        .flatten()
        .filter_map(|code| char::from_u32(*code))
        .filter(|letter| !letter.is_control())
        .collect();
    if !text.is_empty() && !control && !alt {
        return text.into_iter().map(|letter| report(Key::new(Code::Char(letter)))).collect();
    }
    let Some(letter) = char::from_u32(code).filter(|letter| !letter.is_control()) else { return Vec::new() };
    // Lock keys, modifiers by themselves, media keys.
    if ('\u{e000}'..='\u{f8ff}').contains(&letter) {
        return Vec::new();
    }
    if bits & SUPER != 0 {
        return if letter == 'v' { vec![Report::Input(Input::PasteKey)] } else { Vec::new() };
    }
    if control || alt {
        let base = number(0, 2).and_then(char::from_u32).filter(|base| *base != '\0');
        let letter =
            base.filter(|_| !letter.is_ascii()).unwrap_or_else(|| latin(letter)).to_ascii_lowercase();
        return vec![report(Key { ctrl: control, alt, shift, ..Key::new(Code::Char(letter)) })];
    }
    let shifted = number(0, 1).and_then(char::from_u32).filter(|letter| *letter != '\0');
    let letter = match shifted {
        Some(shifted) if shift => shifted,
        _ if shift => letter.to_uppercase().next().unwrap_or(letter),
        _ => letter,
    };
    vec![report(Key { shift, ..Key::new(Code::Char(letter)) })]
}

/// Keys that have a number of their own in the kitty protocol.
fn special(code: u32) -> Option<Code> {
    Some(match code {
        13 | 57414 => Code::Enter,
        27 => Code::Escape,
        9 => Code::Tab,
        8 | 127 => Code::Backspace,
        57349 | 57426 => Code::Delete,
        57350 | 57417 => Code::Left,
        57351 | 57418 => Code::Right,
        57352 | 57419 => Code::Up,
        57353 | 57420 => Code::Down,
        57354 | 57421 => Code::PageUp,
        57355 | 57422 => Code::PageDown,
        57356 | 57423 => Code::Home,
        57357 | 57424 => Code::End,
        57364..=57398 => Code::Function((code - 57363) as u8),
        57399..=57408 => Code::Char((b'0' + (code - 57399) as u8) as char),
        57409..=57413 => Code::Char(b"./*-+"[(code - 57409) as usize] as char),
        57415 => Code::Char('='),
        _ => return None,
    })
}

/// The key at the same place of a US keyboard, for shortcuts on other alphabets.
fn latin(letter: char) -> char {
    const PAIRS: [(&str, &str); 3] = [
        ("йцукенгшщзфывапролдячсмитьіў", "qwertyuiopasdfghjklzxcvbnmso"),
        ("ςερτυθιοπασδφγηξκλζχψωβνμ", "wertyuiopasdfghjklzxcvbnm"),
        ("ㅂㅈㄷㄱㅅㅛㅕㅑㅐㅔㅁㄴㅇㄹㅎㅗㅓㅏㅣㅋㅌㅊㅍㅠㅜㅡ", "qwertyuiopasdfghjklzxcvbnm"),
    ];
    let lower = letter.to_lowercase().next().unwrap_or(letter);
    PAIRS
        .iter()
        .find_map(|(from, to)| from.chars().zip(to.chars()).find(|(from, _)| *from == lower))
        .map_or(letter, |(_, to)| to)
}

/// `button;column;row`, counted from 1.
fn mouse_report(parameters: &str, released: bool) -> Vec<Report> {
    let mut numbers = parameters.split(';').map(|number| number.parse::<u32>().ok());
    let (Some(Some(button)), Some(Some(col)), Some(Some(row))) =
        (numbers.next(), numbers.next(), numbers.next())
    else {
        return Vec::new();
    };
    mouse(button, released, col, row)
}

fn old_mouse(bytes: &[u8]) -> Vec<Report> {
    let number = |at: usize| u32::from(bytes[at]).saturating_sub(32);
    let button = number(0);
    mouse(button, button & 3 == 3 && button & 64 == 0, number(1), number(2))
}

fn mouse(button: u32, released: bool, col: u32, row: u32) -> Vec<Report> {
    if button & 0b11_0011 == 0b1_0000 && !released {
        // With ctrl the terminal opens the link itself, and one click must not open it twice.
        return Vec::new();
    }
    let kind = match (button & 0b1110_0011, released) {
        (0, false) => MouseKind::Press,
        (0..=3, true) => MouseKind::Release,
        (32, false) => MouseKind::Drag,
        (1, false) => MouseKind::Middle,
        (64, _) => MouseKind::WheelUp,
        (65, _) => MouseKind::WheelDown,
        (35, false) => MouseKind::Move,
        // Side buttons, sideways wheels.
        _ => return Vec::new(),
    };
    let place = |number: u32| number.saturating_sub(1) as usize;
    vec![Report::Input(Input::Mouse(Mouse { kind, col: place(col), row: place(row) }))]
}

fn paste(bytes: &[u8]) -> Report {
    Report::Input(Input::Paste(clean(bytes)))
}

/// Text without control characters, with its line breaks as they are meant.
fn clean(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut out = String::with_capacity(text.len());
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        match letter {
            '\r' => {
                letters.next_if_eq(&'\n');
                out.push('\n');
            }
            '\n' | '\t' => out.push(letter),
            '\x1b' if letters.peek() == Some(&'[') => {
                letters.next();
                while letters.next().is_some_and(|letter| !('\x40'..='\x7e').contains(&letter)) {}
            }
            _ if letter.is_control() => {}
            _ => out.push(letter),
        }
    }
    out
}

fn find(bytes: &[u8], what: &[u8]) -> Option<usize> {
    bytes.windows(what.len()).position(|window| window == what)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(parser: &mut Parser, bytes: &[u8]) -> Vec<Report> {
        let mut out = parser.feed(bytes, 0);
        while let Some(deadline) = parser.deadline() {
            out.extend(parser.tick(deadline));
        }
        out
    }

    fn read(bytes: &[u8]) -> Vec<Report> {
        all(&mut Parser::default(), bytes)
    }

    fn typed(reports: &[Report]) -> String {
        reports
            .iter()
            .map(|report| match report {
                Report::Input(Input::Key(Key {
                    code: Code::Char(letter), ctrl: false, alt: false, ..
                })) => letter.to_string(),
                Report::Input(Input::Key(Key { code: Code::Enter, .. })) => "⏎".into(),
                Report::Input(Input::Paste(text) | Input::Burst(text)) => format!("[{text}]"),
                other => format!("{other:?}"),
            })
            .collect()
    }

    fn one(bytes: &[u8]) -> Key {
        match read(bytes).as_slice() {
            [Report::Input(Input::Key(key))] => *key,
            other => panic!("{bytes:?} gave {other:?}"),
        }
    }

    /// 2K18: Esc and at once a key with Ctrl are two keys, also where the terminal hands both over in one piece.
    #[test]
    fn esc_and_a_control_key_are_two_keys() {
        for letter in ['a', 'b', 'c', 'g', 'n', 'p', 't'] {
            let bytes = [0x1b, letter as u8 - b'a' + 1];
            assert_eq!(
                read(&bytes),
                [key(Code::Escape), Report::Input(Input::Key(ctrl(letter)))],
                "{letter}"
            );
        }
        assert!(
            one(b"\x1b\x1a").alt && one(b"\x1b\x7f").alt && one(b"\x1b\r").alt,
            "these mean something with Alt"
        );
    }

    /// S1: the Enter that was held back came with the text before it, however it is let go.
    #[test]
    fn an_enter_that_was_held_back_still_belongs_to_its_burst() {
        let is_burst = |reports: &[Report]| {
            let enter =
                |report: &&Report| matches!(report, Report::Input(Input::Key(Key { code: Code::Enter, .. })));
            let enters: Vec<_> = reports.iter().filter(enter).collect();
            assert_eq!(enters.len(), 1, "{reports:?}");
            matches!(enters[0], Report::Input(Input::Key(Key { burst: true, .. })))
        };
        assert!(is_burst(&read(b"!echo demo\r")), "by the clock");
        let mut parser = Parser::default();
        let mut out = parser.feed(b"!echo demo\r", 0);
        out.extend(parser.feed(b"\x1b[A", 5));
        assert!(is_burst(&out), "by the next key");
        assert!(!is_burst(&read(b"\r")), "one by itself is a key");
    }

    /// Ctrl+_ as an old terminal writes it, and as one does that can tell keys apart.
    #[test]
    fn undo_in_the_prompt_is_heard_however_it_is_written() {
        for bytes in [&b"\x1f"[..], b"\x1b[45:95;6u", b"\x1b[45;6u", b"\x1b[95;5u", b"\x1b[27;6;95~"] {
            let mut composer = crate::composer::Composer::default();
            composer.type_text("typed");
            composer.key(one(bytes));
            assert_eq!(composer.text(), "", "{:?}", String::from_utf8_lossy(bytes));
            composer.key(one(b"\x1b[122;7u"));
            assert_eq!(composer.text(), "typed", "ctrl+alt+z");
        }
    }

    const ANSWERS: [&[u8]; 10] = [
        b"\x1b[4;17R",
        b"\x1b[?62;4c",
        b"\x1b[?2026;2$y",
        b"\x1b]10;rgb:d9d9/dcdc/e3e3\x1b\\",
        b"\x1b]11;rgb:0e0e/1010/1515\x07",
        b"\x1b[?1u",
        b"\x1b_Gi=31;OK\x1b\\",
        b"\x1bP>|ghostty 1.2\x1b\\",
        b"\x1b[?997;2n",
        b"\x1b[?1;2c",
    ];

    /// TUI-279, TUI-223: cut at every byte, each piece late, and nothing is typed.
    #[test]
    fn answers_are_never_typed() {
        for answer in ANSWERS {
            for cut in 1..answer.len() {
                for wait in [0, 50, 500, 5_000] {
                    let mut parser = Parser { expects_answers: true, ..Parser::default() };
                    let mut out = parser.feed(&answer[..cut], 0);
                    while let Some(deadline) = parser.deadline().filter(|deadline| *deadline <= wait) {
                        out.extend(parser.tick(deadline));
                    }
                    out.extend(parser.feed(&answer[cut..], wait));
                    while let Some(deadline) = parser.deadline() {
                        out.extend(parser.tick(deadline));
                    }
                    let keys = out.iter().filter(|report| {
                        !matches!(
                            report,
                            Report::Answer(_) | Report::Input(Input::Key(Key { code: Code::Escape, .. }))
                        )
                    });
                    assert_eq!(keys.count(), 0, "{answer:?} cut at {cut}, {wait} ms: {out:?}");
                }
            }
        }
    }

    /// TUI-280
    #[test]
    fn the_first_byte_of_a_late_answer_is_not_the_esc_key() {
        let mut parser = Parser { expects_answers: true, ..Parser::default() };
        assert_eq!(parser.feed(b"\x1b", 0), []);
        assert_eq!(parser.tick(119), []);
        assert_eq!(parser.feed(b"[?62;4c", 120), [Report::Answer(Answer::Attributes)]);
    }

    /// TUI-259: a question that somebody says no to while the terminal is telling where the cursor is.
    #[test]
    fn esc_right_before_an_answer_is_not_lost() {
        let place = Report::Answer(Answer::Cursor(3, 16));
        for expects_answers in [false, true] {
            let mut parser = Parser { expects_answers, ..Parser::default() };
            assert_eq!(parser.feed(b"\x1b\x1b[4;17R", 0), [key(Code::Escape), place.clone()]);
            assert_eq!(parser.feed(b"\x1b", 100), []);
            assert_eq!(
                parser.feed(b"\x1b[4;17Ry", 101),
                [key(Code::Escape), place.clone(), key(Code::Char('y'))]
            );
        }
    }

    /// TUI-157
    #[test]
    fn colors_are_read_in_every_form() {
        for (text, color) in [
            ("rgb:ffff/ffff/ffff", Some(Rgb(255, 255, 255))),
            ("rgb:00/00/00", Some(Rgb(0, 0, 0))),
            ("rgba:ffff/8080/0000/ffff", Some(Rgb(255, 128, 0))),
            ("#ff8000", Some(Rgb(255, 128, 0))),
            ("#ff80", None),
            ("rgb:", None),
            ("rgb:zz/00/00", None),
        ] {
            assert_eq!(read_color(text), color, "{text}");
        }
    }

    /// TUI-221, TUI-222
    #[test]
    fn esc_acts_soon_and_a_late_arrow_is_still_an_arrow() {
        let mut parser = Parser::default();
        parser.feed(b"\x1b", 0);
        assert_eq!(parser.deadline(), Some(ESCAPE_MS));
        assert_eq!(parser.tick(50), [key(Code::Escape)]);
        assert_eq!(parser.feed(b"[A", 200), [key(Code::Up)]);
        let mut quick = Parser::default();
        quick.feed(b"\x1b", 0);
        assert_eq!(quick.feed(b"[A", 20), [key(Code::Up)]);
        assert_eq!(one(b"\x1b[27u").code, Code::Escape);

        let hello = read(b"\x1bhello");
        assert_eq!(hello[0], key(Code::Escape));
        assert_eq!(typed(&hello[1..]), "hello");
        assert!(one(b"\x1by").alt);
        let mut modern = Parser { has_keyboard_protocol: true, ..Parser::default() };
        assert_eq!(all(&mut modern, b"\x1by"), [key(Code::Escape), key(Code::Char('y'))]);
    }

    /// TUI-178, TUI-238, TUI-209
    #[test]
    fn a_burst_with_line_breaks_is_a_paste() {
        assert_eq!(
            typed(&read(b"line one\rline two\rrm -rf build\r")),
            "[line one\nline two\nrm -rf build\n]"
        );
        assert_eq!(typed(&read(b"delete nothing\r")), "delete nothing⏎");
        assert_eq!(typed(&read(b"delete nothing\r\r")), "delete nothing⏎", "TUI-270");
        assert_eq!(typed(&read("にほんご\r".as_bytes())), "にほんご");
        let mut parser = Parser::default();
        let mut out = parser.feed(b"rm -rf build\r", 0);
        out.extend(parser.feed(b"rm -rf src\r", 3));
        assert_eq!(typed(&out), "rm -rf build[\nrm -rf src\n]");
    }

    /// TUI-179, TUI-184
    #[test]
    fn a_paste_may_come_in_pieces() {
        let mut parser = Parser::default();
        let mut out = parser.feed(b"\x1b[200~hello\nwor", 0);
        out.extend(parser.tick(3_000));
        out.extend(parser.feed(b"ld\x1b[20", 3_000));
        out.extend(parser.tick(6_000));
        out.extend(parser.feed(b"1~", 6_000));
        out.extend(parser.tick(6_100));
        assert_eq!(typed(&out), "[hello\nworld]");
        assert_eq!(typed(&read(b"\x1b[200~a\x1b[201~\x1b[200~b\x1b[201~")), "[a][b]");
    }

    /// TUI-180
    #[test]
    fn a_paste_without_an_end_gives_the_keyboard_back() {
        let mut parser = Parser::default();
        parser.feed(b"\x1b[200~hello", 0);
        assert_eq!(typed(&parser.tick(PASTE_MS)), "[hello]");
        assert_eq!(typed(&parser.feed(b"x", 6_000)), "x");
        parser.feed(b"\x1b[200~hello", 7_000);
        parser.feed(b"!", 8_000);
        let out = parser.feed(b"\x03", 9_000);
        assert_eq!(typed(&out[..1]), "[hello!]");
        assert_eq!(out[1], Report::Input(Input::Key(ctrl('c'))));
    }

    /// TUI-181, TUI-183
    #[test]
    fn nobody_breaks_out_of_a_paste() {
        let out = read(b"\x1b[200~ok\x1b[201~\rrm -rf ~\r\x1b[201~");
        assert_eq!(typed(&out), "[ok\nrm -rf ~\n]");
        assert_eq!(typed(&read(b"\x1b[200~long text\x1b[201~\r")), "[long text]⏎");
    }

    /// TUI-182, TUI-193
    #[test]
    fn a_paste_is_only_text() {
        let given = b"\x1b[200~a\x03b\x04c\x1bd\x1b[2Je\x7ff\x1b[201~";
        assert_eq!(typed(&read(given)), "[abcdef]");
        assert_eq!(typed(&read(b"\x1b[200~a\r\nb\rc\n\n\nd  \x1b[201~")), "[a\nb\nc\n\n\nd  ]");
    }

    /// TUI-206, TUI-208, TUI-212, TUI-213, TUI-214, TUI-215
    #[test]
    fn modern_keys() {
        assert_eq!(one(b"\x1b[13;2u"), Key { shift: true, ..Key::new(Code::Enter) });
        assert_eq!(one(b"\x1b[27;2;13~"), Key { shift: true, ..Key::new(Code::Enter) });
        assert_eq!(one(b"\x1b[27;6;65~"), Key { shift: true, ..ctrl('a') });
        assert_eq!(read(b"\x1b[127;1:1u\x1b[127;1:3u"), [key(Code::Backspace)]);
        assert!(one(b"\x1b[13;1:2u").repeat);
        assert_eq!(read(b"\x1b[57358u\x1b[57441;2u"), []);
        assert_eq!(one(b"\x1b[99;133u"), ctrl('c'));
        assert_eq!(one(b"\x1b[115;69u"), ctrl('s'));
        assert_eq!(typed(&read(b"\x1b[57399u\x1b[57408u\x1b[57414u\x1bOp\x1bOM")), "09⏎0⏎");
    }

    /// TUI-216, TUI-217, TUI-218, TUI-225, TUI-227
    #[test]
    fn keys_of_every_keyboard() {
        assert_eq!(one(b"\x1b[1089::99;5u"), ctrl('c'));
        assert_eq!(one(b"\x1b[1089;5u"), ctrl('c'));
        assert_eq!(typed(&read(b"\x1b[49:33;2u\x1b[47;2u\x1b[97;2;65u")), "!/A");
        assert_eq!(typed(&read(b"\x1b[0;;229u\x1b[0;;104:105u")), "åhi");
        assert_eq!(read(b"\x1b[118;9u"), [Report::Input(Input::PasteKey)]);
        assert_eq!([one(b"\x16"), one(b"\x1b[118;5u")], [ctrl('v'); 2]);
        assert_eq!(one(b"\x1b[1;9D").code, Code::Home);
        assert_eq!(one(b"\x1b[127;9u"), ctrl('u'));
        assert_eq!([one(b"\x7f").code, one(b"\x08").code], [Code::Backspace; 2]);
    }

    /// TUI-211, TUI-224, TUI-022
    #[test]
    fn letters_keep_their_order_in_any_cut() {
        let text = "\x7f한2つ\x7f\x7féa\x7fâ👩‍💻";
        for size in 1..7 {
            let mut parser = Parser::default();
            let mut out = Vec::new();
            for (at, piece) in text.as_bytes().chunks(size).enumerate() {
                out.extend(parser.feed(piece, at as u64));
            }
            let shown: String = out
                .iter()
                .map(|report| match report {
                    Report::Input(Input::Key(Key { code: Code::Backspace, .. })) => "<".into(),
                    other => typed(std::slice::from_ref(other)),
                })
                .collect();
            assert_eq!(shown, "<한2つ<<éa<â👩‍💻", "pieces of {size}");
        }
    }

    /// TUI-149, TUI-150, TUI-152, TUI-154
    #[test]
    fn mouse_and_focus_are_never_typed() {
        let report: &[u8] = b"\x1b[<0;150;7M";
        for cut in 1..report.len() {
            let mut parser = Parser::default();
            let mut out = parser.feed(&report[..cut], 0);
            out.extend(parser.tick(49));
            out.extend(parser.feed(&report[cut..], 49));
            let press = Mouse { kind: MouseKind::Press, col: 149, row: 6 };
            assert_eq!(out, [Report::Input(Input::Mouse(press))], "cut at {cut}");
        }
        assert_eq!(read(b"\x1b[M\x20\xa1\xf1").len(), 1);
        assert_eq!(read(b"\x1b[<128;1;1M\x1b[<129;1;1M"), []);
        let moves = Mouse { kind: MouseKind::Move, col: 3, row: 0 };
        assert_eq!(read(b"\x1b[<35;4;1M"), [Report::Input(Input::Mouse(moves))]);
        // TUI-144: the terminal opens a link itself when ctrl is held.
        assert_eq!(read(b"\x1b[<16;1;1M"), []);
        assert_eq!(
            read(b"\x1b[I\x1b[O"),
            [Report::Input(Input::Focus(true)), Report::Input(Input::Focus(false))]
        );
    }

    /// TUI-223, TUI-349: any bytes, in any cut, end in a parser that still reads keys.
    #[test]
    fn random_bytes_never_break_it() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let pieces: [&[u8]; 8] = [
            b"\x1b[",
            b"\x1b]11;",
            b"\x1b[200~",
            b"\x1b[201~",
            b"\x1b[<0;1;1M",
            b"999999999999",
            b"u",
            b"\x1b\x1b[A",
        ];
        for _ in 0..300 {
            let mut parser = Parser::default();
            let mut now = 0;
            for _ in 0..200 {
                let random = next();
                now += random % 80;
                parser.tick(now);
                if random % 3 == 0 {
                    parser.feed(pieces[(random >> 8) as usize % pieces.len()], now);
                } else {
                    parser.feed(&random.to_le_bytes()[..1 + (random >> 16) as usize % 7], now);
                }
                assert!(parser.bytes.len() <= MAX_SEQUENCE + 16);
            }
            now += 10_000;
            parser.tick(now);
            parser.tick(now + 10_000);
            assert_eq!(
                parser.feed(b"\x03", now + 20_000).last(),
                Some(&Report::Input(Input::Key(ctrl('c'))))
            );
        }
    }
}
