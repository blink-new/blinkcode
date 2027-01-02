//! PowerShell and cmd: harmless commands with plain words are recognised, and everything else
//! is a question. Their quoting and operators are too different to guess at.

use std::{path::Path, sync::Arc};

use crate::{
    Places,
    facts::{CommandFacts, Cwds, Place, Word},
    judge::{Judged, judge},
    paths,
    syntax::{Dialect, Read, Unreadable},
};

/// Each command by all of its names, and the POSIX command that does the same.
const POWERSHELL: [(&[&str], &str); 12] = [
    (&["get-childitem", "gci", "ls", "dir"], "ls"),
    (&["get-content", "gc", "cat", "type"], "cat"),
    (&["get-location", "gl", "pwd"], "pwd"),
    (&["get-date"], "date"),
    (&["get-host", "get-culture"], "whoami"),
    (&["write-output", "write-host", "echo"], "echo"),
    (&["get-process", "gps", "ps"], "ps"),
    (&["get-filehash"], "sha256sum"),
    (&["resolve-path", "rvpa"], "realpath"),
    (&["test-path"], "ls"),
    (&["get-item", "gi"], "ls"),
    (&["whoami", "hostname"], "whoami"),
];

const CMD: [(&[&str], &str); 5] = [
    (&["dir"], "ls"),
    (&["type"], "cat"),
    (&["cd", "chdir"], "ls"),
    (&["echo"], "echo"),
    (&["ver", "vol", "whoami", "hostname"], "whoami"),
];

pub(crate) fn powershell(line: &str, cwd: &Path, places: &Places) -> Read<Vec<Judged>> {
    let words = plain_words(line)?;
    let mut kept = Vec::new();
    for word in &words[1..] {
        match word.strip_prefix('-') {
            None => kept.push(word.clone()),
            // Names of parameters whose value stands behind them, or that take none.
            Some(name)
                if [
                    "path",
                    "literalpath",
                    "recurse",
                    "force",
                    "name",
                    "file",
                    "directory",
                    "raw",
                    "hidden",
                    "depth",
                ]
                .contains(&name.to_lowercase().as_str()) => {}
            Some(_) if is_shared(&words[0]) => kept.push(word.clone()),
            Some(_) => return Err(Unreadable(format!("`{word}` isn't a parameter we know"))),
        }
    }
    Ok(same_as(&words[0], kept, &POWERSHELL, cwd, places))
}

pub(crate) fn cmd(line: &str, cwd: &Path, places: &Places) -> Read<Vec<Judged>> {
    let words = plain_words(line)?;
    let kept: Vec<String> = words[1..]
        .iter()
        .filter(|word| {
            !matches!(
                word.to_lowercase().as_str(),
                "/b" | "/s" | "/a" | "/w" | "/p" | "/q" | "/o" | "/l" | "/n"
            )
        })
        .cloned()
        .collect();
    if !is_shared(&words[0]) && kept.iter().any(|word| word.starts_with('/')) {
        return Err(Unreadable("one of its options isn't known".into()));
    }
    Ok(same_as(&words[0], kept, &CMD, cwd, places))
}

/// Programs with the same options on every system.
fn is_shared(program: &str) -> bool {
    ["git", "cargo", "npm", "pnpm", "yarn", "go", "docker", "rg", "node", "python", "dotnet"]
        .contains(&program.to_lowercase().trim_end_matches(".exe"))
}

fn same_as(
    program: &str,
    arguments: Vec<String>,
    table: &[(&[&str], &str)],
    cwd: &Path,
    places: &Places,
) -> Vec<Judged> {
    let lower = program.to_lowercase();
    let known = table.iter().find(|(names, _)| names.contains(&lower.as_str()));
    let program = match known {
        Some((_, same)) => (*same).to_owned(),
        None if is_shared(program) => lower.trim_end_matches(".exe").to_owned(),
        // Never the POSIX command that happens to have this name: `sort` and `find` differ.
        None => format!("{program} (Windows)"),
    };
    let mut words = vec![Word::text(program)];
    words.extend(arguments.into_iter().map(Word::text));
    let facts = [CommandFacts {
        words,
        assignments: Vec::new(),
        redirects: Vec::new(),
        place: Place::START,
        cwds: Cwds::one(paths::real(cwd)),
        pipe: 0,
        stage: 0,
        input: None,
        functions: Arc::default(),
        dialect: Dialect::Bash,
    }];
    judge(&facts, places)
}

/// Words without a single character that means something to either shell.
fn plain_words(line: &str) -> Read<Vec<String>> {
    let plain = |c: char| c.is_alphanumeric() || " \t._-/\\:=+".contains(c);
    if let Some(c) = line.chars().find(|c| !plain(*c)) {
        return Err(Unreadable(format!("`{c}` can mean something to this shell")));
    }
    let words: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
    if words.is_empty() { Err(Unreadable("it is empty".into())) } else { Ok(words) }
}
