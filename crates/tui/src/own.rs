//! Commands the person runs themselves, after `!`: what completes one, and which can't work here.

use std::{
    fs,
    path::{Path, PathBuf},
};

/// More names than anybody reads.
const MOST: usize = 200;

/// Programs that draw on a whole terminal or ask on it. Here they have none.
const FULL_SCREEN: &[&str] = &[
    "vi",
    "vim",
    "nvim",
    "nano",
    "emacs",
    "hx",
    "helix",
    "less",
    "more",
    "man",
    "top",
    "htop",
    "btop",
    "watch",
    "tmux",
    "screen",
    "ssh",
    "ftp",
    "sftp",
    "telnet",
    "passwd",
    "su",
    "sudo",
    "fzf",
    "lazygit",
    "tig",
    "gdb",
    "lldb",
    "claude",
    "codex",
    "opencode",
    "blinkcode",
];
/// They wait for lines when nothing says what to do.
const ASK_ALONE: &[&str] = &[
    "python",
    "python3",
    "node",
    "irb",
    "ghci",
    "psql",
    "mysql",
    "sqlite3",
    "redis-cli",
    "bash",
    "zsh",
    "sh",
    "fish",
];

/// The program in a command that would wait for a terminal. A guess from its name, so it only
/// leads to a question.
pub fn wants_terminal(command: &str) -> Option<&str> {
    let mut words = command.split_whitespace().skip_while(|word| {
        word.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty() && name.chars().all(|letter| letter.is_ascii_alphanumeric() || letter == '_')
        })
    });
    let program = words.next()?;
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
    let has_more = words.next().is_some();
    // Behind a pipe or in a script it may well do without.
    let is_simple = !command.contains(['|', '>', '<', '\n']);
    let waits = FULL_SCREEN.contains(&name) || (!has_more && ASK_ALONE.contains(&name));
    let is_quiet = name == "sudo" && command.split_whitespace().any(|word| word == "-n");
    (is_simple && waits && !is_quiet).then_some(name)
}

/// Where the last word of an unfinished command begins, and what it says without its quotes.
pub fn last_word(command: &str) -> (usize, String) {
    let (mut from, mut word) = (0, String::new());
    let mut quote = None;
    let mut letters = command.char_indices();
    while let Some((at, letter)) = letters.next() {
        match (quote, letter) {
            (Some(open), letter) if letter == open => quote = None,
            (None, '"' | '\'') => quote = Some(letter),
            (None, '\\') if !cfg!(windows) => word.extend(letters.next().map(|(_, letter)| letter)),
            (None, letter)
                if letter.is_whitespace() || matches!(letter, ';' | '|' | '&' | '<' | '>' | '(' | '=') =>
            {
                (from, word) = (at + letter.len_utf8(), String::new());
            }
            _ => word.push(letter),
        }
    }
    (from, word)
}

/// Files and folders that begin with `word`, written so that a shell takes them as one word.
/// Folders end in `/`, because more may follow.
pub fn paths(folder: &Path, home: Option<&Path>, word: &str) -> Vec<String> {
    let split = word.rfind(['/', '\\'].as_slice()).filter(|_| cfg!(windows)).or_else(|| word.rfind('/'));
    let (parent, start) = split.map_or(("", word), |at| word.split_at(at + 1));
    let place = match (parent.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => folder.join(parent),
    };
    let Ok(entries) = fs::read_dir(place) else { return Vec::new() };
    let mut found: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let is_wanted = name.starts_with(start) && (start.starts_with('.') || !name.starts_with('.'));
            is_wanted.then(|| (name, entry.path()))
        })
        .map(|(name, path)| written(parent, &name, path.is_dir()))
        .collect();
    found.sort_unstable();
    found.truncate(MOST);
    found
}

fn written(parent: &str, name: &str, is_folder: bool) -> String {
    let path = format!("{parent}{name}{}", if is_folder { "/" } else { "" });
    let is_plain = |letter: char| letter.is_alphanumeric() || "/._-+,:@%".contains(letter);
    if path.strip_prefix("~/").unwrap_or(&path).chars().all(is_plain) {
        return path;
    }
    if cfg!(windows) {
        return format!("\"{path}\"");
    }
    let (home, rest) = if path.starts_with("~/") { path.split_at(2) } else { ("", path.as_str()) };
    let mut out = home.to_owned();
    for letter in rest.chars() {
        // A line can't be continued in the middle of a name, so this one goes in quotes.
        match letter {
            '\n' => out.push_str("$'\\n'"),
            letter if is_plain(letter) => out.push(letter),
            letter => out.extend(['\\', letter]),
        }
    }
    out
}

/// Where commands run after this one, when its output says that it went elsewhere.
pub fn moved_to(output: &str) -> Option<PathBuf> {
    let lines = output.lines().rev().chain(output.lines().take(1));
    let mut found = lines.filter_map(|line| line.strip_prefix("[you are now in ")?.strip_suffix(']'));
    found.next().map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_waits_for_a_terminal_is_known_by_name() {
        for (command, program) in [
            ("vim a.txt", Some("vim")),
            ("EDITOR=vi /usr/bin/less log", Some("less")),
            ("python3", Some("python3")),
            ("python3 make.py", None),
            ("git log | less", None),
            ("sudo -n true", None),
            ("sudo make install", Some("sudo")),
            ("echo vim", None),
            ("", None),
        ] {
            assert_eq!(wants_terminal(command), program, "{command}");
        }
    }

    #[test]
    fn a_word_begins_where_the_shell_begins_it() {
        for (command, from, word) in [
            ("cat src/ma", 4, "src/ma"),
            ("cat ", 4, ""),
            ("a;b", 2, "b"),
            ("x --file=sr", 9, "sr"),
            ("cat 'my fi", 4, "my fi"),
            ("sort <in", 6, "in"),
        ] {
            assert_eq!(last_word(command), (from, word.to_owned()), "{command}");
        }
        if !cfg!(windows) {
            assert_eq!(last_word("cat my\\ fi"), (4, "my fi".to_owned()));
        }
    }

    #[test]
    fn a_path_comes_back_as_one_word() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["main.rs", "make it.sh", ".hidden", "über.txt"] {
            fs::write(folder.path().join(name), "").unwrap();
        }
        fs::create_dir_all(folder.path().join("src/map")).unwrap();
        fs::write(folder.path().join("src/map.rs"), "").unwrap();
        let found = |word: &str| paths(folder.path(), Some(folder.path()), word);
        let spaced = if cfg!(windows) { "\"make it.sh\"" } else { "make\\ it.sh" };
        assert_eq!(found("ma"), ["main.rs", spaced]);
        assert_eq!(found("make i"), [spaced], "asked for with a quote or a backslash");
        assert_eq!(found("src/"), ["src/map.rs", "src/map/"]);
        assert_eq!(found("~/s"), ["~/src/"]);
        assert_eq!(found("."), [".hidden"]);
        assert_eq!(found("ü"), ["über.txt"]);
        assert_eq!((found("nothing").len(), found("no/where").len()), (0, 0));
        if !cfg!(windows) {
            fs::write(folder.path().join("$(rm x);"), "").unwrap();
            assert_eq!(found("$"), ["\\$\\(rm\\ x\\)\\;"], "a name runs nothing");
        }
    }

    #[test]
    fn the_folder_is_read_from_the_note_about_it() {
        assert_eq!(moved_to("[you are now in /a b]\nx"), Some("/a b".into()));
        assert_eq!(moved_to("x\n[you are now in /c]\n"), Some("/c".into()));
        assert_eq!(moved_to("you are now in /c"), None);
    }
}
