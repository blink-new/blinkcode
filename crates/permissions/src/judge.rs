//! What each command of a line does, from its words and the table.
//!
//! A command that starts another one is followed by an entry for that one, so nothing hides
//! behind `env`, `xargs`, `find -exec` or `sh -c`.

use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use blinkcode_protocol::may_look;

use crate::{
    Places,
    behind::{self, Language},
    code,
    facts::{CommandFacts, Cwds, Listing, Part, Place, Source, Unknown, Word, facts, is_name},
    glob::{Pattern, Token},
    ignored,
    paths::{self, Device, Spot},
    project, scripts,
    syntax::{Dialect, RedirectKind, parse},
    table::{Argument, Arguments, Command, Kind, Takes, Times, What, table},
};

const DEEPEST: u32 = 8;

/// Folders that lie at the top of a disk somewhere.
const TOP: [&str; 24] = [
    "Applications",
    "Library",
    "System",
    "Users",
    "Volumes",
    "bin",
    "boot",
    "data",
    "dev",
    "etc",
    "home",
    "lib",
    "lib64",
    "media",
    "mnt",
    "opt",
    "private",
    "proc",
    "root",
    "sbin",
    "srv",
    "tmp",
    "usr",
    "var",
];
/// Reasons start with "it", so that the part of a line they are about can take its place.
pub(crate) const GOES_ONLINE: &str = "it goes online";
const NOT_KNOWN: &str = "it isn't a command we know, so it can do anything";
const MOST_FILES: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Effect {
    /// Only reads, as far as the table knows, and it knows every word of it.
    Harmless,
    /// Changes the files named in `files`, and nothing else.
    Writes,
    /// Anything can happen.
    Unsure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Via {
    Argument,
    /// The value of an option, such as `--output=x`.
    Option,
    /// `>` or `<`. That is the shell's doing, so no rule for the command covers it.
    Redirect,
    /// A word that may be a path. Only a refusal or a secret counts for it.
    Perhaps,
}

#[derive(Debug, Clone)]
pub(crate) enum Where {
    At(Vec<Spot>),
    /// Any file in these folders.
    Below(Vec<Spot>),
    /// One of the files that another command lists, all in the project.
    Listed(Listing),
    Unknown,
}

/// A file a command reads or writes.
#[derive(Debug, Clone)]
pub(crate) struct FileUse {
    pub shown: String,
    pub place: Where,
    pub writes: bool,
    pub via: Via,
    /// Only names and sizes are shown, never what is in it.
    pub names: bool,
    /// Only what fits a search is shown, or a sum of it.
    pub partly: bool,
    /// It searches hidden files too, for something that stands in files with keys.
    pub finds_keys: bool,
    /// Its name is known, and nobody but the command can follow it: `/proc/self/cwd/x`.
    pub veiled: bool,
    /// A folder that a tool fills again when it is deleted.
    pub is_renewed: bool,
    /// Names are all that comes out, and no other command gets them.
    pub only_names: bool,
    /// Code names it. That can be a file it reads, and just as well a text it writes.
    pub in_code: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct Judged {
    pub shown: String,
    /// The program and its arguments, as rules see them.
    pub words: Vec<Word>,
    /// The program, its commands and its arguments, without the options between them.
    pub path: Vec<String>,
    /// The folders it runs in.
    pub cwds: Cwds,
    /// Those the line was in, before an option such as `-C`.
    pub started_in: Cwds,
    /// Variables set for it that can change what runs.
    pub variables: Vec<(String, Word)>,
    pub effect: Effect,
    /// Why it is more than harmless.
    pub why: String,
    pub files: Vec<FileUse>,
    pub network: bool,
    /// It can't work in the sandbox.
    pub outside: bool,
    /// What no rule for the command covers, unless it allows every command.
    pub uncovered: Option<String>,
    /// That is a program which a file of the project names.
    pub by_project: bool,
    /// The functions that are defined beside it.
    functions: Arc<[String]>,
    /// A word nobody knows yet that may turn out to be an option. No rule covers it either,
    /// except one that names what `xargs` or `find` starts.
    pub hidden: Option<String>,
    pub destroys: Option<String>,
    /// Its code removes what `xargs` or `find` fills in.
    removes_filled: bool,
    /// Values of options that start a program.
    starts: Vec<Word>,
    /// All it deletes are folders that a tool fills again.
    renews: bool,
    /// It runs once, after what stands before it and before what stands behind it.
    pub is_in_turn: bool,
    /// It can need the network, and what it starts is there already.
    is_there: bool,
    /// Always a question, whatever a rule allows.
    pub always: Option<String>,
    /// That question is asked in full access too: it would remove a critical path, or write over a disk.
    pub critical: bool,
    /// The pipe that it is a part of, and where in it. The first number tells the scripts of a line apart.
    pub pipe: (usize, usize, usize),
    /// Another command gets what it prints as words, as with `$(…)`.
    pub substitution: bool,
    /// Git shows what is in files, out of the repository, and the sandbox hides none of that. The files and folders it is
    /// about, and none when it is about all of them.
    pub shows_history: Option<Vec<PathBuf>>,
    /// The same of what lies there now. The sandbox hides a refused file in that.
    pub shows_only_disk: bool,
    /// Git takes another repository than the one around its folder: an option, a variable or `submodule foreach` says so,
    /// or its folder is one itself.
    pub takes_another_repository: bool,
    /// A path among its words can be another file than the one of this name here.
    names_mean_others: bool,
    /// The settings let the whole line run outside the sandbox.
    pub is_excluded: bool,
    /// Never done.
    pub refused: Option<String>,
    /// The command that starts it, and where its words begin in that one.
    pub outer: Option<(usize, usize)>,
    /// How many words name what it does, as in `npm run build`. `None`: no rule is offered.
    pub named_by: Option<usize>,
    /// It prints names of files, all in the project, and nothing else.
    lists: Option<Listing>,
    /// What stands in the line for it to read, as behind `<<`.
    inputs: Vec<Word>,
    /// What a text for PowerShell or cmd in it starts. Only refusals and questions of rules count for those.
    pub behind: Vec<Judged>,
}

impl Judged {
    /// The same command with the one in front of it that starts it.
    pub(crate) fn with_words(&self, words: Vec<Word>, path: Vec<String>) -> Self {
        Self { words, path, ..self.clone() }
    }
}

/// How far a command starts others: its own place in the list, and how deep it is.
#[derive(Clone, Copy)]
struct Inside {
    outer: Option<(usize, usize)>,
    depth: u32,
}

pub(crate) struct Judge<'a> {
    places: &'a Places,
    facts: &'a [CommandFacts],
    /// Folders that were resolved already.
    folders: RefCell<HashMap<PathBuf, PathBuf>>,
    /// Another one for each script inside a line, such as that of `sh -c`.
    script: usize,
    /// It judges what stands in a text for PowerShell or cmd, and that text was read to its end.
    is_behind: bool,
}

/// What a line does, command by command.
pub(crate) fn judge(facts: &[CommandFacts], places: &Places) -> Vec<Judged> {
    let judge = Judge { places, facts, folders: RefCell::default(), script: 0, is_behind: false };
    let mut all = Vec::new();
    for command in facts {
        judge.whole(command, &mut all);
    }
    no_program_has_the_name_of_a_function(&mut all);
    follow_new_links(&mut all);
    find_other_repositories(&mut all);
    project::look(&mut all, places);
    all
}

/// A variable such as `GIT_DIR` has Git take another repository than the one around its folder, and so does `git submodule
/// foreach` for what it starts. Others change which file a path means. A variable counts for everything behind it in the
/// line, whether it is exported or not, and so does one whose name nobody knows before it runs.
fn find_other_repositories(all: &mut [Judged]) {
    const REPOSITORY: [&str; 5] = [
        "GIT_DIR",
        "GIT_COMMON_DIR",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    ];
    const FILES: [&str; 2] = ["GIT_WORK_TREE", "GIT_ICASE_PATHSPECS"];
    const SET: [&str; 5] = ["export", "declare", "typeset", "local", "readonly"];
    let sets_one = |part: &Judged, names: &[&str]| {
        let is_one = |word: &Word| {
            let (name, is_whole) = match word.start().split_once('=') {
                Some((name, _)) => (name, true),
                None => (word.start(), word.literal().is_some()),
            };
            names.contains(&name) || !is_whole && !name.starts_with('-')
        };
        let sets = part.words.first().and_then(Word::literal).is_some_and(|word| SET.contains(&word));
        part.variables.iter().any(|(name, _)| names.contains(&&**name))
            || sets && part.words[1..].iter().any(is_one)
    };
    let (mut another_repository, mut other_files) = (false, false);
    for at in 0..all.len() {
        another_repository |= sets_one(&all[at], &REPOSITORY);
        other_files |= sets_one(&all[at], &FILES);
        let is_inside = all[at].outer.is_some_and(|(outer, _)| {
            all[outer].takes_another_repository
                || all[outer].path.starts_with(&["git", "submodule", "foreach"].map(str::to_owned))
        });
        let part = &mut all[at];
        part.takes_another_repository |= another_repository || is_inside;
        if let Some(named) = part.shows_history.as_mut().filter(|_| other_files) {
            named.clear();
        }
    }
}

/// Whether the options before a command of Git change which file a path means: another folder for the files, or capital
/// letters that make no difference.
fn means_other_files(given: &Given) -> bool {
    let of_settings = given.options.iter().filter(|(name, _)| ["-c", "--config-env"].contains(&&**name));
    let moves = |value: &Option<Word>| {
        value
            .as_ref()
            .and_then(Word::literal)
            .is_none_or(|text| text.to_lowercase().starts_with("core.worktree"))
    };
    given.has(&["--work-tree", "--icase-pathspecs"]) || of_settings.map(|(_, value)| value).any(moves)
}

/// In `ln -s lock/a.txt l; echo x > l` the second command changes `lock/a.txt`. The link isn't there yet when that is
/// judged, so the line itself has to say where it leads.
fn follow_new_links(all: &mut [Judged]) {
    let mut links: Vec<(PathBuf, PathBuf)> = Vec::new();
    for part in all {
        let led = |path: &Path| {
            let (link, target) = links.iter().rev().find(|(link, _)| path.starts_with(link))?;
            Some(target.join(path.strip_prefix(link).ok()?))
        };
        for file in &mut part.files {
            let Where::At(spots) = &mut file.place else { continue };
            let more: Vec<Spot> =
                spots.iter().filter_map(|spot| led(&spot.written)).map(|path| Spot::new(&path)).collect();
            spots.extend(more);
        }
        let Some(made) = new_links(&part.words) else { continue };
        let mut new = Vec::new();
        for cwd in part.cwds.0.iter().flatten() {
            let place = cwd.join(made.place.unwrap_or("."));
            let is_folder = made.is_folder || made.files.len() > 1 || paths::is_dir(&place);
            for file in &made.files {
                let name = Path::new(file).file_name().unwrap_or_default();
                let link = paths::straight(&if is_folder { place.join(name) } else { place.clone() });
                let from = if made.is_soft { link.parent().unwrap_or(cwd) } else { cwd };
                let target = paths::straight(&from.join(file));
                // It can be a link of this line, too, and where that one leads is known by now.
                new.push((link, led(&target).unwrap_or(target)));
            }
        }
        links.extend(new);
    }
}

/// What a command makes links to, and where it puts them.
struct NewLinks<'w> {
    files: Vec<&'w str>,
    /// None: here, with the same name.
    place: Option<&'w str>,
    /// An option says that this is a folder.
    is_folder: bool,
    /// What stands in it is seen from where it lies.
    is_soft: bool,
}

/// `ln`, `link`, and `cp` with `-s` or `-l`.
fn new_links(words: &[Word]) -> Option<NewLinks<'_>> {
    let program = words.first().and_then(Word::literal).and_then(program_name)?;
    let is_copy = match program.as_str() {
        "ln" | "gln" | "link" => false,
        "cp" | "gcp" => true,
        _ => return None,
    };
    let (mut files, mut folder, mut is_soft, mut is_hard) = (Vec::new(), None, false, false);
    let mut texts = words[1..].iter().filter_map(Word::literal);
    while let Some(text) = texts.next() {
        match text.strip_prefix("--") {
            Some("") => files.extend(texts.by_ref()),
            Some("target-directory") => folder = texts.next(),
            Some("suffix") => drop(texts.next()),
            Some(option) => {
                folder = option.strip_prefix("target-directory=").or(folder);
                is_soft |= ["symbolic", "symbolic-link"].contains(&option);
                is_hard |= option == "link";
            }
            None if text.len() > 1 && text.starts_with('-') => {
                // `-st dir` and `-stdir`
                let (letters, value) = match text[1..].find(['t', 'S']) {
                    Some(at) => (&text[1..=at], Some((&text[at + 1..=at + 1], &text[at + 2..]))),
                    None => (&text[1..], None),
                };
                is_soft |= letters.contains('s');
                is_hard |= letters.contains('l');
                let value = value.map(|(name, value)| (name, Some(value).filter(|value| !value.is_empty())));
                if let Some((name, value)) = value {
                    let value = value.or_else(|| texts.next());
                    folder = value.filter(|_| name == "t").or(folder);
                }
            }
            None => files.push(text),
        }
    }
    if files.is_empty() || is_copy && !is_soft && !is_hard {
        return None;
    }
    let place = folder.or_else(|| (files.len() > 1).then(|| files.pop()).flatten());
    Some(NewLinks { files, place, is_folder: folder.is_some(), is_soft })
}

/// What a line for PowerShell or cmd names and starts, when nobody can read it whole.
pub(crate) fn behind_line(line: &str, language: Language, cwd: &Path, places: &Places) -> Behind {
    let judge = Judge { places, facts: &[], folders: RefCell::default(), script: 0, is_behind: false };
    let home = places.home.as_ref().map(|home| home.to_string_lossy());
    judge.behind(behind::in_line(language, line, home.as_deref()), &Cwds::one(paths::real(cwd)), false)
}

/// The files that such a text names, and the commands that it starts.
pub(crate) type Behind = (Vec<FileUse>, Vec<Judged>);

/// A place that a program of Windows names, as WSL has it: `C:/x` is `/mnt/c/x`, and `//wsl.localhost/Ubuntu/x` is `/x`.
fn from_windows(name: &str, disks: &Path) -> Option<String> {
    let lower = name.to_lowercase();
    if ["//wsl.localhost/", "//wsl$/"].iter().any(|start| lower.starts_with(start)) {
        return name.splitn(5, '/').nth(4).map(|rest| format!("/{rest}"));
    }
    let (drive, rest) = name.split_once(":/")?;
    let is_drive = drive.len() == 1 && drive.starts_with(|c: char| c.is_ascii_alphabetic());
    is_drive.then(|| format!("{}/{}/{rest}", disks.display(), drive.to_lowercase()))
}

/// A word with `UNKNOWN` where nobody knows what stands there.
fn as_word(text: &str) -> Word {
    let mut parts = Vec::new();
    for (at, known) in text.split(behind::UNKNOWN).enumerate() {
        parts.extend((at > 0).then(|| Part::Unknown(Unknown { shown: "$…".into(), ..Unknown::default() })));
        parts.extend((!known.is_empty()).then(|| Part::Text(known.to_owned())));
    }
    Word { parts }
}

/// Whoever allowed `mytool` meant the program. In a line that defines a function with that name,
/// the word can mean the function, wherever it stands: `time mytool x`, `trap 'mytool x' EXIT`.
/// A plain call was followed into the function and needs no permission.
fn no_program_has_the_name_of_a_function(all: &mut [Judged]) {
    let names: BTreeSet<String> = all.iter().flat_map(|part| part.functions.iter().cloned()).collect();
    for part in all {
        if let Some(name) = names.iter().find(|name| part.words.iter().any(|word| word.names(name))) {
            let why = format!("it uses the name `{name}`, and the same line gives that another meaning");
            part.uncovered.get_or_insert(why);
        }
    }
}

/// The words of a command with their options taken apart.
#[derive(Default)]
struct Given {
    /// Every option as the table spells it, with the value it got.
    options: Vec<(String, Option<Word>)>,
    arguments: Vec<Word>,
    /// Where the first argument stands.
    first: usize,
    reads: Vec<Word>,
    writes: Vec<Word>,
    folder: Option<Word>,
    /// The option that starts another program.
    starts: Option<String>,
    /// The values of all such options.
    started: Vec<Word>,
    writes_arguments: bool,
    /// An option the table doesn't know.
    strange: Option<String>,
    /// A word that may turn out to be an option.
    hidden: Option<String>,
}

impl Given {
    fn has(&self, names: &[&str]) -> bool {
        self.options.iter().any(|(option, _)| names.contains(&option.as_str()))
    }

    fn value(&self, names: &[&str]) -> Option<&Word> {
        self.options.iter().rev().find(|(option, _)| names.contains(&option.as_str()))?.1.as_ref()
    }
}

/// Whether the shell may make several words of this one, or an option.
fn may_be_option(word: &Word) -> bool {
    let first_unknown = matches!(word.parts.first(), Some(Part::Unknown(unknown)) if !unknown.number);
    first_unknown
        || word
            .parts
            .iter()
            .any(|part| matches!(part, Part::Unknown(unknown) if unknown.splits && !unknown.number))
}

fn not_known(word: &Word) -> String {
    let shown = word.unknown().map_or_else(|| word.shown(), |unknown| unknown.shown.clone());
    format!("it depends on `{shown}`, which nobody can know before it runs")
}

fn read_options(entry: &Command, words: &[Word], stop: bool) -> Given {
    let mut given = Given { first: words.len(), ..Given::default() };
    let mut at = 0;
    let mut only_arguments = false;
    while let Some(word) = words.get(at) {
        let start = word.start();
        let is_option = !only_arguments && start.starts_with('-') && start != "-";
        if !is_option {
            if !only_arguments && may_be_option(word) {
                given.hidden.get_or_insert_with(|| not_known(word));
            }
            given.first = given.first.min(at);
            if stop {
                return given;
            }
            given.arguments.push(word.clone());
            at += 1;
            continue;
        }
        at += 1;
        if word.literal() == Some("--") {
            given.options.push(("--".into(), None));
            only_arguments = true;
            if stop {
                given.first = at;
                return given;
            }
            continue;
        }
        if word
            .parts
            .iter()
            .any(|part| matches!(part, Part::Unknown(unknown) if unknown.splits && !unknown.number))
        {
            given.hidden.get_or_insert_with(|| not_known(word));
        }
        let name = start.split('=').next().unwrap_or(start);
        let joined = (name.len() < start.len()).then(|| word.after(name.len() + 1));
        let flag =
            if name.starts_with("--") || entry.has_single_dash_names() { entry.long(name) } else { None };
        if let Some(flag) = flag {
            if joined.is_none() && word.parts.len() > 1 {
                given.strange.get_or_insert_with(|| not_known(word));
            }
            take(&mut given, name.to_owned(), flag, joined, words, &mut at);
            continue;
        }
        if name.starts_with("--") {
            given
                .strange
                .get_or_insert_with(|| format!("it has the option `{name}`, and what that does isn't known"));
            given.options.push((name.to_owned(), joined));
            continue;
        }
        // `-5`
        let letters = &start[1..];
        if entry.takes_numbers() && letters.chars().all(|c| c.is_ascii_digit()) && word.parts.len() == 1 {
            continue;
        }
        let mut wants_more = true;
        for (index, letter) in letters.char_indices() {
            let option = format!("-{letter}");
            let Some(flag) = entry.short(letter) else {
                given.strange.get_or_insert_with(|| {
                    if letters.chars().count() == 1 {
                        format!("it has the option `{option}`, and what that does isn't known")
                    } else {
                        format!(
                            "it has the option `{option}` in `{}`, and what that does isn't known",
                            word.shown()
                        )
                    }
                });
                given.options.push((option, None));
                continue;
            };
            let rest = word.after(1 + index + letter.len_utf8());
            let rest = (!rest.parts.is_empty()).then_some(rest);
            if flag.takes == Takes::Nothing {
                take(&mut given, option, flag, None, words, &mut at);
            } else {
                take(&mut given, option, flag, rest, words, &mut at);
                wants_more = false;
                break;
            }
        }
        if wants_more && word.parts.len() > 1 {
            given.strange.get_or_insert_with(|| not_known(word));
        }
    }
    given
}

fn take(
    given: &mut Given,
    name: String,
    flag: crate::table::Flag,
    joined: Option<Word>,
    words: &[Word],
    at: &mut usize,
) {
    if flag.starts {
        given.starts.get_or_insert_with(|| name.clone());
    }
    given.writes_arguments |= flag.writes;
    let mut next = |given: &mut Given| {
        let word = words.get(*at).cloned();
        *at += 1;
        if let Some(word) = &word
            && word.unknown().is_some_and(|unknown| unknown.splits && !unknown.number)
        {
            given.hidden.get_or_insert_with(|| not_known(word));
        }
        word
    };
    let keep = |given: &mut Given, what: What, value: Option<Word>| {
        given.started.extend(value.clone().filter(|_| flag.starts));
        if let Some(value) = &value {
            match what {
                What::Read | What::From => given.reads.push(value.clone()),
                What::Write | What::To => given.writes.push(value.clone()),
                What::Data if value.start().starts_with('@') => given.reads.push(value.after(1)),
                What::Form => given.reads.extend(files_of_a_form(value)),
                What::Folder => given.folder = Some(value.clone()),
                // Systems differ in which options take a number, so a path is never passed over.
                What::Number if value.shown().contains(['/', '~']) => given.reads.push(value.clone()),
                _ => {}
            }
        }
        given.options.push((name.clone(), value));
    };
    match flag.takes {
        Takes::Nothing => {
            if joined.is_some() {
                given.strange.get_or_insert_with(|| {
                    format!("it gives the option `{name}` a value, and what that does isn't known")
                });
            }
            keep(given, What::Text, None);
        }
        Takes::Joined => keep(given, What::Text, joined),
        Takes::One(what) => {
            let value = joined.or_else(|| next(given));
            keep(given, what, value);
        }
        Takes::Two(what) => {
            let first = joined.or_else(|| next(given));
            let second = next(given);
            keep(given, What::Text, first);
            keep(given, what, second);
        }
    }
}

/// The names of files that a program can find inside a word: behind `@` or `<`, as in `-d @x`,
/// `-F f=@x` and `f@x`, in a list, as in `source=x,target=/y`, before the place where it is shown,
/// as in `-v x:/y`, behind a letter, as in `-Tx`, and in `file://x`.
fn names_inside(word: &Word) -> BTreeSet<String> {
    /// No system opens a longer one.
    const LONGEST: usize = 4096;
    let known = |part: &Part| if let Part::Text(text) = part { text.clone() } else { "\0".into() };
    let text: String = word.parts.iter().map(known).collect();
    // A sentence is no list.
    let parts = text.split([',', ';']).filter(|_| !text.contains(char::is_whitespace));
    let mut found = BTreeSet::new();
    for part in parts.chain([text.as_str()]).filter(|part| part.len() <= LONGEST) {
        let value = part.split_once('=').map_or(part, |(_, value)| value);
        let joined = part.strip_prefix('-').and_then(|part| part.strip_prefix(|c: char| c != '-'));
        for name in [Some(value), joined].into_iter().flatten() {
            if let Some((scheme, rest)) = name.split_once("://") {
                // With a computer before the path, or without one.
                if scheme.to_lowercase().starts_with("file") {
                    found.insert(rest.to_owned());
                    found.extend(rest.find('/').map(|at| rest[at..].to_owned()));
                }
                continue;
            }
            let behind = name.split_once('@').map(|(_, name)| name).or_else(|| name.strip_prefix('<'));
            // `@"a b"`
            let behind = behind.map(|name| name.split('"').find(|name| !name.is_empty()).unwrap_or(name));
            let shown_as = name.split_once(":/").map(|(name, _)| name);
            found.extend([Some(name), behind, shown_as].into_iter().flatten().map(str::to_owned));
        }
    }
    found.retain(|name| {
        !name.is_empty() && !name.starts_with('-') && !name.contains(['\0', '"', '\n']) && *name != text
    });
    found
}

/// `kill -INT $pid` after `pid=$!`, and `kill %1`: what this line started, which runs in the same
/// sandbox. From in there nothing else can be reached.
fn ends_its_own(words: &[Word]) -> bool {
    let is_own = |word: &Word| match word.literal() {
        Some(text) => text.starts_with('%'),
        None => matches!(word.parts.as_slice(), [Part::Unknown(unknown)] if unknown.child),
    };
    let is_signal = |word: &Word| {
        word.literal().is_some_and(|text| !text.is_empty() && !text.starts_with(|c: char| c.is_ascii_digit()))
    };
    words.iter().any(is_own) && words.iter().all(|word| is_own(word) || is_signal(word))
}

/// Those in `name=@a,b;type=x` and in `name=<a`, as `curl -F` takes them.
fn files_of_a_form(value: &Word) -> Vec<Word> {
    let Some(at) = value.start().find('=').map(|at| at + 1) else { return Vec::new() };
    if !value.start()[at..].starts_with(['@', '<']) {
        return Vec::new();
    }
    let files = value.after(at + 1);
    let Some(text) = files.literal() else { return vec![files] };
    let text = text.split(';').next().unwrap_or_default();
    text.split(',').map(|name| Word::text(name.trim_matches('"'))).collect()
}

/// `host:x`, `me@host:x` and `s3://x`. A single letter is a drive of Windows.
fn is_on_another(word: &Word) -> bool {
    word.literal().and_then(|text| text.split_once(':')).is_some_and(|(place, rest)| {
        !place.contains(['/', '\\']) && (place.len() > 1 || !cfg!(windows)) && !place.is_empty()
            || rest.starts_with("//")
    })
}

impl Judged {
    /// The pieces of code that a language gets here, in its words or from a text behind `<<`.
    pub(crate) fn code(&self) -> Option<impl Iterator<Item = String> + '_> {
        let from = code::given_to_a_language(&self.words)?;
        Some(self.words[from..].iter().chain(&self.inputs).map(Word::shown))
    }
}

impl Judge<'_> {
    /// A command as it stands in the line, with its redirections and variables.
    fn whole(&self, command: &CommandFacts, all: &mut Vec<Judged>) {
        let first = all.len();
        if !command.words.is_empty() || !command.assignments.is_empty() {
            let inside = Inside { outer: None, depth: 0 };
            self.command(command, command.words.clone(), command.assignments.clone(), inside, all);
        }
        let mut files = Vec::new();
        let mut network = false;
        for (kind, target) in &command.redirects {
            if *kind == RedirectKind::Text {
                continue;
            }
            for writes in [false, true] {
                if (writes && *kind == RedirectKind::Read) || (!writes && *kind == RedirectKind::Write) {
                    continue;
                }
                let mut file = self.file(target, &command.cwds, writes, Via::Redirect);
                // Shells differ about a pattern here, so it is no name.
                if target.is_pattern() {
                    file.iter_mut().for_each(|file| file.place = Where::Unknown);
                }
                network |= target.start().starts_with("/dev/tcp/") || target.start().starts_with("/dev/udp/");
                files.extend(file);
            }
        }
        if files.is_empty() && !network {
            return;
        }
        if all.len() == first {
            all.push(self.blank(command, Vec::new()));
        }
        let judged = &mut all[first];
        judged.refused = judged.refused.take().or_else(|| disk(&files));
        judged.files.extend(files);
        if network {
            judged.network = true;
            judged.effect = Effect::Unsure;
            judged.why = "it opens a connection to another computer".into();
            judged.uncovered = Some(judged.why.clone());
        }
    }

    fn blank(&self, command: &CommandFacts, words: Vec<Word>) -> Judged {
        let shown = words.iter().map(shown_word).collect::<Vec<_>>().join(" ");
        let inputs = command.redirects.iter().filter(|(kind, _)| *kind == RedirectKind::Text);
        Judged {
            shown,
            words,
            path: Vec::new(),
            cwds: command.cwds.clone(),
            started_in: command.cwds.clone(),
            variables: Vec::new(),
            effect: Effect::Harmless,
            why: String::new(),
            files: Vec::new(),
            network: false,
            outside: false,
            uncovered: None,
            by_project: false,
            functions: Arc::clone(&command.functions),
            hidden: None,
            destroys: None,
            removes_filled: false,
            starts: Vec::new(),
            renews: false,
            is_in_turn: {
                let place = &command.place;
                !(place.repeated
                    || place.function
                    || place.background
                    || place.feeds_pipe
                    || place.substitution)
            },
            is_there: false,
            always: None,
            critical: false,
            pipe: (self.script, command.pipe, command.stage),
            substitution: command.place.substitution,
            shows_history: None,
            shows_only_disk: false,
            takes_another_repository: false,
            names_mean_others: false,
            is_excluded: false,
            refused: None,
            outer: None,
            named_by: None,
            lists: None,
            inputs: inputs.map(|(_, text)| text.clone()).collect(),
            behind: Vec::new(),
        }
    }

    fn command(
        &self,
        command: &CommandFacts,
        words: Vec<Word>,
        assignments: Vec<(String, Word)>,
        inside: Inside,
        all: &mut Vec<Judged>,
    ) {
        let mut judged = self.blank(command, words);
        judged.outer = inside.outer;
        for (name, value) in assignments {
            if table().is_decisive(&name) && !turns_off(&name, &value) {
                judged.variables.push((name, value));
            }
        }
        if let Some((name, _)) = judged.variables.first() {
            judged.effect = Effect::Unsure;
            judged.why = format!("it sets `{name}`, which can change what programs run");
            if judged.words.is_empty() {
                judged.shown = format!("{name}=…");
                judged.uncovered = Some(judged.why.clone());
            }
        }
        if judged.words.is_empty() {
            all.push(judged);
            return;
        }
        let place = all.len();
        all.push(judged);
        if inside.depth >= DEEPEST {
            unsure(&mut all[place], "it is nested too deeply", true);
            return;
        }
        self.program(command, place, inside.depth, all);
    }

    fn program(&self, command: &CommandFacts, place: usize, depth: u32, all: &mut Vec<Judged>) {
        let judged = &mut all[place];
        let Some(program) = judged.words[0].literal().map(str::to_owned) else {
            let why = {
                let shown = judged.words[0].shown();
                format!("it starts whatever `{shown}` stands for, which nobody can know before it runs")
            };
            return unsure(judged, why, true);
        };
        let Some(name) = program_name(&program) else {
            let why = "it starts a program of its own, which can do anything".to_owned();
            judged.named_by = Some(judged.words.len());
            unsure(judged, why, false);
            self.look_for_secrets(judged);
            let words = judged.words[1..].to_vec();
            return self.destruction(judged, &[program.as_str()], &words);
        };
        if name == "function" {
            let given = judged.words.get(1).map(Word::shown).unwrap_or_default();
            return unsure(judged, format!("it gives the name `{given}` a new meaning"), true);
        }
        let words = self.expand(&judged.words, &judged.cwds);
        let Some(mut entry) = table().command(&name) else {
            judged.named_by = (!starts_anything(&name)).then_some(judged.words.len());
            unsure(judged, NOT_KNOWN, false);
            if words[1..].iter().any(may_be_option) {
                let why = words[1..].iter().find(|word| may_be_option(word)).map(not_known);
                judged.hidden = judged.hidden.take().or(why);
            }
            self.look_for_secrets(judged);
            return self.destruction(judged, &[name.as_str()], &words[1..]);
        };
        // Down to the command of a program with commands of its own.
        let mut path = vec![name.clone()];
        let mut at = 1;
        let mut key = name.clone();
        judged.outside |= entry.outside;
        judged.network |= entry.net;
        // `cargo +nightly build`
        if matches!(name.as_str(), "cargo" | "rustc" | "rustfmt")
            && let Some(toolchain) =
                words.get(at).and_then(Word::literal).and_then(|word| word.strip_prefix('+'))
        {
            if toolchain.contains('/') {
                unsure(judged, "it uses a toolchain from a folder", true);
            }
            at += 1;
        }
        // Where its own words begin, options included.
        let mut behind_name = at;
        while entry.kind == Kind::Sub {
            if let Some(next) = words.get(at).and_then(Word::literal)
                && let Some(found) = table().command(&format!("{key} {next}"))
            {
                key = format!("{key} {next}");
                path.push(next.to_owned());
                entry = found;
                at += 1;
                behind_name = at;
                judged.outside |= entry.outside;
                judged.network |= entry.net;
                continue;
            }
            let given = read_options(entry, &words[at..], true);
            self.common(judged, &given, entry);
            if name == "git" {
                judged.takes_another_repository |= given.has(&["--git-dir", "--bare"]);
                judged.names_mean_others |= means_other_files(&given);
            }
            at += given.first;
            let Some(word) = words.get(at) else {
                judged.path.clone_from(&path);
                if given.has(&["--version", "--help", "-V", "-v", "-h", "-version"]) {
                    // That asks no server and no daemon.
                    judged.network = false;
                    judged.outside = false;
                    return;
                }
                match table().command(&format!("{key} -")) {
                    Some(found) => {
                        entry = found;
                        judged.outside |= entry.outside;
                        judged.network |= entry.net;
                        break;
                    }
                    None if given.options.is_empty() => unsure(judged, NOT_KNOWN, false),
                    None => {}
                }
                return;
            };
            let Some(next) = word.literal() else {
                return unsure(judged, not_known(word), true);
            };
            path.push(next.to_owned());
            if table().command(&format!("{key} {next}")).is_none() {
                judged.named_by = Some(at + 1);
                if key == "git" {
                    let alias = judged.cwds.0.iter().flatten().find_map(|cwd| project::alias(next, cwd));
                    if let Some(why) = alias {
                        unsure(judged, why, true);
                    }
                    // An alias of Git can stand for any program.
                    unsure(judged, "it isn't a command of Git we know, so it may stand for anything", true);
                }
                unsure(judged, NOT_KNOWN, false);
                let hidden = words[at + 1..].iter().find(|word| may_be_option(word)).map(not_known);
                judged.hidden = judged.hidden.take().or(hidden);
                self.starts_later(judged, &name, &words[at + 1..]);
                if name == "git" {
                    self.git(judged, &words[at + 1..], true);
                }
                self.look_for_secrets(judged);
                let rest =
                    words[at + 1..].iter().filter_map(Word::literal).filter(|word| !word.starts_with('-'));
                judged.path = path.iter().cloned().chain(rest.map(str::to_owned)).collect();
                let path: Vec<&str> = path.iter().map(String::as_str).collect();
                return self.destruction(judged, &path, &words[at + 1..]);
            }
        }
        judged.named_by = (!starts_anything(&name)).then_some(at.min(judged.words.len()));
        let own = &words[at.min(words.len())..];
        // These read their words themselves.
        let reads_itself = matches!(
            entry.arguments,
            Arguments::Code(
                "command"
                    | "exec"
                    | "eval"
                    | "trap"
                    | "set"
                    | "test"
                    | "print"
                    | "find"
                    | "tar"
                    | "env"
                    | "sh"
                    | "dd"
            )
        );
        let given = if reads_itself {
            Given { arguments: own.to_vec(), ..Given::default() }
        } else {
            read_options(entry, own, entry.kind == Kind::Runs)
        };
        self.common(judged, &given, entry);
        if entry.net && self.is_there(&path, entry, own, &judged.cwds) {
            (judged.is_there, judged.network) = (true, false);
        }
        if name == "kill" && ends_its_own(own) {
            judged.outside = false;
        }
        self.starts_later(judged, &name, &words[at.min(words.len())..]);
        if name == "git" {
            // The options of `git reflog -p` were taken while a command behind them was looked for.
            let all = (behind_name < at).then(|| read_options(entry, &words[behind_name..], false));
            let shown = shows_history(&path, all.as_ref().unwrap_or(&given));
            judged.shows_only_disk = shown == Shown::OnDisk;
            judged.shows_history = (shown != Shown::Nothing).then(|| {
                let behind = own.iter().position(|word| word.literal() == Some("--"));
                let named = behind.map_or(&*given.arguments, |at| &own[at + 1..]);
                // `'*.rs'` and `:/` are patterns of Git, and what is unknown can be anything.
                let is_pattern = |word: &Word| {
                    word.literal().is_none_or(|text| text.contains(['*', '?', '[']) || text.starts_with(':'))
                };
                // In these the first word is a pattern or a file of its own, and no place to look at.
                let has_others = behind.is_none() && matches!(path[1].as_str(), "grep" | "bundle");
                let is_about_all = has_others && shown == Shown::OnDisk || path[1] == "bundle";
                if is_about_all || judged.names_mean_others || named.iter().any(is_pattern) {
                    return Vec::new();
                }
                let at = |cwd: &PathBuf| {
                    let all = named.iter().filter_map(Word::literal).map(|name| cwd.join(name));
                    // Without `--` a word can be a branch, too.
                    all.filter(|path| behind.is_some() || paths::exists(path))
                        .map(|path| paths::real(&path))
                        .collect::<Vec<_>>()
                };
                judged.cwds.0.iter().flatten().flat_map(at).collect()
            });
            self.brought_back(judged, &path, own, &given);
            self.git(judged, &given.arguments, entry.kind != Kind::Reads);
        }
        let spelled: Vec<&str> =
            path.iter().map(String::as_str).chain(given.arguments.iter().filter_map(Word::literal)).collect();
        judged.path = spelled.iter().map(|word| (*word).to_owned()).collect();
        self.destruction(judged, &spelled, &words[at.min(words.len())..]);
        let rest = Rest { name: &name, words: &words, at, depth, place };
        self.started_inside(command, rest, all);
        match &entry.arguments {
            Arguments::Code(code) => self.code(code, command, &given, entry, rest, all),
            Arguments::List { list, only_with } => {
                if entry.kind == Kind::Runs {
                    return self.starts(list, command, &given, rest, all);
                }
                let judged = &mut all[place];
                self.arguments(judged, &given, entry, list);
                let with = |name: &&str| {
                    let name =
                        name.strip_prefix('_').map_or_else(|| (*name).to_owned(), |name| format!("-{name}"));
                    given.has(&[&name]) || given.arguments.iter().any(|word| word.literal() == Some(&name))
                };
                if !only_with.is_empty() && !only_with.iter().any(with) {
                    unsure(judged, "it does more than read when it is used like this", false);
                }
                let searches = match path.first().map(String::as_str) {
                    Some("rg" | "ag") => true,
                    Some("grep" | "egrep" | "fgrep" | "ggrep") => given.has(&["-r", "-R", "--recursive"]),
                    _ => false,
                };
                if searches
                    && judged.files.iter().all(|file| file.via == Via::Option)
                    && !command.place.reads_pipe
                {
                    // Without a folder they search the one they are in.
                    judged.files.extend(self.file(&Word::text("."), &judged.cwds, false, Via::Argument));
                }
                if searches_for_keys(&given, &path) {
                    judged.files.iter_mut().for_each(|file| file.finds_keys = true);
                }
                self.settle(judged, entry, &path);
                let lists_files = match path.first().map(String::as_str) {
                    Some("fd" | "fdfind") => true,
                    Some("rg") => given.has(&["--files"]),
                    _ => false,
                };
                if lists_files {
                    self.only_names(judged, command);
                }
                if matches!(&*name, "fd" | "fdfind") {
                    self.started_by_fd(command, entry, rest, all);
                }
            }
        }
    }

    /// `fd x -X rm` starts a command as `find x -exec rm {} +` does.
    fn started_by_fd(&self, command: &CommandFacts, entry: &Command, rest: Rest<'_>, all: &mut Vec<Judged>) {
        const MARKS: [&str; 5] = ["{}", "{/}", "{//}", "{.}", "{/.}"];
        // `-X rm`, `-HXrm`, `--exec=rm`: what stands in the same word.
        let starts = |word: &Word| -> Option<Option<Word>> {
            let text = word.start();
            let joined = |from: usize| Some(word.after(from)).filter(|word| !word.parts.is_empty());
            if let Some(name) =
                ["--exec-batch", "--exec"].iter().find(|name| text.split('=').next() == Some(name))
            {
                return Some(joined(name.len() + 1));
            }
            let letters = text.strip_prefix('-').filter(|letters| !letters.starts_with('-'))?;
            let takes_value =
                |letter: char| entry.short(letter).is_some_and(|flag| flag.takes != Takes::Nothing);
            let (at, letter) = letters.char_indices().find(|(_, letter)| takes_value(*letter))?;
            matches!(letter, 'x' | 'X').then(|| joined(at + 2))
        };
        let own = &rest.words[rest.at.min(rest.words.len())..];
        let own = own.split(|word| word.literal() == Some("--")).next().unwrap_or_default();
        let found = Unknown { shown: "{}".into(), splits: true, ..Unknown::default() };
        let listed = self.listing(&all[rest.place], &[rest.name.to_owned()]);
        let found = Part::Unknown(Unknown { listed, ..found });
        let (mut from, mut before) = (0, None);
        while let Some((at, joined)) = (from..own.len()).find_map(|at| Some((at, starts(&own[at])?))) {
            let words = own[at + 1..].split(|word| word.literal() == Some(";")).next().unwrap_or_default();
            from = at + 1 + words.len();
            let words: Vec<Word> = joined.into_iter().chain(words.iter().cloned()).collect();
            let has_mark = words.iter().any(|word| MARKS.iter().any(|mark| word.shown().contains(mark)));
            let filled = words
                .into_iter()
                .map(|word| MARKS.iter().fold(word, |word, mark| replace(&word, mark, &found)));
            let mut words: Vec<Word> = rest.words[..=rest.at + at].iter().cloned().chain(filled).collect();
            words.extend((!has_mark).then(|| Word { parts: vec![found.clone()] }));
            let first = all.len();
            self.inner(command, &words, rest.at + at + 1, Vec::new(), rest, all);
            many_times(&mut all[first..]);
            let before = *before.get_or_insert(rest.at + at);
            if let Some((why, _)) = self.lists_everything(&rest.words[..before], &all[rest.place].cwds) {
                takes_it_all(&mut all[first..], |unknown| is_filled(unknown) || is_given(unknown), &why);
            }
        }
    }

    /// What starts among the words of another command: the value of an option such as `--pre`, and what stands behind
    /// `flock file`. When that is a program from the table it is judged like any other, so that a rule counts for it.
    fn started_inside(&self, command: &CommandFacts, rest: Rest<'_>, all: &mut Vec<Judged>) {
        const WITH_OPTIONS: [&str; 12] =
            ["git", "rg", "ag", "sort", "gsort", "rsync", "ssh", "mosh", "scp", "sftp", "npm", "wget"];
        const IN_FRONT: [&str; 10] = [
            "su", "chroot", "nsenter", "unshare", "runuser", "setarch", "script", "flock", "parallel", "entr",
        ];
        const OF_TAR: [&str; 4] = ["-I", "--use-compress-program", "--to-command", "--checkpoint-action"];
        let is_known = |text: &str| {
            let program = text.split_whitespace().next().and_then(program_name);
            program.is_some_and(|name| table().command(&name).is_some())
        };
        // `pwsh -c …` in one word. When each of them is a word of its own, `look_behind` finds it.
        let is_for_windows = |text: &str| {
            let mut words = text.split_whitespace();
            let language = words.next().and_then(program_name).and_then(|name| behind::language(&name));
            language.is_some() && words.next().is_some()
        };
        let own = &rest.words[rest.at.min(rest.words.len())..];
        let mut values = std::mem::take(&mut all[rest.place].starts);
        values.retain(|_| WITH_OPTIONS.contains(&rest.name));
        if matches!(rest.name, "tar" | "gtar" | "bsdtar") {
            for (word, next) in own.iter().zip(own.iter().skip(1).map(Some).chain([None])) {
                let (name, joined) = word.start().split_once('=').unwrap_or((word.start(), ""));
                if OF_TAR.contains(&name) {
                    values.push(if joined.is_empty() {
                        next.cloned().unwrap_or_default()
                    } else {
                        Word::text(joined)
                    });
                }
            }
        }
        for value in values.iter().filter_map(Word::literal) {
            // `-c core.pager=less`, `-o ProxyCommand=…`, `exec=…`
            let named = value.split_once('=').filter(|(name, _)| !name.contains([' ', '/']));
            let text = named.map_or(value, |(_, text)| text).trim_start_matches('!');
            if is_known(text) || is_for_windows(text) {
                self.script(Some(text.to_owned()), Dialect::Sh, rest, all);
            }
        }
        if IN_FRONT.contains(&rest.name) {
            // Besides the first word that is known, and never in its place: that one can be what removes everything.
            for text in own.iter().filter_map(Word::literal).filter(|text| is_for_windows(text)) {
                self.script(Some(text.to_owned()), Dialect::Sh, rest, all);
            }
            let starts =
                |word: &Word| word.literal().is_some_and(|text| !text.starts_with('-') && is_known(text));
            let Some(at) = own.iter().position(starts) else { return };
            match own[at].literal().filter(|text| text.contains(char::is_whitespace)) {
                Some(code) => self.script(Some(code.to_owned()), Dialect::Sh, rest, all),
                None => self.inner(command, rest.words, rest.at + at, Vec::new(), rest, all),
            }
        }
    }

    /// It looks for files by name. Where the names go only to a person or through a filter, that is all
    /// anybody learns. A command that gets them could open the files.
    fn only_names(&self, judged: &mut Judged, command: &CommandFacts) {
        const FILTERS: [&str; 9] = ["head", "tail", "wc", "sort", "uniq", "grep", "egrep", "cut", "nl"];
        if judged.effect != Effect::Harmless || command.place.substitution || judged.outer.is_some() {
            return;
        }
        let mut last = command;
        while last.place.feeds_pipe {
            let next =
                self.facts.iter().find(|fact| fact.pipe == command.pipe && fact.stage == last.stage + 1);
            let Some(next) = next.filter(|next| {
                let name = next.words.first().and_then(Word::literal);
                name.is_some_and(|name| FILTERS.contains(&name)) && !next.place.repeated
            }) else {
                return;
            };
            let mut filter = Vec::new();
            self.whole(next, &mut filter);
            if !filter.iter().all(|part| part.effect == Effect::Harmless && part.files.is_empty()) {
                return;
            }
            last = next;
        }
        judged.files.iter_mut().for_each(|file| file.only_names = !file.writes);
    }

    /// What options mean for every command.
    fn common(&self, judged: &mut Judged, given: &Given, entry: &Command) {
        if let Some(option) = &given.starts {
            judged.starts.extend(given.started.iter().cloned());
            unsure(judged, format!("it starts another program through `{option}`"), true);
        }
        if let Some(strange) = &given.strange
            && !matches!(entry.kind, Kind::Other | Kind::Network | Kind::Any)
        {
            unsure(judged, strange.clone(), false);
        }
        if let Some(hidden) = &given.hidden
            && !matches!(entry.kind, Kind::Mild | Kind::Any)
        {
            unsure(judged, hidden.clone(), false);
            judged.hidden.get_or_insert_with(|| hidden.clone());
        }
        if let Some(folder) = &given.folder {
            // Git reads there. Others run what that project says.
            let via = if judged.words[0].literal() == Some("git") { Via::Argument } else { Via::Option };
            let files = self.file(folder, &judged.cwds, false, via);
            judged.files.extend(files.into_iter().map(|file| FileUse { names: true, ..file }));
            judged.cwds = match (folder.literal(), &judged.cwds.0) {
                (Some(text), Some(cwds)) => Cwds(cwds.iter().map(|cwd| paths::join(cwd, text)).collect()),
                _ => Cwds(None),
            };
        }
        for word in &given.reads {
            judged.files.extend(self.file(word, &judged.cwds, false, Via::Option));
        }
        for word in &given.writes {
            judged.files.extend(self.file(word, &judged.cwds, true, Via::Option));
        }
    }

    /// `npm run x --script-shell=…`: npm reads its own options anywhere before `--`.
    fn starts_later(&self, judged: &mut Judged, name: &str, words: &[Word]) {
        let Some(entry) = table().command(name).filter(|_| matches!(name, "npm" | "pnpm" | "yarn" | "bun"))
        else {
            return;
        };
        let count = words.iter().take_while(|word| word.literal() != Some("--")).count();
        for (index, word) in words[..count].iter().enumerate() {
            let option = word.start().split('=').next().unwrap_or_default();
            let Some(flag) = entry.long(option).filter(|_| option.starts_with("--")) else { continue };
            if flag.starts {
                unsure(judged, format!("it starts another program through `{option}`"), true);
            }
            if flag.takes == Takes::One(What::Folder) {
                let joined = word.start().contains('=').then(|| word.after(option.len() + 1));
                let value = joined.or_else(|| words.get(index + 1).cloned()).unwrap_or_default();
                let files = self.file(&value, &judged.cwds, false, Via::Option);
                judged.files.extend(files.into_iter().map(|file| FileUse { names: true, ..file }));
            }
        }
    }

    /// Shares out the arguments the way the table says.
    fn arguments(&self, judged: &mut Judged, given: &Given, entry: &Command, list: &[Argument]) {
        let list: Vec<&Argument> = list.iter().filter(|argument| !given.has(&argument.unless)).collect();
        let many = list.iter().position(|argument| argument.times == Times::Any);
        let count = given.arguments.len();
        let after = many.map_or(0, |many| list.len() - many - 1);
        for (index, word) in given.arguments.iter().enumerate() {
            let argument = match many {
                Some(many) if index >= many => {
                    let from_end = count - index;
                    if from_end <= after { list.get(list.len() - from_end) } else { list.get(many) }
                }
                _ => list.get(index),
            };
            let Some(argument) = argument else {
                if entry.kind != Kind::Any {
                    unsure(
                        judged,
                        format!("it gets `{}`, and what it does with that isn't known", word.shown()),
                        false,
                    );
                }
                continue;
            };
            let writes = given.writes_arguments;
            match argument.what {
                What::Text | What::Command | What::Folder | What::Data | What::Form => {}
                What::From | What::To if is_on_another(word) => judged.network = true,
                What::Number => {
                    if word.shown().contains(['/', '~']) {
                        judged.files.extend(self.file(word, &judged.cwds, false, Via::Argument));
                    }
                }
                What::Read | What::From => {
                    judged.files.extend(self.file(word, &judged.cwds, writes, Via::Argument))
                }
                What::Write | What::To => {
                    judged.files.extend(self.file(word, &judged.cwds, true, Via::Argument))
                }
                What::Revision => self.revision(judged, word),
            }
        }
    }

    /// Git takes a path where a revision can stand, and `HEAD:path` for a file in a commit.
    fn revision(&self, judged: &mut Judged, word: &Word) {
        // In `$(git rev-parse HEAD):a.txt` nobody knows the commit, and the file all the same.
        let text = word.shown_as("\0");
        let behind = text.rsplit_once(':').map(|(_, path)| path).filter(|path| !path.contains('\0'));
        let text = match (word.literal(), behind) {
            (Some(text), _) => text,
            (None, Some(_)) => &text[text.rfind('\0').unwrap_or_default() + 1..],
            (None, None) => return,
        };
        if text.starts_with(['/', '~']) || text == ".." || text.starts_with("../") || text.contains("/../") {
            judged.files.extend(self.file(word, &judged.cwds, false, Via::Argument));
            return;
        }
        let path = text.rsplit(':').next().unwrap_or(text);
        if path.is_empty() {
            return;
        }
        let mut perhaps = self.file(&Word::text(path), &judged.cwds, false, Via::Perhaps);
        if text.contains(':') {
            // From the top of the repository, not from here.
            let tops: Vec<PathBuf> =
                judged.cwds.0.iter().flatten().filter_map(|cwd| paths::repository(cwd)).collect();
            perhaps.extend(self.file(&Word::text(path), &Cwds(Some(tops)), false, Via::Perhaps));
        }
        judged.files.extend(perhaps);
    }

    fn git(&self, judged: &mut Judged, arguments: &[Word], takes_addresses: bool) {
        // `ext::sh -c …` is an address whose program Git starts.
        if takes_addresses && arguments.iter().any(|word| word.start().contains("::")) {
            unsure(judged, "it starts another program through an address with `::`", true);
        }
        let bare = judged.cwds.0.iter().flatten().any(|cwd| paths::holds_bare_repository(cwd));
        judged.takes_another_repository |= bare;
        if bare {
            unsure(
                judged,
                "it runs in a repository without a `.git` folder, whose settings can start programs",
                true,
            );
        }
    }

    /// The files that Git puts in the place of others, or takes away: `git checkout HEAD~1 -- a.txt`. A rule that refuses
    /// to change one counts. Nothing else does, because what is lost has a question of its own.
    fn brought_back(&self, judged: &mut Judged, path: &[String], own: &[Word], given: &Given) {
        let behind = own.iter().position(|word| word.literal() == Some("--")).map(|at| &own[at + 1..]);
        let named = match path.get(1).map(String::as_str) {
            Some("checkout") => match (behind, &*given.arguments) {
                (Some(behind), _) => behind,
                (None, _) if given.has(&["-b", "-B", "--orphan"]) => &[],
                // One word is a branch, when there is one of that name.
                (None, [one]) if self.is_branch(one, &judged.cwds) => &[],
                (None, [one]) => std::slice::from_ref(one),
                // Behind the first word only files can stand, and that one is mostly a commit.
                (None, [first, files @ ..]) if self.is_branch(first, &judged.cwds) => files,
                (None, all) => all,
            },
            Some("stash") if path.get(2).is_some_and(|word| word == "push") => {
                behind.unwrap_or(&given.arguments)
            }
            Some("restore") if given.has(&["--staged", "-S"]) && !given.has(&["--worktree", "-W"]) => &[],
            Some("rm") if given.has(&["--cached"]) => &[],
            Some("clean") if given.has(&["-n", "--dry-run"]) => &[],
            Some("restore" | "rm" | "mv" | "clean") => behind.unwrap_or(&given.arguments),
            _ => &[],
        };
        for word in named {
            judged.files.extend(self.file(word, &judged.cwds, true, Via::Perhaps));
        }
    }

    /// Whether the repository has a branch or a tag of this name.
    fn is_branch(&self, word: &Word, cwds: &Cwds) -> bool {
        let Some(name) = word.literal() else { return false };
        cwds.0.iter().flatten().any(|cwd| project::has_branch(cwd, name))
    }

    /// The last word on a command from the table.
    fn settle(&self, judged: &mut Judged, entry: &Command, path: &[String]) {
        for file in &mut judged.files {
            file.names |= entry.names && !file.writes;
            file.is_renewed = judged.renews && file.via == Via::Argument;
            file.partly = path.first().is_some_and(|name| {
                ["grep", "egrep", "fgrep", "ggrep", "zgrep", "rg", "ag", "wc", "cmp", "file"]
                    .contains(&name.as_str())
                    || name.ends_with("sum")
            });
        }
        judged.refused = judged.refused.take().or_else(|| disk(&judged.files));
        match entry.kind {
            Kind::Network => unsure(judged, GOES_ONLINE, false),
            Kind::Other if entry.net && !judged.is_there => {
                unsure(judged, GOES_ONLINE, false);
            }
            Kind::Other => unsure(judged, "it can change files and start other programs", false),
            Kind::Any => {}
            _ => {
                // Where it works is what it reads.
                let away = match &judged.cwds.0 {
                    Some(cwds) => cwds.iter().any(|cwd| !self.places.may_read(&paths::real(cwd))),
                    None => true,
                };
                if away {
                    let place = judged.cwds.0.as_ref().map_or(Where::Unknown, |cwds| {
                        Where::At(cwds.iter().map(|cwd| Spot::new(cwd)).collect())
                    });
                    let shown = match judged.cwds.0.as_deref() {
                        Some([cwd]) => cwd.display().to_string(),
                        _ => "a folder that isn't known before it runs".into(),
                    };
                    judged.files.push(FileUse {
                        shown,
                        place,
                        writes: false,
                        via: Via::Argument,
                        names: true,
                        partly: false,
                        finds_keys: false,
                        veiled: false,
                        is_renewed: false,
                        only_names: false,
                        in_code: false,
                    });
                }
                if judged.effect == Effect::Harmless && judged.files.iter().any(|file| file.writes) {
                    judged.effect = Effect::Writes;
                }
                judged.lists = self.listing(judged, path);
            }
        }
        if judged.effect == Effect::Unsure {
            self.look_for_secrets(judged);
        }
    }

    /// What a command that prints names of files prints.
    fn listing(&self, judged: &Judged, path: &[String]) -> Option<Listing> {
        // Written in another way, they could be other files.
        if has_word(&judged.words, &["-printf", "--format", "--path-separator"]) {
            return None;
        }
        let folders = || self.top_spots(judged).into_iter().map(|spot| spot.real).collect::<Vec<PathBuf>>();
        let any = |secrets: bool| Some(Listing { folders: folders(), secrets, names: Vec::new() });
        let hidden = ["-H", "-u", "-I", "-.", "--hidden", "--no-ignore", "--unrestricted", "-uu", "-uuu"];
        let with_keys = || folders().iter().any(|folder| paths::secret_in(folder).is_some());
        match path.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            ["find" | "gfind"] => {
                let names = finds_only(&judged.words);
                let secrets = names.is_empty()
                    || names.iter().any(|name| paths::may_name_a_secret(&Pattern::read(name)));
                Some(Listing { folders: folders(), secrets, names })
            }
            ["fd" | "fdfind"] => any(has_word(&judged.words, &hidden)),
            ["ls"] => any(with_keys()),
            ["git", "ls-files"] => any(false),
            ["git", "diff"] if has_word(&judged.words, &["--name-only"]) => any(false),
            ["rg"] if has_word(&judged.words, &["-l", "--files", "--files-with-matches"]) => {
                any(has_word(&judged.words, &hidden))
            }
            ["grep" | "egrep" | "fgrep"]
                if has_word(
                    &judged.words,
                    &["-l", "-rl", "-lr", "-ril", "-rli", "-rlE", "-rlF", "--files-with-matches"],
                ) =>
            {
                any(with_keys())
            }
            _ => None,
        }
    }

    /// The folders a command goes through, or the one it is in.
    fn top_spots(&self, judged: &Judged) -> Vec<Spot> {
        let named = judged.files.iter().flat_map(|file| match &file.place {
            Where::At(spots) | Where::Below(spots) => spots.clone(),
            _ => Vec::new(),
        });
        let named: Vec<Spot> = named.collect();
        if !named.is_empty() {
            return named;
        }
        judged.cwds.0.iter().flatten().map(|cwd| Spot::new(cwd)).collect()
    }

    // ---- Commands that start commands

    /// `timeout 5 command …`: the arguments of its own, then the command.
    fn starts(
        &self,
        list: &[Argument],
        command: &CommandFacts,
        given: &Given,
        rest: Rest<'_>,
        all: &mut Vec<Judged>,
    ) {
        let own = list.iter().filter(|argument| argument.what != What::Command).count();
        let from = rest.at + given.first + own;
        self.inner(command, rest.words, from, Vec::new(), rest, all);
    }

    /// Judges the command that starts at `from` in these words.
    fn inner(
        &self,
        command: &CommandFacts,
        words: &[Word],
        from: usize,
        assignments: Vec<(String, Word)>,
        rest: Rest<'_>,
        all: &mut Vec<Judged>,
    ) {
        let Some(inner) = words.get(from..).filter(|inner| !inner.is_empty()) else { return };
        let inside = Inside { outer: Some((rest.place, from)), depth: rest.depth + 1 };
        let mut command = command.clone();
        command.cwds = all[rest.place].cwds.clone();
        self.command(&command, inner.to_vec(), assignments, inside, all);
    }

    /// Judges the text of a script, such as the one after `sh -c`. A program that has a shell run what it gets takes `sh`.
    fn script(&self, text: Option<String>, dialect: Dialect, rest: Rest<'_>, all: &mut Vec<Judged>) {
        let Some(text) = text else {
            return unsure(
                &mut all[rest.place],
                "it runs commands that nobody can know before it runs",
                true,
            );
        };
        let cwds = all[rest.place].cwds.clone();
        if rest.depth >= DEEPEST {
            return unsure(&mut all[rest.place], "it is nested too deeply", true);
        }
        let commands = match parse(&text, dialect).and_then(|tree| facts(tree, cwds, self.places, true)) {
            Ok(commands) => commands,
            Err(why) => {
                return unsure(
                    &mut all[rest.place],
                    format!("it runs commands that can't be checked: {why}"),
                    true,
                );
            }
        };
        let script = all.len();
        let judge = Judge { facts: &commands, folders: RefCell::default(), script, ..*self };
        for command in &commands {
            let first = all.len();
            judge.whole(command, all);
            for judged in &mut all[first..] {
                // The words of the script are inside one word of the outer command.
                judged.outer.get_or_insert((rest.place, usize::MAX));
            }
            if rest.depth + 1 >= DEEPEST {
                unsure(&mut all[rest.place], "it is nested too deeply", true);
            }
        }
    }

    // ---- Languages of their own

    fn code(
        &self,
        code: &str,
        command: &CommandFacts,
        given: &Given,
        entry: &Command,
        rest: Rest<'_>,
        all: &mut Vec<Judged>,
    ) {
        let place = rest.place;
        let judged = &mut all[place];
        let words = &rest.words[rest.at.min(rest.words.len())..];
        let literal = |index: usize| words.get(index).and_then(Word::literal);
        let path = [rest.name.to_owned()];
        match code {
            "print" => {
                if rest.name == "printf" && words.first().is_some_and(|word| word.start().starts_with("-v")) {
                    unsure(judged, "it sets a variable by its name with `-v`", false);
                }
            }
            "command" => match literal(0) {
                Some("-v" | "-V") => {}
                Some("-p") => self.inner(command, rest.words, rest.at + 1, Vec::new(), rest, all),
                Some(option) if option.starts_with('-') => unsure(
                    judged,
                    format!("it has the option `{option}`, and what that does isn't known"),
                    false,
                ),
                _ => self.inner(command, rest.words, rest.at, Vec::new(), rest, all),
            },
            "exec" => match literal(0) {
                Some(option) if option.starts_with('-') => unsure(
                    judged,
                    format!("it has the option `{option}`, and what that does isn't known"),
                    false,
                ),
                _ => self.inner(command, rest.words, rest.at, Vec::new(), rest, all),
            },
            // Its text was read together with the line, when it is known.
            "eval" => {
                if words.iter().any(|word| word.literal().is_none()) {
                    unsure(judged, "it runs commands that nobody can know before it runs", true);
                }
            }
            "trap" => match literal(0) {
                None if words.is_empty() => {}
                Some("-" | "" | "-p" | "-l") => {}
                text => self.script(text.map(str::to_owned), command.dialect, rest, all),
            },
            "names" => {
                let plain = given.arguments.iter().all(|word| word.literal().is_some_and(is_name));
                if !plain {
                    unsure(judged, "it sets variables in a way that can't be followed", true);
                }
                self.sets(judged, given.arguments.iter().filter_map(Word::literal));
            }
            "set" => {
                let known = |word: &Word| {
                    word.literal().is_some_and(|word| match word.strip_prefix(['-', '+']) {
                        Some(letters) => letters.chars().all(|c| "euxvfoCET".contains(c)),
                        None => matches!(
                            word,
                            "errexit"
                                | "nounset"
                                | "pipefail"
                                | "xtrace"
                                | "noglob"
                                | "verbose"
                                | "noclobber"
                                | "errtrace"
                                | "functrace"
                        ),
                    })
                };
                if !words.iter().all(known) && literal(0) != Some("--") {
                    unsure(judged, "it changes how the shell works", true);
                }
            }
            "shopt" => {
                let known = |word: &Word| {
                    matches!(
                        word.literal(),
                        Some("nullglob" | "failglob" | "globstar" | "inherit_errexit" | "lastpipe")
                    )
                };
                if !given.arguments.iter().all(known) {
                    unsure(judged, "it changes how the shell works", true);
                }
            }
            "declare" => {
                let mut names = Vec::new();
                for word in &given.arguments {
                    let name = word.start().split('=').next().unwrap_or_default().trim_end_matches('+');
                    if is_name(name) && (word.start().contains('=') || word.literal().is_some()) {
                        names.push(name);
                    } else {
                        unsure(judged, "it sets variables in a way that can't be followed", true);
                    }
                }
                self.sets(judged, names.into_iter());
            }
            "cd" => {
                if given.arguments.len() > 1 {
                    unsure(judged, "it goes to a folder that can't be followed", false);
                }
                for word in &given.arguments {
                    judged.files.extend(self.file(word, &judged.cwds, false, Via::Argument));
                }
                if given.arguments.is_empty() {
                    let home = self.places.home.iter().map(|home| Spot::new(home)).collect();
                    judged.files.push(FileUse {
                        shown: "the home folder".into(),
                        place: Where::At(home),
                        writes: false,
                        via: Via::Argument,
                        names: true,
                        partly: false,
                        finds_keys: false,
                        veiled: false,
                        is_renewed: false,
                        only_names: false,
                        in_code: false,
                    });
                }
                judged.files.iter_mut().for_each(|file| file.names = true);
            }
            "test" => {
                for (index, word) in words.iter().enumerate() {
                    let looks = matches!(word.literal(), Some("-v" | "-R"))
                        || index == 0 && word.literal().is_none() && words.len() > 2 && may_be_option(word);
                    if looks && !literal(index + 1).is_some_and(is_name) {
                        unsure(judged, "it looks at a variable in a way that can't be followed", true);
                    }
                }
            }
            "pager" => {
                if given.arguments.iter().any(|word| word.start().starts_with('+')) {
                    unsure(judged, "it runs a command through `+`", true);
                }
                for word in &given.arguments {
                    judged.files.extend(self.file(word, &judged.cwds, false, Via::Argument));
                }
                self.settle(judged, entry, &path);
            }
            "node" => {
                // What stands behind the file belongs to the script in it.
                let given = read_options(entry, words, true);
                self.common(judged, &given, entry);
                match words.get(given.first) {
                    Some(file) if given.has(&["-c", "--check"]) => {
                        judged.files.extend(self.file(file, &judged.cwds, false, Via::Argument));
                    }
                    Some(_) => unsure(judged, "it runs a script, which can do anything", false),
                    None if given.has(&["-v", "--version", "-h", "--help", "--v8-options"]) => {}
                    None => unsure(judged, "it runs whatever it is given to read", false),
                }
                self.settle(judged, entry, &path);
            }
            "find" => self.find(command, words, rest, all),
            "sed" => {
                self.sed(judged, given);
                self.settle(judged, entry, &path);
            }
            "awk" => {
                self.first_is_script(judged, given, false, scripts::awk);
                self.settle(judged, entry, &path);
            }
            "jq" => {
                let mut given_words = given.arguments.as_slice();
                if rest.name == "yq"
                    && matches!(
                        given_words.first().and_then(Word::literal),
                        Some("e" | "eval" | "ea" | "eval-all")
                    )
                {
                    given_words = &given_words[1..];
                }
                let from_file = given.has(&["-f", "--from-file"]);
                let files = if from_file { given_words } else { given_words.get(1..).unwrap_or_default() };
                if !from_file && let Some(script) = given_words.first() {
                    self.check_script(judged, script, scripts::jq);
                }
                if !given.has(&["--args", "--jsonargs"]) {
                    for word in files {
                        judged.files.extend(self.file(
                            word,
                            &judged.cwds,
                            given.writes_arguments,
                            Via::Argument,
                        ));
                    }
                }
                self.settle(judged, entry, &path);
            }
            "date" => {
                let sets = given.arguments.iter().any(|word| !word.start().starts_with('+'));
                if sets && !given.has(&["-j"]) {
                    unsure(judged, "it can set the clock", false);
                }
                self.settle(judged, entry, &path);
            }
            "tar" => self.tar(judged, words, entry),
            "copy" => {
                let into_folder = given.has(&["-t", "--target-directory"]);
                let last = given.arguments.len().saturating_sub(1);
                for (index, word) in given.arguments.iter().enumerate() {
                    let writes = index == last && !into_folder;
                    judged.files.extend(self.file(word, &judged.cwds, writes, Via::Argument));
                }
                self.settle(judged, entry, &path);
            }
            "git-list" => {
                let lists =
                    ["-l", "--list", "--contains", "--no-contains", "--merged", "--no-merged", "--points-at"];
                if !given.arguments.is_empty() && !given.has(&lists) {
                    unsure(judged, "it makes, moves or changes a branch or a tag", false);
                }
                self.settle(judged, entry, &path);
            }
            "git-config" => {
                let reads = given.has(&[
                    "-l",
                    "--list",
                    "--get",
                    "--get-all",
                    "--get-regexp",
                    "--get-urlmatch",
                    "--get-colorbool",
                ]);
                let changes = given.has(&["--unset", "--unset-all", "--add", "--replace-all"]);
                if changes || !reads && given.arguments.len() != 1 {
                    unsure(judged, "it changes settings of Git, and those can start programs", true);
                }
                self.settle(judged, entry, &path);
            }
            "env" => self.env(command, words, rest, all),
            "xargs" => self.xargs(command, given, rest, all),
            "watch" => {
                let from = rest.at + given.first;
                if given.has(&["-x", "--exec"]) {
                    return self.inner(command, rest.words, from, Vec::new(), rest, all);
                }
                let text: Option<Vec<&str>> =
                    rest.words[from.min(rest.words.len())..].iter().map(Word::literal).collect();
                self.script(text.map(|text| text.join(" ")), Dialect::Sh, rest, all);
            }
            "submodule" => {
                let from = rest.at + given.first;
                let text: Option<Vec<&str>> =
                    rest.words[from.min(rest.words.len())..].iter().map(Word::literal).collect();
                self.script(text.map(|text| text.join(" ")), Dialect::Sh, rest, all);
            }
            "sudo" => {
                judged.outside = true;
                judged.network = true;
                unsure(judged, "it runs with the rights of another user", false);
                let mut from = rest.at + given.first;
                let mut assignments = Vec::new();
                while let Some(assignment) = rest.words.get(from).and_then(assignment) {
                    assignments.push(assignment);
                    from += 1;
                }
                self.inner(command, rest.words, from, assignments, rest, all);
            }
            "sh" => self.shell(command, words, rest, all),
            "cargo" => {
                let linker = |word: &Word| word.shown().contains("linker") || word.shown().contains("runner");
                if given.arguments.iter().any(linker) {
                    unsure(judged, "it names the program that links the result", true);
                }
                self.settle(
                    judged,
                    entry,
                    &[rest.name.to_owned(), literal_or_dots(rest.words.get(rest.at.saturating_sub(1)))],
                );
            }
            "dd" => {
                for word in words {
                    let (key, value) = match word.start().split_once('=') {
                        Some((key, _)) => (key.to_owned(), word.after(key.len() + 1)),
                        None => continue,
                    };
                    if key == "of" || key == "if" {
                        judged.files.extend(self.file(&value, &judged.cwds, key == "of", Via::Argument));
                    }
                }
                self.settle(judged, entry, &path);
            }
            _ => unsure(judged, NOT_KNOWN, false),
        }
    }

    fn sets<'n>(&self, judged: &mut Judged, names: impl Iterator<Item = &'n str>) {
        for name in names {
            if table().is_decisive(name) {
                unsure(judged, format!("it sets `{name}`, which can change what programs run"), true);
            }
        }
    }

    fn check_script(&self, judged: &mut Judged, script: &Word, check: fn(&str) -> Result<(), String>) {
        let mut text = String::new();
        for part in &script.parts {
            match part {
                Part::Text(part) => text.push_str(part),
                // A number can stand for any other.
                Part::Unknown(unknown) if unknown.number => text.push('1'),
                _ => return unsure(judged, not_known(script), true),
            }
        }
        if let Err(why) = check(&text) {
            unsure(judged, why, true);
        }
    }

    fn first_is_script(
        &self,
        judged: &mut Judged,
        given: &Given,
        elsewhere: bool,
        check: fn(&str) -> Result<(), String>,
    ) {
        let files =
            if elsewhere { &given.arguments[..] } else { given.arguments.get(1..).unwrap_or_default() };
        if !elsewhere && let Some(script) = given.arguments.first() {
            self.check_script(judged, script, check);
        }
        for word in files {
            // `name=value` sets a variable of the script.
            if word.start().split_once('=').is_some_and(|(name, _)| is_name(name)) {
                continue;
            }
            judged.files.extend(self.file(word, &judged.cwds, given.writes_arguments, Via::Argument));
        }
    }

    fn sed(&self, judged: &mut Judged, given: &Given) {
        let in_place = given.has(&["-i", "-I", "--in-place"]);
        let given_scripts: Vec<&Word> = given
            .options
            .iter()
            .filter(|(option, _)| option == "-e" || option == "--expression")
            .filter_map(|(_, value)| value.as_ref())
            .collect();
        let mut arguments = given.arguments.iter();
        if given_scripts.is_empty() {
            // On a Mac `-i` takes the next word as the ending of a copy, often an empty one.
            let mut script = arguments.next();
            if in_place && script.and_then(Word::literal) == Some("") {
                script = arguments.next();
            }
            if let Some(script) = script {
                self.check_script(judged, script, scripts::sed);
            }
        } else {
            let mut joined = Word::default();
            for (index, script) in given_scripts.iter().enumerate() {
                if index > 0 {
                    joined.parts.push(Part::Text("\n".into()));
                }
                joined.parts.extend(script.parts.iter().cloned());
            }
            self.check_script(judged, &joined, scripts::sed);
        }
        for word in arguments {
            if in_place && word.literal() == Some("") {
                continue;
            }
            judged.files.extend(self.file(word, &judged.cwds, in_place, Via::Argument));
        }
        if in_place && !judged.files.iter().any(|file| file.writes) {
            unsure(judged, "it changes files that nobody can know before it runs", false);
        }
    }

    fn tar(&self, judged: &mut Judged, words: &[Word], entry: &Command) {
        let mut lists = false;
        let mut wants_file = false;
        if words.iter().any(|word| word.shown().contains(':')) {
            unsure(judged, "it opens an archive on another computer, as the `:` says", true);
        }
        for (index, word) in words.iter().enumerate() {
            if std::mem::take(&mut wants_file) {
                judged.files.extend(self.file(word, &judged.cwds, false, Via::Option));
                continue;
            }
            let Some(text) = word.literal() else {
                unsure(judged, not_known(word), true);
                continue;
            };
            if text == "--list" {
                lists = true;
            } else if let Some(file) = text.strip_prefix("--file=") {
                judged.files.extend(self.file(&Word::text(file), &judged.cwds, false, Via::Option));
            } else if index == 0 && !text.starts_with("--")
                || text.starts_with('-') && !text.starts_with("--")
            {
                let letters = text.trim_start_matches('-');
                if !letters.chars().all(|c| "tvfzjJ".contains(c)) {
                    unsure(
                        judged,
                        format!("it does more than list what is in an archive, as `{text}` says"),
                        false,
                    );
                }
                lists |= letters.contains('t');
                wants_file = letters.ends_with('f');
                if letters.contains('f') && !wants_file {
                    unsure(
                        judged,
                        format!("it has the option `{text}`, and what that does isn't known"),
                        false,
                    );
                }
            } else if text.starts_with("--") && !matches!(text, "--verbose" | "--gzip" | "--auto-compress") {
                unsure(judged, format!("it has the option `{text}`, and what that does isn't known"), false);
            }
        }
        if !lists {
            unsure(judged, "it does more than list what is in an archive", false);
        }
        self.settle(judged, entry, &["tar".to_owned()]);
    }

    fn env(&self, command: &CommandFacts, words: &[Word], rest: Rest<'_>, all: &mut Vec<Judged>) {
        let judged = &mut all[rest.place];
        let mut at = 0;
        let mut assignments = Vec::new();
        while let Some(word) = words.get(at) {
            match word.literal() {
                Some("-i" | "-" | "-0" | "-v" | "--ignore-environment" | "--null" | "--debug") => at += 1,
                Some("-u" | "--unset") => at += 2,
                Some(text) if text.starts_with("--unset=") => at += 1,
                Some("--") => at += 1,
                _ if word.start().starts_with('-') => {
                    unsure(
                        judged,
                        format!("it has the option `{}`, and what that does isn't known", word.shown()),
                        true,
                    );
                    return;
                }
                _ => match assignment(word) {
                    Some(assignment) => {
                        assignments.push(assignment);
                        at += 1;
                    }
                    None => break,
                },
            }
        }
        self.inner(command, rest.words, rest.at + at, assignments, rest, all);
    }

    fn xargs(&self, command: &CommandFacts, given: &Given, rest: Rest<'_>, all: &mut Vec<Judged>) {
        let from = rest.at + given.first;
        let inside = given.value(&["-a", "--arg-file"]).is_none()
            && command.input.is_some_and(|source| self.prints_files(source));
        let handed = match command.input.filter(|_| given.value(&["-a", "--arg-file"]).is_none()) {
            Some(source) => self.handed_over(source, inside),
            None => Handed::Unknown,
        };
        let filled = Part::Unknown(Unknown {
            shown: READ_BY_XARGS.into(),
            splits: !inside,
            listed: command.input.filter(|_| inside).and_then(|source| self.printed_files(source)),
            handed_over: !matches!(handed, Handed::Some),
            ..Unknown::default()
        });
        let mark = match given.value(&["-I", "-J"]) {
            Some(mark) => mark.literal().map(str::to_owned),
            None if given.has(&["-i", "--replace"]) => Some("{}".into()),
            None => None,
        };
        let mut words = rest.words.to_vec();
        match mark.filter(|mark| !mark.is_empty()) {
            Some(mark) => {
                for word in words.iter_mut().skip(from) {
                    *word = replace(word, &mark, &filled);
                }
            }
            None => words.push(Word { parts: vec![filled] }),
        }
        if words.len() > from + 1 || given.first < rest.words.len() - rest.at.min(rest.words.len()) {
            let first = all.len();
            self.inner(command, &words, from, Vec::new(), rest, all);
            many_times(&mut all[first..]);
            // A script that it starts gets them as `$0` and `$1`.
            let is_read = |unknown: &Unknown| unknown.shown == READ_BY_XARGS || is_given(unknown);
            match handed {
                Handed::All(why) => takes_it_all(&mut all[first..], is_read, &why),
                Handed::Unknown => {
                    let gets_it =
                        |judged: &&mut Judged| judged.always.is_some() && removes_one(judged, is_given);
                    all[first..].iter_mut().filter(gets_it).for_each(|judged| judged.critical = true);
                }
                Handed::Some => {}
            }
        }
    }

    fn find(&self, command: &CommandFacts, words: &[Word], rest: Rest<'_>, all: &mut Vec<Judged>) {
        let judged = &mut all[rest.place];
        let mut at = 0;
        while matches!(
            words.get(at).and_then(Word::literal),
            Some("-H" | "-L" | "-P" | "-E" | "-X" | "-d" | "-s" | "-x")
        ) {
            at += 1;
        }
        let mut roots = Vec::new();
        while let Some(word) = words.get(at) {
            if word.start().starts_with('-') || matches!(word.literal(), Some("(" | "!" | ")" | ",")) {
                break;
            }
            if may_be_option(word) {
                unsure(judged, not_known(word), true);
            }
            roots.push(word.clone());
            at += 1;
        }
        if roots.is_empty() {
            roots.push(Word::text("."));
        }
        for root in &roots {
            judged.files.extend(self.file(root, &judged.cwds, false, Via::Argument));
        }
        let in_project = judged.files.iter().all(|file| self.is_in_project(file));
        let mut started = Vec::new();
        while let Some(word) = words.get(at) {
            at += 1;
            let Some(text) = word.literal() else {
                unsure(judged, not_known(word), true);
                continue;
            };
            match text {
                "(" | ")" | "!" | "," | "-not" | "-o" | "-or" | "-a" | "-and" | "-print" | "-print0"
                | "-ls" | "-prune" | "-empty" | "-follow" | "-xdev" | "-mount" | "-depth" | "-daystart"
                | "-true" | "-false" | "-quit" | "-executable" | "-readable" | "-writable" | "-nouser"
                | "-nogroup" | "-noleaf" | "-nowarn" | "-warn" => {}
                _ if has_value(text) => {
                    if words.get(at).is_some_and(|value| {
                        value.unknown().is_some_and(|unknown| unknown.splits && !unknown.number)
                    }) {
                        unsure(judged, not_known(&words[at]), true);
                    }
                    at += 1;
                }
                "-exec" | "-execdir" | "-ok" | "-okdir" => {
                    let from = at;
                    at = end_of_command(words, at);
                    started.push(from..at.min(words.len()));
                    at += 1;
                }
                "-delete" => unsure(judged, "it deletes every file it finds", false),
                _ => unsure(
                    judged,
                    format!("it has the option `{text}`, and what that does isn't known"),
                    false,
                ),
            }
        }
        // `~/*` is the home folder, and no list of what is in it now.
        let (as_written, cwds) = (judged.words[1..].to_vec(), judged.cwds.clone());
        let comes_to_all = |tests: &[Word]| {
            let limits = |needs_name| narrows(tests, false, needs_name) && !self.names_critical(tests, &cwds);
            self.finds_everything(&as_written, &cwds, limits)
        };
        // What stands behind it says nothing about what it deletes.
        if let Some(place) = words.iter().position(|word| word.literal() == Some("-delete")) {
            judged.destroys = Some("it deletes every file it finds".into());
            // A rule that refuses to change what lies there refuses this.
            for root in roots_of(&as_written) {
                judged.files.extend(self.file(&root, &cwds, true, Via::Perhaps));
            }
            let unknown = || roots.iter().find_map(|root| self.takes_everything(root, &cwds));
            let tests = &words[..place];
            judged.always =
                comes_to_all(tests).or_else(|| unknown().filter(|_| !narrows(tests, false, false)));
            judged.critical = judged.always.is_some();
        }
        self.settle(judged, table().command("find").unwrap_or_else(|| unreachable!()), &["find".to_owned()]);
        if started.is_empty() {
            self.only_names(judged, command);
        }
        let found = Part::Unknown(Unknown {
            shown: "{}".into(),
            splits: !in_project,
            listed: all[rest.place].lists.clone().filter(|_| in_project),
            ..Unknown::default()
        });
        for range in started {
            let inner: Vec<Word> =
                words[range.clone()].iter().map(|word| replace(word, "{}", &found)).collect();
            let tests = words;
            let mut words = rest.words[..rest.at + range.start].to_vec();
            words.extend(inner);
            let first = all.len();
            self.inner(command, &words, rest.at + range.start, Vec::new(), rest, all);
            // `-execdir` starts it in the folder of each file, where Git can find another repository.
            if tests[range.start - 1].literal().is_some_and(|test| test.ends_with("dir")) {
                all[first..].iter_mut().for_each(|part| part.cwds = Cwds(None));
            }
            many_times(&mut all[first..]);
            if let Some(why) = comes_to_all(&tests[..range.start - 1]) {
                // A script that it starts gets the file as `$1`.
                let is_found = |unknown: &Unknown| unknown.shown == "{}" || is_given(unknown);
                takes_it_all(&mut all[first..], is_found, &why);
            }
        }
    }

    fn shell(&self, command: &CommandFacts, words: &[Word], rest: Rest<'_>, all: &mut Vec<Judged>) {
        let judged = &mut all[rest.place];
        let mut at = 0;
        let mut runs_text = false;
        let mut only_checks = false;
        while let Some(text) = words.get(at).and_then(Word::literal) {
            if matches!(text, "--version" | "--help") && words.len() == 1 {
                return;
            }
            if matches!(text, "--noprofile" | "--norc" | "--posix" | "--login") {
                at += 1;
                continue;
            }
            let Some(letters) = text.strip_prefix('-').filter(|letters| !letters.is_empty()) else { break };
            at += 1;
            if letters == "o" || letters.ends_with('o') && letters.chars().all(|c| "euxo".contains(c)) {
                if words.get(at).and_then(Word::literal) != Some("pipefail") {
                    unsure(judged, "it changes how the shell works", true);
                }
                at += 1;
                continue;
            }
            if !letters.chars().all(|c| "ceuxlnf".contains(c)) {
                return unsure(
                    judged,
                    format!("it has the option `{text}`, and what that does isn't known"),
                    true,
                );
            }
            runs_text |= letters.contains('c');
            only_checks |= letters.contains('n');
        }
        if runs_text {
            let Some(text) = words.get(at) else { return };
            if rest.name == "fish" {
                return unsure(judged, "commands for Fish can't be checked", true);
            }
            if let Some(removal) = self.removal_of_filled(text, Dialect::of(rest.name), &judged.cwds) {
                judged.removes_filled = true;
                (judged.destroys, judged.always) = (removal.destroys, removal.always);
            }
            return self.script(text.literal().map(str::to_owned), Dialect::of(rest.name), rest, all);
        }
        match words.get(at) {
            Some(file) if only_checks => {
                judged.files.extend(self.file(file, &judged.cwds, false, Via::Argument))
            }
            Some(file) => {
                let why = format!("it runs the script {}, which can do anything", file.shown());
                unsure(judged, why, may_be_option(file));
                self.look_for_secrets(judged);
            }
            None if command.place.reads_pipe || !command.redirects.is_empty() => {
                unsure(judged, "it runs whatever it is given to read", true);
            }
            None => unsure(judged, "it waits for commands", false),
        }
    }

    /// `xargs -I{} sh -c 'rm -rf "{}"'`: nobody knows the code before it runs, and yet that it removes what comes in the
    /// place of `{}`. The command that does.
    fn removal_of_filled(&self, text: &Word, dialect: Dialect, cwds: &Cwds) -> Option<Judged> {
        /// A name like any other for the shell.
        const IN_ITS_PLACE: &str = "_what_is_filled_in_";
        let mut code = String::new();
        let mut filled = None;
        for part in &text.parts {
            match part {
                Part::Text(text) => code.push_str(text),
                Part::Unknown(unknown) if is_filled(unknown) => {
                    code.push_str(IN_ITS_PLACE);
                    filled = Some(part);
                }
                _ => return None,
            }
        }
        let filled = filled?;
        let mut commands =
            parse(&code, dialect).and_then(|tree| facts(tree, cwds.clone(), self.places, true)).ok()?;
        for word in commands.iter_mut().flat_map(|command| &mut command.words) {
            *word = replace(word, IN_ITS_PLACE, filled);
        }
        let judge = Judge { facts: &commands, folders: RefCell::default(), ..*self };
        let mut all = Vec::new();
        commands.iter().for_each(|command| judge.whole(command, &mut all));
        all.into_iter().find(|judged| removes_one(judged, is_filled))
    }

    // ---- Files

    /// Any word of an unknown command can be a file, or name one: a refusal must see it. So can the code that a
    /// language gets.
    fn look_for_secrets(&self, judged: &mut Judged) {
        let code = code::given_to_a_language(&judged.words);
        let inputs = if code.is_some() { &*judged.inputs } else { &[] };
        let code = code.unwrap_or(judged.words.len());
        for name in code::files_with_keys(&judged.words[code..], inputs) {
            // `event.key` is mostly no file. When there is one, it is.
            let is_there = || judged.cwds.0.iter().flatten().any(|cwd| paths::exists(&cwd.join(&name)));
            if name.contains('/') || !name.ends_with(".key") || is_there() {
                let named = self.file(&Word::text(&*name), &judged.cwds, false, Via::Perhaps);
                let closed = self.closed_at_home(&name);
                judged.files.extend(named.into_iter().map(|file| {
                    let place = closed.clone().map_or(file.place, |spot| Where::At(vec![spot]));
                    FileUse { in_code: true, place, ..file }
                }));
            }
        }
        // A program is a file, too, and mostly nobody asks where it lies.
        let program = judged.words.first().cloned().unwrap_or_default();
        let lies_away = |file: &FileUse| matches!(&file.place, Where::At(spots) if !spots.iter().all(|spot| may_look(&spot.real)));
        let files = self.file(&program, &judged.cwds, false, Via::Perhaps);
        judged
            .files
            .extend(files.into_iter().filter(|_| program.start().contains(['/', '\\'])).filter(lies_away));
        for (at, word) in judged.words.clone().iter().enumerate().skip(1) {
            let value = match word.start().split_once('=') {
                Some((name, _)) => word.after(name.len() + 1),
                None => word.clone(),
            };
            let is_name = value.unknown().is_none()
                && !value.parts.is_empty()
                && !value.start().starts_with('-')
                && !value.start().contains("://");
            let inside = names_inside(word).into_iter().map(Word::text);
            let names = is_name.then_some(value).into_iter().chain(inside);
            for name in names.filter(|name| at < code || !code::is_a_piece(name, word)) {
                judged.files.extend(self.file(&name, &judged.cwds, false, Via::Perhaps));
            }
        }
        self.look_behind(judged);
    }

    /// What a text for PowerShell or cmd names and starts, also behind another program, as in `winpty powershell -c …`.
    fn look_behind(&self, judged: &mut Judged) {
        let language = |(at, word): (usize, &Word)| {
            let name = word.literal()?.rsplit(['/', '\\']).next()?;
            // `cmd` is a word like any other.
            let next = judged.words.get(at + 1).map(Word::start).unwrap_or_default();
            let language = behind::language(name)?;
            let is_one = at == 0 || language != Language::Cmd || next.starts_with('/');
            is_one.then(|| (at, language, name.to_lowercase().ends_with(".exe")))
        };
        let found = judged.words.iter().enumerate().find_map(language).filter(|_| !self.is_behind);
        let Some((at, language, is_exe)) = found else { return };
        let known = |word: &Word| word.shown_as(&behind::UNKNOWN.to_string());
        let words: Vec<String> = judged.words[at + 1..].iter().map(known).collect();
        let home = self.places.home.as_ref().map(|home| home.to_string_lossy());
        let mut all = vec![behind::in_words(language, &words, home.as_deref())];
        all.extend(
            judged.inputs.iter().map(|input| behind::in_line(language, &known(input), home.as_deref())),
        );
        for found in all {
            let (files, commands) = self.behind(found, &judged.cwds, is_exe);
            judged.files.extend(files);
            judged.behind.extend(commands);
        }
    }

    /// `is_exe`: a program of Windows, which WSL can start as well.
    fn behind(&self, found: behind::Found, cwds: &Cwds, is_exe: bool) -> Behind {
        let disks = self.places.disks.as_deref().filter(|_| is_exe);
        let here = |name: &str| from_windows(name, disks?);
        // As with code, each can be a file and just as well a text.
        let file = |(name, writes): behind::Named| {
            let names = here(&name).into_iter().chain([name]);
            let files = names.flat_map(|name| self.file(&Word::text(name), cwds, writes, Via::Perhaps));
            files.map(|file| FileUse { in_code: true, ..file }).collect::<Vec<_>>()
        };
        let judge = Judge { facts: &[], folders: RefCell::default(), is_behind: true, ..*self };
        let mut commands = Vec::new();
        for behind::Started { words, pipe, stage } in found.commands {
            let words: Vec<Word> = words.iter().map(|word| as_word(word)).collect();
            let command = CommandFacts {
                words: words.clone(),
                assignments: Vec::new(),
                redirects: Vec::new(),
                place: Place::START,
                cwds: cwds.clone(),
                pipe,
                stage,
                input: None,
                functions: Arc::default(),
                dialect: Dialect::Sh,
            };
            judge.command(&command, words, Vec::new(), Inside { outer: None, depth: 1 }, &mut commands);
        }
        (found.names.into_iter().flat_map(file).collect(), commands)
    }

    /// Code has many ways to write the home folder: `expanduser("~/.ssh")`, `Path.home() / ".ssh"`,
    /// `process.env.HOME + "/.ssh"`. Where keys and logins are kept there, the rest of the name is enough.
    fn closed_at_home(&self, name: &str) -> Option<Spot> {
        let rest = name.trim_start_matches(['~', '/', '…']);
        let spot = Spot::new(&self.places.home.as_ref()?.join(rest));
        let is_closed = spot.both().any(|path| self.places.is_private_to_read(path));
        is_closed.then_some(spot)
    }

    fn file(&self, word: &Word, cwds: &Cwds, writes: bool, via: Via) -> Vec<FileUse> {
        if word.literal().is_some_and(|text| text == "-" && !writes || text.is_empty()) {
            return Vec::new();
        }
        let place = self.place(word, cwds);
        let veiled = place.is_none();
        let place = place.unwrap_or(Where::Unknown);
        if let Where::At(spots) = &place
            && !spots.is_empty()
            && spots.iter().all(|spot| matches!(paths::device(&spot.written), Some(Device::Harmless)))
        {
            return Vec::new();
        }
        vec![FileUse {
            shown: word.shown(),
            place,
            writes,
            via,
            names: false,
            partly: false,
            finds_keys: false,
            veiled,
            is_renewed: false,
            only_names: false,
            in_code: false,
        }]
    }

    fn locate(&self, word: &Word, cwds: &Cwds) -> Where {
        self.place(word, cwds).unwrap_or(Where::Unknown)
    }

    /// `None`: the name is known, and still nobody can tell which file that is.
    fn place(&self, word: &Word, cwds: &Cwds) -> Option<Where> {
        if let Some(unknown) = word.unknown() {
            // `<(…)` is a file only this command sees.
            if unknown.number && word.parts.len() == 1 {
                return Some(Where::At(Vec::new()));
            }
            // Below a known folder a number changes nothing about where it is.
            if word.parts.iter().all(|part| !matches!(part, Part::Unknown(unknown) if !unknown.number)) {
                let text: String = word
                    .parts
                    .iter()
                    .map(|part| match part {
                        Part::Text(text) => text.as_str(),
                        _ => "0",
                    })
                    .collect();
                return self.place(&Word::text(text), cwds);
            }
            // `src/{}` with names from `ls src`.
            let in_folder = match word.parts.as_slice() {
                [Part::Unknown(_)] => true,
                [Part::Text(folder), Part::Unknown(_)] if folder.ends_with('/') && !unknown.splits => {
                    let folder = self.locate(&Word::text(folder.clone()), cwds);
                    matches!(folder, Where::At(spots) if spots.iter().all(|spot| self.places.may_read(&spot.real)))
                }
                _ => false,
            };
            let from = unknown.from.filter(|_| in_folder);
            let listed = unknown.listed.clone().filter(|_| in_folder);
            let listed = listed.or_else(|| from.and_then(|source| self.printed_files(source)));
            return Some(listed.map_or(Where::Unknown, Where::Listed));
        }
        let text = word.shown();
        let absolute = Path::new(&text).is_absolute() || text.starts_with('/');
        let folders = match &cwds.0 {
            _ if absolute => vec![PathBuf::from("/")],
            Some(cwds) => cwds.clone(),
            None => return Some(Where::Unknown),
        };
        if !word.is_pattern() {
            return folders
                .iter()
                .map(|folder| self.spot(folder, &text))
                .collect::<Option<_>>()
                .map(Where::At);
        }
        // Too many files to look at: whatever is below its fixed folder.
        let fixed: String = match word.parts.first() {
            Some(Part::Text(text)) => {
                text.rsplit_once('/').map(|(folder, _)| format!("{folder}/")).unwrap_or_default()
            }
            _ => String::new(),
        };
        let below = folders.iter().map(|folder| self.spot(folder, &fixed)).collect::<Option<_>>()?;
        let leaves = text
            .split('/')
            .any(|name| name == ".." || name.starts_with('.') && name.contains(['*', '?', '[']));
        let last = text.rsplit('/').next().unwrap_or_default();
        if leaves || paths::may_name_a_secret(&Pattern::read(last)) {
            return Some(Where::Unknown);
        }
        Some(Where::Below(below))
    }

    /// The same as [`Spot::new`], for many files in one folder.
    fn spot(&self, folder: &Path, text: &str) -> Option<Spot> {
        let path = &paths::join(folder, text)?;
        let written = paths::straight(path);
        let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
            return Some(Spot::from_both(written, paths::real(path)));
        };
        let folder = self
            .folders
            .borrow_mut()
            .entry(folder.to_path_buf())
            .or_insert_with_key(|folder| paths::real(folder))
            .clone();
        let there = folder.join(name);
        let real = match may_look(&there).then(|| fs::symlink_metadata(&there)) {
            // Nobody was asked yet whether we go to that computer.
            None => there,
            Some(Ok(about)) if !about.is_symlink() => there,
            Some(_) => paths::real(path),
        };
        // A link can lead there too. Only Linux has such places.
        let is_veiled = cfg!(target_os = "linux") && real != written && paths::has_a_link_through_proc(path);
        (!is_veiled).then(|| Spot::from_both(written, real))
    }

    /// Replaces patterns by the files they stand for, as the shell will do.
    fn expand(&self, words: &[Word], cwds: &Cwds) -> Vec<Word> {
        let mut all = Vec::with_capacity(words.len());
        for word in words {
            if !word.is_pattern() || word.unknown().is_some() {
                all.push(word.clone());
                continue;
            }
            let text = word.start();
            let absolute = text.starts_with('/');
            let folder = match cwds.0.as_deref() {
                _ if absolute => Path::new("/"),
                Some([cwd]) => cwd.as_path(),
                _ => {
                    all.push(word.clone());
                    continue;
                }
            };
            match paths::expand(folder, &tokens(word), absolute) {
                Some(files) if files.is_empty() => all.push(word.clone()),
                Some(files) if files.len() <= MOST_FILES => {
                    let dotted = text.starts_with("./");
                    all.extend(files.iter().map(|file| {
                        let file = file.to_string_lossy();
                        Word::text(if dotted { format!("./{file}") } else { file.into_owned() })
                    }));
                }
                _ => all.push(word.clone()),
            }
        }
        all
    }

    fn is_in_project(&self, file: &FileUse) -> bool {
        match &file.place {
            Where::Listed(_) => true,
            Where::At(spots) | Where::Below(spots) => {
                spots.iter().all(|spot| spot.both().all(|path| self.places.may_read(path)))
            }
            Where::Unknown => false,
        }
    }

    /// Whether these commands print names of files in the project and nothing else.
    fn prints_files(&self, source: Source) -> bool {
        self.printed_files(source).is_some()
    }

    /// Whether a `find` looks for a critical folder by its whole path.
    fn names_critical(&self, words: &[Word], cwds: &Cwds) -> bool {
        let is = |at: usize, names: &[&str]| {
            words.get(at).and_then(Word::literal).is_some_and(|text| names.contains(&text))
        };
        (1..words.len()).any(|at| {
            let is_path = is(at - 1, &["-path", "-wholename", "-ipath", "-iwholename"]);
            let is_not = at > 1 && is(at - 2, &["!", "-not"]);
            // `-path /proc -prune -o …`
            let is_left_out = is(at + 1, &["-prune"]) && is(at + 2, &["-o", "-or"]);
            is_path && !is_not && !is_left_out && self.is_critical(&words[at], cwds, Does::Removes).is_some()
        })
    }

    /// Why a `find` comes to everything in a folder that nobody should lose. `limits`: whether its tests let only some
    /// files through, and with `true` whether they name them.
    fn finds_everything(&self, words: &[Word], cwds: &Cwds, limits: impl Fn(bool) -> bool) -> Option<String> {
        roots_of(words).iter().find_map(|root| {
            let why = self.is_critical(root, cwds, Does::Removes)?;
            (!limits(self.takes_everything(root, cwds).is_some())).then_some(why)
        })
    }

    /// What the commands before `xargs` hand to it. `inside`: a list of files in the project.
    fn handed_over(&self, source: Source, inside: bool) -> Handed {
        let before = self.facts.iter().filter(|fact| fact.pipe == source.pipe && fact.stage < source.before);
        let stages: Vec<&CommandFacts> = before.collect();
        let otherwise = || if inside { Handed::Some } else { Handed::Unknown };
        let [first, filters @ ..] = stages.as_slice() else { return otherwise() };
        // `(ls a; ls b) | xargs`
        if stages.iter().enumerate().any(|(at, fact)| fact.stage != at) {
            return otherwise();
        }
        let only_filter = filters.iter().all(|filter| self.is_filter(filter));
        let is_named = filters.iter().any(|filter| picks(&filter.words));
        let program = first.words.first().and_then(Word::literal).and_then(program_name);
        let words = first.words.get(1..).unwrap_or_default();
        let all = match program.as_deref() {
            Some("find" | "gfind") if prints_files_only(words) => {
                let limits = |needs_name| {
                    is_named || prints_some(words, needs_name) && !self.names_critical(words, &first.cwds)
                };
                match self.finds_everything(words, &first.cwds, limits) {
                    Some(why) => return Handed::All(why),
                    // `$DIR` could be any folder, unless the tests say which files are meant.
                    None if only_filter
                        && (roots_of(words).iter().all(|root| root.unknown().is_none()) || limits(true)) =>
                    {
                        return Handed::Some;
                    }
                    None => None,
                }
            }
            Some("ls" | "gls") if !is_named => {
                let is_option = |word: &&Word| word.start().starts_with('-');
                let named: Vec<Word> = words.iter().filter(|word| !is_option(word)).cloned().collect();
                let named = if named.is_empty() { vec![Word::text(".")] } else { named };
                named.iter().find_map(|word| self.is_critical(word, &first.cwds, Does::Removes))
            }
            Some(_) if only_filter && !is_named => {
                let list = self.only_reads(first);
                match list.and_then(|list| self.lists_everything(&list.words, &list.cwds)) {
                    Some((why, false)) => return Handed::All(why),
                    // Git brings back what it has, as after `git reset --hard`. In its list a submodule is a folder.
                    Some((why, true)) => Some(why),
                    None => None,
                }
            }
            _ => None,
        };
        // A plain `rm` leaves the folders that are in such a list, so only one that takes them along is asked about.
        if all.is_some() { Handed::Unknown } else { otherwise() }
    }

    /// Why the list of Git, `rg`, `fd` or `grep` can hold every file in a folder that nobody should lose. `find` and `ls`
    /// are looked at by themselves. The second value: only files that Git has.
    fn lists_everything(&self, words: &[Word], cwds: &Cwds) -> Option<(String, bool)> {
        let name = words.first().and_then(Word::literal).and_then(program_name)?;
        let (path, at) = match &*name {
            "git" => ("git ls-files", words.iter().position(|word| word.literal() == Some("ls-files"))?),
            "rg" | "fd" | "fdfind" | "grep" => (&*name, 0),
            _ => return None,
        };
        let given = read_options(table().command(path)?, &words[at + 1..], false);
        // `.`, `'*'` and `:/` are all there is.
        let is_any = |word: &Word| {
            word.literal().is_some_and(|text| text.trim_matches(':').trim_matches(EVERY_LETTER).is_empty())
        };
        let (first, others) =
            given.arguments.split_first().map_or((None, &[][..]), |(one, more)| (Some(one), more));
        let mut only_tracked = false;
        let (is_limited, folders) = match path {
            "git ls-files" => {
                only_tracked = !given.has(&["-o", "--others"]);
                let others = !only_tracked && !given.has(&["-c", "--cached"]);
                let some = [
                    "-d",
                    "--deleted",
                    "-m",
                    "--modified",
                    "-u",
                    "--unmerged",
                    "-k",
                    "--killed",
                    "-i",
                    "--ignored",
                ];
                (others || given.has(&some), &*given.arguments)
            }
            "rg" if given.has(&["--files"]) => {
                let is_wanted = |(name, value): &(String, Option<Word>)| match name.as_str() {
                    "-t" | "--type" => true,
                    "-g" | "--glob" | "--iglob" => {
                        !value.as_ref().is_some_and(|glob| glob.start().starts_with('!') || is_any(glob))
                    }
                    _ => false,
                };
                (given.options.iter().any(is_wanted), &*given.arguments)
            }
            "fd" | "fdfind" => {
                let some = ["-e", "--extension", "-S", "--size", "--changed-within", "--changed-before"];
                (given.has(&some) || first.is_some_and(|pattern| !is_any(pattern)), others)
            }
            _ => (!given.has(&["-l", "--files-with-matches"]) || !first.is_some_and(is_any), others),
        };
        if is_limited {
            return None;
        }
        // `':!x'` only takes something away.
        let leaves_out =
            |word: &&Word| [":!", ":^", ":(exclude"].iter().any(|sign| word.start().starts_with(sign));
        let here = Word::text(".");
        let named: Vec<&Word> = folders.iter().filter(|word| !leaves_out(word)).collect();
        let named = if named.is_empty() { vec![&here] } else { named };
        let why =
            |word: &Word| self.is_critical(if is_any(word) { &here } else { word }, cwds, Does::Removes);
        named.into_iter().find_map(why).map(|why| (why, only_tracked))
    }

    fn printed_files(&self, source: Source) -> Option<Listing> {
        let mut listing = None;
        let mut stages = 0;
        for command in self.facts.iter().filter(|fact| fact.pipe == source.pipe && fact.stage < source.before)
        {
            let is_next = command.stage == stages;
            stages += 1;
            if !is_next || stages > 1 && !self.is_filter(command) {
                return None;
            }
            if stages == 1 {
                let judged = self.only_reads(command)?;
                if !judged.files.iter().all(|file| self.is_in_project(file)) {
                    return None;
                }
                listing = Some(judged.lists?);
            }
        }
        listing.filter(|_| stages == source.before)
    }

    /// A command in a pipe that lets some of the lines through that it gets, and reads nothing else.
    fn is_filter(&self, command: &CommandFacts) -> bool {
        let name = command.words.first().and_then(Word::literal);
        matches!(name, Some("grep" | "egrep" | "fgrep" | "head" | "tail" | "sort" | "uniq"))
            && self.only_reads(command).is_some_and(|judged| judged.files.is_empty())
    }

    /// A command that changes nothing, and that can be judged by its own words.
    fn only_reads(&self, command: &CommandFacts) -> Option<Judged> {
        let reads_more = command.redirects.iter().any(|(kind, _)| *kind != RedirectKind::Write);
        // Only its own words count here, so this can't go round in circles.
        let depends =
            command.words.iter().any(|word| word.unknown().is_some_and(|unknown| unknown.from.is_some()));
        if reads_more || depends {
            return None;
        }
        let mut all = Vec::new();
        self.whole(command, &mut all);
        let only = all.pop().filter(|_| all.is_empty())?;
        (only.effect == Effect::Harmless).then_some(only)
    }

    // ---- Destruction

    fn destruction(&self, judged: &mut Judged, path: &[&str], words: &[Word]) {
        let mut spelled: Vec<String> = Vec::new();
        let mut only_names = false;
        for word in words {
            let text = word.start();
            // Behind `--` a file can be called `-rf`.
            if only_names && text.starts_with('-') {
                continue;
            }
            only_names |= text == "--";
            spelled.push(text.to_owned());
            if text.starts_with("--") {
                spelled.push(text.split('=').next().unwrap_or(text).to_owned());
            } else if let Some(letters) = text.strip_prefix('-') {
                spelled
                    .extend(letters.chars().take_while(|c| c.is_ascii_alphabetic()).map(|c| format!("-{c}")));
            }
        }
        let has = |names: &[&str]| spelled.iter().any(|word| names.contains(&word.as_str()));
        let found = table()
            .destroys(path)
            .find(|destroys| {
                destroys.always
                    || destroys
                        .words
                        .iter()
                        .any(|wanted| spelled.iter().any(|word| wanted.matches(word, false)))
            })
            .map(|destroys| destroys.why);
        let only_tries = match path {
            ["git", "restore", ..] => has(&["--staged", "-S"]) && !has(&["--worktree", "-W"]),
            ["git", "clean", ..] => has(&["-n", "--dry-run"]),
            ["git", "push", ..] => has(&["--dry-run"]),
            _ => false,
        };
        if let Some(why) = found.filter(|_| !only_tries) {
            judged.destroys = Some(why.into());
        }
        // `mkfs /dev/sda`. What `dd of=` writes to is a file like any other.
        if judged.destroys.as_deref() == Some("it writes to a disk") && path.first() != Some(&"dd") {
            let is_disk = |word: &&Word| {
                word.literal()
                    .is_some_and(|text| matches!(paths::device(Path::new(text)), Some(Device::Disk)))
            };
            if let Some(disk) = words.iter().find(is_disk) {
                judged.always = Some(format!(
                    "it writes to the disk {} itself, which destroys what is on it",
                    disk.shown()
                ));
                judged.critical = true;
            }
        }
        // The disk, the home folder and whole projects are asked about in every mode.
        let whole = matches!(
            path.first(),
            Some(
                &("rm"
                    | "grm"
                    | "rmdir"
                    | "chmod"
                    | "chown"
                    | "chgrp"
                    | "chflags"
                    | "shred"
                    | "srm"
                    | "trash"
                    | "mv"
                    | "gmv")
            )
        );
        let takes_all = |word: &Word| matches!(word.parts.last(), Some(Part::Star));
        let folders = has(&["-r", "-R", "--recursive"])
            || matches!(path.first(), Some(&("trash" | "mv" | "gmv" | "rmdir")))
            || matches!(path.first(), Some(&("rm" | "grm"))) && judged.words.iter().any(takes_all);
        if !whole || !folders {
            return;
        }
        let original = judged.words.clone();
        let targets: Vec<&Word> =
            original.iter().skip(1).filter(|word| !word.start().starts_with('-')).collect();
        let last = targets.len().saturating_sub(1);
        let moves = matches!(path.first(), Some(&("mv" | "gmv")));
        for (index, word) in targets.iter().enumerate() {
            if moves && index == last {
                continue;
            }
            if judged.always.is_none() {
                judged.always = self.takes_everything(word, &judged.cwds);
            }
        }
        // Who may do what in a project changes often, and for the home folder or the disk never.
        let does = match path.first() {
            Some(&("chmod" | "chown" | "chgrp" | "chflags")) => Does::Changes,
            Some(name) if removes(name) => Does::Removes,
            _ => Does::Moves,
        };
        let goes = targets.iter().take(if moves { last } else { targets.len() });
        let critical = |word: &Word| {
            let why = self.is_critical(word, &judged.cwds, does)?;
            Some(self.takes_everything(word, &judged.cwds).unwrap_or(why))
        };
        // The reason speaks about the worst word, and not about the first one.
        if let Some(why) = goes.copied().find_map(critical) {
            judged.critical = true;
            judged.always = Some(why);
        }
        if judged.always.is_none()
            && matches!(path.first(), Some(&("rm" | "grm")))
            && !targets.is_empty()
            && targets.iter().all(|word| self.is_made_again(word, &judged.cwds))
        {
            judged.destroys = None;
            judged.renews = true;
        }
    }

    /// Why this is a critical path to remove: <https://code.claude.com/docs/en/permission-modes#critical-paths>.
    fn is_critical(&self, word: &Word, cwds: &Cwds, does: Does) -> Option<String> {
        let (whole, is_all) = match word.parts.as_slice() {
            [start @ .., Part::Star] => (Word { parts: start.to_vec() }, true),
            // `*/`
            [start @ .., Part::Star, Part::Text(end)] if end.trim_matches('/').is_empty() => {
                (Word { parts: start.to_vec() }, true)
            }
            _ => (word.clone(), false),
        };
        if let [start @ .., last] = whole.parts.as_slice()
            && let Some(unknown) = word.unknown().filter(|unknown| !unknown.number)
        {
            let can_be_empty = !unknown.never_empty;
            // What `xargs` reads is the output of a command as well.
            let is_printed =
                |unknown: &Unknown| unknown.is_printed() || unknown.handed_over && does == Does::Removes;
            let why = format!("it deletes everything in `/` when `{}` is empty", unknown.shown);
            return match (start, last) {
                // `"$DIR"/*` and `"$DIR/"`, and `"$DIR/usr"`.
                ([Part::Unknown(_)], Part::Text(text)) => {
                    let name = text.trim_matches('/');
                    let is_top = text.starts_with('/') && TOP.contains(&name);
                    (can_be_empty && (name.is_empty() || is_top)).then_some(why)
                }
                ([], Part::Unknown(_)) if is_all => can_be_empty.then_some(why),
                // `"$(pwd)"`
                ([], Part::Unknown(unknown)) if is_printed(unknown) => Some(format!(
                    "what it deletes isn't known before it runs: `{}` can stand for anything",
                    unknown.shown
                )),
                // `~/$(cmd)`, and `~/$X`, which are the folder before them when nothing comes.
                ([Part::Text(text)], Part::Unknown(unknown)) if can_be_empty && text.ends_with('/') => {
                    let does = if is_printed(unknown) { does } else { Does::Changes };
                    self.is_critical(&Word::text(&**text), cwds, does)
                }
                _ => None,
            };
        }
        // `$!` and `$RANDOM` are numbers, so `/$!` is a folder at the top of the disk.
        let known = |part: &Part| match part {
            Part::Text(text) => Some(text.clone()),
            Part::Unknown(unknown) if unknown.number => Some("0".to_owned()),
            _ => None,
        };
        let text: String = whole.parts.iter().map(known).collect::<Option<_>>()?;
        if is_all && !text.is_empty() && !text.ends_with('/') {
            return None;
        }
        let text = if text.is_empty() { ".".to_owned() } else { text };
        let folders = cwds.0.clone().unwrap_or_default();
        let mut spots = folders.iter().filter_map(|folder| self.spot(folder, &text));
        let home = self.places.home.as_deref();
        let spot = spots.find(|spot| {
            spot.both().any(|path| match does {
                Does::Changes => home.is_some_and(|home| home.starts_with(path)),
                Does::Removes | Does::Moves => self.places.is_critical(path),
            })
        })?;
        if self.places.holds_everything(&spot.real)
            && let Some(why) = self.takes_everything(word, cwds)
        {
            return Some(why);
        }
        Some(format!("it takes {} with all that is in it", spot.real.display()))
    }

    /// Why deleting this could take everything with it.
    fn takes_everything(&self, word: &Word, cwds: &Cwds) -> Option<String> {
        // `x/*` takes all that is in `x`.
        let mut whole = word.clone();
        while let Some(part) = whole.parts.last() {
            match part {
                Part::Star | Part::Question => {
                    whole.parts.pop();
                }
                Part::Text(text) if whole.parts.len() < word.parts.len() && text.ends_with("/.") => {
                    let text = text.trim_end_matches('.').to_owned();
                    whole.parts.pop();
                    whole.parts.push(Part::Text(text));
                    break;
                }
                Part::Text(text) if whole.parts.len() < word.parts.len() && text == "." => {
                    whole.parts.pop();
                }
                _ => break,
            }
        }
        if whole.parts.len() < word.parts.len()
            && !matches!(whole.parts.last(), None | Some(Part::Unknown(_)))
            && !whole.shown().ends_with('/')
        {
            // `x*` stands for some files only.
            return None;
        }
        if let Some(unknown) = whole.unknown().filter(|unknown| !unknown.number) {
            let named = match whole.parts.last() {
                Some(Part::Text(text)) => {
                    text.split('/').any(|name| !name.is_empty() && name != "." && name != "..")
                }
                _ => false,
            };
            let listed = unknown.from.is_some() || unknown.listed.is_some();
            return (!named && !listed).then(|| {
                format!(
                    "what it deletes isn't known before it runs: `{}` can stand for anything",
                    unknown.shown
                )
            });
        }
        let text = if whole.parts.is_empty() { ".".to_owned() } else { whole.shown() };
        let folders = cwds.0.clone().unwrap_or_else(|| vec![PathBuf::from("/")]);
        let Some(spots) = folders.iter().map(|folder| self.spot(folder, &text)).collect::<Option<Vec<_>>>()
        else {
            return Some(format!("what it deletes isn't known before it runs: only it can follow `{text}`"));
        };
        spots.into_iter().find(|spot| spot.both().any(|path| self.places.holds_everything(path))).map(
            |spot| {
                let path = spot.real.display();
                if self.places.home.as_deref() == Some(&spot.real) {
                    format!("it deletes the entire home folder {path}")
                } else if self.places.roots.contains(&spot.real) {
                    format!("it deletes the entire project {path}")
                } else {
                    format!("it deletes {path} and everything in it, including personal files")
                }
            },
        )
    }

    /// A folder in the project that a tool fills again. No link on the way, and a name that is
    /// known before it runs.
    fn is_made_again(&self, word: &Word, cwds: &Cwds) -> bool {
        let (Some(text), Some(cwds)) = (word.literal(), &cwds.0) else { return false };
        !cwds.is_empty()
            && cwds.iter().all(|cwd| {
                let Some(path) = paths::join(cwd, text).map(|path| paths::straight(&path)) else {
                    return false;
                };
                let is_in_project = |path: &Path| {
                    let real = paths::real(path);
                    self.places.is_for_commands(&real) && !self.places.roots.contains(&real)
                };
                let real = paths::real(&path);
                let project = self.places.roots.iter().filter(|root| real.starts_with(root)).max();
                is_in_project(&path)
                    && !path.ancestors().take_while(|path| is_in_project(path)).any(Path::is_symlink)
                    && project.is_some_and(|project| ignored::is_made_again(&real, project))
            })
    }

    /// What it starts is there already, so it can begin in the sandbox. When it wants the network all
    /// the same, it fails, and only then somebody is asked.
    fn is_there(&self, path: &[String], entry: &Command, words: &[Word], cwds: &Cwds) -> bool {
        // What stands behind the program belongs to that.
        let given = read_options(entry, words, true);
        match path.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            ["uv", "run"] => !given.has(&[
                "--with",
                "--with-editable",
                "--with-requirements",
                "--python",
                "-p",
                "--script",
            ]),
            ["npx" | "bunx"] | ["npm", "exec" | "x"] => {
                let program = words.get(given.first).and_then(Word::literal);
                let program = program.filter(|program| !program.contains(['/', '\\', '@']));
                let has = |cwd: &PathBuf, program: &str| {
                    cwd.ancestors()
                        .take_while(|folder| self.places.in_project(&paths::real(folder)))
                        .any(|folder| paths::exists(&folder.join("node_modules/.bin").join(program)))
                };
                matches!((program, &cwds.0), (Some(program), Some(cwds))
                    if !cwds.is_empty() && cwds.iter().all(|cwd| has(cwd, program)))
            }
            _ => false,
        }
    }
}

/// Whether this command of Git prints, or puts somewhere, what is in files of its repository.
fn shows_history(path: &[String], given: &Given) -> Shown {
    const PATCH: [&str; 15] = [
        "-p",
        "-u",
        "-U",
        "-L",
        "-c",
        "-W",
        "--patch",
        "--patch-with-stat",
        "--patch-with-raw",
        "--unified",
        "--cc",
        "--dd",
        "--remerge-diff",
        "--diff-merges",
        "--binary",
    ];
    const NAMES: [&str; 13] = [
        "-s",
        "--no-patch",
        "--stat",
        "--numstat",
        "--shortstat",
        "--dirstat",
        "--summary",
        "--name-only",
        "--name-status",
        "--raw",
        "--check",
        "--quiet",
        "--compact-summary",
    ];
    let shows_changes = given.has(&PATCH);
    // `HEAD:src/a.rs` is that file.
    let names_all =
        !given.arguments.is_empty() && given.arguments.iter().all(|word| word.shown().contains(':'));
    let shows = match path.get(1).map(String::as_str) {
        Some("show" | "cat-file") if names_all => false,
        Some("show" | "diff" | "diff-tree" | "diff-index" | "diff-files" | "range-diff" | "whatchanged") => {
            shows_changes || !given.has(&NAMES)
        }
        Some("log" | "reflog" | "rev-list" | "stash") => shows_changes,
        Some("grep") => {
            let pattern = usize::from(!given.has(&["-e", "-f"]));
            let only_names =
                given.has(&["-l", "-L", "-c", "-q", "--files-with-matches", "--files-without-match"]);
            if only_names {
                return Shown::Nothing;
            }
            if !given.has(&["--cached"]) && given.arguments.len() <= pattern {
                return Shown::OnDisk;
            }
            true
        }
        Some("cat-file") => !given.has(&["-t", "-s", "-e", "--batch-check"]),
        // What is in the index and not in the last commit.
        Some("status" | "commit") => given.has(&["-v", "--verbose"]),
        Some("request-pull") => given.has(&["-p"]),
        Some("bundle") => given.arguments.first().is_some_and(|word| word.literal() == Some("create")),
        Some("fast-export") => !given.arguments.iter().any(|word| word.literal() == Some("--no-data")),
        Some("archive" | "checkout-index" | "difftool" | "format-patch") => true,
        _ => false,
    };
    if shows { Shown::History } else { Shown::Nothing }
}

/// What a command of Git shows of files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    Nothing,
    /// What lies in the folders, and nothing out of the repository.
    OnDisk,
    History,
}

/// Whether a search goes through hidden files and looks for something that stands in a file with
/// keys: a very short pattern, or a word such as `token`.
fn searches_for_keys(given: &Given, path: &[String]) -> bool {
    let hidden = match path.first().map(String::as_str) {
        Some("grep" | "egrep" | "fgrep" | "ggrep") => {
            let narrow = given.value(&["--include"]).map(Word::shown);
            given.has(&["-r", "-R", "--recursive", "--dereference-recursive"])
                && narrow.is_none_or(|name| paths::may_name_a_secret(&Pattern::read(&name)))
        }
        Some("rg") => {
            let twice =
                given.options.iter().filter(|(name, _)| name == "-u" || name == "--unrestricted").count() > 1;
            let narrow = given.has(&["-t", "--type"])
                || given.value(&["-g", "--glob", "--iglob"]).map(Word::shown).is_some_and(|name| {
                    !name.starts_with('!') && !paths::may_name_a_secret(&Pattern::read(&name))
                });
            (twice || given.has(&["--hidden", "-."])) && !narrow
        }
        Some("ag") => given.has(&["--hidden", "-u", "-U"]),
        _ => false,
    };
    if !hidden {
        return false;
    }
    let pattern =
        given.value(&["-e", "--regexp"]).or(given.arguments.first()).map(Word::shown).unwrap_or_default();
    let pattern = pattern.to_lowercase();
    let longest =
        pattern.split(|c: char| !c.is_alphanumeric()).map(|word| word.chars().count()).max().unwrap_or(0);
    let telling = ["key", "secret", "token", "pass", "cred", "auth", "api", "pwd", "private", "http"];
    longest < 3 || telling.iter().any(|word| pattern.contains(word))
}

/// Where a wrapper stands, for the functions that look into it.
#[derive(Clone, Copy)]
struct Rest<'w> {
    name: &'w str,
    words: &'w [Word],
    /// Its first word after the program and its commands.
    at: usize,
    depth: u32,
    place: usize,
}

/// The patterns for names that `find` holds every file to. Empty: some can have any name.
fn finds_only(words: &[Word]) -> Vec<String> {
    let texts: Vec<String> = words.iter().map(Word::shown).collect();
    let mut names = Vec::new();
    for branch in texts.split(|word| word == "-o" || word == "-or" || word == ",") {
        if branch.iter().any(|word| word == "-prune") {
            continue;
        }
        let wanted = branch.iter().enumerate().find_map(|(index, word)| {
            let refused = index > 0 && matches!(branch[index - 1].as_str(), "!" | "-not");
            (matches!(word.as_str(), "-name" | "-iname") && !refused)
                .then(|| branch.get(index + 1).cloned())?
        });
        match wanted {
            Some(name) => names.push(name),
            None => return Vec::new(),
        }
    }
    names
}

fn unsure(judged: &mut Judged, why: impl Into<String>, uncovered: bool) {
    let why = why.into();
    if judged.effect != Effect::Unsure || judged.why.is_empty() {
        judged.why.clone_from(&why);
    }
    judged.effect = Effect::Unsure;
    if uncovered {
        judged.uncovered.get_or_insert(why);
    }
}

/// What a command does with the folders that it is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Does {
    Removes,
    /// To another place, or only when it is empty.
    Moves,
    /// Who may do what there.
    Changes,
}

/// Whether it removes a file that only such an unknown names, and not something in it.
fn removes_one(judged: &Judged, is_wanted: impl Fn(&Unknown) -> bool) -> bool {
    let program = judged.words.first().and_then(Word::literal).and_then(program_name);
    let is_one = |word: &Word| {
        let parts = match word.parts.as_slice() {
            [parts @ .., Part::Text(end)] if end.trim_matches('/').is_empty() => parts,
            parts => parts,
        };
        matches!(parts.last(), Some(Part::Unknown(unknown)) if is_wanted(unknown))
    };
    judged.removes_filled || program.as_deref().is_some_and(removes) && judged.words[1..].iter().any(is_one)
}

/// What `xargs`, `find` or `fd` puts in the place of `{}`.
fn is_filled(unknown: &Unknown) -> bool {
    unknown.shown == READ_BY_XARGS || unknown.shown == "{}"
}

/// What a script was started with, `$0`, `$1` or `$@`, or a name that it gave to one of them.
fn is_given(unknown: &Unknown) -> bool {
    let is_argument = unknown.shown.strip_prefix('$').is_some_and(|name| {
        matches!(name, "@" | "*") || !name.is_empty() && name.chars().all(|c| c.is_ascii_digit())
    });
    is_argument || !unknown.inherited && unknown.shown.starts_with('$')
}

/// Marks the removals of what `find` or `xargs` hands them, when that is everything.
fn takes_it_all(all: &mut [Judged], is_handed: impl Fn(&Unknown) -> bool, why: &str) {
    for judged in all.iter_mut().filter(|judged| removes_one(judged, &is_handed)) {
        judged.critical = true;
        judged.always.get_or_insert_with(|| why.to_owned());
    }
}

/// A `grep` that lets only some lines through: not `grep -v x`, and not `grep .`.
fn picks(words: &[Word]) -> bool {
    let turns_round = |word: &Word| {
        let text = word.start();
        text == "--invert-match" || text.starts_with('-') && !text.starts_with("--") && text.contains('v')
    };
    let says_which =
        |word: &Word| !word.start().starts_with('-') && !word.shown().trim_matches(EVERY_LETTER).is_empty();
    let [name, words @ ..] = words else { return false };
    matches!(name.literal(), Some("grep" | "egrep" | "fgrep"))
        && !words.iter().any(turns_round)
        && words.iter().any(says_which)
}

/// A pattern of only these says nothing about a name.
const EVERY_LETTER: [char; 7] = ['.', '*', '?', '+', '/', '^', '$'];

/// How what `xargs` fills in stands in a sentence.
const READ_BY_XARGS: &str = "(what `xargs` reads)";

/// What a pipe hands to `xargs`.
enum Handed {
    /// Files that lie in the project, or that somebody has named.
    Some,
    /// Everything in a folder that nobody should lose.
    All(String),
    /// Nothing says which files it can be.
    Unknown,
}

/// The commands that remove a file whatever it is.
fn removes(name: &str) -> bool {
    matches!(name, "rm" | "grm" | "srm")
}

/// A test of `find` that has a value.
fn has_value(test: &str) -> bool {
    matches!(
        test,
        "-name"
            | "-iname"
            | "-path"
            | "-ipath"
            | "-wholename"
            | "-iwholename"
            | "-type"
            | "-xtype"
            | "-maxdepth"
            | "-mindepth"
            | "-size"
            | "-mtime"
            | "-mmin"
            | "-ctime"
            | "-cmin"
            | "-atime"
            | "-amin"
            | "-newer"
            | "-anewer"
            | "-cnewer"
            | "-perm"
            | "-user"
            | "-group"
            | "-uid"
            | "-gid"
            | "-regex"
            | "-iregex"
            | "-regextype"
            | "-lname"
            | "-ilname"
            | "-samefile"
            | "-inum"
            | "-links"
            | "-fstype"
            | "-printf"
            | "-newermt"
            | "-newerct"
            | "-used"
    )
}

/// Whether only some of the files below these folders pass this test.
fn passes_some(test: &str, value: &Word, roots: &[String], needs_name: bool) -> bool {
    let pattern = || Pattern::read(&value.shown());
    match test {
        "-type" | "-maxdepth" | "-mindepth" | "-printf" | "-regextype" => false,
        // A name that nobody has, with an end and without.
        "-name" | "-iname" => {
            !["\u{fffd}\u{fffd}", "\u{fffd}.\u{fffd}"].iter().any(|name| pattern().matches(name, false))
        }
        // `./*` is everything in `.`, and `*/build/*` isn't.
        "-path" | "-ipath" | "-wholename" | "-iwholename" => !roots.iter().any(|root| {
            pattern().matches(&format!("{}/\u{fffd}\u{fffd}", root.trim_end_matches('/')), false)
        }),
        "-regex" | "-iregex" => !value.shown().trim_matches(EVERY_LETTER).is_empty(),
        // Older than a day is most of what somebody has.
        _ => !needs_name && !value.shown().trim_matches('*').is_empty(),
    }
}

/// The folders that a `find` starts from.
fn roots_of(words: &[Word]) -> Vec<Word> {
    let is_root = |word: &&Word| {
        !word.start().starts_with('-') && !matches!(word.literal(), Some("(" | "!" | ")" | ","))
    };
    let options = words.iter().take_while(|word| matches!(word.literal(), Some("-H" | "-L" | "-P"))).count();
    let roots: Vec<Word> = words[options..].iter().take_while(is_root).cloned().collect();
    if roots.is_empty() { vec![Word::text(".")] } else { roots }
}

/// Whether a `find` prints the files that it comes to, and nothing else.
fn prints_files_only(words: &[Word]) -> bool {
    const OTHERS: [&str; 12] = [
        "-printf",
        "-fprintf",
        "-fprint",
        "-fprint0",
        "-ls",
        "-fls",
        "-delete",
        "-exec",
        "-execdir",
        "-ok",
        "-okdir",
        "-files0-from",
    ];
    !words.iter().any(|word| word.literal().is_some_and(|text| OTHERS.contains(&text)))
}

/// Whether it prints only some of them. What stands behind a `-print` says nothing about what that one prints.
fn prints_some(words: &[Word], needs_name: bool) -> bool {
    let (mut has_print, mut at) = (false, 0);
    while let Some(word) = words.get(at) {
        match word.literal().unwrap_or_default() {
            "-print" | "-print0" if !narrows(&words[..at], false, needs_name) => return false,
            "-print" | "-print0" => has_print = true,
            text if has_value(text) => at += 1,
            _ => {}
        }
        at += 1;
    }
    has_print || narrows(words, true, needs_name)
}

/// Whether only some files get through the words of a `find`. `ends`: those are all its words, and what counts is what it
/// prints. Otherwise they end where it starts a command.
///
/// A test behind `!` lets nearly everything through, and nobody looks at what stands in or behind `! (`. In a folder that
/// holds everything somebody has (`needs_name`) only a name says which files are meant, and no age or size.
fn narrows(words: &[Word], ends: bool, needs_name: bool) -> bool {
    let roots: Vec<String> = roots_of(words).iter().map(Word::shown).collect();
    // Of each bracket: whether all it has before the last `-o` is narrow, and whether what it has behind it is.
    let (mut here, mut around) = ((true, false), Vec::new());
    let (mut is_not, mut is_open, mut at) = (false, true, 0);
    while let Some(word) = words.get(at) {
        at += 1;
        let text = word.literal().unwrap_or_default();
        match text {
            "!" | "-not" => {
                is_not = true;
                continue;
            }
            "(" => {
                is_open &= !is_not;
                around.push(std::mem::replace(&mut here, (true, false)));
            }
            ")" => {
                let inside = here.0 && here.1;
                here = around.pop().unwrap_or((true, false));
                here.1 |= inside;
            }
            "-o" | "-or" => here = (here.0 && here.1, false),
            "," => here = (true, false),
            "-empty" => here.1 |= is_open && !is_not,
            "-exec" | "-execdir" | "-ok" | "-okdir" => at = end_of_command(words, at) + 1,
            _ if has_value(text) => {
                let passes_some =
                    words.get(at).is_some_and(|value| passes_some(text, value, &roots, needs_name));
                here.1 |= is_open && !is_not && passes_some;
                at += 1;
            }
            _ => {}
        }
        is_not = false;
    }
    if ends { here.0 && here.1 } else { here.1 || around.iter().any(|(_, narrow)| *narrow) }
}

/// Where the command ends that `find` starts from here on.
fn end_of_command(words: &[Word], from: usize) -> usize {
    let mut at = from;
    while words.get(at).is_some_and(|word| word.literal() != Some(";"))
        && !(words[at].literal() == Some("+") && words[at - 1].literal() == Some("{}"))
    {
        at += 1;
    }
    at
}

/// A command that `find` or `xargs` starts again and again.
fn many_times(all: &mut [Judged]) {
    for judged in all {
        if matches!(
            judged.words.first().and_then(Word::literal),
            Some("rm" | "grm" | "unlink" | "shred" | "trash")
        ) {
            judged.destroys.get_or_insert_with(|| "it deletes every file it is given".into());
        }
    }
}

fn disk(files: &[FileUse]) -> Option<String> {
    files.iter().filter(|file| file.writes).find_map(|file| {
        let Where::At(spots) = &file.place else { return None };
        let spot = spots
            .iter()
            .find(|spot| spot.both().any(|path| matches!(paths::device(path), Some(Device::Disk))))?;
        Some(format!("it writes to the disk {} itself, which destroys what is on it", spot.real.display()))
    })
}

fn has_word(words: &[Word], wanted: &[&str]) -> bool {
    words.iter().any(|word| {
        let start = word.start();
        wanted.contains(&start.split('=').next().unwrap_or(start))
    })
}

/// `PAGER=cat` and the like switch a program off.
fn turns_off(name: &str, value: &Word) -> bool {
    match value.literal() {
        Some("" | "cat") => name.ends_with("PAGER"),
        Some("true" | ":") => name.ends_with("EDITOR"),
        _ => false,
    }
}

fn assignment(word: &Word) -> Option<(String, Word)> {
    let (name, _) = word.start().split_once('=')?;
    is_name(name).then(|| (name.to_owned(), word.after(name.len() + 1)))
}

fn replace(word: &Word, mark: &str, by: &Part) -> Word {
    let mut parts = Vec::new();
    for part in &word.parts {
        let Part::Text(text) = part else {
            parts.push(part.clone());
            continue;
        };
        for (index, piece) in text.split(mark).enumerate() {
            if index > 0 {
                parts.push(by.clone());
            }
            if !piece.is_empty() {
                parts.push(Part::Text(piece.to_owned()));
            }
        }
    }
    Word { parts }
}

fn literal_or_dots(word: Option<&Word>) -> String {
    word.map_or_else(|| "…".into(), Word::shown)
}

/// The name in the table of a program that is found by its name, or that belongs to the system.
fn program_name(program: &str) -> Option<String> {
    let program = if cfg!(windows) { program.strip_suffix(".exe").unwrap_or(program) } else { program };
    if !program.contains(['/', '\\']) {
        return Some(program.to_owned());
    }
    let (folder, name) = program.rsplit_once('/')?;
    ["/bin", "/usr/bin", "/sbin", "/usr/sbin", "/usr/local/bin", "/opt/homebrew/bin"]
        .contains(&folder)
        .then(|| name.to_owned())
}

/// Programs that run what they are given. A rule for one would allow everything.
pub(crate) fn starts_anything(name: &str) -> bool {
    const ANYTHING: [&str; 60] = [
        "sh",
        "bash",
        "zsh",
        "dash",
        "ksh",
        "ash",
        "fish",
        "csh",
        "tcsh",
        "pwsh",
        "powershell",
        "cmd",
        "python",
        "python2",
        "python3",
        "node",
        "nodejs",
        "ruby",
        "perl",
        "php",
        "lua",
        "luajit",
        "R",
        "Rscript",
        "julia",
        "osascript",
        "awk",
        "gawk",
        "mawk",
        "nawk",
        "sed",
        "gsed",
        "npx",
        "bunx",
        "pnpx",
        "uvx",
        "pipx",
        "env",
        "sudo",
        "doas",
        "su",
        "xargs",
        "gxargs",
        "eval",
        "exec",
        "source",
        ".",
        "command",
        "builtin",
        "find",
        "gfind",
        "ssh",
        "script",
        "watch",
        "parallel",
        "timeout",
        "nohup",
        "tsx",
        "ts-node",
        "irb",
    ];
    ANYTHING.contains(&name)
        || name.starts_with("python3.")
        || matches!(table().command(name), Some(entry) if entry.kind == Kind::Runs)
}

/// Commands of a program that run what they are given.
pub(crate) fn runs_anything(path: &[String]) -> bool {
    const ANYTHING: [&str; 25] = [
        "docker run",
        "docker exec",
        "docker compose run",
        "docker compose exec",
        "docker-compose run",
        "docker-compose exec",
        "podman run",
        "podman exec",
        "kubectl exec",
        "kubectl run",
        "npm exec",
        "npm x",
        "pnpm exec",
        "pnpm dlx",
        "yarn dlx",
        "yarn exec",
        "bun x",
        "uv run",
        "uv tool run",
        "poetry run",
        "bundle exec",
        "go run",
        "nix run",
        "git config",
        "mise exec",
    ];
    ANYTHING.iter().any(|known| {
        known.split(' ').enumerate().all(|(index, word)| path.get(index).is_some_and(|given| given == word))
    })
}

pub(crate) fn shown_word(word: &Word) -> String {
    let shown = word.shown();
    let plain = !shown.is_empty() && shown.chars().all(|c| !c.is_whitespace() && !"'\"\\;&|<>()".contains(c));
    if plain { shown } else { format!("'{}'", shown.replace('\'', r"'\''")) }
}

/// The names of a path, as the shell looks for them. Without the empty ones and `.`.
pub(crate) fn tokens(word: &Word) -> Vec<Vec<Token>> {
    let mut names = vec![Vec::new()];
    for part in &word.parts {
        let token = match part {
            Part::Text(text) => {
                for c in text.chars() {
                    match (c, names.last_mut()) {
                        ('/', _) => names.push(Vec::new()),
                        (c, Some(name)) => name.push(Token::Char(c)),
                        (_, None) => {}
                    }
                }
                continue;
            }
            Part::Star => Token::Star,
            Part::Question | Part::Unknown(_) => Token::One,
            Part::Class(class) => crate::glob::class(class),
        };
        if let Some(name) = names.last_mut() {
            name.push(token);
        }
    }
    names.retain(|name| !name.is_empty() && *name != [Token::Char('.')]);
    names
}
