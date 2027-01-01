//! A mistyped command. The word would otherwise go to a model as a prompt, and cost money.

use std::ffi::OsString;

/// What other agents call a thing that is an option here, or has another name.
const ELSEWHERE: [(&str, &str); 9] = [
    ("continue", "--continue"),
    ("exec", "-p"),
    ("print", "-p"),
    ("resume", "--resume"),
    ("run", "-p"),
    ("signin", "login"),
    ("signout", "logout"),
    ("status", "auth status"),
    ("whoami", "auth status"),
];

/// In Codex `resume --last` is what `--continue` is here, and nothing else can be meant. Takes the whole command line,
/// and leaves every other one as it is.
pub fn with_continue(mut words: Vec<OsString>) -> Vec<OsString> {
    let end = words.iter().position(|word| word == "--").unwrap_or(words.len());
    let at = |wanted: &[&str]| words[..end].iter().position(|word| wanted.iter().any(|name| word == *name));
    let resume =
        if words.get(1).is_some_and(|first| first == "resume") { Some(1) } else { at(&["--resume", "-r"]) };
    if let (Some(resume), Some(last)) = (resume, at(&["--last"])) {
        words[resume] = "--continue".into();
        words.remove(last);
    }
    words
}

/// Nothing but one word was typed. It can be a command that somebody expects, so the screen doesn't send
/// it by itself.
pub fn is_one_word(arguments: &[OsString]) -> bool {
    let [only] = arguments else { return false };
    only.to_str().is_some_and(|word| {
        word.starts_with(|first: char| first.is_ascii_alphabetic())
            && word.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    })
}

/// The command that was meant, when the first word is almost the name of one.
pub fn meant<'a>(
    arguments: &[OsString],
    commands: impl Iterator<Item = &'a str>,
) -> Option<(String, String)> {
    let first = arguments.first()?.to_str()?;
    let is_word = first.len() > 2 && first.bytes().all(|byte| byte.is_ascii_alphabetic() || byte == b'-');
    let is_prompt = arguments.iter().any(|given| given == "-p" || given == "--print");
    if !is_word || first.starts_with('-') || is_prompt {
        return None;
    }
    let typed = first.to_lowercase();
    if let Some((_, ours)) = ELSEWHERE.iter().find(|(name, _)| *name == typed) {
        return Some((first.to_owned(), (*ours).to_owned()));
    }
    // Two mistakes in a long word, one in a short one.
    let most = if typed.len() > 5 { 2 } else { 1 };
    let nearest = commands.map(|name| (distance(&typed, name), name)).min()?;
    (1..=most).contains(&nearest.0).then(|| (first.to_owned(), nearest.1.to_owned()))
}

/// How many letters were left out, added, changed or swapped with the next one.
fn distance(a: &str, b: &str) -> usize {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut rows: Vec<Vec<usize>> = vec![(0..=b.len()).collect()];
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let changed = rows[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]);
            let mut least = changed.min(rows[i - 1][j] + 1).min(row[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                least = least.min(rows[i - 2][j - 2] + 1);
            }
            row.push(least);
        }
        rows.push(row);
    }
    rows[a.len()][b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_word_that_is_almost_a_command_is_one() {
        let commands = ["login", "logout", "auth", "mcp", "update", "uninstall"];
        let meant = |line: &str| {
            let arguments: Vec<OsString> = line.split(' ').map(OsString::from).collect();
            meant(&arguments, commands.into_iter()).map(|(_, meant)| meant)
        };
        for (typed, wanted) in [
            ("udpate", "update"),
            ("lgoin", "login"),
            ("Unistall --yes", "uninstall"),
            ("resume", "--resume"),
        ] {
            assert_eq!(meant(typed).as_deref(), Some(wanted), "{typed}");
        }
        for fine in ["update", "hello", "fix", "-- udpate", "-p udpate", "udpate -p", "--model udpate", "ab"]
        {
            assert_eq!(meant(fine), None, "{fine}");
        }
    }

    /// 4P28
    #[test]
    fn the_last_session_has_the_name_it_has_in_codex() {
        let words = |line: &str| line.split(' ').map(OsString::from).collect::<Vec<_>>();
        for (typed, meant) in [
            ("blinkcode resume --last", "blinkcode --continue"),
            ("blinkcode --resume --last", "blinkcode --continue"),
            ("blinkcode --last -r go", "blinkcode --continue go"),
            ("blinkcode resume --last go", "blinkcode --continue go"),
            ("blinkcode resume", "blinkcode resume"),
            ("blinkcode --last", "blinkcode --last"),
            ("blinkcode --resume -- --last", "blinkcode --resume -- --last"),
            ("blinkcode -p resume --last", "blinkcode -p resume --last"),
        ] {
            assert_eq!(with_continue(words(typed)), words(meant), "{typed}");
        }
    }

    #[test]
    fn one_word_alone_can_be_a_command() {
        let alone = |line: &str| is_one_word(&line.split(' ').map(OsString::from).collect::<Vec<_>>());
        assert!(alone("hello") && alone("list-models") && alone("Setup"));
        for line in ["fix it", "-- hello", "-c hello", "--help", "", "修复", "what?", "3"] {
            assert!(!alone(line), "{line}");
        }
        assert!(!is_one_word(&["fix the tests".into()]));
    }
}
