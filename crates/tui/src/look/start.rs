//! The first thing a person sees: the name, where it is, where to write, and what it runs on.

use super::{
    foot::in_short,
    frame::{self, Place, put_sign},
    logo,
    signs::{self, GAP, HANG},
    wordmark,
};
use crate::{
    app::PullRequest,
    areas::{Area, Hit},
    format,
    input::{Code, Key},
    screen::Screen,
    style::{ACCENT, ROSE, SOFT, Style, TEXT, WARN},
    text::{self, Line},
};

#[derive(Default)]
pub struct Start<'a> {
    pub folder: &'a str,
    pub branch: Option<&'a str>,
    pub pull_request: Option<&'a PullRequest>,
    /// What answers, and who is paid for it. Empty as long as nobody knows.
    pub model: &'a str,
    /// How long it thinks.
    pub effort: String,
    pub payer: &'a str,
    pub is_signed_out: bool,
    /// The key that opens the list of models, when one does and reaches the program.
    pub model_key: Option<String>,
    /// The page before the first session: nothing runs yet, so there is no model to name.
    pub is_before: bool,
    /// What came with the version that runs for the first time.
    pub news: &'a str,
    /// What the project brings and may not run yet.
    pub held: Option<String>,
    /// What the program has to say about the start.
    pub notes: Vec<Line>,
    /// So many notes about the set-up of the person wait in `/doctor`.
    pub set_up: usize,
    /// Which servers wait for somebody, and the command that shows them.
    pub servers: Option<String>,
    /// What other programs have for the person, and the command that shows it.
    pub others_have: Option<(&'a str, &'static str)>,
}

/// Where the parts of the first screen stand.
pub struct Arranged {
    rows: Vec<(usize, Place, Drawn)>,
    /// The row after the last one of the field to write in, when it has three.
    pub field_end: usize,
    head: Head,
    /// Its first row.
    top: usize,
}

/// What stands at the top: the name in large letters with two rows below it, the round B with them beside it, or
/// the small sign.
#[derive(Clone, Copy, PartialEq)]
enum Size {
    Name,
    Letter,
    Sign,
}

#[derive(Clone, Copy)]
pub struct Head {
    size: Size,
    pub height: usize,
    /// Where its words stand.
    beside: Place,
}

impl Head {
    /// The largest that fits a window with so many rows.
    pub fn largest(place: &Place, rows: usize) -> Self {
        let whole = place.right - place.mark;
        match rows {
            ROWS_FOR_NAME.. if whole >= wordmark::WIDTH => Self::new(place, Size::Name),
            ROWS_FOR_LETTER.. if whole >= logo::WIDTH + 4 + LEAST_BESIDE => Self::new(place, Size::Letter),
            _ => Self::small(place),
        }
    }

    pub fn small(place: &Place) -> Self {
        Self::new(place, Size::Sign)
    }

    fn new(place: &Place, size: Size) -> Self {
        let (height, left) = match size {
            Size::Name => (wordmark::HEIGHT + 3, place.mark),
            Size::Letter => (logo::HEIGHT, place.mark + logo::WIDTH + 4),
            Size::Sign => (2, place.left),
        };
        let beside = Place { left, width: place.right.saturating_sub(left), ..*place };
        Self { size, height, beside }
    }

    /// The model stands here, so it need not stand in the last line too.
    pub fn has_model(&self) -> bool {
        self.size != Size::Sign
    }

    /// The empty rows between it and what comes next on a page that asks something.
    pub fn below(&self) -> usize {
        if self.size == Size::Letter { 2 } else { 1 }
    }

    /// Its words, each with the row it stands in, counted from the first one.
    fn words(&self, start: &Start<'_>) -> Vec<(usize, Drawn)> {
        let width = self.beside.width;
        match self.size {
            Size::Name => {
                let version = version();
                let mut first = if start.is_before {
                    what_it_is(width.saturating_sub(version.len() + 2))
                } else {
                    start.runs_on(width)
                };
                let gap = width.saturating_sub(first.line.width() + version.len());
                first.line.push(&" ".repeat(gap), TEXT);
                first.line.push(&version, SOFT);
                vec![(wordmark::HEIGHT + 1, first), (wordmark::HEIGHT + 2, start.folder(width, TEXT))]
            }
            Size::Letter => {
                let runs_on = if start.is_before { what_it_is(width) } else { start.runs_on(width) };
                vec![(1, start.name()), (3, start.folder(width, TEXT)), (5, runs_on)]
            }
            Size::Sign => vec![(0, start.name()), (1, start.folder(width, TEXT.bold()))],
        }
    }

    pub fn draw(&self, screen: &mut Screen, place: &Place, top: usize, start: &Start<'_>) {
        self.draw_sign(screen, place, top, None);
        for (row, words) in self.words(start) {
            words.draw(screen, &self.beside, top + row);
        }
    }

    /// `since` the large name began to move.
    fn draw_sign(&self, screen: &mut Screen, place: &Place, top: usize, since: Option<u64>) {
        let rows: &[Line] = match self.size {
            Size::Name => &wordmark::rows(since),
            Size::Letter => &logo::rows(),
            Size::Sign => return put_sign(screen, place, top, signs::OURS),
        };
        for (at, line) in rows.iter().enumerate() {
            screen.put_line(place.mark, top + at, place.right, line);
        }
    }
}

/// For somebody who has never seen it.
pub const WHAT_IT_IS: &str = "An AI agent that writes and runs code in this folder";

fn what_it_is(width: usize) -> Drawn {
    Drawn::new(Line::new(&text::shorten(WHAT_IT_IS, width), TEXT))
}

fn version() -> String {
    format!("v{}", env!("CARGO_PKG_VERSION"))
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

    /// Words begin right at the edge here, also where a sign would stand.
    fn draw(&self, screen: &mut Screen, place: &Place, row: usize) {
        screen.put_line(place.left, row, place.right, &self.line);
        let moved = |(cols, hit): &(std::ops::Range<usize>, Hit)| {
            Area::new(row, place.left + cols.start..place.left + cols.end, hit.clone())
        };
        screen.areas.extend(self.areas.iter().map(moved));
    }
}

/// A window with fewer rows has the next smaller sign.
const ROWS_FOR_NAME: usize = 19;
const ROWS_FOR_LETTER: usize = 20;
/// Of a folder beside the letter.
const LEAST_BESIDE: usize = 14;
const FIELD: usize = 3;
/// The row that says what is new has its place also when there is none, so that nothing moves for it.
const NEWS: usize = 2;
/// All of it, from one edge to the other.
const WHOLE: usize = 82;

/// The columns of the first screen, and of the page before it.
pub fn place(cols: usize, widest: usize) -> Place {
    if cols < WHOLE {
        return Place::new(cols, widest.min(WHOLE - HANG));
    }
    let whole = WHOLE.min(cols - 2).min(widest.clamp(20, WHOLE) + HANG);
    let mark = (cols - whole) / 2;
    Place { mark, left: mark + HANG, right: mark + whole, width: whole - HANG }
}

impl Start<'_> {
    /// The parts in a window of `rows` rows, a little above its middle, with one blank row between them.
    pub fn arrange(&self, place: &Place, head: Head, rows: usize) -> Arranged {
        let known = self.known(place.width);
        let needs =
            head.height + 1 + FIELD + 1 + 1 + NEWS.max(if known.is_empty() { 0 } else { known.len() + 1 });
        let top = (rows.saturating_sub(needs + 1) / 2).min(rows.saturating_sub(needs));
        let field_end = top + head.height + 1 + FIELD;
        let words = head.words(self).into_iter().map(|(row, words)| (top + row, head.beside, words));
        let mut out: Vec<_> = words.collect();
        out.push((field_end + 1, *place, keys(place.width, self.model_key.as_deref())));
        let known = known.into_iter().enumerate();
        out.extend(known.map(|(at, line)| (field_end + 3 + at, *place, line)));
        Arranged { rows: out, field_end, head, top }
    }

    /// Only the name and the folder, in the terminal's own scrollback.
    pub fn head(&self, width: usize) -> [Line; 2] {
        [self.name().line, self.folder(width, TEXT.bold()).line]
    }

    fn name(&self) -> Drawn {
        let mut line = Line::new("Blink Code", TEXT.bold());
        line.push(&format!("{GAP}{}", version()), SOFT);
        Drawn::new(line)
    }

    /// `DeepSeek V4.1 Flash   Blink Max`: what answers, and who is paid for it.
    fn runs_on(&self, width: usize) -> Drawn {
        let mut row = Drawn::default();
        if self.is_signed_out {
            row.push("Not signed in, /login", ROSE, Hit::Run("/login"));
            return row;
        }
        if !self.model.is_empty() {
            row.push(&text::shorten(&text::exact(self.model), width), TEXT.bold(), Hit::List("/model "));
        }
        // In a small window one word is enough, and that it is off takes two.
        let short = self.effort.strip_prefix("thinking ").filter(|level| *level != "off");
        let fits = |words: &&str| !words.is_empty() && row.line.width() + 2 + text::width(words) <= width;
        let effort = [&*self.effort, short.unwrap_or_default()].into_iter().find(fits);
        if let Some(effort) = effort.filter(|_| !row.line.is_empty()) {
            row.line.push("  ", TEXT);
            row.push(effort, SOFT, Hit::List("/effort "));
        }
        let payer = text::exact(self.payer);
        if !payer.is_empty() && row.line.width() + GAP.len() + text::width(&payer) + 10 <= width {
            row.line.push(if row.line.is_empty() { "" } else { GAP }, TEXT);
            row.line.push(&payer, SOFT);
        }
        row
    }

    /// `~/code/orders   on main   #12 passed`
    fn folder(&self, width: usize, style: Style) -> Drawn {
        let mut row = Drawn::new(folder(self.folder, self.branch, width, style));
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
        let mut out: Vec<Drawn> = Vec::new();
        if !self.news.is_empty() {
            let mut news =
                Drawn::new(Line::new(&text::shorten(self.news, width.saturating_sub(13)), TEXT.bold()));
            news.line.push(GAP, TEXT);
            news.push("/changelog", ACCENT, Hit::Run("/changelog"));
            out.push(news);
        }
        out.extend(rows.into_iter().map(Drawn::new));
        if let Some((what, place)) = self.others_have {
            let what = text::shorten(what, width.saturating_sub(place.len() + 3));
            let mut row = Drawn::new(Line::default());
            row.push(&format!("{what} · {place}"), SOFT, Hit::Run(place));
            out.push(row);
            return out;
        }
        let notes = (self.set_up > 0).then(|| notes_in_words(self.set_up));
        for (words, command) in [(self.servers.clone(), "/mcp"), (notes, "/doctor")] {
            let Some(words) = words else { continue };
            let mut row = Drawn::new(Line::default());
            row.push(&words, SOFT, Hit::Run(command));
            out.push(row);
        }
        out
    }
}

pub fn things(count: usize) -> String {
    format::plural(count, "thing", "things")
}

/// `2 things to check in your setup · /doctor`
pub fn notes_in_words(count: usize) -> String {
    format!("{} to check in your setup · /doctor", things(count))
}

/// How to begin. In a narrow window the last line is missed the least.
fn keys(width: usize, model_key: Option<&str>) -> Drawn {
    let letter = |letter| Hit::Key(Key::new(Code::Char(letter)));
    let mut keys = vec![
        ("@", " files", letter('@')),
        ("/", " commands", letter('/')),
        ("?", " help", letter('?')),
        match model_key {
            Some(key) => (key, " model", Hit::List("/model ")),
            None => ("/model", " switch model", Hit::List("/model ")),
        },
    ];
    let wide = GAP.len() + 1;
    for at in [3, 0, 0] {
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
    /// `extra` rows of the field stand below its usual end, and move what comes after it. `since` the name began
    /// to move.
    pub fn draw(&self, screen: &mut Screen, place: &Place, extra: usize, rows: usize, since: Option<u64>) {
        for (at, place, words) in &self.rows {
            let row = if *at < self.field_end { *at } else { at + extra };
            if row >= rows {
                continue;
            }
            words.draw(screen, place, row);
        }
        self.head.draw_sign(screen, place, self.top, since);
    }
}

/// `~/code/orders   on main`: what one calls it stands out, in this style.
pub fn folder(path: &str, branch: Option<&str>, width: usize, style: Style) -> Line {
    let path = text::exact(path);
    let branch = branch.map(|branch| text::exact(branch).into_owned()).unwrap_or_default();
    let whole = text::width(&path) + text::width(&branch);
    // The path of a deep folder is cut before anything else, and a branch keeps half of the room.
    let gap = if whole + 6 <= width { "   on " } else { " on " };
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
        line.push(&text::shorten(&branch, width.saturating_sub(line.width())), SOFT);
    }
    line
}
