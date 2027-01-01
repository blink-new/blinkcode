//! Patterns for many paths at once. `sandbox-exec` reads the policy anew for every command, and what it reads longest are
//! these: each letter counts, and some hundred places lie in the same home folder. So what several paths begin with is
//! said once.

use std::{
    collections::BTreeSet,
    fmt::Write as _,
    path::{Path, PathBuf},
};

/// The system reads no longer text in a policy than about a thousand letters.
const LONGEST: usize = 700;

/// Patterns that together fit exactly these paths, without what stands for the beginning and the end. What lies in each
/// of the `homes` stands there once for all of them.
pub fn of(paths: &[&Path], homes: &BTreeSet<PathBuf>) -> Vec<String> {
    let paths: Vec<String> = paths.iter().map(|path| path.to_string_lossy().into_owned()).collect();
    let homes: Vec<String> = homes.iter().map(|home| format!("{}/", home.to_string_lossy())).collect();
    let below = |home: &String| -> BTreeSet<&str> {
        paths
            .iter()
            .filter_map(|path| path.strip_prefix(home.as_str()))
            .filter(|name| !name.is_empty())
            .collect()
    };
    let in_each = match &*homes {
        [first, others @ ..] if !others.is_empty() => {
            others.iter().fold(below(first), |all, home| &all & &below(home))
        }
        _ => BTreeSet::new(),
    };
    let is_in_each = |path: &String| {
        homes.iter().any(|home| path.strip_prefix(home.as_str()).is_some_and(|name| in_each.contains(name)))
    };
    let mut patterns = Vec::new();
    let all: Vec<String> = homes.iter().map(|home| exactly(home)).collect();
    add(&mut patterns, &format!("({})", all.join("|")), in_each.iter().copied());
    add(&mut patterns, "", paths.iter().filter(|path| !is_in_each(path)).map(String::as_str));
    patterns
}

fn add<'a>(patterns: &mut Vec<String>, before: &str, names: impl Iterator<Item = &'a str>) {
    let mut names: Vec<Vec<char>> = names.map(|name| name.chars().collect()).collect();
    names.sort();
    names.dedup();
    let mut rest = &*names;
    while !rest.is_empty() {
        // About how long it gets: what a name doesn't share with the one before it, and the signs between them.
        let mut length = before.len();
        let more = |pair: &[Vec<char>]| pair[1].len() - shared(&pair[0], &pair[1]) + 4;
        let count = rest.windows(2).take_while(|pair| {
            length += more(pair);
            length + rest[0].len() < LONGEST
        });
        let (now, later) = rest.split_at(count.count() + 1);
        add_as_short_as_needed(patterns, before, now);
        rest = later;
    }
}

fn add_as_short_as_needed(patterns: &mut Vec<String>, before: &str, names: &[Vec<char>]) {
    let pattern = format!("{before}{}", one_of(alternatives(names, 0)));
    if pattern.len() < LONGEST || names.len() == 1 {
        return patterns.push(pattern);
    }
    let (some, others) = names.split_at(names.len() / 2);
    add_as_short_as_needed(patterns, before, some);
    add_as_short_as_needed(patterns, before, others);
}

fn one_of(mut all: Vec<String>) -> String {
    if all.len() == 1 { all.remove(0) } else { format!("({})", all.join("|")) }
}

/// How many letters both begin with.
fn shared(one: &[char], other: &[char]) -> usize {
    one.iter().zip(other).take_while(|(a, b)| a == b).count()
}

/// What these names say from the letter `at` on. All before it is the same. They are sorted, and each is there once.
fn alternatives(mut names: &[Vec<char>], at: usize) -> Vec<String> {
    let mut all = Vec::new();
    while let Some(first) = names.first() {
        let same = names.partition_point(|name| name.get(at) <= first.get(at));
        let (group, others) = names.split_at(same);
        names = others;
        // The first and the last of them differ the most.
        let end = at + shared(&first[at..], &group[same - 1][at..]);
        let mut head = String::new();
        first[at..end].iter().for_each(|letter| itself(&mut head, *letter));
        let ends = usize::from(first.len() == end);
        let longer = alternatives(&group[ends..], end);
        if ends == 1 {
            all.push(head.clone());
        }
        if !longer.is_empty() {
            all.push(head + &one_of(longer));
        }
    }
    all
}

pub fn exactly(text: &str) -> String {
    let mut pattern = String::new();
    text.chars().for_each(|letter| itself(&mut pattern, letter));
    pattern
}

/// A pattern for one letter. A quote would end the text, and the system knows no sign that takes the meaning from the
/// next one.
pub fn itself(pattern: &mut String, letter: char) {
    match letter {
        '"' | '\\' | '^' | '[' | ']' | '\u{fffd}' => pattern.push('.'),
        '!'..='~' if !letter.is_ascii_alphanumeric() && !matches!(letter, '/' | '-' | '_') => {
            // One letter in brackets is only itself.
            let _ = write!(pattern, "[{letter}]");
        }
        _ => pattern.push(letter),
    }
}
