//! The first thing a person sees: the name, where it is, where to write, and what it runs on.

use blinkcode_protocol::report::FileCount;

use super::{
    foot::in_short,
    frame::{self, Place},
    signs::{GAP, NARROW},
    wordmark,
};
use crate::{
    app::PullRequest,
    areas::{Area, Hit},
    format,
    input::{Code, Key},
    receipt,
    screen::Screen,
    style::{ACCENT, Ink, ROSE, SOFT, Style, TEXT, WARN},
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
    pub stage: Stage,
    /// What somebody has called this session.
    pub name: &'a str,
    /// What the session has changed so far.
    pub changed: Option<&'a FileCount>,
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
    /// From the left edge, and below the field from where the text begins.
    rows: Vec<(usize, Drawn)>,
    /// The row after the last one of the field to write in, when it has three.
    pub field_end: usize,
    head: Head,
    /// Its first row.
    pub top: usize,
}

/// What stands at the top: the name, in large letters or in words, and where it works.
#[derive(Clone, Copy)]
pub struct Head {
    is_large: bool,
    pub height: usize,
}

impl Head {
    /// Large in most windows, also where the last letter goes beyond the edge of the text.
    pub fn largest(place: &Place, (cols, rows): (usize, usize)) -> Self {
        let fits = cols >= NARROW && place.mark + wordmark::WIDTH <= cols && rows >= ROWS_FOR_NAME;
        if fits { Self { is_large: true, height: wordmark::HEIGHT + 3 } } else { Self::small() }
    }

    pub fn small() -> Self {
        Self { is_large: false, height: 2 }
    }

    /// The model stands here, so it need not stand in the last line too.
    pub fn has_model(&self) -> bool {
        self.is_large
    }

    /// Its rows from the left edge on, `width` cells wide. `since` the large name began to move.
    fn rows(&self, start: &Start<'_>, width: usize, since: Option<u64>) -> Vec<Drawn> {
        if !self.is_large {
            return vec![start.name(), start.place(width, None)];
        }
        let below = match start.stage {
            Stage::Before => Some(Drawn::new(Line::new(&text::shorten(WHAT_IT_IS, width), TEXT))),
            Stage::Empty => Some(start.runs_on(width)),
            Stage::Begun => None,
        };
        let name = wordmark::rows(since).into_iter().map(Drawn::new);
        name.chain([Drawn::default(), start.place(width, Some(version()))]).chain(below).collect()
    }

    pub fn draw(&self, screen: &mut Screen, place: &Place, top: usize, start: &Start<'_>) {
        let rows = self.rows(start, place.right - place.mark, None);
        rows.iter().enumerate().for_each(|(at, row)| row.draw(screen, place, top + at));
    }

    /// The start as the first thing of the conversation: `above` blank rows, then the name and where it works, and two
    /// blank rows before what was said. What only helps to begin is gone.
    pub fn opening(&self, start: &Start<'_>, width: usize, above: usize) -> Vec<Drawn> {
        let blank = |count| std::iter::repeat_with(Drawn::default).take(count);
        blank(above).chain(self.rows(start, width, None)).chain(blank(2)).collect()
    }
}

/// How far somebody has come.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Stage {
    /// On a page before the first session: nothing runs yet, so there is no model to name.
    Before,
    /// Nothing was said yet.
    #[default]
    Empty,
    Begun,
}

/// For somebody who has never seen it.
pub const WHAT_IT_IS: &str = "An AI agent that writes and runs code in this folder";

fn version() -> String {
    format!("v{}", env!("CARGO_PKG_VERSION"))
}

/// A row that begins right at the left edge, with what a click on its parts does.
#[derive(Debug, Default)]
pub struct Drawn {
    pub line: Line,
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

    /// The same behind what stands before it in the row.
    fn behind(self, mut line: Line) -> Self {
        let by = line.width();
        line.push_line(&self.line);
        let areas = self.areas.into_iter().map(|(cols, hit)| (cols.start + by..cols.end + by, hit));
        Self { line, areas: areas.collect() }
    }

    fn is_empty(&self) -> bool {
        self.line.is_empty()
    }

    pub fn draw(&self, screen: &mut Screen, place: &Place, row: usize) {
        self.draw_from(screen, place.mark, row);
    }

    fn draw_from(&self, screen: &mut Screen, from: usize, row: usize) {
        screen.put_line(from, row, screen.cols(), &self.line);
        let moved = |(cols, hit): &(std::ops::Range<usize>, Hit)| {
            Area::new(row, from + cols.start..from + cols.end, hit.clone())
        };
        screen.areas.extend(self.areas.iter().map(moved));
    }
}

/// A window with fewer rows has only the words.
const ROWS_FOR_NAME: usize = 19;
const FIELD: usize = 3;
/// So much of the name of a session, one knows it by.
const ENOUGH_OF_A_NAME: usize = 16;
/// The row that says what is new has its place also when there is none, so that nothing moves for it.
const NEWS: usize = 2;
impl Start<'_> {
    /// The parts in a window of `rows` rows, a little above its middle, with one blank row between them.
    pub fn arrange(&self, place: &Place, head: Head, rows: usize) -> Arranged {
        let known = self.known(place.width);
        let needs =
            head.height + 1 + FIELD + 1 + 1 + NEWS.max(if known.is_empty() { 0 } else { known.len() + 1 });
        let top = (rows.saturating_sub(needs + 1) / 2).min(rows.saturating_sub(needs));
        let field_end = top + head.height + 1 + FIELD;
        let rows = head.rows(self, place.right - place.mark, None).into_iter().enumerate();
        let mut out: Vec<_> = rows.map(|(at, row)| (top + at, row)).collect();
        out.push((field_end + 1, keys(place.width, self.model_key.as_deref())));
        let known = known.into_iter().enumerate();
        out.extend(known.map(|(at, line)| (field_end + 3 + at, line)));
        Arranged { rows: out, field_end, head, top }
    }

    /// The name in words, each letter in its color, and the version.
    fn name(&self) -> Drawn {
        const NAME: &str = "Blink Code";
        let mut line = Line::default();
        for (at, letter) in NAME.char_indices() {
            let ink = Ink::Name((at * 255 / (NAME.len() - 1)) as u8);
            line.push(&NAME[at..at + letter.len_utf8()], Style::ink(ink).bold());
        }
        line.push(&format!("{GAP}{}", version()), SOFT);
        Drawn::new(line)
    }

    /// `~/code/orders   on main   the refund bug          3 files changed  +12 −3   /diff   v0.1.5`
    fn place(&self, width: usize, version: Option<String>) -> Drawn {
        // Of a long path the end is enough, as long as the folder itself stands there whole. Somebody chose the name of
        // the session, so enough of it goes before what was changed.
        let last = self.folder.rsplit(['/', '\\']).next().unwrap_or(self.folder);
        let branch = self.branch.map_or(0, |branch| text::width(branch) + 6);
        let least = branch + (text::width(last) * 3 / 2 + 2).min(text::width(self.folder));
        let for_name = |most: usize| match text::width(self.name) {
            0 => 0,
            wide => GAP.len() + wide.min(most),
        };
        let for_version = version.as_ref().map_or(0, |version| version.len() + GAP.len());
        let taken = least + for_name(ENOUGH_OF_A_NAME) + GAP.len() + for_version;
        let mut right = self.changes(width.saturating_sub(taken));
        if let Some(version) = version {
            right.line.push(if right.is_empty() { "" } else { GAP }, TEXT);
            right.line.push(&version, SOFT);
        }
        let room = width.saturating_sub(right.line.width() + GAP.len());
        let mut row = self.folder(room.saturating_sub(for_name(32)).max(least).min(room), TEXT);
        let name = self.named(room.saturating_sub(row.line.width() + GAP.len()));
        if !name.is_empty() {
            row.line.push(if row.line.is_empty() { "" } else { GAP }, TEXT);
            row.line.push_line(&name);
        }
        if right.is_empty() {
            return row;
        }
        row.line.push(&" ".repeat(width.saturating_sub(row.line.width() + right.line.width())), TEXT);
        let areas = std::mem::take(&mut row.areas);
        let mut whole = right.behind(row.line);
        whole.areas.extend(areas);
        whole
    }

    /// The name of the session, where there is room for enough of it to know it by.
    fn named(&self, room: usize) -> Line {
        let wide = text::width(self.name);
        let fits = wide > 0 && room >= wide.min(ENOUGH_OF_A_NAME);
        Line::new(&if fits { text::shorten(self.name, room) } else { "".into() }, SOFT)
    }

    fn changes(&self, room: usize) -> Drawn {
        const DIFF: &str = "/diff";
        for is_short in [false, true] {
            let Some(files) = self.changed else { break };
            let mut row = Drawn::new(receipt::total(files, is_short));
            row.line.push(GAP, TEXT);
            row.push(DIFF, ACCENT.bold(), Hit::Run(DIFF));
            if row.line.width() <= room {
                return row;
            }
        }
        Drawn::default()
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
        for (at, words) in &self.rows {
            let (row, from) = if *at < self.field_end { (*at, place.mark) } else { (at + extra, place.left) };
            if row < rows {
                words.draw_from(screen, from, row);
            }
        }
        if since.is_some() && self.head.is_large {
            for (at, line) in wordmark::rows(since).iter().enumerate() {
                screen.put_line(place.mark, self.top + at, screen.cols(), line);
            }
        }
    }
}

/// `~/code/orders   on main`: what one calls it stands out, in this style.
pub fn folder(path: &str, branch: Option<&str>, width: usize, style: Style) -> Line {
    let path = text::exact_row(path);
    let branch = branch.map(|branch| text::exact_row(branch).into_owned()).unwrap_or_default();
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
