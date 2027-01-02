//! Markdown that is drawn while it arrives.
//!
//! The source is the truth. It is cut into blocks (a paragraph, one list item, a table); a
//! finished block is laid out once per width, and only the last, open one is read again
//! when more text arrives.

// A mistake here would end the program with each answer that has it, and each time the session is opened again. So no
// place in a text is taken without asking: [`part`] has nothing where there is none.
#![deny(clippy::indexing_slicing, clippy::string_slice)]

use std::{collections::HashMap, ops::Range, sync::Arc};

use pulldown_cmark::{Alignment, CodeBlockKind, CowStr, Event, LinkType, Options, Parser, Tag, TagEnd};

use crate::{
    code::{self, Language, Open},
    look::{frame, signs},
    style::{FAINT, Ink, Paper, SOFT, Style, TEXT, WARN},
    text::{self, Line, part, wrap},
};

const OPTIONS: Options =
    Options::ENABLE_TABLES.union(Options::ENABLE_STRIKETHROUGH).union(Options::ENABLE_TASKLISTS);

/// Columns narrower than this can't be read; the table becomes a list of records.
const MIN_COLUMN: usize = 8;
const COLUMN_GAP: usize = 3;
/// Deeper lists and quotes look like this level.
const MAX_NESTING: usize = 24;
/// Text in deep lists and quotes keeps at least this many cells.
const MIN_TEXT: usize = 16;

#[derive(Debug, Default)]
pub struct Document {
    source: String,
    /// Everything before this is in `blocks` for good.
    sealed: usize,
    blocks: Vec<Block>,
    /// The blocks after `sealed`, cut again whenever text arrives.
    open_blocks: usize,
    links: HashMap<String, Arc<str>>,
    /// The last block is code whose end hasn't come.
    fence: Option<Fence>,
    finished: bool,
    dirty: bool,
    /// A page of our own: its tables have columns of the same width, and emphasis is a warning.
    is_in_columns: bool,
}

/// An open code block. It can grow for a long time, so each of its lines is read, colored
/// and laid out once.
#[derive(Debug)]
struct Fence {
    mark: u8,
    length: usize,
    /// Spaces before the fence, which are taken off every line.
    indent: usize,
    language: Option<&'static Language>,
    /// Up to here the end has been looked for.
    looked: usize,
    /// Up to here lines are laid out for `width`, as `rows` rows, and what they left open.
    drawn: usize,
    width: usize,
    rows: usize,
    open: Open,
}

/// A paragraph longer than this is cut where a word ends, so that its end stays quick.
const MAX_PARAGRAPH: usize = 16 * 1024;

#[derive(Debug)]
struct Block {
    source: Range<usize>,
    gap: bool,
    /// The rows, and the width they were made for.
    rows: Option<(usize, Vec<Line>)>,
}

impl Document {
    pub fn new(source: &str) -> Self {
        let mut document = Self::default();
        document.push(source);
        document.finish();
        document
    }

    pub fn in_columns(source: &str) -> Self {
        Self { is_in_columns: true, ..Self::new(source) }
    }

    pub fn push(&mut self, text: &str) {
        self.source.push_str(text);
        self.dirty = true;
    }

    /// No more text will come.
    pub fn finish(&mut self) {
        self.dirty |= !self.finished;
        self.finished = true;
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    /// The content of all code blocks, exactly as written.
    pub fn code(&self) -> Option<String> {
        let mut out = String::new();
        let mut is_code = false;
        for event in Parser::new_ext(&self.source, OPTIONS) {
            match event {
                Event::Start(Tag::CodeBlock(_)) => {
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    is_code = true;
                }
                Event::End(TagEnd::CodeBlock) => is_code = false,
                Event::Text(text) if is_code => out.push_str(&text),
                _ => {}
            }
        }
        (!out.is_empty()).then_some(out)
    }

    /// The addresses in the text, in order.
    pub fn links(&self) -> impl Iterator<Item = &Arc<str>> {
        self.drawn().flat_map(|line| line.runs.iter().filter_map(|run| run.link.as_ref()))
    }

    #[cfg(test)]
    fn rows(&mut self, width: usize) -> impl Iterator<Item = &Line> {
        self.layout(width);
        self.drawn()
    }

    /// The rows as they were last laid out.
    pub fn drawn(&self) -> impl Iterator<Item = &Line> {
        self.blocks.iter().flat_map(|block| block.rows.iter().flat_map(|(_, rows)| rows))
    }

    pub fn height(&mut self, width: usize) -> usize {
        self.layout(width);
        self.blocks.iter().filter_map(|block| block.rows.as_ref()).map(|(_, rows)| rows.len()).sum()
    }

    fn layout(&mut self, width: usize) {
        if self.dirty {
            self.cut();
            self.dirty = false;
        }
        let count = self.blocks.len();
        let mut columns = self.is_in_columns.then(Vec::new);
        if columns.is_some() {
            // The first time only to see how wide they are.
            for block in &self.blocks {
                let source = text::prose(part(&self.source, block.source.clone()));
                render(&source, width, &self.links, columns.as_mut(), &mut Vec::new());
            }
        }
        for (index, block) in self.blocks.iter_mut().enumerate() {
            if let Some(fence) = self.fence.as_mut().filter(|_| index + 1 == count) {
                fence.draw(&self.source, block, width);
                continue;
            }
            if block.rows.as_ref().is_some_and(|(made_for, _)| *made_for == width) {
                continue;
            }
            let mut rows = Vec::new();
            if block.gap {
                rows.push(Line::default());
            }
            let source = text::prose(part(&self.source, block.source.clone()));
            let is_open = !self.finished && index + 1 == count;
            let source = if is_open { close_marks(&source) } else { source.into_owned() };
            render(&source, width, &self.links, columns.as_mut(), &mut rows);
            block.rows = Some((width, rows));
        }
    }

    /// Cut the text after `sealed` into blocks. A block is final once a complete line after
    /// it belongs to another one: half a line can still turn out to be part of the last block.
    fn cut(&mut self) {
        if !self.grow_fence() {
            return;
        }
        self.blocks.truncate(self.blocks.len() - self.open_blocks);
        self.collect_links();
        let complete = self.source.rfind('\n').map_or(0, |at| at + 1);
        if complete > self.sealed {
            let mut found = find_blocks(part(&self.source, self.sealed..complete));
            if let Some((last, _)) = found.pop() {
                let base = self.sealed;
                self.add(base, found);
                self.sealed = base + last.start;
            }
        }
        let mut open = find_blocks(part(&self.source, self.sealed..));
        while let [.., (last, Kind::Text)] = open.as_slice()
            && last.len() > MAX_PARAGRAPH
        {
            let start = self.sealed + last.start;
            let Some(space) =
                part(part(&self.source, start..), ..floor(part(&self.source, start..), MAX_PARAGRAPH / 2))
                    .rfind(' ')
            else {
                break;
            };
            let count = open.len() - 1;
            let base = self.sealed;
            self.add(base, open.drain(..count).collect());
            self.add(start, vec![(0..space, Kind::Text)]);
            self.sealed = start + space + 1;
            open = vec![(0..self.source.len() - self.sealed, Kind::Text)];
        }
        self.open_blocks = open.len();
        self.add(self.sealed, open);
        self.open_fence();
    }

    /// Is the last block code that is still being written?
    fn open_fence(&mut self) {
        let Some(block) = self.blocks.last().filter(|_| self.open_blocks == 1 && !self.finished) else {
            return;
        };
        let start = block.source.start;
        let Some(line_end) = part(&self.source, start..).find('\n').map(|at| start + at) else { return };
        let line = part(&self.source, start..line_end);
        let (indent, text) = (line.len() - line.trim_start_matches(' ').len(), line.trim_start_matches(' '));
        let mark = text.bytes().next().unwrap_or(0);
        let length = text.bytes().take_while(|byte| *byte == mark).count();
        if !matches!(mark, b'`' | b'~') || length < 3 || indent > 3 {
            return;
        }
        let after = line_end + 1;
        self.fence = Some(Fence {
            mark,
            length,
            indent,
            language: Language::named(part(text, length..).trim()),
            looked: after,
            drawn: after,
            width: 0,
            rows: 0,
            open: Open::default(),
        });
        // The text may already hold the end.
        self.grow_fence();
    }

    /// Give new text to the open code block. True when there is none, or it has just ended.
    fn grow_fence(&mut self) -> bool {
        let Some(fence) = &mut self.fence else { return true };
        let Some(block) = self.blocks.last_mut() else { return true };
        let ends = |line: &str| {
            let text = line.trim_start_matches(' ');
            let count = text.bytes().take_while(|byte| *byte == fence.mark).count();
            line.len() - text.len() <= 3 && count >= fence.length && part(text, count..).trim().is_empty()
        };
        while let Some(length) = part(&self.source, fence.looked..).find('\n') {
            let line = fence.looked..fence.looked + length;
            if ends(part(&self.source, line.clone())) {
                block.source.end = line.end;
                // Laid out once more as a finished block, together with what follows.
                (block.rows, self.fence) = (None, None);
                self.sealed = line.end + 1;
                self.open_blocks = 0;
                return true;
            }
            fence.looked = line.end + 1;
        }
        block.source.end = self.source.len();
        if self.finished {
            (block.rows, self.fence) = (None, None);
            self.open_blocks = 1;
            return true;
        }
        false
    }

    fn add(&mut self, base: usize, found: Vec<(Range<usize>, Kind)>) {
        for (range, kind) in found {
            let source = base + range.start..base + range.end;
            let gap = !self.blocks.is_empty()
                && (kind.needs_gap()
                    || self.last_needs_gap(&source)
                    || blank_before(&self.source, source.start));
            self.blocks.push(Block { source, gap, rows: None });
        }
    }

    fn last_needs_gap(&self, next: &Range<usize>) -> bool {
        self.blocks.last().is_some_and(|last| {
            let text = part(&self.source, last.source.clone());
            next.start > last.source.start && (text.starts_with(['#', '|']) || text.starts_with("```"))
        })
    }

    /// `[label]: address` lines, which may come long after the text that uses them.
    fn collect_links(&mut self) {
        let mut changed = false;
        for line in part(&self.source, self.sealed..).lines() {
            if let Some((label, address)) = line.strip_prefix('[').and_then(|line| line.split_once("]: "))
                && !label.starts_with('^')
                && let Some(address) = address.split_whitespace().next()
            {
                let address = address.trim_matches(['<', '>']);
                changed |= self.links.insert(label.to_lowercase(), address.into()).is_none();
            }
        }
        if changed {
            for block in
                self.blocks.iter_mut().filter(|block| part(&self.source, block.source.clone()).contains("]["))
            {
                block.rows = None;
            }
        }
    }
}

impl Fence {
    /// Lay out the lines that aren't yet, and the unfinished one at the end.
    fn draw(&mut self, source: &str, block: &mut Block, width: usize) {
        let mut rows = block.rows.take().map(|(_, rows)| rows).unwrap_or_default();
        if self.width != width {
            let start = block.source.start;
            self.drawn = start + part(source, start..).find('\n').map_or(0, |at| at + 1);
            (self.width, self.open) = (width, Open::default());
            rows.clear();
            if block.gap {
                rows.push(Line::default());
            }
            self.rows = rows.len();
        }
        rows.truncate(self.rows);
        while let Some(length) = part(source, self.drawn..).find('\n') {
            let line = part(source, self.drawn..self.drawn + length);
            let line = strip(line, self.indent);
            code_row(self.language, &mut self.open, line, width, &mut rows);
            self.drawn += length + 1;
        }
        self.rows = rows.len();
        let rest = part(source, self.drawn..);
        let may_be_the_end = rest.trim().bytes().all(|byte| byte == self.mark);
        if !may_be_the_end {
            let mut open = self.open;
            code_row(self.language, &mut open, strip(rest, self.indent), width, &mut rows);
        }
        block.rows = Some((width, rows));
    }
}

/// Code in an indented block loses the spaces that the fence has too.
fn strip(line: &str, indent: usize) -> &str {
    part(line, line.bytes().take(indent).take_while(|byte| *byte == b' ').count()..)
}

fn code_row(
    language: Option<&'static Language>,
    open: &mut Open,
    line: &str,
    width: usize,
    rows: &mut Vec<Line>,
) {
    let paper = TEXT.on(Paper::Panel);
    let line = text::prose(line.strip_suffix('\r').unwrap_or(line));
    let mut out = Line::default().with_fill(paper);
    code::color(language, open, &line, Paper::Panel, &mut out);
    wrap(&out, width, &Line::default(), &Line::default(), rows);
}

/// The nearest place at or before `at` where a character begins.
fn floor(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    Item,
    Other,
}

impl Kind {
    fn needs_gap(self) -> bool {
        self == Self::Other
    }
}

/// Top-level blocks, with every item of a top-level list as a block of its own.
fn find_blocks(source: &str) -> Vec<(Range<usize>, Kind)> {
    let mut out = Vec::new();
    let (mut depth, mut in_list) = (0usize, false);
    for (event, range) in Parser::new_ext(source, OPTIONS).into_offset_iter() {
        match event {
            Event::Start(tag) => {
                match (&tag, depth) {
                    (Tag::List(_), 0) => in_list = true,
                    (Tag::Item, 1) if in_list => out.push((range, Kind::Item)),
                    (Tag::Paragraph | Tag::HtmlBlock, 0) => out.push((range, Kind::Text)),
                    (_, 0) => out.push((range, Kind::Other)),
                    _ => {}
                }
                depth += 1;
            }
            Event::End(_) => {
                depth -= 1;
                in_list &= depth > 0;
            }
            Event::Rule if depth == 0 => out.push((range, Kind::Other)),
            _ => {}
        }
    }
    out
}

/// Is the line before the one that holds `at` blank, apart from quote marks?
fn blank_before(source: &str, at: usize) -> bool {
    let Some(line_start) = part(source, ..at).rfind('\n') else { return false };
    let before = part(source, ..line_start).rsplit('\n').next().unwrap_or("");
    before.trim_matches([' ', '\t', '>', '\r']).is_empty()
}

/// While text streams, bold and code that aren't closed yet are drawn as if they were, so
/// they don't change their look when the closing mark arrives.
fn close_marks(source: &str) -> String {
    let mut out = source.to_owned();
    if source.contains("```") || source.contains("~~~") {
        return out;
    }
    let paragraph = source.rfind("\n\n").map_or(source, |at| part(source, at..));
    for mark in ["`", "**"] {
        if paragraph.matches(mark).count() % 2 == 1 {
            if out.ends_with(mark) {
                out.truncate(out.len() - mark.len());
            } else if !out.ends_with(char::is_whitespace) {
                out.push_str(mark);
            }
            break;
        }
    }
    out
}

struct Prefix {
    first: Line,
    rest: Line,
    used: bool,
}

struct Table {
    alignments: Vec<Alignment>,
    rows: Vec<Vec<Line>>,
}

/// A link that is being drawn, or a picture, which can stand in one.
struct Link {
    address: Arc<str>,
    /// Where its text begins, in `said` with the row that isn't drawn yet.
    start: usize,
}

struct Renderer<'a> {
    source: &'a str,
    width: usize,
    out: &'a mut Vec<Line>,
    line: Line,
    style: Style,
    styles: Vec<Style>,
    prefixes: Vec<Prefix>,
    code: Option<(Option<&'static Language>, String)>,
    table: Option<Table>,
    links: Vec<Link>,
    /// What the open links say in the rows that are drawn already.
    said: String,
    /// Blocks drawn so far in each open container.
    drawn: Vec<usize>,
    /// How wide the columns of a page of our own are, as far as its tables have been seen.
    columns: Option<&'a mut Vec<usize>>,
}

fn render(
    source: &str,
    width: usize,
    links: &HashMap<String, Arc<str>>,
    columns: Option<&mut Vec<usize>>,
    out: &mut Vec<Line>,
) {
    let mut find_link = |link: pulldown_cmark::BrokenLink<'_>| {
        let address = links.get(&link.reference.to_lowercase())?;
        Some((CowStr::from(address.to_string()), CowStr::from("")))
    };
    let parser = Parser::new_with_broken_link_callback(source, OPTIONS, Some(&mut find_link));
    let mut renderer = Renderer {
        source,
        width: width.max(1),
        out,
        line: Line::default(),
        style: TEXT,
        styles: Vec::new(),
        prefixes: Vec::new(),
        code: None,
        table: None,
        links: Vec::new(),
        said: String::new(),
        drawn: vec![0],
        columns,
    };
    for (event, range) in parser.into_offset_iter() {
        renderer.event(event, range);
    }
    renderer.end_text();
}

impl Renderer<'_> {
    fn event(&mut self, event: Event<'_>, range: Range<usize>) {
        match event {
            Event::Start(tag) => self.start(tag, range),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => self.text(&text),
            Event::Code(code) => {
                let style = Style { ink: Ink::Type, ..self.style };
                self.line.push(&code, style);
            }
            Event::Html(html) | Event::InlineHtml(html) => self.html(&html),
            Event::SoftBreak => self.line.push(" ", self.style),
            Event::HardBreak => self.end_text(),
            Event::Rule => {
                self.begin_block(&range);
                let line = frame::line(self.room(), FAINT);
                self.put(&line);
            }
            Event::TaskListMarker(done) => {
                let (mark, style) = if done { signs::DONE } else { signs::TO_DO };
                self.line.push(&format!("{mark} "), style);
            }
            Event::FootnoteReference(name) => self.line.push(&format!("[{name}]"), SOFT),
            Event::InlineMath(math) | Event::DisplayMath(math) => self.line.push(&math, self.style),
        }
    }

    fn start(&mut self, tag: Tag<'_>, range: Range<usize>) {
        self.styles.push(self.style);
        match tag {
            Tag::Paragraph | Tag::HtmlBlock => self.begin_block(&range),
            Tag::Heading { .. } => {
                self.begin_block(&range);
                self.style = self.style.bold();
            }
            Tag::BlockQuote(_) => {
                self.begin_block(&range);
                self.style.ink = Ink::Soft;
                let bar = Line::new("▎ ", FAINT);
                self.open(bar.clone(), bar);
            }
            Tag::CodeBlock(kind) => {
                self.begin_block(&range);
                let language = match kind {
                    CodeBlockKind::Fenced(name) => Language::named(&name),
                    CodeBlockKind::Indented => None,
                };
                self.code = Some((language, String::new()));
            }
            Tag::List(_) => self.begin_block(&range),
            Tag::Item => {
                self.begin_block(&range);
                let marker = marker(part(self.source, range.start..));
                let indent = Line::new(&" ".repeat(text::width(&marker)), TEXT);
                self.open(Line::new(&marker, SOFT), indent);
            }
            Tag::Table(alignments) => {
                self.begin_block(&range);
                self.table = Some(Table { alignments, rows: Vec::new() });
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some(table) = &mut self.table {
                    table.rows.push(Vec::new());
                }
            }
            Tag::Emphasis if self.columns.is_some() => self.style = WARN,
            Tag::Emphasis => self.style.italic = true,
            Tag::Strong => self.style.bold = true,
            // A single `~` is somebody's home folder or "about", not crossed-out text.
            Tag::Strikethrough if part(self.source, range.start..).starts_with("~~") => {
                self.style.strike = true
            }
            Tag::Strikethrough => self.line.push("~", self.style),
            Tag::Link { dest_url, link_type, .. } => {
                let address = if link_type == LinkType::Email {
                    format!("mailto:{dest_url}")
                } else {
                    dest_url.to_string()
                };
                self.begin_link(address.into());
                self.style = self.style.underline();
            }
            Tag::Image { dest_url, .. } => {
                self.line.push("image ", SOFT);
                self.begin_link(dest_url.to_string().into());
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::HtmlBlock => self.end_text(),
            TagEnd::BlockQuote(_) | TagEnd::Item => {
                self.end_text();
                if self.prefixes.last().is_some_and(|prefix| !prefix.used) {
                    self.put(&Line::default());
                }
                self.prefixes.pop();
                self.drawn.pop();
            }
            TagEnd::CodeBlock => self.end_code(),
            TagEnd::TableCell => {
                let cell = std::mem::take(&mut self.line);
                if let Some(row) = self.table.as_mut().and_then(|table| table.rows.last_mut()) {
                    row.push(cell);
                }
            }
            TagEnd::Table => {
                if let Some(table) = self.table.take() {
                    self.end_table(&table);
                }
            }
            TagEnd::Strikethrough if !self.style.strike => self.line.push("~", self.style),
            TagEnd::Link | TagEnd::Image => self.end_link(),
            _ => {}
        }
        if let Some(style) = self.styles.pop() {
            self.style = style;
        }
    }

    fn begin_link(&mut self, address: Arc<str>) {
        if self.links.is_empty() {
            self.said.clear();
        }
        self.links.push(Link { address, start: self.said.len() + self.line.text.len() });
    }

    /// Show the real address of a link whose text claims to be another one, in however many rows.
    fn end_link(&mut self) {
        let Some(Link { address, start }) = self.links.pop() else { return };
        // Nobody writes pictures in pictures, and there each would read the text of all the others. So it's shown at once.
        if self.links.len() > 1 || self.claims_another(start, &address) {
            let style = Style { ink: Ink::Soft, underline: false, ..self.style };
            self.line.push(&format!(" ({})", text::exact(&address)), style);
        }
    }

    /// Does the text from here on look like an address, and like another one than this?
    fn claims_another(&self, start: usize, address: &str) -> bool {
        let above = self.said.get(start..).unwrap_or_default();
        let here = self.line.text.get(start.saturating_sub(self.said.len())..).unwrap_or_default();
        let said = format!("{above}{here}");
        let label = said.trim();
        let bare = |text: &str| {
            text.trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/').to_owned()
        };
        (label.contains("://") || label.starts_with("www.") || label.contains(".com"))
            && bare(label) != bare(address)
    }

    fn text(&mut self, content: &str) {
        if let Some((_, code)) = &mut self.code {
            code.push_str(content);
            return;
        }
        if let Some(Link { address, .. }) = self.links.last() {
            let link = Arc::clone(address);
            self.line.push_link(content, self.style, Some(link));
            return;
        }
        let mut rest = content;
        while let Some((before, address)) = find_address(rest) {
            self.line.push(before, self.style);
            self.line.push_link(address, self.style.underline(), Some(address.into()));
            rest = part(rest, before.len() + address.len()..);
        }
        self.line.push(rest, self.style);
    }

    /// HTML isn't drawn, but it's never swallowed either: `Vec<String>` is not a tag.
    fn html(&mut self, html: &str) {
        if matches!(html.trim().to_ascii_lowercase().as_str(), "<br>" | "<br/>" | "<br />") {
            if self.table.is_some() {
                self.line.push(" ", self.style)
            } else {
                self.end_text()
            }
            return;
        }
        let mut lines = html.split('\n').peekable();
        while let Some(line) = lines.next() {
            self.line.push(line, self.style);
            if lines.peek().is_some() {
                self.end_text();
            }
        }
    }

    fn open(&mut self, first: Line, rest: Line) {
        // Deep nesting stops indenting before there is no room left for text.
        let prefix = if self.prefixes.len() >= MAX_NESTING {
            Prefix { first: Line::default(), rest: Line::default(), used: true }
        } else if self.room() >= MIN_TEXT + rest.width() {
            Prefix { first, rest, used: false }
        } else {
            Prefix { first, rest: Line::default(), used: false }
        };
        self.prefixes.push(prefix);
        self.drawn.push(0);
    }

    /// A blank row before a block, where the source has one or the block stands on its own.
    fn begin_block(&mut self, range: &Range<usize>) {
        self.end_text();
        let has_company = self.drawn.last().is_some_and(|count| *count > 0);
        if has_company && blank_before(self.source, range.start) {
            self.put(&Line::default());
        }
        if let Some(count) = self.drawn.last_mut() {
            *count += 1;
        }
    }

    fn prefix(&mut self, take: bool) -> Line {
        let mut line = Line::default();
        for prefix in &mut self.prefixes {
            let part = if prefix.used { &prefix.rest } else { &prefix.first };
            line.push_line(part);
            prefix.used |= take;
        }
        line
    }

    fn room(&mut self) -> usize {
        let prefix = self.prefix(false);
        self.width.saturating_sub(prefix.width()).max(1)
    }

    fn end_text(&mut self) {
        if !self.line.is_empty() {
            let line = std::mem::take(&mut self.line);
            if !self.links.is_empty() {
                self.said.push_str(&line.text);
                self.said.push(' ');
            }
            self.put(&line);
        }
    }

    fn put(&mut self, line: &Line) {
        let first = self.prefix(true);
        let rest = self.prefix(true);
        wrap(line, prose(self.width), &first, &rest, self.out);
    }

    fn end_code(&mut self) {
        let Some((language, code)) = self.code.take() else { return };
        let mut open = Open::default();
        for source in code.strip_suffix('\n').unwrap_or(&code).split('\n') {
            let mut line = Line::default().with_fill(TEXT.on(Paper::Panel));
            code::color(language, &mut open, source, Paper::Panel, &mut line);
            let (first, rest) = (self.prefix(true), self.prefix(true));
            wrap(&line, self.width, &first, &rest, self.out);
        }
    }

    fn end_table(&mut self, table: &Table) {
        let columns = table.alignments.len();
        let mut natural: Vec<usize> = (0..columns)
            .map(|column| {
                table.rows.iter().filter_map(|row| row.get(column)).map(Line::width).max().unwrap_or(0)
            })
            .collect();
        if let Some(widest) = &mut self.columns {
            widest.resize(widest.len().max(columns), 0);
            for (own, widest) in natural.iter_mut().zip(widest.iter_mut()) {
                *widest = (*widest).max(*own);
                *own = *widest;
            }
        }
        let room = self.room().saturating_sub(COLUMN_GAP * columns.saturating_sub(1));
        match share(&natural, room) {
            Some(widths) => self.put_grid(table, &widths),
            None => self.put_records(table),
        }
    }

    fn put_grid(&mut self, table: &Table, widths: &[usize]) {
        // Columns without names need no row for them, and no rule below it.
        let has_no_names = table.rows.first().is_some_and(|head| head.iter().all(Line::is_empty));
        for (index, row) in table.rows.iter().enumerate().skip(usize::from(has_no_names)) {
            let cells: Vec<Vec<Line>> = widths
                .iter()
                .enumerate()
                .map(|(column, width)| {
                    let mut lines = Vec::new();
                    let none = Line::default();
                    wrap(row.get(column).unwrap_or(&none), (*width).max(1), &none, &none, &mut lines);
                    lines
                })
                .collect();
            let height = cells.iter().map(Vec::len).max().unwrap_or(1);
            for at in 0..height {
                let mut line = self.prefix(true);
                line.skip = line.text.len();
                for (column, (width, cell)) in widths.iter().zip(&cells).enumerate() {
                    let empty = Line::default();
                    let cell = cell.get(at).unwrap_or(&empty);
                    let spare = width.saturating_sub(cell.width());
                    let left = match table.alignments.get(column) {
                        Some(Alignment::Right) => spare,
                        Some(Alignment::Center) => spare / 2,
                        Some(Alignment::Left | Alignment::None) | None => 0,
                    };
                    line.push(&" ".repeat(left), TEXT);
                    line.push_line(cell);
                    if column + 1 < widths.len() {
                        line.push(&" ".repeat(spare - left + COLUMN_GAP), TEXT);
                    }
                }
                if index == 0 {
                    let (from, to) = (line.skip, line.text.len());
                    line.restyle(from, to, |style| if style == TEXT { SOFT } else { style });
                }
                self.out.push(line);
            }
            if index == 0 {
                let mut line = self.prefix(true);
                line.skip = line.text.len();
                let total = widths.iter().sum::<usize>() + COLUMN_GAP * (widths.len() - 1);
                line.push(&signs::LINE.repeat(total), FAINT);
                self.out.push(line);
            }
        }
    }

    /// One record per row: the heading, then the cell.
    fn put_records(&mut self, table: &Table) {
        let Some((head, rows)) = table.rows.split_first() else { return };
        let label = head.iter().map(Line::width).max().unwrap_or(0).min(self.room() / 3);
        for (index, row) in rows.iter().enumerate() {
            if index > 0 {
                self.put(&Line::default());
            }
            for (name, cell) in head.iter().zip(row).filter(|(_, cell)| !cell.is_empty()) {
                let mut first = self.prefix(true);
                let mut rest = first.clone();
                let name = text::shorten(&name.text, label);
                first.push(&name, SOFT);
                first.push(&" ".repeat(label - text::width(&name) + 2), TEXT);
                rest.push(&" ".repeat(label + 2), TEXT);
                wrap(cell, self.width, &first, &rest, self.out);
            }
        }
    }
}

/// Longer lines than this are tiring to read. Code and tables take all there is, and so does somebody who has
/// asked for wider lines in the settings.
fn prose(width: usize) -> usize {
    if width > signs::MAX_TEXT { width } else { width.min(signs::PROSE) }
}

/// The bullet as we draw it, or the number as it was written.
fn marker(item: &str) -> String {
    let digits = item.trim_start().chars().take_while(char::is_ascii_digit).collect::<String>();
    if digits.is_empty() { format!("{} ", signs::POINT) } else { format!("{digits}. ") }
}

/// Widths that fit into `room`: narrow columns get what they need, wide ones share the rest.
fn share(natural: &[usize], room: usize) -> Option<Vec<usize>> {
    if natural.iter().sum::<usize>() <= room {
        return Some(natural.to_vec());
    }
    let mut widths: Vec<(usize, usize)> = natural.iter().copied().enumerate().collect();
    widths.sort_by_key(|(_, natural)| *natural);
    let (mut left, mut count) = (room, natural.len());
    for (_, width) in &mut widths {
        let natural = *width;
        *width = natural.min(left / count);
        if *width < natural && *width < MIN_COLUMN {
            return None;
        }
        left -= *width;
        count -= 1;
    }
    widths.sort_by_key(|(index, _)| *index);
    Some(widths.into_iter().map(|(_, width)| width).collect())
}

/// The first web address in `text`, and what stands before it.
pub fn find_address(text: &str) -> Option<(&str, &str)> {
    let start = ["https://", "http://"].iter().filter_map(|scheme| text.find(scheme)).min()?;
    let rest = part(text, start..);
    let end = rest
        .find(|c: char| {
            c.is_whitespace() || c.is_control() || "<>\"`{}|\\^。、，；：！？）】」』".contains(c)
        })
        .unwrap_or(rest.len());
    let mut address = part(rest, ..end);
    // A full stop or bracket at the end belongs to the sentence, unless the bracket was opened inside.
    while let Some(last) = address.chars().next_back() {
        let unopened = |open: char, close: char| {
            last == close && address.matches(close).count() > address.matches(open).count()
        };
        if ".,;:!?'*_~".contains(last) || unopened('(', ')') || unopened('[', ']') {
            address = part(address, ..address.len() - last.len_utf8());
        } else {
            break;
        }
    }
    (address.len() > "https://".len()).then(|| (part(text, ..start), address))
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::string_slice, reason = "a test that reads too far should fail")]
mod tests {
    use super::*;

    fn draw(source: &str, width: usize) -> String {
        rows_of(&mut Document::new(source), width)
    }

    fn rows_of(document: &mut Document, width: usize) -> String {
        document.rows(width).map(|line| format!("{}\n", line.text.trim_end())).collect()
    }

    #[test]
    fn a_page_of_everything() {
        let source = "# Plan\n\nFirst **bold**, *italic*, `code` and [a link](https://a.b).\n\n\
                      1. one\n   ```rust\n   fn main() {}\n   ```\n2. two\n   - deep\n\n> quoted\n> text\n\n\
                      | File | Lines |\n|---|--:|\n| a.rs | 12 |\n| long.rs | 4 |\n\n---\n\nEnd.";
        insta::assert_snapshot!(draw(source, 40));
    }

    /// TUI-064, TUI-350: the same rows, however the text was cut.
    #[test]
    fn streaming_ends_with_the_same_rows() {
        let source = "Title\n---\n\n```js\nlet a = `x\n  y`;\n\n```\n~~~\n```\n~~~\nSome **bold text** and\n\n- a\n- b\n\n  more\n\n  ```sh\n  ls\n```\n\n| a | b |\n|-|-|\n| 1 | 2 |\n\nlast `x`";
        for size in [1, 2, 3, 7, 50] {
            let mut document = Document::default();
            let letters: Vec<char> = source.chars().collect();
            for piece in letters.chunks(size) {
                document.push(&piece.iter().collect::<String>());
                document.height(30);
            }
            document.finish();
            assert_eq!(rows_of(&mut document, 30), draw(source, 30), "pieces of {size}");
        }
    }

    /// TUI-063, TUI-077: four times the text takes about four times as long, not sixteen times.
    #[test]
    fn the_work_grows_with_the_text_and_not_with_its_square() {
        let quotes = |lines: usize| (1..lines).map(|n| format!("{} x\n", ">".repeat(n))).collect();
        // The size that makes a text, and the one that makes it four times as long.
        type Made<'a> = (&'a dyn Fn(usize) -> String, usize, usize);
        let texts: [Made<'_>; 5] = [
            (&quotes, 400, 800),
            (&|size| "[".repeat(size), 2_500, 10_000),
            (&|size| "*a ".repeat(size), 2_500, 10_000),
            (&|size| "\n".repeat(size), 50_000, 200_000),
            (&|size| "-".repeat(size), 50_000, 200_000),
        ];
        for (text, small, large) in texts {
            let (small, large) = (text(small), text(large));
            // The fastest of a few: a machine that stands still for a moment doesn't count.
            let time = |source: &str| {
                let once = || {
                    let begun = std::time::Instant::now();
                    Document::new(source).height(80);
                    begun.elapsed()
                };
                (0..5).map(|_| once()).min().unwrap()
            };
            let (short, long) = (time(&small), time(&large));
            let most = short * 10 + std::time::Duration::from_millis(5);
            assert!(long < most, "{short:?}, then {long:?} for {:?}", &small[..10]);
        }
    }

    #[test]
    fn a_very_long_paragraph_loses_nothing() {
        let text = "one two three ".repeat(6_000);
        let mut document = Document::default();
        for piece in text.as_bytes().chunks(5_000) {
            document.push(std::str::from_utf8(piece).unwrap());
            document.height(80);
        }
        document.finish();
        let shown: Vec<_> = document.rows(80).flat_map(|line| line.text.split_whitespace()).collect();
        assert_eq!(shown.join(" "), text.trim());
    }

    /// TUI-051
    #[test]
    fn a_table_that_does_not_fit_becomes_records() {
        let head = (1..=12).map(|n| format!("Column {n}")).collect::<Vec<_>>().join("|");
        let row = (1..=12).map(|n| format!("value number {n} is long")).collect::<Vec<_>>().join("|");
        let source = format!("|{head}|\n|{}\n|{row}|", "-|".repeat(12));
        for width in [80, 20] {
            let drawn = draw(&source, width);
            assert!(drawn.lines().all(|line| text::width(line) <= width), "{drawn}");
            let words = drawn.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(words.contains("value number 12 is"), "{words}");
        }
    }

    /// TUI-052, TUI-053
    #[test]
    fn odd_tables() {
        let drawn = draw("|a|b|c|\n|-|-|-|\n| a \\| b | `x\\|y` | |\n|1|\n|1|2|3|4|", 40);
        insta::assert_snapshot!(drawn);
        draw("|a|b|\n|-|-|", 40);
    }

    /// TUI-055, TUI-056
    #[test]
    fn fences_inside_fences() {
        assert_eq!(draw("````md\n```sh\nls\n```\n````", 40), "```sh\nls\n```\n");
        assert_eq!(draw("~~~\n```\n~~~", 40), "```\n");
    }

    /// TUI-058, TUI-059, TUI-060, TUI-070
    #[test]
    fn plain_signs_stay_as_they_were_written() {
        for text in [
            "~/a and ~/b",
            "about ~5 or 10~ items",
            "5 * 3 * 2",
            "snake_case_name and __init__.py",
            "$HOME and $PATH cost $5 and $6",
            "Use <T> with Vec<String> or <details>",
            "C:\\new\\table",
        ] {
            assert_eq!(draw(text, 80), format!("{text}\n").replace("__init__.py", "init.py"), "{text}");
        }
        assert_eq!(draw("&lt;div&gt;&nbsp;x", 80), "<div>\u{a0}x\n");
    }

    /// TUI-062
    #[test]
    fn lists_keep_their_numbers_and_leave_room_for_text() {
        assert_eq!(draw("7. a\n8. b\n8. c", 40), "7. a\n8. b\n8. c\n");
        let deep = (0..12).map(|n| format!("{}- level {n}\n", "  ".repeat(n))).collect::<String>();
        assert!(draw(&deep, 40).lines().all(|line| text::width(line) <= 40 && line.contains("level")));
    }

    /// TUI-047, TUI-143
    #[test]
    fn links_say_where_they_go() {
        assert_eq!(
            draw("[https://github.com](https://evil.example)", 80),
            "https://github.com (https://evil.example)\n"
        );
        let rows = "image https://a.bc (b.png) and more (https://d.ef)\n";
        assert_eq!(
            draw("[![https://a.bc](b.png) and more](https://d.ef)", 80),
            rows,
            "a picture in it is part of it"
        );
        for (text, address) in [
            ("(see https://a.b/c_(d)).", "https://a.b/c_(d)"),
            ("https://a.b/c。", "https://a.b/c"),
            ("\"https://a.bc\"", "https://a.bc"),
            ("x https://a.b/%2F?q=1#x, y", "https://a.b/%2F?q=1#x"),
        ] {
            assert_eq!(find_address(text).unwrap().1, address);
        }
    }

    /// TUI-057
    #[test]
    fn a_link_defined_later_still_works() {
        let mut document = Document::default();
        document.push("See [a][1].\n\nMore text.\n\n");
        document.height(40);
        document.push("[1]: https://x.y/z\n");
        document.finish();
        assert!(
            document
                .rows(40)
                .any(|line| line.runs.iter().any(|run| run.link.as_deref() == Some("https://x.y/z")))
        );
    }
}
