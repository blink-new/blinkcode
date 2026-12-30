//! Our reader against real shells: the words we say a program gets are the ones it gets.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test that can't start a shell should fail")]

mod common;

use std::{path::Path, process::Command};

use blinkcode_permissions::{CommandFacts, Places, ShellParser, Word};
use proptest::{prelude::*, test_runner::TestRunner};

/// Writes its words to standard error, so commands inside others are seen too.
const PRINT: &str = "c() { for i in \"$@\"; do printf '<%s>' \"$i\" >&2; done; printf '\\n' >&2; }\n";

const PIECES: [&str; 47] = [
    "c ",
    "c ",
    "c ",
    "; c ",
    " && c ",
    "\nc ",
    " ",
    "  ",
    "\t",
    "a",
    "b",
    "-x",
    "1",
    "'",
    "\"",
    "\\",
    "$'",
    "$",
    "{",
    ",",
    "}",
    "{a,b}",
    "x{a,b}y",
    "{a,{b,d}}",
    "#",
    " # ",
    "\\\n",
    "=",
    "~",
    "~/a",
    "x=1 ",
    "x=1; c $x",
    "\"$x\"",
    "'a b'",
    "\"a  b\"",
    "\\ ",
    "\\'",
    "\"$(c d)\"",
    " $(c e)",
    "`c f`",
    " \"$(c \"g h\")\"",
    "$'a\\tb'",
    " <<E\nq \"\n$(c i)\nE\n",
    " <<'E'\nit's $(c j)\nE\n",
    "\"$(c <<'E'\nit's (k)\nE\n)\"",
    "f() { c \"$1\" z; }; f y",
    "\"${x:-l}\"",
];

/// The shells of this computer, and more in `SHELLS_TO_COMPARE`, such as a Bash 3.2 on Linux.
fn shells() -> Vec<String> {
    let more = std::env::var("SHELLS_TO_COMPARE").unwrap_or_default();
    let known = ["/bin/bash", "/bin/zsh", "/bin/dash"].into_iter().chain(more.split(':'));
    let shells: Vec<String> = known.filter(|shell| Path::new(shell).is_file()).map(str::to_owned).collect();
    assert!(!shells.is_empty(), "there is no shell to compare with");
    shells
}

fn run(shell: &str, line: &str) -> (Vec<String>, bool) {
    let mut command = Command::new(shell);
    if shell.ends_with("zsh") {
        command.arg("-f");
    }
    // Nothing else can start: no program is found, and no piece holds `/` before a name or `>`.
    let folder = tempfile::tempdir().unwrap();
    let output = command
        .arg("-c")
        .arg(format!("{PRINT}{line}"))
        .env_clear()
        .env("PATH", "/nonexistent")
        .env("HOME", "/h")
        .current_dir(folder.path())
        .output()
        .unwrap();
    let printed = String::from_utf8_lossy(&output.stderr).into_owned();
    let lines = printed.split_terminator('\n').map(str::to_owned).collect();
    (lines, output.status.success())
}

/// What `c` prints for these words. Newlines in a word are kept.
fn printed(words: &[&str]) -> String {
    words.iter().map(|word| format!("<{word}>")).collect()
}

fn check(line: &str, commands: &[CommandFacts]) -> Result<(), String> {
    // Zsh starts `cat` for a redirection that stands alone.
    let alone = commands.iter().any(|command| command.words.is_empty() && !command.redirects.is_empty());
    let commands: Vec<&CommandFacts> = commands.iter().filter(|command| !command.words.is_empty()).collect();
    // Other programs print an error of their own.
    if commands.iter().any(|command| command.words[0].literal() != Some("c")) {
        return Ok(());
    }
    // A word with several lines and one nobody knows can't be told apart in what is printed.
    let shown = |word: &Word| word.shown().contains('\n');
    if commands.iter().any(|command| {
        command.words.iter().any(shown) && command.words.iter().any(|word| word.literal().is_none())
    }) {
        return Ok(());
    }
    for shell in shells() {
        if shell.ends_with("dash") && (line.contains('{') || line.contains("$'")) {
            continue;
        }
        // Zsh fills in `$(…)` once and then the braces, Bash the other way round.
        if shell.ends_with("zsh") && (alone || line.contains('{') && line.contains(['(', '`'])) {
            continue;
        }
        let (got, worked) = run(&shell, line);
        let text = got.join("\n");
        let mut rest = text.as_str();
        for command in &commands {
            let words = &command.words[1..];
            let known: Option<Vec<&str>> = words.iter().map(Word::literal).collect();
            let fits = match &known {
                Some(known) => rest
                    .strip_prefix(printed(known).as_str())
                    .and_then(|rest| if rest.is_empty() { Some(rest) } else { rest.strip_prefix('\n') }),
                // A word nobody knows can be anything on this line, or nothing.
                None => {
                    let end = rest.find('\n').map_or(rest.len(), |end| end + 1);
                    let (this, after) = rest.split_at(end);
                    let mut left = this;
                    let all = words.iter().filter_map(Word::literal).all(|word| {
                        let wanted = format!("<{word}>");
                        left.find(&wanted).map(|at| left = &left[at + wanted.len()..]).is_some()
                    });
                    all.then_some(after)
                }
            };
            match fits {
                Some(after) => rest = after,
                // A shell that finds a mistake runs less, never something else.
                None if !worked => {
                    rest = "";
                    break;
                }
                None => {
                    return Err(format!("{shell} prints\n{text}\nfor\n{line}\nand we expect {commands:#?}"));
                }
            }
        }
        if worked && !rest.is_empty() {
            return Err(format!("{shell} runs more than we see:\n{rest}\nfor\n{line}"));
        }
    }
    Ok(())
}

/// Whatever a line is made of, we either read it like the shells
/// or refuse to read it.
#[test]
fn words_are_the_ones_a_shell_makes() {
    let places = Places::new("/work", Some("/h".into()));
    let read = std::cell::Cell::new(0);
    let line = prop::collection::vec(prop::sample::select(PIECES.to_vec()), 1..9)
        .prop_map(|pieces| format!("c {}", pieces.concat()));
    let config = ProptestConfig { max_shrink_iters: 300, ..common::random_lines(700) };
    TestRunner::new(config)
        .run(&line, |line| {
            if let Ok(commands) = ShellParser.parse(&line, Path::new("/work"), &places) {
                read.set(read.get() + 1);
                check(&line, &commands).map_err(TestCaseError::fail)?;
            }
            Ok(())
        })
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(read.get() > 200, "only {} of the lines could be read", read.get());
}

/// Lines on which shells, or versions of them, are known to disagree.
#[test]
fn tricky_lines() {
    let places = Places::new("/work", Some("/h".into()));
    for line in [
        "c \"$(cat <<'E'\n)\" ; c hidden ; c \"(\nE\n)\"",
        "c $'a\\'b; c hidden #'",
        "c \\\n# '\nc hidden\n#'",
        "c a{b,c}d{e,f}",
        "c {a}{b,c}",
        "c {a,b}}",
        "c {{a,b}",
        "c \"{a,b}\" {a\\,b} {'a,b',c}",
        "c a#b #c",
        "c a;c b&&c d",
        "c ''\"\" a",
        "x='a b'; c \"$x\"",
        "x=; c $x a",
        "c ~ ~/a \"~\" a~",
        "c $((1+2)) $(( (3) ))",
        "c <<E a\n$x\nE\nc b",
        "c <<-E a\n\tq\n\tE\nc b",
        "for i in a b; do c \"$i\"; done",
        "case a in b) c 1;; a|d) c 2;; esac",
        "if c 1; then c 2; fi",
        "f() { c \"$1\"; }; f a; f b",
        "(c a); { c b; }",
        "eval 'c a; c b'",
        "eval c \"'a b'\"",
        "c a\\\nb",
    ] {
        if let Ok(commands) = ShellParser.parse(line, Path::new("/work"), &places) {
            // Only the arm that runs prints; the others are seen by us alone.
            if line.starts_with("case") {
                assert_eq!(commands.len(), 2, "{line}");
                continue;
            }
            check(line, &commands).unwrap();
        }
    }
}
