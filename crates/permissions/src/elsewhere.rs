//! Another computer that a line names anywhere: in a word, a variable, code, or a text that it hands on.
//!
//! No table knows all the ways in which a program opens a file, and a look is enough to send the person's sign-in. So
//! the letters count wherever they stand, and nobody looks at a disk for it.

use std::{
    collections::{BTreeSet, HashMap},
    ffi::OsString,
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

use blinkcode_protocol::{away, is_on_another_computer, link_away, may_look};

use crate::{
    Places,
    facts::{Part, Word},
    folders::Mark,
    glob::Pattern,
    judge::{FileUse, Judged, Where, tokens},
    paths::{self, straight},
    project::short_to_its_end,
};

/// Programs that get patterns, and `/net/p` is one for `sed`.
const SEARCH: [&str; 13] =
    ["sed", "gsed", "awk", "gawk", "mawk", "nawk", "perl", "grep", "egrep", "fgrep", "zgrep", "rg", "ag"];

/// The first file of these commands that lies there, or behind a link that leads there.
pub(crate) fn file_in(judged: &[Judged]) -> Option<&FileUse> {
    let is_away = |file: &&FileUse| matches!(&file.place, Where::At(spots) if spots.iter().any(|spot| !may_look(&spot.real)));
    judged.iter().flat_map(|part| &part.files).find(is_away)
}

/// The first place on another computer that the line names, unless the person has opened it. `judged`: its commands, as
/// far as anybody can read them.
pub(crate) fn named_in(line: &str, judged: &[Judged]) -> Option<String> {
    let mut patterns: Vec<String> = Vec::new();
    for part in judged {
        // In `/net` each name is another computer.
        if let Some(gate) = part.cwds.0.iter().flatten().find(|folder| is_there(&folder.to_string_lossy())) {
            return Some(gate.display().to_string());
        }
        for (_, word) in &part.variables {
            if let Some((_, place)) = places_in(&word.shown()).next() {
                return Some(place.to_owned());
            }
        }
        for word in part.words.iter().filter(|word| word.literal().is_none_or(|text| text.contains('/'))) {
            let shown = word.shown();
            if is_pattern_of_a_gate(word) || goes_up_to_a_gate(part, &shown) {
                return Some(shown);
            }
            for (before, place) in places_in(&shown) {
                if !is_for_searching(part, &shown, before) {
                    return Some(place.to_owned());
                }
                patterns.push(place.to_owned());
            }
        }
    }
    // What is no word of a command: a list, the text of a function, what stands behind `<<`.
    for (_, place) in places_in(line) {
        match patterns.iter().position(|pattern| pattern == place) {
            Some(known) => drop(patterns.swap_remove(known)),
            None => return Some(place.to_owned()),
        }
    }
    None
}

/// What the folders of a project hold, so that not each command reads all of them again. By the letters of their paths:
/// a path is taken apart each time that it is looked for.
#[derive(Debug, Default)]
pub(crate) struct Links(HashMap<OsString, Inside>);

/// What was in a folder when it was read. Names alone: there can be many thousand folders.
#[derive(Debug)]
struct Inside {
    /// `None`: read it again.
    mark: Option<Mark>,
    names: usize,
    folders: Box<[OsString]>,
    links: Box<[OsString]>,
}

impl Links {
    /// The first link that leads to another computer in the folders that are open, or around the command that starts in
    /// `cwd`. Also why nobody can tell. What lies in the home folder comes with no project, and is the person's.
    pub(crate) fn first(&mut self, places: &Places, cwd: &Path) -> Option<String> {
        const MOST: usize = 300_000;
        let (mut open, cwd) = (places.roots.clone(), paths::real(cwd));
        let holds_home = |folder: &PathBuf| places.home.iter().any(|home| home.starts_with(folder));
        // Such as the copy of the project in which an agent works.
        if !open.iter().any(|folder| cwd.starts_with(folder)) {
            open.push(paths::repository(&cwd).filter(|around| !holds_home(around)).unwrap_or(cwd));
        }
        open.retain(|folder| !holds_home(folder));
        open.sort();
        open.dedup_by(|inside, around| inside.starts_with(around));
        let shown = |path: &Path| {
            let inside = places.roots.first().and_then(|project| path.strip_prefix(project).ok());
            format!("`{}`", short_to_its_end(&inside.unwrap_or(path).to_string_lossy()))
        };
        let mut seen = 0;
        while let Some(folder) = open.pop() {
            let inside = match self.inside(&folder, MOST - seen) {
                Ok(inside) => inside,
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                // Where nobody gets in, no command follows a link, either.
                Err(_) if is_shut(&folder) => continue,
                Err(_) => return Some(format!("nobody can look for one in {}", shown(&folder))),
            };
            for name in &inside.links {
                if let Some(place) = link_away(&folder, name) {
                    let link = shown(&folder.join(name));
                    return Some(if is_on_another_computer(&place) {
                        format!("{link} leads there")
                    } else {
                        format!("nobody can tell where {link} leads")
                    });
                }
            }
            seen += inside.names;
            if seen > MOST {
                return Some("there are too many files to look for one".into());
            }
            open.extend(inside.folders.iter().map(|name| folder.join(name)));
        }
        None
    }

    /// Of more than `most` names it reads one too many, and no further.
    fn inside(&mut self, folder: &Path, most: usize) -> io::Result<&Inside> {
        // Taken before the names are read, so that a change meanwhile isn't missed.
        let mark = Mark::of(&fs::metadata(folder)?);
        let key = folder.as_os_str();
        let is_known = self.0.get(key).is_some_and(|inside| inside.mark.is_some() && inside.mark == mark);
        if !is_known {
            let (mut names, mut folders, mut links) = (0, Vec::new(), Vec::new());
            for entry in fs::read_dir(folder)? {
                let entry = entry?;
                let kind = entry.file_type()?;
                names += 1;
                if names > most {
                    break;
                }
                if kind.is_symlink() {
                    links.push(entry.file_name());
                } else if kind.is_dir() && entry.file_name() != ".git" {
                    folders.push(entry.file_name());
                }
            }
            let mark = mark.filter(|mark| names <= most && mark.is_settled());
            self.0
                .insert(key.to_owned(), Inside { mark, names, folders: folders.into(), links: links.into() });
        }
        self.0.get(key).ok_or_else(|| ErrorKind::NotFound.into())
    }
}

/// Whether this person can't enter a folder at all. One that only can't be listed still opens what somebody names in it.
fn is_shut(folder: &Path) -> bool {
    folder.join("x").symlink_metadata().is_err_and(|error| error.kind() == ErrorKind::PermissionDenied)
}

/// The paths in a text that lead to another computer, each with what stands before it.
fn places_in(text: &str) -> impl Iterator<Item = (&str, &str)> {
    pieces(text).filter(|(before, place)| {
        // `https://net/x` is an address. `file:///net/x` and `unix:///net/x` are files, and Windows has `file://server`.
        let is_address = before.ends_with(':') && place.starts_with("//") && !place.starts_with("///");
        (!is_address || before.ends_with("file:")) && is_there(place)
    })
}

/// `../../net/host/x` from here, or `net/host/x` in `/`.
fn goes_up_to_a_gate(part: &Judged, word: &str) -> bool {
    if !["net", "afs"].iter().any(|gate| word.to_lowercase().contains(gate)) {
        return false;
    }
    let from_the_top = part.words.iter().any(|word| word.literal() == Some("/"));
    let folders = part.cwds.0.iter().flatten().map(PathBuf::as_path);
    let folders: Vec<&Path> = folders.chain(from_the_top.then_some(Path::new("/"))).collect();
    let is_near = |piece: &&str| piece.contains('/') && !piece.starts_with('/');
    word.split(is_between)
        .filter(is_near)
        .any(|piece| folders.iter().any(|folder| is_there(&straight(&folder.join(piece)).to_string_lossy())))
}

/// Every place on another computer that a line names or reaches through a link, by its whole path: what a yes to it is
/// for. Not those of which only the shell knows the name.
pub(crate) fn all_named_in(line: &str, judged: &[Judged]) -> BTreeSet<PathBuf> {
    let known = |place: &str| !place.contains(['$', '*', '?', '[', '{']);
    let in_text = |text: &str| -> Vec<PathBuf> {
        places_in(text).map(|(_, place)| place).filter(|place| known(place)).map(PathBuf::from).collect()
    };
    let mut all: BTreeSet<PathBuf> = in_text(line).into_iter().collect();
    for part in judged {
        for file in &part.files {
            if let Where::At(spots) = &file.place {
                all.extend(spots.iter().map(|spot| spot.real.clone()));
            }
        }
        for word in part.words.iter().filter_map(Word::literal) {
            all.extend(in_text(word));
            let folders = part.cwds.0.iter().flatten();
            all.extend(folders.filter_map(|folder| away(&folder.join(word))));
        }
    }
    all.into_iter()
        .map(|place| straight(&place))
        .filter(|place| is_on_another_computer(place) && !may_look(place))
        .collect()
}

/// What can be a path, wherever it stands: behind a quote, in `a=/x`, in `a:/x`, or behind a letter as in `-f/x`.
fn pieces(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.split(is_between).filter_map(move |piece| {
        let begins = if cfg!(windows) { piece.find(['/', '\\']) } else { piece.find('/') }?;
        let is_start = begins == 0
            || piece
                .strip_prefix('-')
                .is_some_and(|rest| rest[..begins - 1].chars().all(|letter| letter.is_ascii_alphanumeric()));
        let at = piece.as_ptr() as usize - text.as_ptr() as usize + begins;
        is_start.then(|| (&text[..at], &piece[begins..]))
    })
}

fn is_between(letter: char) -> bool {
    letter.is_whitespace() || "\"'`=:,@<>()[]{};|&!^".contains(letter)
}

fn is_there(place: &str) -> bool {
    let path = Path::new(place);
    if is_on_another_computer(path) {
        // In code `\\d\w` is no computer.
        let is_name = |letter: char| letter.is_alphanumeric() || "._-$?%".contains(letter);
        let strokes = ['/', '\\'];
        let mut names = place.trim_start_matches(strokes).split(strokes);
        let is_share = !place.starts_with('\\')
            || names.next().is_some_and(|host| !host.is_empty() && host.chars().all(is_name))
                && names.next().is_some_and(|share| !share.is_empty());
        return is_share && !may_look(path);
    }
    // `/net` itself: whoever is there has only the name of a computer before them.
    if place.starts_with('/') && is_on_another_computer(&path.join("x")) {
        return true;
    }
    // `/proc/self/cwd/../../net/x`: the way up is as long as the folder is deep, and nobody counts it here.
    place.strip_prefix("/proc/").is_some_and(|rest| {
        let behind = ["/cwd/", "/root/", "/fd/"].iter().find_map(|link| rest.split_once(link));
        let gate = |gate: &str| behind.is_some_and(|(_, rest)| format!("/{rest}").contains(gate));
        gate("/net/") || gate("/afs/")
    })
}

/// Whether what begins behind `before` in this word is a pattern of a program that searches, and no file.
fn is_for_searching(part: &Judged, word: &str, before: &str) -> bool {
    let Some(name) = part.path.first().map(String::as_str).filter(|name| SEARCH.contains(name)) else {
        return false;
    };
    let is_file = part.files.iter().any(|file| file.shown == word && !matches!(file.place, Where::Unknown));
    !is_file
        && match name {
            _ if before.is_empty() => true,
            // Files are in quotes there.
            "awk" | "gawk" | "mawk" | "nawk" => !before.ends_with('"'),
            // `r /net/x` reads it, and `w` writes it.
            "sed" | "gsed" => !before.trim_end().ends_with(char::is_alphabetic),
            _ => false,
        }
}

/// `/n*/host`: the shell looks for `host` in each folder that fits, and `/net` can be one. So can `/$x`.
fn is_pattern_of_a_gate(word: &Word) -> bool {
    if word.literal().is_some() || !word.start().starts_with('/') {
        return false;
    }
    let any = |part: &Part| if matches!(part, Part::Unknown(_)) { Part::Star } else { part.clone() };
    let word = Word { parts: word.parts.iter().map(any).collect() };
    let mut names = tokens(&word).into_iter().map(Pattern);
    let (Some(gate), Some(host)) = (names.next(), names.next()) else { return false };
    gate.has_wildcard() && !host.has_wildcard() && ["net", "afs"].iter().any(|name| gate.matches(name, false))
}
