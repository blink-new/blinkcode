//! The first thing a person sees: the name, where it is, where to write, and what it runs on.

use super::{
    foot::in_short,
    frame::{self, Place, put_row},
    letters::{self, Face},
    signs::{GAP, HANG, NARROW},
};
use crate::{
    app::PullRequest,
    areas::{Area, Hit},
    input::{Code, Key},
    screen::Screen,
    style::{ACCENT, SOFT, Style, TEXT, WARN},
    text::{self, Line},
};

pub struct Start<'a> {
    pub folder: &'a str,
    pub branch: Option<&'a str>,
    pub pull_request: Option<&'a PullRequest>,
    /// The terminal draws fine blocks itself.
    pub draws_sixths: bool,
    /// What the project brings and may not run yet.
    pub held: Option<String>,
    /// What the program has to say about the start.
    pub notes: Vec<Line>,
}

/// Where the parts of the first screen stand.
pub struct Arranged {
    rows: Vec<(usize, Place, Drawn)>,
    /// The row after the last one of the field to write in, when it has three.
    pub field_end: usize,
    /// The first row of the sign, large or small.
    top: usize,
    is_large: bool,
    draws_sixths: bool,
}

/// A row, with what a click on its parts does.
#[derive(Default)]
struct Drawn {
    line: Line,
    areas: Vec<(std::ops::Range<usize>, Hit)>,
}

impl Drawn {
    fn new(line: Line) -> Self {
        Self { line, areas: Vec::new() }
    }

    fn push(&mut self, words: &str, style: Style, hit: Hit) {
        let from = self.line.width();
        self.line.push(words, style);
        self.areas.push((from..self.line.width(), hit));
    }
}

/// A smaller window has the small face.
const ROWS_FOR_SIGN: usize = 20;
const FIELD: usize = 3;

impl Start<'_> {
    /// The parts in a window of `rows` rows, in its middle, with one blank row between them.
    pub fn arrange(&self, place: &Place, is_large: bool, rows: usize) -> Arranged {
        let known = self.known(place.width);
        // Beside the large sign there is air. The small one is as high as the two rows beside it.
        let (head, beside, first, folder) = if is_large {
            (letters::mark(None).len(), place.indented(letters::WIDTH + 4 - HANG), 1, 3)
        } else {
            (2, *place, 0, 1)
        };
        let needs = head + 1 + FIELD + 1 + 1 + if known.is_empty() { 0 } else { known.len() + 1 };
        let top = rows.saturating_sub(needs) / 2;
        let field_end = top + head + 1 + FIELD;
        let mut out =
            vec![(top + first, beside, self.name()), (top + folder, beside, self.folder(beside.width))];
        out.push((field_end + 1, *place, keys(place.width)));
        let known = known.into_iter().enumerate();
        out.extend(known.map(|(at, line)| (field_end + 3 + at, *place, line)));
        Arranged { rows: out, field_end, top, is_large, draws_sixths: self.draws_sixths }
    }

    /// Is there room for the large sign?
    pub fn is_large(cols: usize, rows: usize) -> bool {
        cols >= NARROW && rows >= ROWS_FOR_SIGN
    }

    /// Only the name and the folder, in the terminal's own scrollback.
    pub fn head(&self, width: usize) -> [Line; 2] {
        [self.name().line, self.folder(width).line]
    }

    fn name(&self) -> Drawn {
        let mut line = Line::new("Blink Code", TEXT.bold());
        line.push(&format!("{GAP}v{}", env!("CARGO_PKG_VERSION")), SOFT);
        Drawn::new(line)
    }

    /// `~/code/orders  /  main   #12 passed`
    fn folder(&self, width: usize) -> Drawn {
        let mut row = Drawn::new(folder(self.folder, self.branch, width, TEXT.bold()));
        if let Some(pull) = self.pull_request {
            let (words, style) = in_short(pull);
            if row.line.width() + words.len() + 3 <= width {
                row.line.push(GAP, TEXT);
                row.push(&words, style, Hit::Address(pull.url.clone()));
            }
        }
        row
    }

    /// What has to be known before the first prompt. Mostly nothing.
    fn known(&self, width: usize) -> Vec<Drawn> {
        let mut rows = self.notes.clone();
        if let Some(held) = &self.held {
            frame::fact("Trust", WARN.bold(), &Line::new(held, TEXT), width, &mut rows);
        }
        rows.into_iter().map(Drawn::new).collect()
    }
}

/// How to begin. In a narrow window the last line is missed the least.
fn keys(width: usize) -> Drawn {
    let next_mode = Key { shift: true, ..Key::new(Code::Tab) };
    let letter = |letter| Hit::Key(Key::new(Code::Char(letter)));
    let mut keys = vec![
        ("@", " files", letter('@')),
        ("/", " commands", letter('/')),
        ("?", " help", letter('?')),
        ("shift+tab", " permissions", Hit::Key(next_mode)),
        ("alt+p", " model", Hit::List("/model ")),
    ];
    let wide = GAP.len() + 1;
    for at in [3, 3, 0, 0] {
        let needs: usize = keys.iter().map(|(key, does, _)| key.len() + does.len() + wide).sum();
        if needs <= width + wide {
            break;
        }
        keys.remove(at);
    }
    let mut row = Drawn::default();
    for (key, does, hit) in keys {
        if !row.line.is_empty() {
            row.line.push(&" ".repeat(wide), TEXT);
        }
        let from = row.line.width();
        row.line.push(key, ACCENT.bold());
        row.line.push(does, SOFT);
        row.areas.push((from..row.line.width(), hit));
    }
    row
}

impl Arranged {
    /// `extra` rows of the field stand below its usual end, and move what comes after it. The sign looks as
    /// it does `ms` after the start.
    pub fn draw(&self, screen: &mut Screen, place: &Place, extra: usize, rows: usize, ms: Option<u64>) {
        for (at, place, Drawn { line, areas }) in &self.rows {
            let row = if *at < self.field_end { *at } else { at + extra };
            if row >= rows {
                continue;
            }
            put_row(screen, place, row, line);
            let moved = |(cols, hit): &(std::ops::Range<usize>, Hit)| {
                Area::new(row, place.left + cols.start..place.left + cols.end, hit.clone())
            };
            screen.areas.extend(areas.iter().map(moved));
        }
        // In the smallest windows there is no place for a face.
        let mark = match self.is_large {
            true => letters::mark(ms),
            false if place.left - place.mark < HANG => Vec::new(),
            false => letters::small(Face::Waiting, self.draws_sixths).to_vec(),
        };
        for (at, line) in mark.iter().enumerate() {
            screen.put_line(place.mark, self.top + at, place.right, line);
        }
    }
}

/// `~/code/orders  /  main`: what one calls it stands out, in this style.
pub fn folder(path: &str, branch: Option<&str>, width: usize, style: Style) -> Line {
    let path = text::exact(path);
    let branch = branch.map(|branch| text::exact(branch).into_owned()).unwrap_or_default();
    let whole = text::width(&path) + text::width(&branch);
    // The path of a deep folder is cut before anything else, and a branch keeps half of the room.
    let gap = if whole + 5 <= width { "  /  " } else { " / " };
    let room = match text::width(&branch) {
        0 => width,
        branch => width.saturating_sub((branch + gap.len()).min(width / 2)),
    };
    let path = text::shorten_middle(&path, room.max(8));
    let name = path.rfind(['/', '\\'].as_slice()).map_or(0, |at| at + 1);
    let mut line = Line::new(&path[..name], SOFT);
    line.push(&path[name..], style);
    if !branch.is_empty() {
        line.push(gap, SOFT);
        line.push(&text::shorten(&branch, width.saturating_sub(line.width())), TEXT);
    }
    line
}
