//! Turns the raw bytes of a terminal program into plain lines, in constant memory.

/// A line longer than this is handed on in pieces.
const LONGEST_PIECE: usize = 64 * 1024;
/// An escape string that never ends must not swallow the output behind it.
const LONGEST_ESCAPE: usize = 64 * 1024;

/// What the cleaner found. `Piece` is part of a line that is too long to hold.
#[derive(Debug, PartialEq, Eq)]
pub enum Found {
    Line(String),
    Piece(String),
    /// The body of an operating system command (`ESC ] … BEL`). Programs use it for titles
    /// and the clipboard; we use it to learn the working folder, see `Bash`.
    Command(Vec<u8>),
}

#[derive(Default)]
pub struct Cleaner {
    state: State,
    line: Vec<u8>,
    escape: Vec<u8>,
    returned: bool,
}

#[derive(Default, Clone, Copy, PartialEq)]
enum State {
    #[default]
    Text,
    Escape,
    Sequence,
    /// Inside a string of the kind the byte names. `]` is the one we look at.
    Command(u8),
    CommandEscape(u8),
}

impl Cleaner {
    pub fn push(&mut self, bytes: &[u8], found: &mut Vec<Found>) {
        let mut rest = bytes;
        while let Some(&byte) = rest.first() {
            // Nearly all output is plain text, which goes over in one piece.
            let plain = rest.iter().take(LONGEST_PIECE / 2).take_while(|byte| is_plain(**byte)).count();
            if self.state == State::Text && !self.returned && plain > 1 {
                self.line.extend_from_slice(&rest[..plain]);
                if self.line.len() >= LONGEST_PIECE {
                    self.piece(found);
                }
                rest = &rest[plain..];
            } else {
                self.byte(byte, found);
                rest = &rest[1..];
            }
        }
    }

    /// The text behind the last line end, such as a prompt that waits for an answer.
    pub fn open_line(&self) -> String {
        decode(&self.line)
    }

    pub fn finish(&mut self) -> Option<String> {
        (!self.line.is_empty()).then(|| decode(&std::mem::take(&mut self.line)))
    }

    fn byte(&mut self, byte: u8, found: &mut Vec<Found>) {
        match self.state {
            State::Text => self.text(byte, found),
            State::Escape => {
                self.state = match byte {
                    b'[' => State::Sequence,
                    b']' | b'P' | b'X' | b'^' | b'_' => State::Command(byte),
                    0x20..=0x2f => State::Escape,
                    _ => State::Text,
                }
            }
            State::Sequence => match byte {
                0x40..=0x7e => self.state = State::Text,
                b'\n' => self.again(byte, found),
                _ => {}
            },
            State::Command(kind) => match byte {
                0x07 => self.end_command(kind, found),
                0x1b => self.state = State::CommandEscape(kind),
                _ if self.escape.len() >= LONGEST_ESCAPE => {
                    self.escape.clear();
                    self.again(byte, found);
                }
                _ => self.escape.push(byte),
            },
            State::CommandEscape(kind) => {
                self.end_command(kind, found);
                if byte != b'\\' {
                    self.state = State::Escape;
                    self.byte(byte, found);
                }
            }
        }
    }

    fn again(&mut self, byte: u8, found: &mut Vec<Found>) {
        self.state = State::Text;
        self.text(byte, found);
    }

    fn end_command(&mut self, kind: u8, found: &mut Vec<Found>) {
        self.state = State::Text;
        let body = std::mem::take(&mut self.escape);
        if kind == b']' {
            found.push(Found::Command(body));
        }
    }

    fn text(&mut self, byte: u8, found: &mut Vec<Found>) {
        match byte {
            b'\n' => {
                self.returned = false;
                found.push(Found::Line(decode(&std::mem::take(&mut self.line))));
            }
            // A progress bar goes back to the start of its line and draws over it.
            b'\r' => self.returned = true,
            0x1b => self.state = State::Escape,
            0x08 => while self.line.pop().is_some_and(|byte| byte & 0xc0 == 0x80) {},
            b'\t' | 0x20..=0x7e | 0x80.. => {
                if std::mem::take(&mut self.returned) {
                    self.line.clear();
                }
                self.line.push(byte);
                if self.line.len() >= LONGEST_PIECE {
                    self.piece(found);
                }
            }
            _ => {}
        }
    }

    fn piece(&mut self, found: &mut Vec<Found>) {
        let mut end = self.line.len();
        while end > self.line.len() - 4 && self.line[end - 1] >= 0x80 {
            end -= 1;
        }
        let rest = self.line.split_off(end);
        found.push(Found::Piece(decode(&std::mem::replace(&mut self.line, rest))));
    }
}

fn is_plain(byte: u8) -> bool {
    byte >= 0x20 && byte != 0x7f
}

/// Text, without the control codes some programs write as two-byte characters.
fn decode(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    // All of them start with this byte.
    if memchr::memchr(0xc2, bytes).is_some() && text.chars().any(is_hidden_control) {
        text.chars().filter(|c| !is_hidden_control(*c)).collect()
    } else {
        text.into_owned()
    }
}

fn is_hidden_control(c: char) -> bool {
    ('\u{80}'..='\u{9f}').contains(&c)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(input: &[u8], step: usize) -> Vec<Found> {
        let mut cleaner = Cleaner::default();
        let mut found = Vec::new();
        for chunk in input.chunks(step) {
            cleaner.push(chunk, &mut found);
        }
        found.extend(cleaner.finish().map(Found::Line));
        found
    }

    fn line(text: &str) -> Found {
        Found::Line(text.into())
    }

    /// SAFE-066, SAFE-067: colors, titles, clearing and the clipboard never reach the text.
    #[test]
    fn escape_codes_vanish_wherever_the_chunks_end() {
        let input =
            "\u{1b}[1;31mred\u{1b}[0m é\r\n\u{1b}]52;c;U2VjcmV0\u{7}\u{1b}[2Jnext\u{1b}(B!\n".as_bytes();
        for step in 1..input.len() {
            let found = lines(input, step);
            assert_eq!(found, [line("red é"), Found::Command(b"52;c;U2VjcmV0".to_vec()), line("next!")]);
        }
    }

    #[test]
    fn only_the_last_state_of_a_progress_bar_stays() {
        assert_eq!(lines(b" 10%\r 50%\r100%\ndone\r\n", 3), [line("100%"), line("done")]);
        assert_eq!(lines(b"abc\x08\x08X\n", 1), [line("aX")]);
        assert_eq!(lines("é\u{8}e\n".as_bytes(), 1), [line("e")]);
    }

    /// SAFE-068
    #[test]
    fn an_escape_string_without_end_is_given_up() {
        let mut input = b"\x1bP".to_vec();
        input.extend(vec![b'x'; 3 * LONGEST_ESCAPE]);
        input.extend(b"\nend\n");
        let found = lines(&input, 4096);
        assert_eq!(found.last(), Some(&line("end")));
    }

    #[test]
    fn an_endless_line_comes_in_whole_characters() {
        let text = "é".repeat(LONGEST_PIECE);
        let found = lines(text.as_bytes(), 1000);
        let joined: String = found
            .into_iter()
            .map(|f| match f {
                Found::Line(text) | Found::Piece(text) => text,
                Found::Command(_) => unreachable!(),
            })
            .collect();
        assert_eq!(joined, text);
    }

    /// Whatever a program prints, the text is the same for every way it is cut, and holds no
    /// control code.
    #[test]
    fn the_text_never_depends_on_the_chunks() {
        let mut state = 5_u64;
        let mut next = move |below: usize| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) as usize % below
        };
        let parts: [&[u8]; 16] = [
            b"a",
            b"text ",
            b"\n",
            b"\r",
            b"\r\n",
            b"\t",
            b"\x08",
            b"\x1b",
            b"\x1b[31m",
            b"\x1b]0;t\x07",
            b"\x1bPx\x1b\\",
            "é🦀".as_bytes(),
            b"\xff",
            b"\xc2\x9b",
            b"\0",
            b"[",
        ];
        for _ in 0..20_000 {
            let input: Vec<u8> = (0..next(12)).flat_map(|_| parts[next(parts.len())].to_vec()).collect();
            let whole = lines(&input, input.len().max(1));
            assert_eq!(whole, lines(&input, 1 + next(5)), "{input:?}");
            for found in whole {
                if let Found::Line(text) = found {
                    assert!(!text.chars().any(|c| c.is_control() && c != '\t'), "{text:?} from {input:?}");
                }
            }
        }
    }
}
