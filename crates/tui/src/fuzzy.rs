//! Finding a file or a command from a few letters of it.

use std::{
    cmp::{Ordering, Reverse},
    collections::BinaryHeap,
};

/// How well `query` fits `text`, or `None` when its letters aren't all there in order.
/// Letters at the start of a word, in a row, and in the file's name count more.
pub fn score(query: &str, text: &str) -> Option<i32> {
    if query.is_empty() {
        return Some(-(text.len() as i32));
    }
    if query.is_ascii() && text.is_ascii() {
        return score_letters(query.as_bytes(), text.as_bytes(), u8::to_ascii_lowercase, |byte| {
            byte.is_ascii_uppercase()
        });
    }
    let lower = |letter: &char| base(*letter);
    let (query, text) = (plain(query), plain(text));
    score_letters(&query, &text, lower, |letter| letter.is_uppercase())
}

/// How sure it is that somebody who typed this means that name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Nearness {
    /// Its letters stand there in order, with others between them. That can be anything.
    Scattered,
    /// It stands there in one piece.
    Within,
    /// One of the words of the name begins like it.
    Word,
    Start,
    Whole,
}

pub fn nearness(query: &str, name: &str) -> Option<Nearness> {
    let [query, name] = [query, name].map(|text| plain(text).into_iter().map(base).collect::<Vec<_>>());
    if !fits(&query, &name, &|letter| *letter) {
        return None;
    }
    let is_word = |at: usize| at == 0 || !name[at - 1].is_alphanumeric();
    let places = || (0..=name.len() - query.len()).filter(|at| name[*at..].starts_with(&query));
    Some(match places().next() {
        None if runs_over_signs(&query, &name) => Nearness::Word,
        None => Nearness::Scattered,
        Some(0) if name.len() == query.len() => Nearness::Whole,
        Some(0) => Nearness::Start,
        Some(_) if places().any(is_word) => Nearness::Word,
        Some(_) => Nearness::Within,
    })
}

/// Is it the beginning of a word and what follows, without the signs between them: `adddir` for `add-dir`?
fn runs_over_signs(query: &[char], name: &[char]) -> bool {
    let is_letter = |letter: &&char| letter.is_alphanumeric();
    let begins = |at: &usize| name[*at].is_alphanumeric() && (*at == 0 || !name[at - 1].is_alphanumeric());
    let mut words = (0..name.len()).filter(begins);
    words.any(|at| name[at..].iter().filter(is_letter).take(query.len()).eq(query))
}

/// How many letters have to be put in, taken out or replaced, or change places with the next one.
pub fn distance(one: &str, other: &str) -> usize {
    let [one, other] = [one, other].map(|text| plain(text).into_iter().map(base).collect::<Vec<_>>());
    let mut rows = vec![(0..=other.len()).collect::<Vec<usize>>()];
    for at in 1..=one.len() {
        let mut row = vec![at];
        for to in 1..=other.len() {
            let same = usize::from(one[at - 1] != other[to - 1]);
            let mut least = (rows[at - 1][to] + 1).min(row[to - 1] + 1).min(rows[at - 1][to - 1] + same);
            if at > 1 && to > 1 && one[at - 1] == other[to - 2] && one[at - 2] == other[to - 1] {
                least = least.min(rows[at - 2][to - 2] + 1);
            }
            row.push(least);
        }
        rows.push(row);
    }
    rows[one.len()][other.len()]
}

/// Letters without their accents, so that `cafe` finds `Café` however it was typed.
fn plain(text: &str) -> Vec<char> {
    text.chars()
        .filter(|letter| !matches!(letter, '\u{300}'..='\u{36f}' | '\u{200c}'))
        .map(|letter| if letter.is_uppercase() { letter } else { base(letter) })
        .collect()
}

/// The small letter without its accent.
pub fn base(letter: char) -> char {
    const PAIRS: &str =
        "àaáaâaãaäaåaçcèeéeêeëeìiíiîiïiñnòoóoôoõoöoøoùuúuûuüuýyÿyšsłlžzčcřrěeąaęeśsćcńnźzżzğgőoűuıi";
    let lower = letter.to_lowercase().next().unwrap_or(letter);
    let mut pairs = PAIRS.chars();
    while let (Some(from), Some(to)) = (pairs.next(), pairs.next()) {
        if from == lower {
            return to;
        }
    }
    lower
}

fn score_letters<T: PartialEq + Copy + Into<char>>(
    query: &[T],
    text: &[T],
    lower: impl Fn(&T) -> T,
    is_upper: impl Fn(&T) -> bool,
) -> Option<i32> {
    if !fits(query, text, &lower) {
        return None;
    }
    let is_gap = |letter: T| matches!(letter.into(), '/' | '\\' | '_' | '-' | '.' | ' ' | ':');
    let is_slash = |letter: &T| matches!((*letter).into(), '/' | '\\');
    // A folder ends with one, and has a name like a file.
    let end = text.len() - usize::from(text.last().is_some_and(is_slash));
    let name = text[..end].iter().rposition(is_slash).map_or(0, |at| at + 1);
    // Of two files with the same name the one nearer to the top of the project is meant more often.
    let folders = text[..name].iter().filter(|letter| is_slash(letter)).count();
    // The name says more than the folders: when the whole query fits there, look only there.
    let in_name = fits(query, &text[name..], &lower);
    let from = if in_name { name } else { 0 };
    // Nobody reads a path of a thousand letters; what is behind them still counts as a fit.
    let text = &text[from..text.len().min(from + MAX_SCORED)];

    const NONE: i32 = i32::MIN / 2;
    // For each place in the text: the best score with the last letter found there, and the
    // best with it found there or before.
    let mut ends_here = vec![NONE; text.len()];
    let mut best = vec![0; text.len() + 1];
    for wanted in query.iter().map(&lower) {
        let mut next_best = vec![NONE; text.len() + 1];
        let mut previous_end = NONE;
        for at in 0..text.len() {
            let after_last = previous_end;
            previous_end = ends_here[at];
            ends_here[at] = if lower(&text[at]) == wanted {
                let starts_word =
                    at == 0 || is_gap(text[at - 1]) || (is_upper(&text[at]) && !is_upper(&text[at - 1]));
                let bonus = if starts_word { 12 } else { 0 };
                (best[at] + bonus).max(after_last + 20) + 16
            } else {
                NONE
            };
            next_best[at + 1] = next_best[at].saturating_sub(1).max(ends_here[at]);
        }
        best = next_best;
    }
    let score = best[text.len()];
    // It fits only behind what was scored.
    let score = if score <= NONE / 2 { 0 } else { score };
    Some(score + if in_name { 40 } else { 0 } - (text.len() / 4) as i32 - 2 * folders.min(10) as i32)
}

const MAX_SCORED: usize = 400;

fn fits<T: PartialEq + Copy>(query: &[T], text: &[T], lower: &impl Fn(&T) -> T) -> bool {
    let mut text = text.iter().map(lower);
    query.iter().map(lower).all(|wanted| text.any(|letter| letter == wanted))
}

/// The best `most` of `texts`, best first. Stops early when `is_stale` says that nobody
/// waits for the answer any more.
pub fn best<'a>(
    query: &str,
    texts: impl Iterator<Item = &'a str>,
    most: usize,
    is_stale: impl Fn() -> bool,
) -> Option<Vec<usize>> {
    let mut found: Vec<(i32, usize)> = Vec::new();
    for (index, text) in texts.enumerate() {
        if index % 4_096 == 0 {
            if is_stale() {
                return None;
            }
            // Keep only what can still win.
            if found.len() > most * 64 {
                found.sort_unstable_by_key(|(score, index)| (-score, *index));
                found.truncate(most);
            }
        }
        if let Some(score) = score(query, text) {
            found.push((score, index));
        }
    }
    found.sort_unstable_by_key(|(score, index)| (-score, *index));
    found.truncate(most);
    Some(found.into_iter().map(|(_, index)| index).collect())
}

/// Like [`best`], for files: those that fit equally well stand by name. Every disk lists a folder in an order of
/// its own.
pub fn best_files<'a>(
    query: &str,
    names: impl Iterator<Item = &'a str>,
    most: usize,
    is_stale: impl Fn() -> bool,
) -> Option<Vec<usize>> {
    // The worst is on top. Names are only compared where the score is the same.
    let mut kept: BinaryHeap<(Reverse<i32>, ByName<'a>, usize)> = BinaryHeap::with_capacity(most + 1);
    for (index, name) in names.enumerate() {
        if index % 4_096 == 0 && is_stale() {
            return None;
        }
        let Some(score) = score(query, name) else { continue };
        let this = (Reverse(score), ByName(name), index);
        if kept.len() < most {
            kept.push(this);
        } else if let Some(mut worst) = kept.peek_mut().filter(|worst| this < **worst) {
            *worst = this;
        }
    }
    Some(kept.into_sorted_vec().into_iter().map(|(.., index)| index).collect())
}

#[derive(PartialEq, Eq)]
struct ByName<'a>(&'a str);

impl Ord for ByName<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        let small = [self.0, other.0].map(|name| name.bytes().map(|letter| letter.to_ascii_lowercase()));
        let [first, last] = small;
        first.cmp(last).then_with(|| self.0.cmp(other.0))
    }
}

impl PartialOrd for ByName<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first<'a>(query: &str, texts: &[&'a str]) -> &'a str {
        texts[best(query, texts.iter().copied(), 1, || false).unwrap()[0]]
    }

    #[test]
    fn the_likely_one_comes_first() {
        let files = [
            "src/main.rs",
            "src/domain/arguments.rs",
            "docs/mail/main_rules.md",
            "examples/m/a/i/n.rs",
            "Makefile",
        ];
        assert_eq!(first("mai", &files), "src/main.rs");
        assert_eq!(first("main.rs", &files), "src/main.rs");
        assert_eq!(first("darg", &files), "src/domain/arguments.rs");
        assert_eq!(first("mk", &files), "Makefile");
        assert_eq!(first("fb", &["src/foobar.rs", "src/FooBar.rs", "fib.rs"]), "src/FooBar.rs");
        assert!(score("xyz", "src/main.rs").is_none());
        assert_eq!(first("", &["long/path/a.rs", "b.rs"]), "b.rs");
    }

    /// TUI-011, TUI-324
    #[test]
    fn accents_and_joiners_do_not_hide_anything() {
        for (query, text) in
            [("cafe", "Café"), ("café", "Cafe\u{301}"), ("한", "한글"), ("fix login", "re: fix/login")]
        {
            let query = query.replace(' ', "");
            assert!(score(&query, text).is_some(), "{query} in {text}");
        }
        assert!(score("میخواهم", "می\u{200c}خواهم").is_some());
    }

    #[test]
    fn two_hundred_thousand_files_are_searched_at_once() {
        let files: Vec<String> =
            (0..200_000).map(|n| format!("packages/part{}/src/module_{n}.rs", n % 700)).collect();
        let begun = std::time::Instant::now();
        let found = best("mod199999", files.iter().map(String::as_str), 8, || false).unwrap();
        assert_eq!(files[found[0]], "packages/part499/src/module_199999.rs");
        // Only against a hang.
        assert!(begun.elapsed().as_secs() < 30, "{:?} in a debug build", begun.elapsed());
        assert!(best("m", files.iter().map(String::as_str), 8, || true).is_none());
    }

    #[test]
    fn a_file_near_the_top_goes_before_the_same_name_further_down() {
        let files = ["examples/typescript/package.json", "examples/package.json", "package.json"];
        assert_eq!(first("pack", &files), "package.json");
        assert_eq!(first("pack", &files[..2]), "examples/package.json");
        assert_eq!(first("typack", &files), "examples/typescript/package.json");
        // A folder is found by its name as a file is.
        let files =
            ["examples/mvc/controllers/user/views/list.hbs", "examples/mvc/lib/", "lib/", "lib/view.js"];
        assert_eq!(first("lib", &files), "lib/");
        assert_eq!(first("lib", &files[..2]), "examples/mvc/lib/");
        assert_eq!(
            first("orders", &["ocr/readers.rs", "src/deep/down/orders.rs"]),
            "src/deep/down/orders.rs"
        );
    }

    /// 2N16: whatever order the disk lists them in.
    #[test]
    fn files_that_fit_equally_well_stand_by_name() {
        let mut files =
            ["test/app.js", "lib/b.js", "index.js", "lib/a.js", "Lib/c.js", "none.rs", "e2e/x.js"];
        let wanted = ["index.js", "e2e/x.js", "lib/a.js", "lib/b.js", "Lib/c.js", "test/app.js"];
        for _ in 0..files.len() {
            files.rotate_left(1);
            for most in [1, 2, 4, 6, 50] {
                let found = best_files(".js", files.into_iter(), most, || false).unwrap();
                let found: Vec<&str> = found.into_iter().map(|at| files[at]).collect();
                assert_eq!(found, wanted[..most.min(6)], "of {files:?}");
            }
        }
        assert!(best_files("js", files.into_iter(), 0, || false).unwrap().is_empty());
        assert!(best_files("js", files.into_iter(), 9, || true).is_none());
    }

    #[test]
    fn letters_that_happen_to_be_there_are_told_from_what_was_meant() {
        for (query, name, near) in [
            ("doctor", "doctor", Some(Nearness::Whole)),
            ("Doc", "doctor", Some(Nearness::Start)),
            ("skill-cr", "kstack-skill-creator", Some(Nearness::Word)),
            ("adddir", "add-dir", Some(Nearness::Word)),
            ("ctor", "doctor", Some(Nearness::Within)),
            ("ctor", "a-doc-tor", Some(Nearness::Scattered)),
            ("doctor", "blender-commercial-director", Some(Nearness::Scattered)),
            ("doctor", "docto", None),
            ("", "", Some(Nearness::Whole)),
        ] {
            assert_eq!(nearness(query, name), near, "{query} in {name}");
        }
        for (one, other, far) in
            [("doctr", "doctor", 1), ("stauts", "status", 1), ("", "ab", 2), ("a", "a", 0)]
        {
            assert_eq!(distance(one, other), far, "{one} {other}");
        }
    }
}
