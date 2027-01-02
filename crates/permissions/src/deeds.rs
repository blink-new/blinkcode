//! What a call does, as data, for a judge that answers in the place of the person. It says only
//! what the words, the table and the files tell. What isn't known is marked, never left out.

use std::path::{Path, PathBuf};

use blinkcode_protocol::Access;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    Places,
    behind::language,
    code,
    facts::Word,
    judge::{Effect, FileUse, GOES_ONLINE, Judged, Via, Where, shown_word},
    paths, project,
    table::table,
};

/// What is known about a question in the mode `auto`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Facts {
    /// Why the rules leave it open. Never in the words of the agent.
    pub why: String,
    /// One for each command of a line, or one for another tool. `None`: the line can't be read, so
    /// nobody knows what it runs.
    pub does: Option<Vec<Deed>>,
}

/// What one command does.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Deed {
    /// The program and its arguments as the program gets them, without quotes. Empty for a tool.
    pub words: Vec<Name>,
    /// What starts it, the outer first: `sudo -u root`, `xargs`, `bash -c`.
    pub within: Vec<String>,
    /// Where it runs, when that is known.
    pub folder: Option<String>,
    pub files: Vec<Touched>,
    /// Other computers that the words, or the settings of the repository, name.
    pub hosts: Vec<Name>,
    /// It goes online. Without `hosts` nobody can say where.
    pub network: bool,
    /// It can do more than is told here: it runs code, or it is a program nobody knows.
    pub anything: bool,
    /// Files with code that it runs. What they start in turn isn't followed.
    pub scripts: Vec<Script>,
    /// It only works outside the sandbox that is there.
    pub leaves_sandbox: bool,
    /// What it takes away that may not come back.
    pub destroys: Option<String>,
    /// Why it isn't harmless.
    pub why: String,
}

/// A word, or the name of a computer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Name {
    pub text: String,
    /// `false` for `$x`, which stays as it is written.
    pub known: bool,
}

/// A file or a folder that is named.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Touched {
    /// Where it really is, after links and `..`. As it is written when that isn't known.
    pub path: String,
    pub does: Does,
    pub known: bool,
    /// Any file in it, and not itself.
    pub below: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Does {
    #[default]
    Reads,
    Changes,
    Deletes,
}

/// A file with code.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Script {
    pub path: String,
    /// The SHA-256 of what is in it now. A yes is for exactly that. `None`: it can't be read.
    pub hash: Option<String>,
}

/// Larger ones nobody reads in time.
const LARGEST_SCRIPT: u64 = 1 << 20;

pub(crate) fn of(part: &Judged, all: &[Judged], places: &Places) -> Deed {
    let folder = one_folder(part);
    let hosts = hosts(part, folder, places);
    Deed {
        words: part.words.iter().map(name).collect(),
        within: within(part, all),
        folder: folder.map(shown),
        files: part
            .files
            .iter()
            .filter(|file| file.via != Via::Perhaps)
            .flat_map(|file| touched(part, file))
            .collect(),
        network: part.network || !hosts.is_empty(),
        hosts,
        anything: part.effect == Effect::Unsure && part.why != GOES_ONLINE,
        scripts: folder.map(|folder| scripts(part, folder)).unwrap_or_default(),
        leaves_sandbox: false,
        destroys: part.always.clone().or_else(|| part.destroys.clone()),
        why: part.why.clone(),
    }
}

/// What another tool than a shell does.
pub(crate) fn of_access(access: &Access) -> Deed {
    let files = |paths: &[PathBuf], does: Does| {
        let touched =
            |path: &PathBuf| Touched { path: shown(&paths::real(path)), does, known: true, below: false };
        Deed { files: paths.iter().map(touched).collect(), ..Deed::default() }
    };
    match access {
        Access::Read { paths } => files(paths, Does::Reads),
        Access::Write { paths } => files(paths, Does::Changes),
        Access::Network { url } => {
            let hosts = host(url).map(|text| Name { text, known: true }).into_iter().collect();
            Deed { hosts, network: true, ..Deed::default() }
        }
        Access::Mcp { .. } | Access::Execute { .. } => Deed { anything: true, ..Deed::default() },
        Access::None => Deed::default(),
    }
}

pub(crate) fn shown(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn name(word: &Word) -> Name {
    Name { text: word.shown(), known: word.unknown().is_none() }
}

fn within(part: &Judged, all: &[Judged]) -> Vec<String> {
    let mut outer = part.outer;
    let mut found = Vec::new();
    // Each one stands before those it starts, so this ends.
    while let Some((place, from)) = outer {
        let Some(starter) = all.get(place) else { break };
        // The text of a script is inside one word, and that word is told command by command.
        let count = if from == usize::MAX { 1 } else { from };
        let words: Vec<String> = starter.words.iter().take(count).map(shown_word).collect();
        found.push(words.join(" "));
        outer = starter.outer.filter(|(before, _)| *before < place);
    }
    found.reverse();
    found
}

/// Whether it takes the files away that it is given.
pub(crate) fn deletes(part: &Judged) -> bool {
    const DELETE: [&str; 6] = ["rm", "rmdir", "unlink", "shred", "del", "rd"];
    part.path.first().is_some_and(|name| DELETE.contains(&&**name))
}

fn touched(part: &Judged, file: &FileUse) -> Vec<Touched> {
    let does = match file.writes {
        false => Does::Reads,
        true if file.via == Via::Argument && deletes(part) => Does::Deletes,
        true => Does::Changes,
    };
    let known = |path: &Path, below: bool| Touched { path: shown(path), does, known: true, below };
    match &file.place {
        Where::At(spots) => spots.iter().map(|spot| known(&spot.real, false)).collect(),
        Where::Below(spots) => spots.iter().map(|spot| known(&spot.real, true)).collect(),
        Where::Listed(files) => files.folders.iter().map(|folder| known(folder, true)).collect(),
        Where::Unknown => vec![Touched { path: file.shown.clone(), does, known: false, below: false }],
    }
}

// ---- Other computers

/// The computer in an address, in small letters and without its port.
pub(crate) fn host(url: &str) -> Option<String> {
    let (_, rest) = url.split_once("://")?;
    let place = rest.split(['/', '?', '#', '\\', '"', '\'']).next()?;
    let place = place.rsplit('@').next()?;
    let host = match place.strip_prefix('[') {
        Some(rest) => rest.split(']').next()?,
        None => place.split(':').next()?,
    };
    let host = host.trim_end_matches('.').to_lowercase();
    (!host.is_empty()).then_some(host)
}

/// `git@host:path`, as SSH, Git and rsync write it.
fn host_before_colon(text: &str) -> Option<String> {
    let (place, _) = text.split_once(':')?;
    let host = place.rsplit('@').next()?;
    let is_drive = host.len() == 1 && cfg!(windows);
    (!host.is_empty() && !host.contains(['/', '\\']) && !is_drive).then(|| host.to_lowercase())
}

/// The computer that Git talks to at this address. None for a folder on this one.
fn host_of_remote(address: &str) -> Option<String> {
    if address.contains("://") { host(address) } else { host_before_colon(address) }
}

/// The computers that a command connects to, as far as its words name them. An address that is printed, searched for or
/// written down leads nowhere, and in code it can be just a text.
pub(crate) fn connects_to(part: &Judged, places: &Places) -> Vec<String> {
    let program = part.words.first().and_then(Word::literal).unwrap_or_default();
    let program = program.rsplit(['/', '\\']).next().unwrap_or(program);
    let is_code = || code::given_to_a_language(&part.words).is_some() || language(program).is_some();
    if !part.network && (table().command(program).is_some() || is_code()) {
        return Vec::new();
    }
    let hosts = hosts(part, one_folder(part), places);
    hosts.into_iter().filter(|host| host.known).map(|host| host.text).collect()
}

fn one_folder(part: &Judged) -> Option<&Path> {
    match part.cwds.0.as_deref() {
        Some([folder]) => Some(folder),
        _ => None,
    }
}

fn hosts(part: &Judged, folder: Option<&Path>, places: &Places) -> Vec<Name> {
    /// Their arguments are computers, with or without a user, a port and a page.
    const NAMES_A_HOST: [&str; 19] = [
        "curl",
        "wget",
        "ping",
        "ping6",
        "nc",
        "ncat",
        "telnet",
        "dig",
        "nslookup",
        "host",
        "ftp",
        "nmap",
        "whois",
        "traceroute",
        "http",
        "https",
        "xh",
        "mosh",
        "ssh",
    ];
    /// `-h` is the computer they talk to.
    const DATABASES: [&str; 9] =
        ["psql", "pg_dump", "pg_restore", "createdb", "dropdb", "mysql", "mysqldump", "mariadb", "redis-cli"];
    let mut found: Vec<Name> = Vec::new();
    let mut add = |text: String, known: bool| {
        let name = Name { text, known };
        if !found.contains(&name) {
            found.push(name);
        }
    };
    for word in &part.words {
        let text = word.shown();
        for (at, _) in text.match_indices("://") {
            let is_scheme = |c: char| c.is_ascii_alphanumeric() || "+-.".contains(c);
            let start = text[..at].rfind(|c| !is_scheme(c)).map_or(0, |before| before + 1);
            let address = text[start..].split_whitespace().next().unwrap_or_default();
            // `https://$HOST/x` is known up to there, and `https://example.com/$x` far enough.
            let is_known =
                word.literal().is_some() || word.start().get(at + 3..).is_some_and(|rest| rest.contains('/'));
            match host(address) {
                Some(host) if is_known => add(host, true),
                _ => add(address.to_owned(), false),
            }
        }
    }
    // The table knows no arguments of a program it doesn't have.
    let plain: Vec<String> = part
        .words
        .iter()
        .filter_map(Word::literal)
        .filter(|word| !word.starts_with('-'))
        .map(str::to_owned)
        .collect();
    let path = if part.path.is_empty() { &plain } else { &part.path };
    let (program, arguments) = path
        .split_first()
        .map_or(("", &[][..]), |(first, rest)| (first.rsplit('/').next().unwrap_or(first), rest));
    match program {
        "ssh" => {
            // These options take the next word. What stands behind the computer runs there.
            let takes_more =
                |option: &str| option.len() == 2 && option.ends_with(|c| "bcDEeFIiJLlmOopQRSWw".contains(c));
            let mut words = part.words.iter().skip(1);
            while let Some(word) = words.next() {
                if word.start().starts_with('-') {
                    if takes_more(word.start()) {
                        words.next();
                    }
                    continue;
                }
                let text = word.shown();
                if !text.contains("://") {
                    let is_known = word.literal().is_some();
                    let host = text.rsplit('@').next().unwrap_or(&text);
                    add(if is_known { host.to_lowercase() } else { text.clone() }, is_known);
                }
                break;
            }
        }
        "scp" | "rsync" | "sftp" => {
            arguments
                .iter()
                .filter(|text| !text.contains("://"))
                .filter_map(|text| host_before_colon(text))
                .for_each(|host| add(host, true));
        }
        "git" => {
            for address in project::addresses(arguments, folder, places) {
                match address {
                    Some(address) => host_of_remote(&address).into_iter().for_each(|host| add(host, true)),
                    None => add("the remote".into(), false),
                }
            }
        }
        _ if DATABASES.contains(&program) => {
            let mut words = part.words.iter();
            while let Some(word) = words.next() {
                let start = word.start();
                let joined = ["--host=", "-h"]
                    .iter()
                    .find_map(|option| start.strip_prefix(option))
                    .filter(|rest| !rest.is_empty());
                match (start, joined) {
                    ("-h" | "--host", _) => {
                        words.next().into_iter().for_each(|word| add(word.shown(), word.literal().is_some()))
                    }
                    (_, Some(host)) => add(host.to_owned(), word.literal().is_some()),
                    _ => {}
                }
            }
        }
        _ if NAMES_A_HOST.contains(&program) => {
            for text in arguments.iter().filter(|text| !text.contains("://")) {
                let host = host(&format!("x://{text}")).unwrap_or_default();
                let looks_like_one = host.contains('.') || host == "localhost";
                if looks_like_one && !folder.is_some_and(|folder| paths::exists(&folder.join(text))) {
                    add(host, true);
                }
            }
        }
        _ => {}
    }
    found
}

// ---- Code in files

/// They run the first file they are given.
const RUN_A_FILE: [&str; 25] = [
    "sh",
    "bash",
    "zsh",
    "dash",
    "ksh",
    "ash",
    "fish",
    "source",
    ".",
    "python",
    "python2",
    "python3",
    "node",
    "nodejs",
    "bun",
    "deno",
    "ruby",
    "perl",
    "php",
    "lua",
    "Rscript",
    "tsx",
    "ts-node",
    "osascript",
    "pwsh",
];

/// Whether it runs the first file it is given.
pub(crate) fn runs_a_file(program: &str) -> bool {
    RUN_A_FILE.contains(&program) || program.starts_with("python3.")
}

/// Whether it runs what a file of the project lists by name.
pub(crate) fn runs_a_list(program: &str) -> bool {
    matches!(program, "npm" | "pnpm" | "yarn" | "make" | "gmake" | "just")
}

pub(crate) fn list_of(program: &str, folder: &Path) -> Option<PathBuf> {
    let names: &[&str] = match program {
        "npm" | "pnpm" | "yarn" => &["package.json"],
        "make" | "gmake" => &["GNUmakefile", "makefile", "Makefile"],
        "just" => &["justfile", "Justfile", ".justfile"],
        _ => return None,
    };
    names.iter().map(|name| folder.join(name)).find(|path| paths::is_file(path))
}

fn scripts(part: &Judged, folder: &Path) -> Vec<Script> {
    let Some(program) = part.words.first().and_then(Word::literal) else { return Vec::new() };
    let script = |path: PathBuf| {
        let path = paths::real(&path);
        Script { hash: hash(&path), path: shown(&path) }
    };
    let there = |text: &str| paths::join(folder, text).filter(|path| paths::is_file(path));
    let base = program.rsplit('/').next().unwrap_or(program);
    let mut found = Vec::new();
    if runs_a_file(base) {
        // Code after `-c` stands in the words. A value of an option that is a file is told too.
        let words = part.words[1..].iter().filter_map(Word::literal);
        found.extend(words.filter(|word| !word.starts_with('-')).find_map(there));
    } else if program.contains('/') && !is_of_the_system(program) {
        found.extend(there(program));
    } else {
        found.extend(list_of(base, folder));
    }
    if base == "bun" && part.path.get(1).is_some_and(|first| first == "run") {
        found.extend(there("package.json"));
    }
    found.into_iter().map(script).collect()
}

pub(crate) fn is_of_the_system(program: &str) -> bool {
    ["/bin/", "/usr/", "/sbin/", "/opt/"].iter().any(|folder| program.starts_with(folder))
}

fn hash(path: &Path) -> Option<String> {
    content(path).map(|content| sum(&content))
}

/// What is in a script, unless it is too large or can't be read.
pub(crate) fn content(path: &Path) -> Option<Vec<u8>> {
    let is_small = paths::about(path).is_some_and(|about| about.is_file() && about.len() <= LARGEST_SCRIPT);
    is_small.then(|| std::fs::read(path).ok()).flatten()
}

pub(crate) fn sum(content: &[u8]) -> String {
    Sha256::digest(content).iter().map(|byte| format!("{byte:02x}")).collect()
}
