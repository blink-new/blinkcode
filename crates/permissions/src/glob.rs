//! Patterns with `*`, `?` and `[…]`: of the shell, and of rules.

use unicode_normalization::UnicodeNormalization;

use crate::paths::Names;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Token {
    Char(char),
    /// Any text without a `/`, or any text at all where there are no folders.
    Star,
    One,
    Class {
        not: bool,
        ranges: Vec<(char, char)>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Pattern(pub Vec<Token>);

/// A letter of a command that is compared with a rule before it runs, or a piece that nobody knows yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Letter {
    Char(char),
    /// Unknown, in quotes: it stays inside its word.
    Word,
    /// Unknown, and it can become several words.
    Anything,
}

impl Pattern {
    /// `\*` stands for a star itself.
    pub(crate) fn read(text: &str) -> Self {
        let chars: Vec<char> = text.nfc().collect();
        let mut tokens = Vec::new();
        let mut at = 0;
        while let Some(&c) = chars.get(at) {
            at += 1;
            tokens.push(match c {
                '*' if tokens.last() == Some(&Token::Star) => continue,
                '*' => Token::Star,
                '?' => Token::One,
                '\\' if at < chars.len() => {
                    at += 1;
                    Token::Char(chars[at - 1])
                }
                '[' => match chars[at..].iter().skip(1).position(|c| *c == ']') {
                    Some(length) => {
                        let inside: String = chars[at..=at + length].iter().collect();
                        at += length + 2;
                        class(&inside)
                    }
                    None => Token::Char('['),
                },
                c => Token::Char(c),
            });
        }
        Self(tokens)
    }

    pub(crate) fn literal(text: &str) -> Self {
        Self(text.nfc().map(Token::Char).collect())
    }

    /// Its text when it holds no star or the like.
    pub(crate) fn text(&self) -> Option<String> {
        self.0.iter().map(|token| if let Token::Char(c) = token { Some(*c) } else { None }).collect()
    }

    /// As it was written, or nearly.
    pub(crate) fn shown(&self) -> String {
        let one = |token: &Token| match token {
            Token::Char(c) => *c,
            Token::Star => '*',
            Token::One | Token::Class { .. } => '?',
        };
        self.0.iter().map(one).collect()
    }

    pub(crate) fn has_wildcard(&self) -> bool {
        self.0.iter().any(|token| !matches!(token, Token::Char(_)))
    }

    /// Whether a text that begins like this can match, whatever follows.
    pub(crate) fn can_begin_with(&self, start: &str, fold: bool) -> bool {
        let same = |a: char, b: char| a == b || fold && a.to_lowercase().eq(b.to_lowercase());
        for (token, c) in self.0.iter().zip(start.nfc()) {
            match token {
                Token::Char(wanted) if same(*wanted, c) => {}
                Token::Char(_) => return false,
                // Anything may stand here, so nothing behind it has a place of its own.
                Token::Star | Token::One | Token::Class { .. } => return true,
            }
        }
        true
    }

    /// Whether a text with pieces that nobody knows yet can still become one that matches.
    pub(crate) fn can_match(&self, text: &[Letter], fold: bool) -> bool {
        let same = |a: char, b: char| a == b || fold && a.to_lowercase().eq(b.to_lowercase());
        let fits = |token: &Token, c: char| match token {
            Token::Char(wanted) => same(*wanted, c),
            Token::Star | Token::One => true,
            Token::Class { .. } => Self(vec![token.clone()]).matches(&c.to_string(), fold),
        };
        // `now[i]`: the first `i` tokens can stand for all the text so far.
        let skip = |now: &mut Vec<bool>| {
            for at in 0..self.0.len() {
                now[at + 1] |= now[at] && self.0[at] == Token::Star;
            }
        };
        let mut now = vec![false; self.0.len() + 1];
        now[0] = true;
        skip(&mut now);
        for piece in text {
            let mut next = vec![false; now.len()];
            match piece {
                Letter::Char(c) => {
                    for (at, token) in self.0.iter().enumerate().filter(|(at, _)| now[*at]) {
                        next[at + usize::from(*token != Token::Star)] |= fits(token, *c);
                    }
                }
                Letter::Word | Letter::Anything => {
                    next.clone_from(&now);
                    for (at, token) in self.0.iter().enumerate() {
                        let is_space = *token == Token::Char(' ') && *piece == Letter::Word;
                        next[at + 1] |= next[at] && !is_space;
                    }
                }
            }
            skip(&mut next);
            now = next;
        }
        now[self.0.len()]
    }

    /// `fold`: capital letters make no difference.
    pub(crate) fn matches(&self, text: &str, fold: bool) -> bool {
        let text: Vec<char> = text.nfc().collect();
        let same = |a: char, b: char| a == b || fold && a.to_lowercase().eq(b.to_lowercase());
        let one = |token: &Token, c: char| match token {
            Token::Char(wanted) => same(*wanted, c),
            Token::One => true,
            Token::Class { not, ranges } => {
                let inside = |c: char| ranges.iter().any(|(from, to)| (*from..=*to).contains(&c));
                let found =
                    inside(c) || fold && (c.to_lowercase().any(inside) || c.to_uppercase().any(inside));
                found != *not
            }
            Token::Star => false,
        };
        let (mut at, mut token) = (0, 0);
        let mut star = None;
        while at < text.len() {
            match self.0.get(token) {
                Some(Token::Star) => {
                    star = Some((token, at));
                    token += 1;
                }
                Some(wanted) if one(wanted, text[at]) => {
                    token += 1;
                    at += 1;
                }
                _ => match star {
                    Some((place, from)) => {
                        star = Some((place, from + 1));
                        token = place + 1;
                        at = from + 1;
                    }
                    None => return false,
                },
            }
        }
        self.0[token..].iter().all(|token| *token == Token::Star)
    }
}

pub(crate) fn class(inside: &str) -> Token {
    // `[:alpha:]` and its like: more than it means is fine where files are looked up.
    if inside.contains("[:") || inside.contains("[.") || inside.contains("[=") {
        return Token::One;
    }
    let not = inside.starts_with(['!', '^']);
    let chars: Vec<char> = inside.chars().skip(usize::from(not)).collect();
    let mut ranges = Vec::new();
    let mut at = 0;
    while let Some(&from) = chars.get(at) {
        match (chars.get(at + 1), chars.get(at + 2)) {
            (Some('-'), Some(&to)) => {
                ranges.push((from, to));
                at += 3;
            }
            _ => {
                ranges.push((from, from));
                at += 1;
            }
        }
    }
    Token::Class { not, ranges }
}

/// Folder names of a path rule. `None` is `**`, any number of folders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PathPattern(pub Vec<Option<Pattern>>);

impl PathPattern {
    pub(crate) fn read(text: &str) -> Self {
        let mut parts: Vec<Option<Pattern>> = Vec::new();
        for part in text.split('/').filter(|part| !part.is_empty() && *part != ".") {
            match part {
                "**" if parts.last() == Some(&None) => {}
                "**" => parts.push(None),
                part => parts.push(Some(Pattern::read(part))),
            }
        }
        Self(parts)
    }

    /// Whether it covers this path: the file itself, or a folder around it.
    pub(crate) fn covers(&self, path: &[String], fold: bool) -> bool {
        // `reached[n]`: the first n parts of the pattern fit what was read so far.
        let mut reached = vec![false; self.0.len() + 1];
        reached[0] = true;
        self.skip(&mut reached);
        if reached[self.0.len()] && !path.is_empty() {
            return true;
        }
        for name in path {
            let mut next = vec![false; self.0.len() + 1];
            for (index, part) in self.0.iter().enumerate() {
                match part {
                    None => next[index] |= reached[index],
                    Some(pattern) if reached[index] => next[index + 1] |= pattern.matches(name, fold),
                    Some(_) => {}
                }
            }
            self.skip(&mut next);
            reached = next;
            if reached[self.0.len()] {
                return true;
            }
        }
        false
    }

    /// One folder with all that is in it, as in `secrets/**`.
    pub(crate) fn is_one_folder(&self) -> bool {
        matches!(self.0.as_slice(), [Some(_), None])
    }

    fn skip(&self, reached: &mut [bool]) {
        for (index, part) in self.0.iter().enumerate() {
            if part.is_none() && reached[index] {
                reached[index + 1] = true;
            }
        }
    }

    /// The names at its start that hold no pattern.
    pub(crate) fn fixed(&self) -> Vec<String> {
        self.0.iter().map_while(|part| part.as_ref().and_then(Pattern::text)).collect()
    }

    /// Whether its last name says which file it means, as in `**/.env` but not in `**` or `*`.
    pub(crate) fn names_a_file(&self) -> bool {
        self.0.last().is_some_and(|last| {
            last.as_ref()
                .is_some_and(|last| last.0.iter().any(|token| matches!(token, Token::Char(c) if *c != '.')))
        })
    }
}

/// A pattern with its fixed names taken out, because most paths fail there at once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReadyPattern {
    pub fixed: Names,
    pub rest: PathPattern,
    /// The one name that the rest looks for in every folder, as in `**/secrets/**` and `**/.env`. Most rules are of this
    /// kind, and each is held against every file that a command names.
    anywhere: Option<Names>,
}

impl ReadyPattern {
    pub(crate) fn new(pattern: PathPattern) -> Self {
        let fixed = pattern.fixed();
        let rest = PathPattern(pattern.0[fixed.len()..].to_vec());
        Self::of(Names::new(fixed), rest)
    }

    pub(crate) fn of(fixed: Names, rest: PathPattern) -> Self {
        let anywhere = match rest.0.as_slice() {
            [None, Some(name)] | [None, Some(name), None] => name.text().map(|name| Names::new(vec![name])),
            _ => None,
        };
        Self { fixed, rest, anywhere }
    }

    pub(crate) fn covers(&self, names: &Names, fold: bool) -> bool {
        let (fixed, given) =
            if fold { (&self.fixed.small, &names.small) } else { (&self.fixed.exact, &names.exact) };
        let starts = given.len() >= fixed.len()
            // From the end, where paths differ most.
            && fixed.iter().zip(given).rev().all(|(wanted, name)| wanted == name);
        if let Some(name) = &self.anywhere {
            let name = if fold { &name.small[0] } else { &name.exact[0] };
            return starts && given[fixed.len()..].contains(name);
        }
        starts
            && (self.rest.0.iter().all(Option::is_none)
                || self.rest.covers(&names.exact[fixed.len()..], fold))
    }
}

impl ReadyPattern {
    /// The same for what lies in the folder before a `**` at the end, and not for that folder itself.
    pub(crate) fn inside(&self) -> Self {
        let mut rest = self.rest.0.clone();
        if rest.last() == Some(&None) {
            rest.insert(rest.len() - 1, Some(Pattern(vec![Token::Star])));
        }
        Self::of(self.fixed.clone(), PathPattern(rest))
    }
}

/// The computers that a rule for pages is about, such as `*.example.com`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HostPattern(pub String);

impl HostPattern {
    /// A `*.` at the start stands for any number of names, and every other star for letters between two dots:
    /// <https://code.claude.com/docs/en/permissions#webfetch>. `is_wide`: a star crosses dots, because whoever refuses
    /// `example.*` can well mean `example.co.uk`.
    pub(crate) fn fits(&self, host: &str, is_wide: bool) -> bool {
        if self.0 == "*" || is_wide && Pattern::read(&self.0).matches(host, true) {
            return true;
        }
        let names: Vec<&str> = host.split('.').collect();
        let below = self.0.strip_prefix("*.");
        let wanted: Vec<&str> = below.unwrap_or(&self.0).split('.').collect();
        let has_all = if below.is_some() { names.len() > wanted.len() } else { names.len() == wanted.len() };
        let fits = |(name, wanted): (&&str, &&str)| Pattern::read(wanted).matches(name, true);
        has_all && names[names.len() - wanted.len()..].iter().zip(&wanted).all(fits)
    }

    pub(crate) fn has_wildcard(&self) -> bool {
        Pattern::read(&self.0).has_wildcard()
    }

    pub(crate) fn is_all(&self) -> bool {
        self.0 == "*"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn covers(pattern: &str, path: &str) -> bool {
        let path: Vec<String> = path.split('/').map(str::to_owned).collect();
        let plain = PathPattern::read(pattern).covers(&path, false);
        let ready = ReadyPattern::new(PathPattern::read(pattern)).covers(&Names::new(path), false);
        assert_eq!(plain, ready, "{pattern}");
        plain
    }

    #[test]
    fn patterns() {
        let fits = |pattern: &str, text: &str| Pattern::read(pattern).matches(text, false);
        assert!(fits("*.rs", "main.rs") && !fits("*.rs", "main.r"));
        assert!(fits("a*b*c", "aXbYbZc") && !fits("a*b*c", "aXbY"));
        assert!(fits("[a-c]?", "bz") && !fits("[!a-c]?", "bz"));
        assert!(fits("\\*", "*") && !fits("\\*", "a"));
        assert!(fits("[", "[") && fits("**", "") && !fits("", "a"));
        assert!(Pattern::read("CAFE\u{301}").matches("café", true));
    }

    #[test]
    fn folders() {
        assert!(covers("src/**", "src/a/b.rs") && !covers("src/**", "lib/a"));
        assert!(covers("src/*.rs", "src/a.rs") && !covers("src/*.rs", "src/a/b.rs"));
        assert!(covers("**/.env", ".env") && covers("**/.env", "a/b/.env") && !covers("**/.env", "a/.envrc"));
        assert!(covers("secrets", "secrets/a/b"), "a folder covers what is in it");
        assert!(covers("a/**/z", "a/z") && covers("a/**/z", "a/b/c/z") && !covers("a/**/z", "a/b"));
        assert!(!covers("a/b", "a"));
        assert!(PathPattern::read("**/.env").names_a_file() && !PathPattern::read("**/*").names_a_file());
        assert_eq!(PathPattern::read("a/b/*.rs").fixed(), ["a", "b"]);
    }
}
