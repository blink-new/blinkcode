//! What we switch on in the terminal, and the bytes that switch all of it off again.
//!
//! The way back is constant bytes, so that a panic hook and a signal can send it without
//! allocating or waiting for a lock.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use crate::Rgb;

/// Terminals differ in what they can be asked. An old console would print the newer codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Modern,
    Basic,
    /// Modern, and what is done goes into the terminal's own scrollback. The mouse stays the
    /// terminal's too, for its wheel and for marking text.
    Inline,
    /// Nothing is switched on: words alone, for a screen reader.
    Bare,
}

/// The kind that a panic or a signal has to undo.
static CURRENT: AtomicU8 = AtomicU8::new(0);
/// The person leaves the mouse to the terminal.
static WITHOUT_MOUSE: AtomicBool = AtomicBool::new(false);

pub fn leave_out_mouse(without: bool) {
    WITHOUT_MOUSE.store(without, Ordering::SeqCst);
}

fn mouse() -> &'static [u8] {
    if WITHOUT_MOUSE.load(Ordering::SeqCst) { b"" } else { MOUSE }
}

/// Save the title; use the second screen, without automatic wrapping, and with a wheel that
/// isn't turned into arrow keys; report pastes and focus.
const ENTER: &[u8] = b"\x1b[22;2t\x1b[?1049h\x1b[?7l\x1b[?1007s\x1b[?1007l\x1b[?2004h\x1b[?1004h";
const ENTER_INLINE: &[u8] = b"\x1b[22;2t\x1b[?7l\x1b[?2004h\x1b[?1004h\x1b[>4;2m\x1b[<99u\x1b[>7u\x1b[?2031h";
/// Keys that can be told apart. Levels left behind by a killed program go first.
const ENTER_MODERN: &[u8] = b"\x1b[>4;2m\x1b[<99u\x1b[>7u\x1b[?2031h";
/// Clicks, moves with a button and without one, in a form without a limit for wide windows.
const MOUSE: &[u8] = b"\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1006h";
/// Another program, or attaching from another terminal, may have reset these.
const REFRESH: &[u8] = b"\x1b[?2004h\x1b[>4;2m\x1b[=7;1u";
/// Some terminals answer this at once with the focus as it is, so it never goes out because of a report.
pub const FOCUS_REPORTS: &[u8] = b"\x1b[?1004h";

/// Colors, keyboard, whole frames, name, and where the cursor is after it was put to [`PLACE_ASKED`].
/// The last one is answered by every terminal, so it says that nothing before it is still to come.
pub const QUESTIONS: &[u8] =
    b"\x1b]10;?\x1b\\\x1b]11;?\x1b\\\x1b[?u\x1b[?2026$p\x1b[>0q\x1b[2;1H\x1b[6n\x1b[c";
/// The same without that place: what stands on the screen counts, and so does its cursor.
pub const QUESTIONS_INLINE: &[u8] = b"\x1b]10;?\x1b\\\x1b]11;?\x1b\\\x1b[?u\x1b[?2026$p\x1b[>0q\x1b[c";
/// Row and column, counted from 0.
pub const PLACE_ASKED: (usize, usize) = (1, 0);
pub const COLOR_QUESTIONS: &[u8] = b"\x1b]10;?\x1b\\\x1b]11;?\x1b\\";
/// Asked last of all, and nowhere else: when the answer is here, no key report is still under way, and no answer
/// to an earlier question. Every terminal since the VT100 says that it is well.
pub const LAST_QUESTION: &[u8] = b"\x1b[5n";
pub const LAST_ANSWER: &[u8] = b"\x1b[0n";

/// End a sequence that was cut off, and a frame that was never finished. Then everything
/// back. The keyboard level goes before the second screen, because each screen has its own.
const LEAVE: &[u8] = b"\x1b\\\x1b[?2026l\x1b[0m\x1b[?1004l\x1b[?2004l\x1b[?1007r\x1b[?7h\x1b[0 q\x1b[?25h\x1b[?1049l\x1b[23;2t";
const LEAVE_MODERN: &[u8] = b"\x1b\\\x1b[?2026l\x1b]8;;\x1b\\\x1b[0m\x1b[?2031l\x1b[<u\x1b[>4;0m\x1b[?1006l\x1b[?1003l\x1b[?1002l\x1b[?1000l\x1b[?1004l\x1b[?2004l\x1b[?1007r\x1b[?7h\x1b[0 q\x1b[?25h\x1b[?1049l\x1b[23;2t";

/// Without the second screen there is none to leave, and that code would move the cursor.
const LEAVE_INLINE: &[u8] = b"\x1b\\\x1b[?2026l\x1b]8;;\x1b\\\x1b[0m\x1b[?2031l\x1b[<u\x1b[>4;0m\x1b[?1004l\x1b[?2004l\x1b[?7h\x1b[0 q\x1b[?25h\x1b[23;2t";

/// The cursor has a color of ours. Whoever has one from their shell keeps it as long as we don't touch it.
static COLORED: AtomicBool = AtomicBool::new(false);
/// First the end of a sequence that was cut off. An older console of Windows drops one that ends before a `;`,
/// and the terminal behind it would keep our color for good.
const CURSOR_BACK: &[u8] = if cfg!(windows) { b"\x1b\\\x1b]112;\x1b\\" } else { b"\x1b\\\x1b]112\x1b\\" };

/// A cursor of this color, or the terminal's own again.
pub fn cursor_color(color: Option<Rgb>) -> Vec<u8> {
    COLORED.store(color.is_some(), Ordering::SeqCst);
    color.map_or_else(
        || CURSOR_BACK.to_vec(),
        |Rgb(red, green, blue)| format!("\x1b]12;#{red:02x}{green:02x}{blue:02x}\x1b\\").into_bytes(),
    )
}

/// Before [`Kind::leave`], also from a signal: nothing, when the cursor is as we found it.
pub fn leave_cursor() -> &'static [u8] {
    if COLORED.swap(false, Ordering::SeqCst) { CURSOR_BACK } else { b"" }
}

impl Kind {
    /// It understands questions about colors and keys.
    pub fn is_modern(self) -> bool {
        matches!(self, Self::Modern | Self::Inline)
    }

    pub fn set_current(self) {
        let number = match self {
            Self::Modern => 0,
            Self::Basic => 1,
            Self::Inline => 2,
            Self::Bare => 3,
        };
        CURRENT.store(number, Ordering::SeqCst);
    }

    pub fn current() -> Self {
        match CURRENT.load(Ordering::SeqCst) {
            0 => Self::Modern,
            1 => Self::Basic,
            2 => Self::Inline,
            _ => Self::Bare,
        }
    }

    /// Set again what others may have reset.
    pub fn refresh(self) -> Vec<u8> {
        match self {
            Self::Modern => [mouse(), REFRESH].concat(),
            Self::Inline => REFRESH.to_vec(),
            Self::Basic | Self::Bare => Vec::new(),
        }
    }

    pub fn of(term: &str) -> Self {
        let is_basic = term.is_empty() || ["linux", "vt100", "vt220", "ansi", "cons25"].contains(&term);
        if is_basic { Self::Basic } else { Self::Modern }
    }

    pub fn enter(self) -> Vec<u8> {
        match self {
            Self::Modern => [ENTER, mouse(), ENTER_MODERN].concat(),
            Self::Basic => ENTER.to_vec(),
            Self::Inline => ENTER_INLINE.to_vec(),
            Self::Bare => Vec::new(),
        }
    }

    pub const fn leave(self) -> &'static [u8] {
        match self {
            Self::Modern => LEAVE_MODERN,
            Self::Basic => LEAVE,
            Self::Inline => LEAVE_INLINE,
            Self::Bare => b"",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TUI-088, TUI-169, TUI-306, TUI-309
    #[test]
    fn everything_that_is_switched_on_is_switched_off() {
        for kind in [Kind::Modern, Kind::Basic, Kind::Inline] {
            let enter = String::from_utf8(kind.enter()).unwrap();
            let leave = String::from_utf8(kind.leave().to_vec()).unwrap();
            for mode in enter.split('\x1b').filter_map(|code| code.strip_prefix("[?")?.strip_suffix('h')) {
                assert!(leave.contains(&format!("\x1b[?{mode}l")), "{mode} stays on");
            }
            let at = |code: &str| leave.find(code).unwrap_or_else(|| panic!("{code:?} is missing"));
            assert!(at("\x1b[?2026l") < 5, "a frame that never ended comes first");
            if kind == Kind::Inline {
                assert!(!enter.contains("1049") && !leave.contains("1049") && !enter.contains("?1000h"));
                continue;
            }
            assert!(at("\x1b[?7h") < at("\x1b[?1049l") && at("\x1b[?25h") < at("\x1b[?1049l"));
        }
        let leave = String::from_utf8(LEAVE_MODERN.to_vec()).unwrap();
        assert!(leave.find("\x1b[<u") < leave.find("\x1b[?1049l"));
        assert!(leave.contains("\x1b[>4;0m"));
    }
}
