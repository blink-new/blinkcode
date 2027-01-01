//! Files with keys that the code of a program names: `python3 -c 'open("a/.env")'`. Nobody reads Python or JavaScript
//! here. A name counts where it stands like a file: alone between quotes, or with a folder before it.

use std::path::Path;

use crate::{facts::Word, paths::is_secret};

/// They get code as a word behind an option, or to read.
const LANGUAGES: [&str; 20] = [
    "python",
    "pypy",
    "ipython",
    "node",
    "nodejs",
    "deno",
    "bun",
    "tsx",
    "ts-node",
    "ruby",
    "irb",
    "perl",
    "php",
    "lua",
    "luajit",
    "R",
    "Rscript",
    "julia",
    "osascript",
    "groovy",
];

/// `python3.12` and `/usr/bin/node` too.
fn speaks_a_language(word: &Word) -> bool {
    let Some(text) = word.literal() else { return false };
    let name = text.rsplit('/').next().unwrap_or(text);
    LANGUAGES.contains(&name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.'))
}

/// Where the words begin that a language gets, also behind another program, as in `uv run python -c …` and
/// `docker exec box node -e …`.
pub(crate) fn given_to_a_language(words: &[Word]) -> Option<usize> {
    words.iter().position(speaks_a_language).map(|at| at + 1)
}

/// A word with two quotes in it is a piece of code, and no name of a file.
fn is_code(text: &str) -> bool {
    text.matches(QUOTES).count() > 1 || text.contains('\n')
}

/// The name that was found in this word is such a piece, and its end only looks like the end of a name:
/// `open("a/.env.local")`.
pub(crate) fn is_a_piece(name: &Word, word: &Word) -> bool {
    let is_cut = |text: &str| text.contains(QUOTES) || text.contains(['(', ')', '\n']);
    is_code(&text_of(word)) && name.literal().is_some_and(|text| is_cut(text) && is_secret(Path::new(text)))
}

const QUOTES: [char; 3] = ['"', '\'', '`'];

/// What is unknown before the command runs, as in `$DIR/.env`.
const UNKNOWN: char = '\0';

fn text_of(word: &Word) -> String {
    use crate::facts::Part;
    let known = |part: &Part| if let Part::Text(text) = part { text.clone() } else { UNKNOWN.to_string() };
    word.parts.iter().map(known).collect()
}

/// `words`: those that a language gets. `inputs`: what stands in the line for it to read, as behind `<<`.
pub(crate) fn files_with_keys(words: &[Word], inputs: &[Word]) -> Vec<String> {
    let mut found = Vec::new();
    for piece in words.iter().map(text_of).filter(|text| is_code(text)).chain(inputs.iter().map(text_of)) {
        for name in names_in(&piece) {
            if !found.contains(&name) {
                found.push(name);
            }
        }
    }
    found
}

fn names_in(code: &str) -> Vec<String> {
    let ends = |c: char| c.is_whitespace() || QUOTES.contains(&c) || "()[]{},;<>=|&+*?!#%^$".contains(c);
    let mut names = Vec::new();
    let mut from = 0;
    for piece in code.split(ends) {
        let (start, end) = (from, from + piece.len());
        from = end + code[end..].chars().next().map_or(0, char::len_utf8);
        let before = code[..start].chars().next_back().filter(|c| QUOTES.contains(c));
        let is_quoted = before.is_some() && before == code[end..].chars().next();
        // `curl -F x=@a/.env`, started from there.
        let piece = piece.trim_start_matches('@');
        let has_folder = piece.contains('/');
        if !(is_quoted || has_folder) || piece.contains("://") || !is_secret(Path::new(piece)) {
            continue;
        }
        if has_folder || is_a_name(piece) && !is_an_ending(&code[..start]) {
            names.push(piece.replace(UNKNOWN, "…"));
        }
    }
    names
}

/// Without a folder before it, `shadow` is a word like any other, and `.pem` is the end of many names.
fn is_a_name(piece: &str) -> bool {
    const ENDINGS: [&str; 7] = [".pem", ".p12", ".pfx", ".jks", ".keystore", ".key", ".kdbx"];
    (piece.contains('.') || piece.starts_with("id_")) && !ENDINGS.contains(&piece)
}

/// `name.endswith(".env")`
fn is_an_ending(before: &str) -> bool {
    let before = before.trim_end_matches(|c: char| c.is_whitespace() || "\"'`(".contains(c)).to_lowercase();
    ["endswith", "ends_with", "end_with?", "hassuffix"].iter().any(|call| before.ends_with(call))
}
