//! Colors for code. A small scanner per family of languages: it never fails, never looks at
//! a character twice, and can't change the text, because it only ever cuts it into pieces.

// A mistake here would end the program with each answer that has it, and each time the session is opened again. So no
// place in a text is taken without asking: [`part`] has nothing where there is none.
#![deny(clippy::indexing_slicing, clippy::string_slice)]

use crate::{
    style::{Ink, Paper, Style},
    text::{Line, part},
};

/// Lines longer than this are data, not code to read.
const MAX_COLORED_LINE: usize = 2_000;

#[derive(Debug)]
pub struct Language {
    names: &'static [&'static str],
    words: &'static str,
    line_comments: &'static [&'static str],
    block_comment: Option<(&'static str, &'static str)>,
    /// Quotes whose strings end on the same line.
    quotes: &'static str,
    /// Quotes whose strings may go on over several lines.
    long_quotes: &'static [&'static str],
    /// Code stands between `${` and `}` in a string of this quote.
    template: Option<char>,
    /// `key: value` and `key = value` formats color the key.
    keys: bool,
    ignore_case: bool,
}

const PLAIN: Language = Language {
    names: &[],
    words: "",
    line_comments: &[],
    block_comment: None,
    quotes: "\"'",
    long_quotes: &[],
    template: None,
    keys: false,
    ignore_case: false,
};

const C_LIKE: Language = Language { line_comments: &["//"], block_comment: Some(("/*", "*/")), ..PLAIN };

static LANGUAGES: &[Language] = &[
    Language {
        names: &["rust", "rs"],
        words: "as async await break const continue crate dyn else enum extern false fn for if impl in let \
                loop match mod move mut pub ref return self Self static struct super trait true type unsafe \
                use where while",
        quotes: "\"",
        ..C_LIKE
    },
    Language {
        names: &[
            "javascript",
            "js",
            "jsx",
            "mjs",
            "cjs",
            "typescript",
            "ts",
            "tsx",
            "mts",
            "cts",
            "vue",
            "svelte",
        ],
        words: "abstract any as async await boolean break case catch class const continue debugger declare \
                default delete do else enum export extends false finally for from function get if implements \
                import in instanceof interface is keyof let namespace never new null number of private \
                protected public readonly return satisfies set static string super switch this throw true try \
                type typeof undefined unknown var void while with yield",
        long_quotes: &["`"],
        template: Some('`'),
        ..C_LIKE
    },
    Language {
        names: &["python", "py", "pyi", "python3"],
        words: "False None True and as assert async await break case class continue def del elif else except \
                finally for from global if import in is lambda match nonlocal not or pass raise return self \
                try while with yield",
        line_comments: &["#"],
        long_quotes: &["\"\"\"", "'''"],
        ..PLAIN
    },
    Language {
        names: &["go", "golang"],
        words: "break case chan const continue default defer else error fallthrough false for func go goto if \
                import interface map nil package range return select struct switch true type var string int \
                bool byte any",
        long_quotes: &["`"],
        ..C_LIKE
    },
    Language {
        names: &[
            "c", "h", "cpp", "cc", "cxx", "hpp", "hh", "c++", "objc", "m", "mm", "java", "kotlin", "kt",
            "kts", "swift", "csharp", "cs", "c#", "scala", "dart", "groovy", "gradle", "proto", "protobuf",
            "zig", "solidity", "sol", "glsl", "wgsl", "metal",
        ],
        words: "abstract alignas as async auto await bool break case catch char class companion const \
                constexpr continue data def default defer delete do double else enum explicit export extends \
                extension extern false final finally float for friend fun func goto guard if implements import \
                in init inline int interface internal is lateinit let long message mutating namespace new nil \
                null nullptr object operator optional override package private protected protocol public \
                record repeated return rpc sealed self service short signed sizeof static string struct super \
                suspend switch syntax template this throw throws trait true try typealias typedef typename \
                union unsigned using val var virtual void volatile when where while yield",
        ..C_LIKE
    },
    Language {
        names: &["php"],
        words: "abstract and array as break case catch class clone const continue declare default do echo else \
                elseif enum extends false final finally fn for foreach function global if implements \
                include instanceof interface isset match namespace new null or private protected public \
                readonly require return static switch throw trait true try unset use var while yield",
        line_comments: &["//", "#"],
        ..C_LIKE
    },
    Language {
        names: &["ruby", "rb", "rake", "gemfile"],
        words: "alias and begin break case class def defined do else elsif end ensure false for if in module \
                next nil not or redo require rescue retry return self super then true undef unless until when \
                while yield",
        line_comments: &["#"],
        ..PLAIN
    },
    Language {
        names: &["shell", "sh", "bash", "zsh", "fish", "console", "shellscript", "shell-session"],
        words: "alias break case continue do done elif else esac eval exec exit export fi for function if in \
                local readonly return set shift source then trap unset until while",
        line_comments: &["#"],
        long_quotes: &["\"", "'"],
        quotes: "",
        ..PLAIN
    },
    Language {
        names: &["sql", "psql", "mysql", "sqlite"],
        words: "add all alter and as asc begin between bigint boolean by cascade case check column commit \
                constraint create cross default delete desc distinct drop else end exists false foreign from \
                full function grant group having if in index inner insert int integer into is join key left \
                like limit not null numeric offset on or order outer primary references returning right \
                rollback select set table text then timestamp timestamptz transaction trigger true union \
                unique update using uuid values varchar view when where with",
        line_comments: &["--"],
        block_comment: Some(("/*", "*/")),
        ignore_case: true,
        ..PLAIN
    },
    Language { names: &["json", "jsonc", "json5"], words: "true false null", keys: true, ..C_LIKE },
    Language {
        names: &["yaml", "yml", "toml", "ini", "cfg", "conf", "properties", "env", "dotenv", "editorconfig"],
        words: "true false null yes no on off",
        line_comments: &["#", ";"],
        long_quotes: &["\"\"\"", "'''"],
        keys: true,
        ..PLAIN
    },
    Language {
        names: &["css", "scss", "sass", "less"],
        words: "important media supports keyframes import include mixin extend",
        keys: true,
        ..C_LIKE
    },
    Language {
        names: &["html", "xml", "svg", "htm", "xhtml", "astro"],
        block_comment: Some(("<!--", "-->")),
        ..PLAIN
    },
    Language {
        names: &["lua"],
        words: "and break do else elseif end false for function goto if in local nil not or repeat return then \
                true until while",
        line_comments: &["--"],
        ..PLAIN
    },
    Language {
        names: &["elixir", "ex", "exs", "erlang", "erl"],
        words: "after and case catch cond def defmodule defp defstruct do else end false fn for if import in \
                nil not or raise receive rescue require true try unless use when with",
        line_comments: &["#", "%"],
        quotes: "\"",
        long_quotes: &["\"\"\""],
        ..PLAIN
    },
    Language {
        names: &["haskell", "hs", "elm", "ocaml", "ml", "fsharp", "fs"],
        words: "case class data deriving do else if import in infix instance let match module newtype of open \
                rec then type where with",
        line_comments: &["--"],
        quotes: "\"",
        ..PLAIN
    },
    Language {
        names: &["dockerfile", "docker", "containerfile"],
        words: "FROM AS RUN CMD LABEL EXPOSE ENV ADD COPY ENTRYPOINT VOLUME USER WORKDIR ARG ONBUILD \
                HEALTHCHECK SHELL",
        line_comments: &["#"],
        ..PLAIN
    },
    Language {
        names: &["makefile", "make", "mk", "cmake", "just", "justfile"],
        words: "define else endef endif export ifdef ifeq ifndef ifneq include",
        line_comments: &["#"],
        ..PLAIN
    },
    Language {
        names: &["terraform", "tf", "hcl", "nix", "graphql", "gql"],
        words: "data false for if in input let locals module mutation null output provider query resource \
                then true type variable with",
        line_comments: &["#", "//"],
        block_comment: Some(("/*", "*/")),
        ..PLAIN
    },
];

impl Language {
    /// By the word after a code fence.
    pub fn named(name: &str) -> Option<&'static Self> {
        let name = name.split([' ', ',', '{', ':']).next().unwrap_or("").to_ascii_lowercase();
        LANGUAGES.iter().find(|language| language.names.contains(&name.as_str()))
    }

    /// By the end of a file name.
    pub fn of_file(path: &str) -> Option<&'static Self> {
        let name = path.rsplit(['/', '\\']).next()?;
        name.rsplit('.').next().and_then(Self::named)
    }
}

/// What a line leaves open for the next one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Open(Option<(&'static str, bool)>);

/// Add `code`, one line, to `out` with its colors.
pub fn color(language: Option<&'static Language>, open: &mut Open, code: &str, paper: Paper, out: &mut Line) {
    let plain = Style::ink(Ink::Text).on(paper);
    let Some(language) = language.filter(|_| code.len() <= MAX_COLORED_LINE) else {
        out.push(code, plain);
        return;
    };
    let mut at = 0;
    // Inside a template: the braces that are open in each `${` around this place.
    let (mut is_template, mut holes) = (false, Vec::new());
    let quote = language.template.filter(|quote| code.contains(*quote) || open.0.is_some());
    if let Some((end, false)) = open.0
        && quote.is_some_and(|quote| end.starts_with(quote))
    {
        (is_template, open.0) = (true, None);
    }
    if let Some((end, is_comment)) = open.0 {
        at = code.find(end).map_or(code.len(), |found| found + end.len());
        if at < code.len() || code.ends_with(end) {
            open.0 = None;
        }
        out.push(part(code, ..at), style(if is_comment { Ink::Comment } else { Ink::Str }, paper));
    }
    while let rest = part(code, at..)
        && let Some(first) = rest.bytes().next()
    {
        let (length, ink) = if let Some(quote) = quote.filter(|_| is_template) {
            let (length, has_hole) = template(rest, quote);
            // It ends here, or code comes, or it goes on in the next line.
            is_template = !has_hole && !part(rest, ..length).ends_with(quote);
            holes.extend(has_hole.then_some(0));
            (length, Ink::Str)
        } else if quote.is_some_and(|quote| rest.starts_with(quote)) {
            is_template = true;
            (1, Ink::Str)
        } else {
            match (holes.last_mut(), first) {
                (Some(0), b'}') => {
                    holes.pop();
                    is_template = true;
                    (1, Ink::Str)
                }
                (Some(braces), b'}') => {
                    *braces -= 1;
                    (1, Ink::Text)
                }
                (Some(braces), b'{') => {
                    *braces += 1;
                    (1, Ink::Text)
                }
                _ => language.piece(rest, part(code, ..at).chars().next_back(), open),
            }
        };
        out.push(part(code, at..at + length), style(ink, paper));
        at += length;
    }
    if is_template || !holes.is_empty() {
        open.0 = language
            .long_quotes
            .iter()
            .find(|end| quote.is_some_and(|quote| end.starts_with(quote)))
            .map(|end| (*end, false));
    }
}

/// The part of a template up to its end, with the quote, or up to where code begins, with `${`.
fn template(rest: &str, quote: char) -> (usize, bool) {
    let mut before = ' ';
    for (at, letter) in rest.char_indices() {
        match (before, letter) {
            ('\\', _) => {
                before = ' ';
                continue;
            }
            (_, letter) if letter == quote => return (at + letter.len_utf8(), false),
            ('$', '{') => return (at + 1, true),
            _ => {}
        }
        before = letter;
    }
    (rest.len(), false)
}

fn style(ink: Ink, paper: Paper) -> Style {
    let style = Style::ink(ink).on(paper);
    if ink == Ink::Comment { style.italic() } else { style }
}

impl Language {
    /// The next piece of `rest`, at least one character long, and its color.
    fn piece(&self, rest: &str, before: Option<char>, open: &mut Open) -> (usize, Ink) {
        let Some(first) = rest.chars().next() else { return (0, Ink::Text) };
        if self.line_comments.iter().any(|mark| rest.starts_with(mark))
            && (first != '#' || before.is_none_or(char::is_whitespace))
        {
            return (rest.len(), Ink::Comment);
        }
        if let Some((start, end)) = self.block_comment
            && rest.starts_with(start)
        {
            return until(rest, start.len(), end, true, open);
        }
        if let Some(quote) = self.long_quotes.iter().find(|quote| rest.starts_with(**quote)) {
            return until(rest, quote.len(), quote, false, open);
        }
        if self.quotes.contains(first) {
            return self.string(rest, first);
        }
        if first.is_ascii_digit() {
            let length = rest.find(|c: char| !(c.is_ascii_alphanumeric() || "._".contains(c)));
            return (length.unwrap_or(rest.len()), Ink::Number);
        }
        if first.is_alphabetic() || first == '_' {
            return self.word(rest, first, before);
        }
        let length =
            rest.char_indices().skip(1).find(|(_, c)| !c.is_whitespace()).map_or(rest.len(), |(at, _)| at);
        (if first.is_whitespace() { length } else { first.len_utf8() }, Ink::Text)
    }

    fn string(&self, rest: &str, quote: char) -> (usize, Ink) {
        let mut escaped = false;
        for (at, letter) in rest.char_indices().skip(1) {
            match letter {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                _ if letter == quote => {
                    let end = at + letter.len_utf8();
                    let is_key = self.keys && part(rest, end..).trim_start().starts_with([':', '=']);
                    return (end, if is_key { Ink::Type } else { Ink::Str });
                }
                _ => {}
            }
        }
        // Never closed: an apostrophe, not a string.
        (quote.len_utf8(), Ink::Text)
    }

    fn word(&self, rest: &str, first: char, before: Option<char>) -> (usize, Ink) {
        let is_part = |c: char| c.is_alphanumeric() || c == '_' || (self.keys && matches!(c, '-' | '.'));
        let length = rest.find(|c: char| !is_part(c)).unwrap_or(rest.len());
        let (word, after) = rest.split_at(length);
        let ink = if self.keys && after.trim_start().starts_with([':', '=']) {
            Ink::Type
        } else if before != Some('.') && self.has_word(word) {
            Ink::Keyword
        } else if first.is_uppercase() && word.chars().any(char::is_lowercase) {
            Ink::Type
        } else {
            Ink::Text
        };
        (length, ink)
    }

    fn has_word(&self, word: &str) -> bool {
        self.words
            .split_ascii_whitespace()
            .any(|known| known == word || (self.ignore_case && known.eq_ignore_ascii_case(word)))
    }
}

fn until(rest: &str, start: usize, end: &'static str, is_comment: bool, open: &mut Open) -> (usize, Ink) {
    let ink = if is_comment { Ink::Comment } else { Ink::Str };
    match part(rest, start..).find(end) {
        Some(at) => (start + at + end.len(), ink),
        None => {
            open.0 = Some((end, is_comment));
            (rest.len(), ink)
        }
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::string_slice, reason = "a test that reads too far should fail")]
mod tests {
    use super::*;

    fn colored(name: &str, code: &str) -> Vec<(String, Ink)> {
        let mut line = Line::default();
        color(Language::named(name), &mut Open::default(), code, Paper::None, &mut line);
        assert_eq!(line.text, code, "coloring never changes the text");
        let mut start = 0;
        let mut out = Vec::new();
        for run in &line.runs {
            out.push((line.text[start..run.end].to_owned(), run.style.ink));
            start = run.end;
        }
        out
    }

    #[test]
    fn code_has_colors() {
        assert_eq!(
            colored("rust", "let wait = \"5\"; // why"),
            [
                ("let".into(), Ink::Keyword),
                (" wait = ".into(), Ink::Text),
                ("\"5\"".into(), Ink::Str),
                ("; ".into(), Ink::Text),
                ("// why".into(), Ink::Comment),
            ]
        );
        assert_eq!(colored("json", "\"a\": 1")[0], ("\"a\"".into(), Ink::Type));
    }

    #[test]
    fn code_inside_a_template_has_its_own_colors() {
        let inks = |code: &str| {
            let pieces = colored("ts", code).into_iter().filter(|(_, ink)| *ink != Ink::Text);
            pieces.map(|(text, ink)| format!("{text}:{ink:?}")).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(inks("`a ${new Day({b: 1})} c`;"), "`a ${:Str new:Keyword Day:Type 1:Number } c`:Str");
        assert_eq!(inks("`${a ? `${b}` : 'c'}` + 2"), "`${:Str `${:Str }`:Str 'c'}`:Str 2:Number");
        assert_eq!(inks(r"`\`${1}\``"), r"`\`${:Str 1:Number }\``:Str");
        // It goes on in the next line, also when the code in it does.
        let mut open = Open::default();
        let mut line = Line::default();
        for code in ["x = `one", "two ${3}` + 4"] {
            line = Line::default();
            color(Language::named("js"), &mut open, code, Paper::None, &mut line);
        }
        let inks: Vec<Ink> = line.runs.iter().map(|run| run.style.ink).collect();
        assert_eq!(inks, [Ink::Str, Ink::Number, Ink::Str, Ink::Text, Ink::Number]);
        assert_eq!(open, Open::default());
    }

    /// TUI-065, TUI-066
    #[test]
    fn odd_code_stays_as_it_is() {
        let long = "x".repeat(200_000);
        let dollars = "${".repeat(5_000);
        for name in ["ruby", "erlang", "perl", "rust", "js", "html", "nonsense"] {
            for code in ["?a", "$a", "$'", "\"open", "a\u{c}b\r", "'it''s", "é漢👩‍💻\"", &long, &dollars]
            {
                colored(name, code);
            }
        }
    }

    #[test]
    fn a_comment_goes_on_over_lines() {
        let mut open = Open::default();
        let mut inks = Vec::new();
        for code in ["a /* b", "c", "d */ e"] {
            let mut line = Line::default();
            color(Language::named("rust"), &mut open, code, Paper::None, &mut line);
            inks.push(line.runs.iter().map(|run| run.style.ink).collect::<Vec<_>>());
        }
        assert_eq!(inks, [vec![Ink::Text, Ink::Comment], vec![Ink::Comment], vec![Ink::Comment, Ink::Text]]);
    }
}
