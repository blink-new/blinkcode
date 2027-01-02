//! Measuring, cleaning and wrapping text.
//!
//! Everything that comes from a model, a tool or a file passes through [`prose`], [`exact`]
//! or [`output`] before it is laid out, so no control code can reach the terminal.

// A mistake here would end the program with each answer that has it, and each time the session is opened again. So no
// place in a text is taken without asking: [`part`] has nothing where there is none.
#![deny(clippy::indexing_slicing, clippy::string_slice)]

use std::{borrow::Cow, slice::SliceIndex};

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::{
    look::signs::Sign,
    style::{Ink, Style},
};

pub const TAB_WIDTH: usize = 4;

/// Letters carry at most this many bytes to the screen; the rest are piled-up accents.
const MAX_CLUSTER: usize = 64;

/// Each character a person sees, with the cells it takes. A tab has width 0 here: only the
/// caller knows the column it starts in.
pub fn cells(text: &str) -> Cells<'_> {
    Cells { text, at: 0 }
}

/// A part of a text, by its bytes. Where the places don't fit there is nothing: that costs a few letters on the screen,
/// and not the program.
pub fn part(text: &str, range: impl SliceIndex<str, Output = str>) -> &str {
    text.get(range).unwrap_or_default()
}

pub struct Cells<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Iterator for Cells<'a> {
    type Item = (&'a str, usize);

    fn next(&mut self) -> Option<Self::Item> {
        let bytes = self.text.as_bytes();
        let first = *bytes.get(self.at)?;
        if first.is_ascii() && bytes.get(self.at + 1).is_none_or(u8::is_ascii) {
            let cluster = part(self.text, self.at..=self.at);
            self.at += 1;
            return Some((cluster, usize::from((0x20..0x7f).contains(&first))));
        }
        let cluster = part(self.text, self.at..).graphemes(true).next()?;
        self.at += cluster.len();
        Some((cluster, cluster_width(cluster)))
    }
}

/// What of a character goes to the terminal.
pub fn shorten_cluster(cluster: &str) -> &str {
    if cluster.len() <= MAX_CLUSTER {
        return cluster;
    }
    let mut end = MAX_CLUSTER;
    while !cluster.is_char_boundary(end) {
        end -= 1;
    }
    part(cluster, ..end)
}

fn cluster_width(cluster: &str) -> usize {
    if let [byte] = cluster.as_bytes() {
        return usize::from((0x20..0x7f).contains(byte));
    }
    shorten_cluster(cluster).width().clamp(1, 4)
}

/// Cells taken by one line of text that starts at column 0.
pub fn width(text: &str) -> usize {
    cells(text).fold(0, |column, (cluster, width)| column + advance(cluster, width, column))
}

/// How far a character moves the cursor from `column`.
pub fn advance(cluster: &str, width: usize, column: usize) -> usize {
    if cluster == "\t" { TAB_WIDTH - column % TAB_WIDTH } else { width }
}

/// True when terminals disagree about how wide this is, so the cursor has to be placed again.
pub fn width_is_unsure(cluster: &str) -> bool {
    let mut chars = cluster.chars();
    let Some(first) = chars.next() else { return false };
    if first.is_ascii() && cluster.len() == 1 {
        return false;
    }
    let is_cjk = matches!(first, '\u{3000}'..='\u{9fff}' | '\u{ac00}'..='\u{d7a3}' | '\u{ff01}'..='\u{ff60}');
    let is_plain = matches!(first, '\u{a0}'..='\u{2af}' | '\u{370}'..='\u{52f}');
    chars.next().is_some() || !(is_cjk || is_plain)
}

/// Cut to `max` cells, ending in `…` when something was left out. Looks no further than that.
pub fn shorten(text: &str, max: usize) -> Cow<'_, str> {
    let (mut column, mut at, mut cut) = (0, 0, 0);
    for (cluster, width) in cells(text) {
        column += advance(cluster, width, column);
        if column > max {
            return if max == 0 {
                Cow::Borrowed("")
            } else {
                Cow::Owned(format!("{}…", part(text, ..cut)))
            };
        }
        at += cluster.len();
        if column < max {
            cut = at;
        }
    }
    Cow::Borrowed(text)
}

/// The same for a sentence: cut behind a word, unless that would leave less than half.
pub fn shorten_words(text: &str, max: usize) -> Cow<'_, str> {
    let cut = shorten(text, max);
    let Some(kept) = cut.strip_suffix('…').filter(|kept| kept.len() < text.len()) else { return cut };
    let is_whole = part(text, kept.len()..).starts_with(char::is_whitespace);
    match kept.rfind(char::is_whitespace).filter(|at| !is_whole && *at > kept.len() / 2) {
        Some(at) => Cow::Owned(format!("{}…", part(kept, ..at).trim_end())),
        None => cut,
    }
}

/// Cut the middle out of a path or an address, whose end says the most.
pub fn shorten_middle(text: &str, max: usize) -> Cow<'_, str> {
    if width(text) <= max || max < 8 {
        return shorten(text, max);
    }
    let clusters: Vec<_> = cells(text).collect();
    let (head, tail) = ((max - 1) / 3, max - 1 - (max - 1) / 3);
    let take = |limit: usize, clusters: &mut dyn Iterator<Item = &(&str, usize)>| {
        let (mut used, mut bytes) = (0, 0);
        for (cluster, width) in clusters {
            if used + width > limit {
                break;
            }
            used += width;
            bytes += cluster.len();
        }
        bytes
    };
    let start = take(head, &mut clusters.iter());
    let end = take(tail, &mut clusters.iter().rev());
    Cow::Owned(format!("{}…{}", part(text, ..start), part(text, text.len() - end..)))
}

/// A terminal obeys it, or it turns the order of the letters behind it around. It is never a letter of a text.
pub fn is_order(letter: char) -> bool {
    letter.is_control() || matches!(letter, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Text written by a model or a person. Joiners inside words and emoji stay.
pub fn prose(text: &str) -> Cow<'_, str> {
    clean(text, false)
}

/// Text somebody decides on: commands, diffs, what a tool gets. Whatever can't be seen is spelled out. A line ends with a
/// line feed, also behind a carriage return, and with nothing else.
pub fn exact(text: &str) -> Cow<'_, str> {
    clean(text, true)
}

/// The same for what stands in one row: a name, a path, a sentence. There a line feed can't be seen either.
pub fn exact_row(text: &str) -> Cow<'_, str> {
    match exact(text) {
        text if text.contains('\n') => Cow::Owned(text.replace('\n', "␊")),
        text => text,
    }
}

fn clean(text: &str, exact: bool) -> Cow<'_, str> {
    if text.bytes().all(|byte| (0x20..0x7f).contains(&byte) || byte == b'\n' || byte == b'\t') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut previous = ' ';
    let mut chars = text.chars().peekable();
    while let Some(letter) = chars.next() {
        match letter {
            '\n' | '\t' => out.push(letter),
            '\r' if chars.peek() == Some(&'\n') => {}
            '\r' | '\u{2028}' | '\u{2029}' | '\u{85}' if !exact => out.push('\n'),
            '\0'..='\x1f' => out.push(control_picture(letter)),
            '\x7f' => out.push('␡'),
            _ if is_hidden(letter, previous, exact) => {
                out.push_str(&format!("<U+{:04X}>", letter as u32));
            }
            _ => out.push(letter),
        }
        previous = letter;
    }
    Cow::Owned(out)
}

fn control_picture(letter: char) -> char {
    char::from_u32(0x2400 + letter as u32).unwrap_or('\u{fffd}')
}

/// Languages that are written without spaces use an invisible one to say where a line may end.
/// Between other letters it only hides something.
fn may_break_here(previous: char) -> bool {
    matches!(previous, '\u{e00}'..='\u{eff}' | '\u{1000}'..='\u{109f}' | '\u{1780}'..='\u{17ff}' | '\u{2e80}'..='\u{9fff}')
}

fn is_hidden(letter: char, previous: char, exact: bool) -> bool {
    match letter {
        '\u{80}'..='\u{9f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => true,
        '\u{200b}' => exact || !may_break_here(previous),
        // Marks around a note, and codes that stand for no character.
        '\u{fff9}'..='\u{fffb}' | '\u{fdd0}'..='\u{fdef}' => exact,
        _ if letter as u32 & 0xfffe == 0xfffe => exact,
        _ => exact && blinkcode_protocol::hides(letter, previous),
    }
}

/// What a command printed, the way a terminal would have left it: escape codes are gone, and
/// a line redrawn with carriage returns shows its last state.
pub fn output(text: &str) -> Cow<'_, str> {
    if !text.bytes().any(|byte| matches!(byte, 0x07 | 0x08 | b'\r' | 0x1b) || byte == 0xc2) {
        return exact(text);
    }
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(['\x1b', '\u{9b}', '\u{9d}', '\u{90}']) {
        plain.push_str(part(rest, ..at));
        rest = part(rest, at + escape_length(part(rest, at..))..);
    }
    plain.push_str(rest);
    let mut out = String::with_capacity(plain.len());
    for (index, line) in plain.split('\n').enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let line = line.strip_suffix('\r').unwrap_or(line);
        let last = line.rsplit('\r').find(|state| !state.trim().is_empty()).unwrap_or("");
        out.push_str(&exact(&overstrike(last)));
    }
    Cow::Owned(out)
}

/// `N\bN` is how manuals print bold. Any other backspace stays visible.
fn overstrike(line: &str) -> Cow<'_, str> {
    if !line.contains(['\x08', '\x07']) {
        return Cow::Borrowed(line);
    }
    let letters: Vec<char> = line.chars().filter(|letter| *letter != '\x07').collect();
    let mut out = String::with_capacity(line.len());
    let mut at = 0;
    while let Some(letter) = letters.get(at) {
        let pair = (letters.get(at + 1), letters.get(at + 2));
        if let (Some('\x08'), Some(next)) = pair
            && (next == letter || *letter == '_')
        {
            at += 2;
            continue;
        }
        out.push(*letter);
        at += 1;
    }
    Cow::Owned(out)
}

/// Bytes of the escape code `text` starts with. One that never ends is given up at the line end.
pub fn escape_length(text: &str) -> usize {
    let mut chars = text.char_indices();
    let Some((_, first)) = chars.next() else { return 0 };
    let kind = match first {
        '\u{9b}' => '[',
        '\u{9d}' => ']',
        '\u{90}' => 'P',
        _ => match chars.next() {
            Some((_, kind)) => kind,
            None => return text.len(),
        },
    };
    match kind {
        '[' => {
            for (at, letter) in chars {
                match letter {
                    '\x20'..='\x3f' => {}
                    '\x40'..='\x7e' => return at + letter.len_utf8(),
                    _ => return at,
                }
            }
            text.len()
        }
        ']' | 'P' | '_' | '^' | 'X' => {
            let mut chars = chars.peekable();
            while let Some((at, letter)) = chars.next() {
                match letter {
                    '\x07' | '\u{9c}' => return at + letter.len_utf8(),
                    '\x1b' if chars.peek().is_some_and(|(_, next)| *next == '\\') => return at + 2,
                    '\n' | '\x1b' => return at,
                    _ => {}
                }
            }
            text.len()
        }
        '\x20'..='\x2f' => chars.next().map_or(text.len(), |(at, letter)| at + letter.len_utf8()),
        '\n' => 1,
        _ => first.len_utf8() + kind.len_utf8(),
    }
}

/// One line of styled text. `text` is what gets copied, apart from the first `skip` bytes,
/// which are margins, bullets and bars.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Line {
    pub text: String,
    pub runs: Vec<Run>,
    pub skip: usize,
    /// The next row goes on with the same line, after this many spaces that stand in neither.
    pub wrapped: Option<usize>,
    /// Fills the row to its right edge.
    pub fill: Style,
    /// What stands at the left edge beside it.
    pub sign: Option<Sign>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    /// Where the run ends, in bytes of the line.
    pub end: usize,
    pub style: Style,
    pub link: Option<std::sync::Arc<str>>,
}

/// The same message for a screen reader, without the color or the backticks.
pub fn spoken(words: &str) -> String {
    Line::with_code(&prose(words), Style::default()).text
}

impl Line {
    pub fn new(text: &str, style: Style) -> Self {
        let mut line = Self::default();
        line.push(text, style);
        line
    }

    /// Inline code in Blink Code's messages. Commands, paths, prompts and output use `new` verbatim.
    pub fn with_code(words: &str, style: Style) -> Self {
        let mut line = Self::default();
        for mut rest in words.split_inclusive('\n') {
            while let Some((before, tail)) = rest.split_once('`')
                && let Some((code, after)) = tail.split_once('`')
            {
                line.push(before, style);
                line.push(code, Style { ink: Ink::Type, ..style });
                rest = after;
            }
            line.push(rest, style);
        }
        line
    }

    /// Fit a message on one row after its inline code has been laid out.
    pub fn shortened(self, width: usize, style: Style) -> Self {
        if self.width() <= width {
            return self;
        }
        let mut line = self.slice(0, byte_at(&self.text, width.saturating_sub(1)));
        if width > 0 {
            line.push("…", style);
        }
        line
    }

    pub fn push(&mut self, text: &str, style: Style) {
        self.push_link(text, style, None);
    }

    pub fn push_link(&mut self, text: &str, style: Style, link: Option<std::sync::Arc<str>>) {
        if text.is_empty() {
            return;
        }
        self.text.push_str(text);
        let end = self.text.len();
        match self.runs.last_mut() {
            Some(run) if run.style == style && run.link == link => run.end = end,
            _ => self.runs.push(Run { end, style, link }),
        }
    }

    pub fn push_line(&mut self, other: &Self) {
        let mut start = 0;
        for run in &other.runs {
            self.push_link(part(&other.text, start..run.end), run.style, run.link.clone());
            start = run.end;
        }
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn width(&self) -> usize {
        width(&self.text)
    }

    pub fn with_fill(self, fill: Style) -> Self {
        Self { fill, ..self }
    }

    pub fn with_sign(self, sign: Sign) -> Self {
        Self { sign: Some(sign), ..self }
    }

    /// The bytes `from..to` as a line of their own.
    pub fn slice(&self, from: usize, to: usize) -> Self {
        let mut line = Self { fill: self.fill, ..Self::default() };
        let mut start = 0;
        for run in &self.runs {
            let (low, high) = (start.max(from), run.end.min(to));
            if low < high {
                line.push_link(part(&self.text, low..high), run.style, run.link.clone());
            }
            start = run.end;
        }
        line
    }

    /// Change the look of the bytes `from..to`.
    pub fn restyle(&mut self, from: usize, to: usize, change: impl Fn(Style) -> Style) {
        let mut out = Self { text: String::new(), runs: Vec::new(), ..self.clone() };
        let mut start = 0;
        for run in &self.runs {
            let cuts = [start, from.clamp(start, run.end), to.clamp(start, run.end), run.end];
            for (low, high) in cuts.iter().zip(cuts.iter().skip(1)).map(|(low, high)| (*low, *high)) {
                let inside = low >= from && high <= to;
                let style = if inside { change(run.style) } else { run.style };
                out.push_link(part(&self.text, low..high), style, run.link.clone());
            }
            start = run.end;
        }
        *self = out;
    }
}

/// The byte where the character stands that covers cell `col`, or the end.
pub fn byte_at(text: &str, col: usize) -> usize {
    let (mut column, mut at) = (0, 0);
    for (cluster, width) in cells(text) {
        column += advance(cluster, width, column);
        if column > col {
            return at;
        }
        at += cluster.len();
    }
    text.len()
}

/// Break a line into rows of at most `width` cells. Every row starts with a prefix that isn't
/// part of the text: `first` on the first row, `rest` on the others.
pub fn wrap(line: &Line, width: usize, first: &Line, rest: &Line, out: &mut Vec<Line>) {
    let mut prefix = first;
    let mut start = 0;
    loop {
        let room = width.saturating_sub(prefix.width()).max(1);
        let (end, next) = break_at(&line.text, start, room);
        let sign = line.sign.filter(|_| start == 0);
        let mut row = Line { fill: line.fill, sign, ..Line::default() };
        row.push_line(prefix);
        row.skip = row.text.len();
        row.push_line(&line.slice(start, end));
        row.wrapped = (next < line.text.len()).then_some(next - end);
        out.push(row);
        if next >= line.text.len() {
            return;
        }
        start = next;
        prefix = rest;
    }
}

/// Where the row that starts at `start` ends, and where the next one starts.
fn break_at(text: &str, start: usize, room: usize) -> (usize, usize) {
    let (mut column, mut at) = (0, start);
    // The best place to break so far: the row's end, and the next row's start.
    let mut best: Option<(usize, usize)> = None;
    let (mut before, mut previous) = ("", "");
    for (cluster, width) in cells(part(text, start..)) {
        let step = advance(cluster, width, column);
        let is_space = matches!(cluster, " " | "\t");
        if is_space {
            // Spaces at the end of a row hang over the edge instead of starting the next one.
            if !previous.is_empty() && !matches!(previous, " " | "\t") {
                best = Some((at, at + 1));
            } else if let Some((_, next)) = &mut best
                && *next == at
            {
                *next = at + 1;
            }
        } else if may_break(before, previous, cluster) {
            best = Some((at, at));
        }
        if column + step > room && !(is_space && best.is_some_and(|(_, next)| next == at + 1)) {
            if at == start {
                return (at + cluster.len(), at + cluster.len());
            }
            return best.filter(|(end, _)| *end > start).unwrap_or((at, at));
        }
        column += step;
        at += cluster.len();
        (before, previous) = (previous, cluster);
    }
    (text.len(), text.len())
}

/// Between two characters that aren't spaces: Chinese and Japanese break anywhere, except
/// that closing marks stay with what they close and opening marks with what they open. A
/// hyphen inside a word may end a row; the dashes of `--flag` may not.
fn may_break(start: &str, previous: &str, next: &str) -> bool {
    let (Some(before), Some(after)) = (previous.chars().next(), next.chars().next()) else { return false };
    if before == ' ' || after == ' ' {
        return false;
    }
    let is_wide = |letter: char| matches!(letter, '\u{2e80}'..='\u{a4cf}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ff60}');
    if is_wide(before) || is_wide(after) {
        return !"、。，．・：；？！）］｝」』】〕〉》ーぁぃぅぇぉっゃゅょァィゥェォッャュョ々…%)]}.,:;!?”’"
            .contains(after)
            && !"（［｛「『【〔〈《([{“‘".contains(before);
    }
    matches!(before, '-' | '–' | '—')
        && after.is_alphabetic()
        && previous.len() == before.len_utf8()
        && start.chars().next().is_some_and(char::is_alphanumeric)
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::string_slice, reason = "a test that reads too far should fail")]
mod tests {
    use super::*;

    #[test]
    fn inline_code_keeps_the_surrounding_style_and_unmatched_ticks() {
        let style = crate::style::WARN.bold();
        let line = Line::with_code("Try `écho 合` or `ls`.\nOne ` here\nand ` there", style);
        assert_eq!(line.text, "Try écho 合 or ls.\nOne ` here\nand ` there");
        let code = Style { ink: Ink::Type, ..style };
        assert_eq!(line.runs[1].style, code);
        assert_eq!(line.runs[1].end, "Try écho 合".len());
        assert_eq!(line.runs[2].style, style);
        assert_eq!(line.runs[3].style, code);
        let short = line.shortened(11, style);
        assert_eq!(short.text, "Try écho …");
        assert_eq!(short.runs[1].style, code);
    }

    fn rows(text: &str, width: usize) -> Vec<String> {
        let mut out = Vec::new();
        wrap(&Line::new(text, Style::default()), width, &Line::default(), &Line::default(), &mut out);
        out.into_iter().map(|line| line.text).collect()
    }

    /// TUI-001, TUI-003, TUI-004
    #[test]
    fn joined_emoji_are_one_character_two_cells_wide() {
        for emoji in ["👨‍👩‍👧‍👦", "👍🏽", "🇺🇸", "✌️", "1️⃣"] {
            assert_eq!(cells(emoji).collect::<Vec<_>>(), [(emoji, 2)], "{emoji}");
            assert!(width_is_unsure(emoji), "{emoji}");
        }
    }

    /// TUI-005, TUI-006
    #[test]
    fn wide_characters_never_straddle_the_edge() {
        assert_eq!(rows("1234567890123456789漢字", 20), ["1234567890123456789", "漢字"]);
        let chinese = "中".repeat(300);
        assert!(rows(&chinese, 80).iter().rev().skip(1).all(|row| width(row) == 80));
    }

    /// TUI-007
    #[test]
    fn closing_marks_stay_with_what_they_close() {
        let rows = rows(&format!("{}。」つづき", "あ".repeat(10)), 20);
        assert!(!rows[1].starts_with(['。', '」']), "{rows:?}");
    }

    /// TUI-008
    #[test]
    fn an_accent_stays_on_its_letter() {
        let text = "Cafe\u{301} resume\u{301}";
        assert_eq!(rows(text, 4), ["Cafe\u{301}", "resu", "me\u{301}"]);
        assert_eq!(rows("abcde\u{301}", 5), ["abcde\u{301}"]);
    }

    /// TUI-012, TUI-015
    #[test]
    fn hidden_characters_are_spelled_out_where_somebody_decides() {
        assert_eq!(exact("echo ok \u{202e}txt.exe"), "echo ok <U+202E>txt.exe");
        assert_eq!(exact("rm a\u{200f}b \u{3164}"), "rm a<U+200F>b <U+3164>");
        assert_eq!(
            exact("git push\u{200b}\u{2060}\u{e0068} origin"),
            "git push<U+200B><U+2060><U+E0068> origin"
        );
        assert_eq!(prose("می\u{200c}خواهم 👩\u{200d}💻"), "می\u{200c}خواهم 👩\u{200d}💻");
        assert_eq!(exact("👩\u{200d}💻"), "👩\u{200d}💻");
    }

    /// Each one that Unicode has takes a cell, changes the letter beside it, or is spelled out, and none but a line feed
    /// ends a line. In one row that one is spelled out as well.
    #[test]
    fn every_character_there_is_can_be_seen() {
        let mut lost = Vec::new();
        for letter in ('\0'..=char::MAX).filter(|letter| *letter != '\t') {
            let text = format!("a{letter}b");
            let (lines, row) = (exact(&text), exact_row(&text));
            for shown in [&lines, &row] {
                let seen: Vec<_> = cells(shown).collect();
                let has_its_place = seen.len() > 2 || seen.iter().any(|(one, _)| one.chars().count() == 2);
                let is_fine = has_its_place
                    && seen.iter().all(|(_, width)| *width > 0)
                    && !shown.contains(|shown: char| shown.is_control() || is_hidden(shown, 'a', true));
                if !is_fine && (letter != '\n' || *shown == row) {
                    lost.push(format!("{:04X}", letter as u32));
                }
            }
        }
        assert!(lost.is_empty(), "{} can't be seen: {:?}", lost.len(), &lost[..lost.len().min(40)]);
        assert_eq!(exact("a\r\nb\nc"), "a\nb\nc");
        assert_eq!(exact("a\u{2028}b\u{2029}c\u{85}d\re"), "a<U+2028>b<U+2029>c<U+0085>d␍e");
        assert_eq!(exact_row("a\nb"), "a␊b");
    }

    /// TUI-020, TUI-024, TUI-025, TUI-026
    #[test]
    fn odd_characters_end_in_bounded_rows() {
        let piled = format!("e{}", "\u{301}".repeat(5000));
        let (cluster, width) = cells(&piled).next().unwrap();
        assert!(shorten_cluster(cluster).len() <= MAX_CLUSTER && width == 1);
        assert_eq!(rows("漢字", 1), ["漢", "字"]);
        assert_eq!(rows("\u{301}", 4).len(), 1);
        assert_eq!(rows("\u{200b}", 4).len(), 1);
    }

    /// TUI-023
    #[test]
    fn shortening_never_cuts_a_character() {
        for text in ["가".repeat(40), "➡\u{202f}（a".repeat(9), "👨‍👩‍👧‍👦".repeat(8)] {
            for max in 0..50 {
                assert!(width(&shorten(&text, max)) <= max, "{text} at {max}");
                assert!(width(&shorten_middle(&text, max)) <= max, "{text} at {max}");
            }
        }
    }

    /// TUI-030, TUI-031, TUI-032, TUI-033, TUI-035, TUI-038, TUI-040, TUI-046, TUI-047, TUI-048
    #[test]
    fn command_output_is_what_a_terminal_would_have_left() {
        let cases = [
            ("Downloading 1%\rDownloading 2%\r100%\n", "100%\n"),
            ("one\r\ntwo\r\n", "one\ntwo\n"),
            ("N\x08NA\x08AM\x08ME\x08E", "NAME"),
            ("rm -rf /\x08\x08ls", "rm -rf /␈␈ls"),
            ("a\0b\x0bc\x07\x07", "a␀b␋c"),
            ("\x1b[2J\x1b[H\x1b[31mowned\x1b[10A", "owned"),
            ("\u{9b}2Jx\u{9d}52;c;abc\u{9c}y", "xy"),
            ("\x1b]0;title without end\nline", "\nline"),
            ("\x1b[6n\x1b[c\x1b]11;?\x07\x1bP$q\"p\x1b\\ok", "ok"),
            ("\x1b]8;;https://evil.example\x1b\\https://github.com\x1b]8;;\x1b\\", "https://github.com"),
            ("cut \x1b[38;2;105;12", "cut "),
        ];
        for (given, wanted) in cases {
            assert_eq!(output(given), wanted, "{given:?}");
        }
    }

    /// TUI-034, TUI-036, TUI-039
    #[test]
    fn a_model_can_not_send_escape_codes() {
        assert_eq!(prose("\x1b]52;c;Y3Vy\x07"), "␛]52;c;Y3Vy␇");
        assert_eq!(prose("a\u{2028}b\u{85}c\rd\r\ne"), "a\nb\nc\nd\ne");
    }

    #[test]
    fn a_flag_stays_whole() {
        assert_eq!(rows("use code --wait now", 13), ["use code", "--wait now"]);
        assert_eq!(rows("a well-known word", 7), ["a well-", "known", "word"]);
    }

    #[test]
    fn words_wrap_and_say_that_they_did() {
        let mut out = Vec::new();
        let bullet = Line::new("• ", Style::default());
        let indent = Line::new("  ", Style::default());
        wrap(&Line::new("one two three", Style::default()), 9, &bullet, &indent, &mut out);
        assert_eq!(out.iter().map(|line| line.text.as_str()).collect::<Vec<_>>(), ["• one two", "  three"]);
        assert_eq!((out[0].wrapped, out[1].wrapped), (Some(1), None));
        assert_eq!(&out[1].text[out[1].skip..], "three");
    }
}
