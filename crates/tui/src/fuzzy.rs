//! Finding a file or a command from a few letters of it.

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
    let name = text.iter().rposition(|letter| matches!((*letter).into(), '/' | '\\')).map_or(0, |at| at + 1);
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
    Some(score + if in_name { 40 } else { 0 } - (text.len() / 4) as i32)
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
}
