//! Finding the text a model wants to replace.
//!
//! The exact text wins. If it is nowhere, a few differences that can't change the meaning are
//! allowed, one step at a time: line ends, typographic quotes, spaces at the end of a line,
//! a block that stands further in or out, and line numbers copied from `Read`. At every step
//! two possible places are a question for the model, never a choice of ours.

use std::{collections::HashMap, ops::Range};

use similar::{DiffOp, TextDiff};

#[derive(Debug, PartialEq)]
pub struct Matched {
    /// In order, without overlap.
    pub places: Vec<(Range<usize>, String)>,
    /// What was not exact, for the result.
    pub note: Option<&'static str>,
}

#[derive(Debug, PartialEq)]
pub enum Miss {
    Nowhere,
    /// The lines where it could be.
    Several(Vec<usize>),
}

pub fn find(text: &str, old: &str, new: &str, all: bool) -> Result<Matched, Miss> {
    match find_as_given(text, old, new, all) {
        Err(Miss::Nowhere) => match without_numbers(old, new) {
            Some((old, new)) => find_as_given(text, &old, &new, all)
                .map(|found| Matched { note: Some("line numbers left out"), ..found }),
            None => Err(Miss::Nowhere),
        },
        found => found,
    }
}

fn find_as_given(text: &str, old: &str, new: &str, all: bool) -> Result<Matched, Miss> {
    let is_crlf = text.contains("\r\n");
    let (plain_old, plain_new) = (old.replace("\r\n", "\n"), new.replace("\r\n", "\n"));
    let forms = if is_crlf {
        [(plain_old.replace('\n', "\r\n"), plain_new.replace('\n', "\r\n")), (old.to_owned(), new.to_owned())]
    } else {
        [(old.to_owned(), plain_new.clone()), (plain_old.clone(), plain_new.clone())]
    };
    for (old, new) in &forms {
        let places: Vec<usize> = text.match_indices(old.as_str()).map(|(at, _)| at).collect();
        if let ([at], false) = (&places[..], all)
            && inside_indentation(text, *at, old)
        {
            // `  }` is also the end of `    }`. A line that is just `  } ` may be the one meant.
            let whole = by_line(&Lines::of(text), &plain_old, &plain_new, false, false);
            if !whole.is_empty() {
                let mut lines: Vec<usize> = whole
                    .iter()
                    .map(|(range, _)| range.start)
                    .chain([*at])
                    .map(|at| line_at(text, at))
                    .collect();
                lines.sort_unstable();
                return Err(Miss::Several(lines));
            }
        }
        if let ([at], false) = (&places[..], all)
            && let Some(second) = overlapping(text, *at, old, new)
        {
            return Err(Miss::Several(vec![line_at(text, *at), line_at(text, second)]));
        }
        if !places.is_empty() {
            let places = places.into_iter().map(|at| (at..at + old.len(), new.clone())).collect();
            return only_one(text, places, all, None);
        }
    }
    if !plain_old.contains('\n') {
        let places =
            typographic(text, &plain_old, &plain_new.replace('\n', if is_crlf { "\r\n" } else { "\n" }));
        if !places.is_empty() {
            return only_one(text, places, all, Some("typographic quotes, dashes or spaces ignored"));
        }
    }
    let file = Lines::of(text);
    for shifted in [false, true] {
        let places = by_line(&file, &plain_old, &plain_new, shifted, all);
        if !places.is_empty() {
            let note = if shifted { "indentation adjusted" } else { "spaces at line ends ignored" };
            return only_one(text, places, all, Some(note));
        }
    }
    Err(Miss::Nowhere)
}

/// `a a` is twice in `a a a`. It matters when the two replacements would differ.
fn overlapping(text: &str, at: usize, old: &str, new: &str) -> Option<usize> {
    let from = at + old.chars().next()?.len_utf8();
    let until = text.len().min(at + 2 * old.len());
    let until = (until..=text.len()).find(|end| text.is_char_boundary(*end))?;
    let second = from + text[from..until].find(old)?;
    let first_way = format!("{new}{}", &text[at + old.len()..second + old.len()]);
    (first_way != format!("{}{new}", &text[at..second])).then_some(second)
}

fn inside_indentation(text: &str, at: usize, old: &str) -> bool {
    let line = &text[text[..at].rfind('\n').map_or(0, |end| end + 1)..at];
    old.starts_with([' ', '\t']) && !line.is_empty() && line.trim().is_empty()
}

fn only_one(
    text: &str,
    places: Vec<(Range<usize>, String)>,
    all: bool,
    note: Option<&'static str>,
) -> Result<Matched, Miss> {
    if places.len() > 1 && !all {
        return Err(Miss::Several(places.iter().map(|(range, _)| line_at(text, range.start)).collect()));
    }
    Ok(Matched { places, note })
}

pub fn line_at(text: &str, at: usize) -> usize {
    memchr::memchr_iter(b'\n', &text.as_bytes()[..at]).count() + 1
}

fn plain(c: char) -> char {
    match c {
        '\u{2018}'..='\u{201b}' => '\'',
        '\u{201c}'..='\u{201f}' => '"',
        '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
        '\u{a0}' | '\u{2002}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}' => ' ',
        other => other,
    }
}

/// One sign stands for one sign, so places in the plain text are places in the real one.
fn typographic(text: &str, old: &str, new: &str) -> Vec<(Range<usize>, String)> {
    let wanted: String = old.chars().map(plain).collect();
    if wanted.is_empty() || (text.is_ascii() && wanted == old) {
        return Vec::new();
    }
    let mut simple = String::with_capacity(text.len());
    // Where each byte of `simple` that starts a character comes from.
    let mut origin: Vec<usize> = Vec::with_capacity(text.len() + 1);
    for (at, c) in text.char_indices() {
        let c = plain(c);
        origin.extend(std::iter::repeat_n(at, c.len_utf8()));
        simple.push(c);
    }
    origin.push(text.len());
    simple
        .match_indices(&wanted)
        .map(|(at, found)| {
            let range = origin[at]..origin[at + found.len()];
            let kept = carry(old, &text[range.clone()], new);
            (range, kept)
        })
        .collect()
}

/// `new`, but with the signs of the file where the model changed nothing.
fn carry(old: &str, actual: &str, new: &str) -> String {
    let [old, actual, new]: [Vec<char>; 3] = [old, actual, new].map(|text| text.chars().collect());
    if old.len() != actual.len() {
        return new.into_iter().collect();
    }
    let shorter = old.len().min(new.len());
    let start = (0..shorter).take_while(|&i| plain(old[i]) == plain(new[i])).count();
    let end = (0..shorter - start)
        .take_while(|&i| plain(old[old.len() - 1 - i]) == plain(new[new.len() - 1 - i]))
        .count();
    actual[..start].iter().chain(&new[start..new.len() - end]).chain(&actual[actual.len() - end..]).collect()
}

struct Lines<'a> {
    text: &'a str,
    /// Without line ends.
    lines: Vec<&'a str>,
    starts: Vec<usize>,
}

impl<'a> Lines<'a> {
    fn of(text: &'a str) -> Self {
        let (mut lines, mut starts, mut at) = (Vec::new(), Vec::new(), 0);
        for line in text.split_inclusive('\n') {
            starts.push(at);
            at += line.len();
            let line = line.strip_suffix('\n').unwrap_or(line);
            lines.push(line.strip_suffix('\r').unwrap_or(line));
        }
        Self { text, lines, starts }
    }

    fn end(&self, line: usize) -> usize {
        self.starts[line] + self.lines[line].len()
    }

    /// Behind the line end of `line`.
    fn next(&self, line: usize) -> usize {
        self.starts.get(line + 1).copied().unwrap_or(self.text.len())
    }
}

/// How a block in the file stands compared with the one the model wrote.
#[derive(Clone, PartialEq)]
enum Shift<'a> {
    None,
    Deeper(&'a str),
    Less(&'a str),
}

/// With `all`, places that don't overlap; otherwise every place, so that a doubt is seen.
fn by_line(file: &Lines<'_>, old: &str, new: &str, shifted: bool, all: bool) -> Vec<(Range<usize>, String)> {
    let with_end = old.ends_with('\n');
    let wanted: Vec<&str> = old.strip_suffix('\n').unwrap_or(old).split('\n').collect();
    let Some(anchor) = wanted.iter().position(|line| !line.trim().is_empty()) else { return Vec::new() };
    let mut places = Vec::new();
    let mut at = 0;
    while at + wanted.len() <= file.lines.len() {
        let window = &file.lines[at..at + wanted.len()];
        let shift = same_content(window[anchor], wanted[anchor]).then(|| shift(window, &wanted)).flatten();
        match shift {
            Some(shift) if shifted || shift == Shift::None => {
                let last = at + wanted.len() - 1;
                let range = file.starts[at]..if with_end { file.next(last) } else { file.end(last) };
                places.push((range, replacement(file, at, &wanted, new, with_end, &shift)));
                at += if all { wanted.len() } else { 1 };
            }
            _ => at += 1,
        }
    }
    places
}

fn same_content(a: &str, b: &str) -> bool {
    a.trim().chars().map(plain).eq(b.trim().chars().map(plain))
}

fn indentation(line: &str) -> &str {
    &line[..line.len() - line.trim_start().len()]
}

fn shift<'a>(window: &[&'a str], wanted: &[&'a str]) -> Option<Shift<'a>> {
    let mut found = None;
    for (there, given) in window.iter().zip(wanted) {
        if !same_content(there, given) {
            return None;
        }
        if given.trim().is_empty() {
            continue;
        }
        let (there, given) = (indentation(there), indentation(given));
        let shift = if there == given {
            Shift::None
        } else if let Some(more) = there.strip_suffix(given) {
            Shift::Deeper(more)
        } else {
            Shift::Less(given.strip_suffix(there)?)
        };
        if *found.get_or_insert_with(|| shift.clone()) != shift {
            return None;
        }
    }
    found
}

fn replacement(
    file: &Lines<'_>,
    at: usize,
    wanted: &[&str],
    new: &str,
    with_end: bool,
    shift: &Shift<'_>,
) -> String {
    let new_has_end = with_end && new.ends_with('\n');
    let given: Vec<&str> = if new_has_end { &new[..new.len() - 1] } else { new }.split('\n').collect();
    let line_end = if file.text[file.end(at)..].starts_with("\r\n") { "\r\n" } else { "\n" };
    let moved = |line: &str| match shift {
        _ if line.trim().is_empty() => line.to_owned(),
        Shift::None => line.to_owned(),
        Shift::Deeper(more) => format!("{more}{line}"),
        Shift::Less(less) => line.strip_prefix(less).unwrap_or(line.trim_start()).to_owned(),
    };
    let mut out: Vec<String> = Vec::with_capacity(given.len());
    // Lines the model did not change keep what the file has, spaces and quotes included.
    for op in TextDiff::from_slices(wanted, &given).ops() {
        match *op {
            DiffOp::Equal { old_index, len, .. } => {
                out.extend(file.lines[at + old_index..][..len].iter().map(|line| (*line).to_owned()));
            }
            DiffOp::Replace { old_index, old_len, new_index, new_len } if old_len == new_len => {
                for i in 0..new_len {
                    let actual = file.lines[at + old_index + i];
                    let kept = &actual[indentation(actual).len()..actual.trim_end().len()];
                    let line = moved(given[new_index + i]);
                    let changed = carry(wanted[old_index + i].trim(), kept, line.trim());
                    let end = &line[line.trim_end().len()..];
                    out.push(format!("{}{changed}{end}", indentation(&line)));
                }
            }
            DiffOp::Replace { new_index, new_len, .. } | DiffOp::Insert { new_index, new_len, .. } => {
                out.extend(given[new_index..][..new_len].iter().map(|line| moved(line)));
            }
            DiffOp::Delete { .. } => {}
        }
    }
    let mut text = out.join(line_end);
    if new_has_end {
        text.push_str(line_end);
    }
    text
}

/// `12<tab>text`, copied from what `Read` shows. Only when every line has the next number.
fn without_numbers(old: &str, new: &str) -> Option<(String, String)> {
    let split = |line: &str| {
        let (number, rest) = line.trim_start().split_once('\t')?;
        Some((number.parse::<u64>().ok()?, rest.to_owned()))
    };
    let lines: Vec<(u64, String)> = old.lines().map(split).collect::<Option<_>>()?;
    let first = lines.first()?.0;
    if !lines.iter().zip(first..).all(|((number, _), expected)| *number == expected) {
        return None;
    }
    let old = lines.into_iter().map(|(_, text)| text).collect::<Vec<_>>().join("\n");
    let new: Vec<String> =
        new.split('\n').map(|line| split(line).map_or_else(|| line.to_owned(), |(_, text)| text)).collect();
    Some((old, new.join("\n")))
}

/// The lines that look most like `old`, to show a model what is really there.
pub fn closest(text: &str, old: &str) -> Option<Range<usize>> {
    const MOST: usize = 30;
    let lines: Vec<&str> = text.lines().collect();
    let wanted: Vec<&str> = old.lines().map(str::trim).collect();
    let mut places: HashMap<&str, Vec<usize>> = HashMap::new();
    for (index, line) in wanted.iter().enumerate().filter(|(_, line)| line.len() > 3) {
        places.entry(line).or_default().push(index);
    }
    let mut votes: HashMap<usize, usize> = HashMap::new();
    for (index, line) in lines.iter().enumerate() {
        for from in places.get(line.trim()).into_iter().flatten() {
            *votes.entry(index.saturating_sub(*from)).or_default() += 1;
        }
    }
    let best = votes.into_iter().max_by_key(|(start, count)| (*count, std::cmp::Reverse(*start)));
    let start = match best {
        Some((start, _)) => start,
        None => {
            let (offset, longest) = wanted.iter().enumerate().max_by_key(|(_, line)| line.len())?;
            let pairs = pairs(longest);
            let score = |line: &str| {
                let there = self::pairs(line.trim());
                let shared = there.iter().filter(|pair| pairs.binary_search(pair).is_ok()).count();
                2 * shared * 100 / (there.len() + pairs.len()).max(1)
            };
            let (score, at) = lines
                .iter()
                .take(50_000)
                .enumerate()
                .filter(|(_, line)| line.len() < 1_000)
                .map(|(at, line)| (score(line), at))
                .max_by_key(|(score, at)| (*score, std::cmp::Reverse(*at)))?;
            if score < 60 {
                return None;
            }
            at.saturating_sub(offset)
        }
    };
    let end = (start + wanted.len().min(MOST) + 1).min(lines.len());
    Some(start.saturating_sub(1)..end)
}

fn pairs(line: &str) -> Vec<[u8; 2]> {
    let mut pairs: Vec<[u8; 2]> = line.as_bytes().windows(2).map(|pair| [pair[0], pair[1]]).collect();
    pairs.sort_unstable();
    pairs.dedup();
    pairs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edited(text: &str, old: &str, new: &str) -> String {
        let found = find(text, old, new, false).unwrap_or_else(|miss| panic!("{miss:?}"));
        let (range, new) = &found.places[0];
        format!("{}{new}{}", &text[..range.start], &text[range.end..])
    }

    #[test]
    fn the_exact_text_wins_over_a_similar_one() {
        assert_eq!(edited("a  \na\n", "a\n", "b\n"), "a  \nb\n");
        assert_eq!(edited("x = 1; y = 1;", "y = 1", "y = 2"), "x = 1; y = 2;");
    }

    #[test]
    fn line_ends_follow_the_file() {
        assert_eq!(edited("a\r\nb\r\nc\r\n", "a\nb", "a\nx\nb"), "a\r\nx\r\nb\r\nc\r\n");
        assert_eq!(edited("a\r\nb\r\n", "a", "a\nx"), "a\r\nx\r\nb\r\n");
        assert_eq!(edited("a\nb\n", "a\r\nb", "c\r\nd"), "c\nd\n");
    }

    #[test]
    fn typographic_signs_stay_where_nothing_changed() {
        assert_eq!(edited("It’s “fine” – really", "It's \"fine\"", "It's \"good\""), "It’s “good” – really");
        assert_eq!(edited("a\u{a0}b", "a b", "a c"), "a\u{a0}c");
    }

    #[test]
    fn spaces_at_line_ends_do_not_matter() {
        assert_eq!(
            edited("fn a() {  \n    b();\t\n}\n", "fn a() {\n    b();\n}", "fn a() {\n    c();\n}"),
            "fn a() {  \n    c();\n}\n"
        );
    }

    #[test]
    fn a_block_may_stand_further_in_or_out() {
        let file = "mod m {\n    fn a() {\n        b();\n    }\n}\n";
        assert_eq!(
            edited(file, "fn a() {\n    b();\n}\n", "fn a() {\n    b();\n    c();\n}\n"),
            "mod m {\n    fn a() {\n        b();\n        c();\n    }\n}\n"
        );
        assert_eq!(edited("a:\n  b\n", "    a:\n      b\n", "    a:\n      c\n"), "a:\n  c\n");
        // Not one block any more: the inner line stands differently than the outer one.
        assert_eq!(find("if x:\n    a\n    b\n", "if x:\n  a\n    b\n", "", false), Err(Miss::Nowhere));
    }

    /// STATE-097
    #[test]
    fn two_possible_places_are_never_chosen_from() {
        assert_eq!(find("a\nb\na\n", "a", "c", false), Err(Miss::Several(vec![1, 3])));
        assert_eq!(find("\tx() \n    x() \n", "x()\n", "y()\n", false), Err(Miss::Several(vec![1, 2])));
        let twice = "  a {\n    x\n  }\n    a {\n      x\n    }\n";
        assert_eq!(find(twice, "a {\n  x\n}\n", "", false), Err(Miss::Several(vec![1, 4])));
        assert_eq!(find("  } \n    }\n", "  }\n", "", false), Err(Miss::Several(vec![1, 2])));
        assert_eq!(find("1\n1\n1\n2\n", "1\n1\n", "3\n", false), Err(Miss::Several(vec![1, 2])));
        assert!(find("}\n}\n}\n", "}\n}\n", "}\n", false).is_ok(), "both ways lead to the same text");
        assert_eq!(find("a \nb\na \nb\n", "a\nb\n", "c\n", true).unwrap().places.len(), 2);
    }

    #[test]
    fn copied_line_numbers_are_left_out() {
        assert_eq!(edited("a\nb\nc\n", "2\tb\n3\tc", "2\tb\n3\tx"), "a\nb\nx\n");
        assert_eq!(find("a\nb\n", "2\ta\n9\tb", "", false), Err(Miss::Nowhere));
    }

    #[test]
    fn deleting_lines_takes_their_ends_along() {
        assert_eq!(edited("a\nb \nc\n", "b\n", ""), "a\nc\n");
        assert_eq!(edited("a\nb \nc\n", "a\nb\n", "a\n"), "a\nc\n");
    }

    #[test]
    fn the_closest_lines_are_found() {
        let text = "one\nfn add(a: u32, b: u32) -> u32 {\n    a + b\n}\nlast\n";
        assert_eq!(closest(text, "fn add(a: i32, b: i32) -> i32 {\n    a + b\n}"), Some(0..5));
        assert_eq!(closest(text, "fn add(a: i32, b: i32) -> i32 {"), Some(0..3));
        assert_eq!(closest(text, "completely different words"), None);
    }

    fn same_line(a: &str, b: &str) -> bool {
        a.trim_end().chars().map(plain).eq(b.trim_end().chars().map(plain))
    }

    /// Thousands of blocks, copied with the slips models make. Either the one line that was to
    /// change does, and nothing else, or the model is asked. Never anything in between.
    #[test]
    fn a_sloppy_copy_changes_the_right_line_or_nothing() {
        let mut state = 7_u64;
        let mut next = |below: usize| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) as usize % below
        };
        let (mut changed, mut asked) = (0, 0);
        for _ in 0..5_000 {
            let line_end = ["\n", "\r\n"][next(2)];
            let lines: Vec<String> = (0..12)
                .map(|_| {
                    let word = ["", "a()", "“b”", "c - d", "if x {", "}"][next(6)];
                    let end = ["", "", " "][next(3)];
                    if word.is_empty() {
                        String::new()
                    } else {
                        format!("{}{word}{end}", "  ".repeat(next(4)))
                    }
                })
                .collect();
            let (from, count) = (next(10), 1 + next(3));
            let block = &lines[from..(from + count).min(lines.len())];
            let target = next(block.len());
            if block[target].is_empty() {
                continue;
            }
            let shift = ["", "    "][next(2)];
            let copy = |line: &String| {
                let line: String = line.trim_end().chars().map(plain).collect();
                if line.is_empty() { line } else { format!("{shift}{line}") }
            };
            let old: Vec<String> = block.iter().map(copy).collect();
            // Copied further in, a block can be a true copy of another one. That one is meant.
            let is_there = |at: usize| {
                let end: String = lines[at].trim_end().chars().map(plain).collect();
                end.ends_with(&old[0]) && lines[at..].iter().zip(&old).skip(1).all(|(a, b)| same_line(a, b))
            };
            if (0..=lines.len() - old.len()).any(|at| at != from && is_there(at)) {
                continue;
            }
            let mut new = old.clone();
            new[target] = format!("{}NEW", indentation(&old[target]));
            let mut expected = lines.clone();
            expected[from + target] = format!("{}NEW", indentation(&lines[from + target]));

            let text = lines.join(line_end) + line_end;
            match find(&text, &(old.join("\n") + "\n"), &(new.join("\n") + "\n"), false) {
                Ok(found) => {
                    let (range, new) = &found.places[0];
                    let result = format!("{}{new}{}", &text[..range.start], &text[range.end..]);
                    assert_eq!(result, expected.join(line_end) + line_end, "{text:?} {old:?}");
                    changed += 1;
                }
                Err(_) => asked += 1,
            }
        }
        assert!(changed > 1_000 && asked > 100, "{changed} changed, {asked} asked");
    }
}
