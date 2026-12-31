//! Attached pictures, small and in the terminal itself, where it can draw them.
//!
//! The terminal gets a picture once and is told that it belongs to a certain character. That
//! character is then written like any other, so a picture moves, is covered and goes away with the
//! text around it, and nothing of it is ever left behind.

use std::{
    io::Cursor,
    sync::atomic::{AtomicU8, Ordering},
};

use image::{ImageFormat, ImageReader, Limits};

use crate::terminal::base64;

/// So much room one gets, in cells.
pub const MOST_COLS: usize = 24;
pub const MOST_ROWS: usize = 6;
/// What a cell has on a sharp screen, nearly everywhere.
const CELL: (u32, u32) = (20, 40);
/// One call to the terminal holds no more than this.
const PIECE: usize = 4_096;
/// A picture that needs more memory than this stays a name.
const MOST_MEMORY: u64 = 256 * 1024 * 1024;

/// The character that stands for a piece of a picture, and the marks that say which row and column
/// of it, in the order of the kitty graphics protocol.
const PIECE_OF_PICTURE: char = '\u{10eeee}';
const NUMBERS: [char; MOST_COLS] = [
    '\u{305}', '\u{30d}', '\u{30e}', '\u{310}', '\u{312}', '\u{33d}', '\u{33e}', '\u{33f}', '\u{346}',
    '\u{34a}', '\u{34b}', '\u{34c}', '\u{350}', '\u{351}', '\u{352}', '\u{357}', '\u{35b}', '\u{363}',
    '\u{364}', '\u{365}', '\u{366}', '\u{367}', '\u{368}', '\u{369}',
];

/// Take away every picture that was sent.
pub const FORGET_ALL: &[u8] = b"\x1b_Ga=d,d=A,q=2\x1b\\";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Small {
    /// The terminal knows it by this number, which is also the color its characters have.
    pub id: u8,
    pub cols: usize,
    pub rows: usize,
    /// Base64 of a PNG that is just as large as it is shown.
    data: String,
}

impl Small {
    /// `None` when it can't be read. Then its name has to do.
    pub fn of(bytes: &[u8]) -> Option<Self> {
        static NEXT: AtomicU8 = AtomicU8::new(0);
        let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
        let mut limits = Limits::default();
        limits.max_alloc = Some(MOST_MEMORY);
        reader.limits(limits);
        let picture = reader.decode().ok()?;
        let most = (MOST_COLS as u32 * CELL.0, MOST_ROWS as u32 * CELL.1);
        // One that is small already isn't blown up.
        let picture = if picture.width() > most.0 || picture.height() > most.1 {
            picture.thumbnail(most.0, most.1)
        } else {
            picture
        };
        let mut png = Vec::new();
        picture.write_to(&mut Cursor::new(&mut png), ImageFormat::Png).ok()?;
        let cells = |size: u32, cell: u32, most: usize| (size.div_ceil(cell) as usize).clamp(1, most);
        Some(Self {
            // 16 to 255: the first ones are colors that a theme may change on the way.
            id: 16 + NEXT.fetch_add(1, Ordering::Relaxed) % 240,
            cols: cells(picture.width(), CELL.0, MOST_COLS),
            rows: cells(picture.height(), CELL.1, MOST_ROWS),
            data: base64(&png),
        })
    }

    /// Hands it to the terminal, in pieces, so that keys come through between them.
    pub fn codes(&self) -> Vec<u8> {
        let pieces: Vec<&[u8]> = self.data.as_bytes().chunks(PIECE).collect();
        let mut out = Vec::with_capacity(self.data.len() + pieces.len() * 16 + 64);
        for (at, piece) in pieces.iter().enumerate() {
            let more = u8::from(at + 1 < pieces.len());
            let head = if at == 0 {
                format!("\x1b_Ga=T,U=1,q=2,f=100,i={},c={},r={},m={more};", self.id, self.cols, self.rows)
            } else {
                format!("\x1b_Gq=2,m={more};")
            };
            out.extend_from_slice(head.as_bytes());
            out.extend_from_slice(piece);
            out.extend_from_slice(b"\x1b\\");
        }
        out
    }
}

/// What stands in one cell of a picture.
pub fn piece(row: usize, col: usize) -> String {
    [PIECE_OF_PICTURE, NUMBERS[row], NUMBERS[col]].iter().collect()
}

/// Whether this terminal draws pictures where such characters stand. Others that say they can draw
/// need another way, and inside a multiplexer nobody can know.
pub fn can_draw(variable: &dyn Fn(&str) -> String) -> bool {
    let has = |name: &str| !variable(name).is_empty();
    let term = variable("TERM");
    let knows = term.contains("kitty") || term.contains("ghostty") || variable("TERM_PROGRAM") == "ghostty";
    knows && !["TMUX", "STY", "ZELLIJ"].into_iter().any(has)
}

#[cfg(test)]
mod tests {
    use image::{DynamicImage, RgbImage};

    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut out = Vec::new();
        // Noise, so that it can't be made small by packing it.
        let picture = RgbImage::from_fn(width, height, |x, y| {
            image::Rgb([(x * 7 + y * 13) as u8, (x * y) as u8, y as u8])
        });
        DynamicImage::from(picture).write_to(&mut Cursor::new(&mut out), ImageFormat::Png).unwrap();
        out
    }

    /// TUI-343: a large picture is made small first, and sent in pieces.
    #[test]
    fn a_picture_gets_its_place_and_goes_out_in_pieces() {
        let small = Small::of(&png(3_000, 1_000)).unwrap();
        assert_eq!((small.cols, small.rows), (24, 4));
        let codes = String::from_utf8(small.codes()).unwrap();
        let pieces: Vec<&str> = codes.split_terminator("\x1b\\").collect();
        assert!(pieces.len() > 1 && pieces.iter().all(|piece| piece.len() <= PIECE + 64));
        assert!(pieces[0].starts_with(&format!("\x1b_Ga=T,U=1,q=2,f=100,i={},c=24,r=4,m=1;", small.id)));
        assert!(pieces.last().unwrap().starts_with("\x1b_Gq=2,m=0;"));
        assert!(codes.len() < 600_000, "{} bytes", codes.len());
        let point = Small::of(&png(1, 1)).unwrap();
        assert_eq!((point.cols, point.rows), (1, 1));
        assert_ne!(point.id, small.id);
        assert_eq!(Small::of(b"\x89PNG and then nothing"), None);
    }

    #[test]
    fn only_terminals_that_are_known_to_get_pictures() {
        let with = |all: &[(&str, &str)]| {
            let all: Vec<(String, String)> =
                all.iter().map(|(name, value)| ((*name).into(), (*value).into())).collect();
            can_draw(&|name: &str| {
                all.iter()
                    .find(|(known, _)| known == name)
                    .map(|(_, value)| value.clone())
                    .unwrap_or_default()
            })
        };
        assert!(
            with(&[("TERM", "xterm-kitty")])
                && with(&[("TERM", "xterm-256color"), ("TERM_PROGRAM", "ghostty")])
        );
        assert!(!with(&[("TERM", "xterm-kitty"), ("TMUX", "/tmp/x")]));
        assert!(!with(&[("TERM", "xterm-256color"), ("TERM_PROGRAM", "vscode")]));
    }
}
