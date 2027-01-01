//! Files of a project that name a program.
//!
//! `cargo tree` only reads, until `.cargo/config.toml` names a `rustc-wrapper`; `git status` only
//! reads, until `.git/config` sets `core.fsmonitor`. A project can come from anybody, so these
//! files are looked at before a command counts as harmless. What a person set for all their
//! projects is theirs, and doesn't count.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

use memchr::memmem;

use crate::{
    Places,
    judge::{Effect, Judged, Where},
    paths::{self, Repository, Text},
    starts::files_beside,
    table::{Names, table},
};

/// Git follows ten files that include each other.
const MOST_INCLUDED: usize = 20;
const MOST_SUBMODULES: usize = 200;

/// What looking gave: nothing here names a program, or why the command isn't harmless. "It can't
/// be checked" is such a reason, so a `?` never turns that into "nothing".
type Looked<Why = String> = Result<(), Why>;

/// Why a command that only reads can do anything here.
#[derive(Debug, Clone)]
struct Found {
    why: String,
    /// A rule for the command covers it. It doesn't cover a program that a file names: whoever
    /// allowed `git status` allowed reading.
    covered: bool,
}

/// Looks again at every part of a line that counts as harmless.
pub(crate) fn look(all: &mut [Judged], places: &Places) {
    // `echo … > .python-version && python --version`
    let written: Vec<PathBuf> = all
        .iter()
        .flat_map(|part| part.files.iter().filter(|file| file.writes))
        .filter_map(|file| if let Where::At(spots) = &file.place { Some(spots) } else { None })
        .flatten()
        .map(|spot| spot.real.clone())
        .collect();
    let look = Look { places, written: &written };
    let mut known: Known = HashMap::new();
    for part in all.iter_mut().filter(|part| part.effect != Effect::Unsure) {
        let Err(found) = look.part(part, &mut known) else { continue };
        part.effect = Effect::Unsure;
        if !found.covered {
            part.by_project = true;
            part.uncovered.get_or_insert_with(|| found.why.clone());
        }
        part.why = found.why;
    }
}

/// Why a program of the project starts with this command, whatever else the command does. Git isn't looked at.
pub(crate) fn named(part: &Judged, places: &Places) -> Option<String> {
    Look { places, written: &[] }.part(part, &mut HashMap::new()).err().map(|found| found.why)
}

/// The program that a name stands for in the settings of this repository.
pub(crate) fn alias(name: &str, folder: &Path) -> Option<String> {
    let (folder, git) = repository(folder).ok()??;
    let file = paths::common_folder(&git)?.join("config");
    let settings = read_settings(&paths::small_text(&file).known()?)?;
    let set = settings.into_iter().find(|set| set.is_alias_of(name))?;
    Some(format!("it runs the alias `{1}` from {0}", shown(&file, &folder), short(&set.value?)))
}

/// What was found for a list or for Git, and a folder.
type Known = HashMap<(usize, PathBuf), Looked<Found>>;

struct Look<'a> {
    places: &'a Places,
    written: &'a [PathBuf],
}

impl Look<'_> {
    fn part(&self, part: &Judged, known: &mut Known) -> Looked<Found> {
        let path: Vec<&str> = part.path.iter().map(String::as_str).collect();
        let lists: Vec<&Names> = table().named_for(&path).collect();
        let reads_git = matches!(path[..], ["git", ..] | ["go", "list", ..]);
        if lists.is_empty() && !reads_git {
            return Ok(());
        }
        let (Some(cwds), Some(started_in)) = (&part.cwds.0, &part.started_in.0) else {
            let why = "it runs in a folder that isn't known before it runs".into();
            return Err(Found { why, covered: true });
        };
        if reads_git {
            for cwd in cwds {
                let command = if path[0] == "git" { path.get(1).copied().unwrap_or_default() } else { "" };
                // The number stands for Git: no list is at that address.
                let looked = known.entry((0, cwd.join(command))).or_insert_with(|| {
                    let git = Git { places: self.places, command, files: 0 };
                    git.look(cwd).map_err(|why| Found { why, covered: false })
                });
                looked.clone()?;
            }
        }
        let mut folders: Vec<&PathBuf> = cwds.iter().chain(started_in).collect();
        folders.dedup();
        for list in lists {
            for folder in &folders {
                let key = (std::ptr::from_ref(list) as usize, (*folder).clone());
                known.entry(key).or_insert_with(|| self.list(list, folder)).clone()?;
            }
        }
        Ok(())
    }

    fn list(&self, list: &Names, cwd: &Path) -> Looked<Found> {
        let home = self.places.home.as_deref();
        // From here up, but not the home folder: what is there is the person's own.
        let around = cwd.ancestors().take_while(|folder| home.is_none_or(|home| !home.starts_with(folder)));
        for file in around.flat_map(|folder| list.files.iter().map(|name| folder.join(name))) {
            let shown = || shown(&file, cwd);
            if self.written.iter().any(|written| file.starts_with(written)) {
                let why = format!("it uses {}, which the same line writes", shown());
                return Err(Found { why, covered: false });
            }
            let text = match paths::small_text(&file) {
                Text::Missing => continue,
                _ if list.words.is_empty() => {
                    return Err(Found { why: format!("it can run code from {}", shown()), covered: true });
                }
                Text::Unreadable => {
                    let why = format!("it reads {}, which can name a program and can't be checked", shown());
                    return Err(Found { why, covered: false });
                }
                Text::Is(text) => text,
            };
            if let Some(line) = text.lines().find(|line| names_a_program(line, &list.words)) {
                let why = format!("it starts a program listed in {}: `{}`", shown(), short(line));
                return Err(Found { why, covered: false });
            }
        }
        Ok(())
    }
}

/// Whether a line of a settings file sets one of these. It looks at the text, so a line that only
/// talks about it counts too, unless it is a comment.
fn names_a_program(line: &str, words: &[&str]) -> bool {
    let line = line.trim();
    if line.starts_with('#') {
        return false;
    }
    let line = match line.split_once('#') {
        Some((before, _)) if !before.contains(['"', '\'']) => before,
        _ => line,
    };
    // `"rustc\u002dwrapper"` is another way to write the same key.
    if ["\\u", "\\U", "\\x"].iter().any(|escape| line.contains(escape)) {
        return true;
    }
    // Nothing, or one that starts the compiler it is given. `"""` goes on in the next line.
    let set = line.split_once('=').map(|(_, value)| value.trim().replace('\'', "\""));
    if matches!(set.as_deref(), Some("\"\"" | "\"sccache\"" | "\"ccache\"" | "\"cachepot\"")) {
        return false;
    }
    words.iter().any(|word| holds(line, word))
}

/// Whether a text holds this word, and not only as a part of a longer one.
fn holds(text: &str, word: &str) -> bool {
    let of_a_name = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
    text.match_indices(word).any(|(at, _)| {
        let before = text[..at].chars().next_back().is_some_and(of_a_name);
        let after = text[at + word.len()..].chars().next().is_some_and(of_a_name);
        !(before && word.starts_with(of_a_name) || after && word.ends_with(of_a_name))
    })
}

/// A file as the person knows it: from the folder they are in when it is there.
pub(crate) fn shown(file: &Path, folder: &Path) -> String {
    format!("`{}`", short(&file.strip_prefix(folder).unwrap_or(file).display().to_string()))
}

/// What a project wrote, for a question: one short line, and nothing that moves the cursor.
fn short(text: &str) -> String {
    const LONGEST: usize = 80;
    let clean = text.trim().chars().map(|c| if c.is_control() || c == '`' { ' ' } else { c });
    let mut short: String = clean.take(LONGEST).collect();
    if text.trim().chars().count() > LONGEST {
        short.push('…');
    }
    short
}

// ---- Git

/// One line of a settings file of Git.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Setting {
    /// `diff`, in small letters.
    pub section: String,
    /// `x` in `diff.x.textconv`.
    pub of: Option<String>,
    /// In small letters.
    pub key: String,
    /// `None` for a key alone, which means yes.
    pub value: Option<String>,
}

impl Setting {
    fn is_alias_of(&self, name: &str) -> bool {
        self.section == "alias"
            && match &self.of {
                None => self.key.eq_ignore_ascii_case(name),
                Some(of) => self.key == "command" && of == name || format!("{of}.{}", self.key) == name,
            }
    }

    /// `core.fsmonitor = ./evil`
    pub(crate) fn shown(&self) -> String {
        let of = self.of.as_ref().map(|of| format!("{of}.")).unwrap_or_default();
        let value = self.value.as_ref().map(|value| format!(" = {value}")).unwrap_or_default();
        short(&format!("{}.{of}{}{value}", self.section, self.key))
    }

    /// Whether a command that only reads can start a program because of this. Editors, tools for
    /// merging and what only sends or commits aren't among them.
    pub(crate) fn names_a_program(&self, command: &str) -> bool {
        let value = self.value.as_deref().unwrap_or("true").trim();
        let is_yes_or_no = value.parse::<i64>().is_ok()
            || value.is_empty()
            || ["true", "false", "yes", "no", "on", "off"]
                .iter()
                .any(|word| value.eq_ignore_ascii_case(word));
        match (self.section.as_str(), self.key.as_str()) {
            ("core", "fsmonitor") => !is_yes_or_no,
            ("core", "pager") | ("pager", _) => !is_yes_or_no && !is_pager(value),
            ("core", "sshcommand" | "gitproxy" | "askpass" | "alternaterefscommand")
            | ("diff", "external" | "command" | "textconv")
            | ("hook", "command")
            | ("remote", "uploadpack") => true,
            ("filter" | "lfs", "clean" | "smudge" | "process") => !is_large_file_storage(value),
            ("gpg", "program" | "defaultkeycommand") => !matches!(value, "gpg" | "gpg2" | "ssh-keygen"),
            // What a clone without all files fetches later.
            ("credential", "helper") => !is_plain_helper(value),
            ("protocol", "allow") => value != "never",
            ("browser" | "man", "cmd" | "path") => command == "help",
            _ => self.is_alias_of(command),
        }
    }
}

/// `less -FRX`
fn is_pager(value: &str) -> bool {
    let mut words = value.split_whitespace();
    words.next().is_some_and(|name| ["cat", "less", "more", "delta"].contains(&name))
        && words.all(|word| {
            word.strip_prefix('-')
                .is_some_and(|rest| rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        })
}

/// What `git lfs install` writes.
fn is_large_file_storage(value: &str) -> bool {
    let words: Vec<&str> = value.split_whitespace().collect();
    matches!(words[..], ["git-lfs", "clean" | "smudge" | "filter-process", ref rest @ ..]
        if rest.iter().all(|word| ["--skip", "--", "%f"].contains(word)))
}

/// `store`, `cache --timeout=3600`: a program of Git, by its name.
fn is_plain_helper(value: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || " -_=./~".contains(c);
    value.chars().all(plain) && !value.split(' ').next().unwrap_or_default().contains(['/', '.', '~'])
}

struct Git<'a> {
    places: &'a Places,
    /// `status`
    command: &'a str,
    files: usize,
}

impl Git<'_> {
    /// Whether anything in this repository, or in one inside it, names a program or leads
    /// elsewhere.
    fn look(mut self, cwd: &Path) -> Looked {
        match repository(cwd) {
            Ok(Some((folder, git))) => self.repository(&folder, &git, 0),
            Ok(None) => Ok(()),
            Err(Unclear) => Err("it runs in a repository whose settings can't be checked".into()),
        }
    }

    fn repository(&mut self, folder: &Path, git: &Path, depth: usize) -> Looked {
        const INSIDE: &str = "it goes into submodules, and their settings can't be checked";
        // One for the settings in the home folder is the person's own.
        if self.places.home.as_deref() == Some(folder) {
            return Ok(());
        }
        let common = paths::common_folder(git).ok_or(INSIDE)?;
        self.file(&common.join("config"), folder)?;
        self.file(&git.join("config.worktree"), folder)?;
        // Git calls it when it writes its index, and `git status` does.
        self.hook(&common.join("hooks"), folder)?;
        for submodule in submodules(git, folder).ok_or(INSIDE)? {
            match paths::git_folder(&submodule) {
                Repository::None => {}
                Repository::At(git) if depth < 4 => self.repository(&submodule, &git, depth + 1)?,
                Repository::At(_) | Repository::Unclear => return Err(INSIDE.into()),
            }
        }
        Ok(())
    }

    fn hook(&self, hooks: &Path, folder: &Path) -> Looked {
        let hook = hooks.join("post-index-change");
        if hook.symlink_metadata().is_ok() {
            return Err(format!("it starts the program {}", shown(&hook, folder)));
        }
        Ok(())
    }

    fn file(&mut self, file: &Path, folder: &Path) -> Looked {
        let shown = shown(file, folder);
        let unclear = || format!("it reads {shown}, which can name a program and can't be checked");
        let text = match paths::small_text(file) {
            Text::Missing => return Ok(()),
            Text::Unreadable => return Err(unclear()),
            Text::Is(text) => text,
        };
        self.files += 1;
        if self.files > MOST_INCLUDED {
            return Err(unclear());
        }
        let beside = file.parent().ok_or_else(unclear)?;
        for set in read_settings(&text).ok_or_else(unclear)? {
            let value = set.value.as_deref().unwrap_or_default();
            match (set.section.as_str(), set.key.as_str()) {
                ("include" | "includeif", "path") => {
                    let next = self.path(value, beside).ok_or_else(unclear)?;
                    if !self.is_own(&next) {
                        self.file(&next, folder)?;
                    }
                }
                ("core", "hookspath") => {
                    self.hook(&self.path(value, folder).ok_or_else(unclear)?, folder)?;
                }
                // `git diff` would show the files that are there.
                ("core", "worktree") => {
                    let elsewhere = paths::real(&self.path(value, beside).ok_or_else(unclear)?);
                    if !self.places.may_read(&elsewhere) {
                        let elsewhere = short(&elsewhere.display().to_string());
                        return Err(format!("it reads the files in `{elsewhere}`, because {shown} says so"));
                    }
                }
                _ if set.names_a_program(self.command) => {
                    return Err(format!("it starts a program listed in {shown}: `{}`", set.shown()));
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn path(&self, text: &str, folder: &Path) -> Option<PathBuf> {
        path_in_settings(text, folder, self.places)
    }

    /// `~/.gitconfig-work` and what is in `~/.config/git`.
    fn is_own(&self, file: &Path) -> bool {
        let (Some(home), file) = (&self.places.home, paths::real(file)) else { return false };
        file.strip_prefix(home).is_ok_and(|rest| {
            rest.to_string_lossy().starts_with(".gitconfig") || rest.starts_with(".config/git")
        })
    }
}

/// A path in the settings, or `None` when only Git knows where it leads: `%(prefix)/x`,
/// `~somebody/x`, `:(optional)x`.
pub(crate) fn path_in_settings(text: &str, folder: &Path, places: &Places) -> Option<PathBuf> {
    if text.starts_with(['%', ':']) {
        return None;
    }
    match text.strip_prefix('~') {
        Some(rest) => Some(places.home.as_ref()?.join(rest.strip_prefix('/')?)),
        None => paths::join(folder, text),
    }
}

/// Git may find a repository that we can't follow.
pub(crate) struct Unclear;

/// The folder with the repository that Git finds from here, and where that keeps its own files.
pub(crate) fn repository(cwd: &Path) -> Result<Option<(PathBuf, PathBuf)>, Unclear> {
    for folder in cwd.ancestors() {
        match paths::git_folder(folder) {
            Repository::None => {}
            Repository::At(git) => return Ok(Some((folder.to_path_buf(), git))),
            Repository::Unclear => return Err(Unclear),
        }
    }
    Ok(None)
}

/// Whether there is a branch of this name, here or on a remote, or a tag.
pub(crate) fn has_branch(cwd: &Path, name: &str) -> bool {
    let Ok(Some((_, git))) = repository(cwd) else { return false };
    let Some(common) = paths::common_folder(&git) else { return false };
    let is_there = |folder: &Path| folder.join(name).is_file();
    let remotes = common.join("refs/remotes");
    let of_remotes = fs::read_dir(&remotes).into_iter().flatten().flatten().map(|entry| entry.path());
    let packed = fs::read_to_string(common.join("packed-refs")).unwrap_or_default();
    let is_packed = |line: &str| {
        let Some((_, full)) = line.split_once(" refs/") else { return false };
        let short = full.strip_prefix("heads/").or_else(|| full.strip_prefix("tags/"));
        short == Some(name)
            || full
                .strip_prefix("remotes/")
                .and_then(|of| of.split_once('/'))
                .is_some_and(|(_, of)| of == name)
    };
    ["refs/heads", "refs/tags"].iter().any(|folder| is_there(&common.join(folder)))
        || of_remotes.into_iter().any(|remote| is_there(&remote))
        || packed.lines().any(is_packed)
}

/// The addresses that `git push`, `git fetch` and the like talk to, from their arguments and the
/// settings of the repository. `None` among them: it goes to one that isn't known here.
pub(crate) fn addresses(arguments: &[String], cwd: Option<&Path>, places: &Places) -> Vec<Option<String>> {
    let Some(command) = arguments.first() else { return Vec::new() };
    let given = arguments.get(1).map(String::as_str);
    let pushes = command == "push";
    match command.as_str() {
        "push" | "fetch" | "pull" | "ls-remote" => {}
        "clone" => return vec![given.map(str::to_owned)],
        "remote" if matches!(given, Some("update" | "prune")) => {}
        "submodule" => return vec![None],
        _ => return Vec::new(),
    }
    let given = given.filter(|_| command != "remote");
    let known = cwd.and_then(|cwd| settings_with_remotes(cwd, places));
    let Some(settings) = known else { return vec![None] };
    let of = |section: &str, key: &str| {
        let fits = |set: &&Setting| set.section == section && set.key == key;
        settings
            .iter()
            .filter(fits)
            .filter_map(|set| Some((set.of.clone()?, set.value.clone()?)))
            .collect::<Vec<_>>()
    };
    let (addresses, for_push) = (of("remote", "url"), of("remote", "pushurl"));
    let of_remote = |name: &str| {
        let own = |all: &[(String, String)]| {
            all.iter().filter(|(of, _)| of == name).map(|(_, url)| url.clone()).collect::<Vec<_>>()
        };
        let push = if pushes { own(&for_push) } else { Vec::new() };
        if push.is_empty() { own(&addresses) } else { push }
    };
    let mut found = match given {
        Some(name) => of_remote(name),
        // Which one it is depends on the branch, so all of them are told.
        None => addresses.iter().flat_map(|(name, _)| of_remote(name)).collect(),
    };
    if found.is_empty() {
        // An address, or the name of nothing we see.
        match given.filter(|given| given.contains(['/', ':'])) {
            Some(address) => found.push(address.to_owned()),
            None => return vec![None],
        }
    }
    let (instead, instead_of_push) = (of("url", "insteadof"), of("url", "pushinsteadof"));
    let rewritten = |address: String| {
        let longest = |all: &[(String, String)]| {
            let fits = all.iter().filter(|(_, before)| address.starts_with(before.as_str()));
            fits.max_by_key(|(_, before)| before.len())
                .map(|(after, before)| format!("{after}{}", &address[before.len()..]))
        };
        pushes.then(|| longest(&instead_of_push)).flatten().or_else(|| longest(&instead)).unwrap_or(address)
    };
    found.into_iter().map(|address| Some(rewritten(address))).collect()
}

/// Where a push goes on this computer: the folders of the repositories that take it.
pub(crate) fn pushes_to(arguments: &[String], cwd: &Path, places: &Places) -> Vec<PathBuf> {
    // Git reads such a path from the folder of the repository, wherever the command was given.
    let Ok(Some((top, _))) = repository(cwd) else { return Vec::new() };
    let found = addresses(arguments, Some(cwd), places).into_iter().flatten();
    found.filter_map(|address| Some(paths::real(&top.join(folder_in(&address)?)))).collect()
}

/// Whether all it pushes to are repositories in the project or in a folder for temporary files.
pub(crate) fn pushes_only_here(arguments: &[String], cwd: Option<&Path>, places: &Places) -> bool {
    let all = addresses(arguments, cwd, places).len();
    let here = cwd.map(|cwd| pushes_to(arguments, cwd, places)).unwrap_or_default();
    all > 0
        && here.len() == all
        && here.iter().all(|folder| places.in_project(folder) || places.in_temp(folder))
}

/// The folder in an address of Git, if it is one: `../x.git`, `/srv/x.git` or `file:///srv/x.git`.
fn folder_in(address: &str) -> Option<&str> {
    if let Some(path) = address.strip_prefix("file://") {
        return path.find('/').map(|at| &path[at..]);
    }
    let is_elsewhere =
        address.contains("://") || address.split_once(':').is_some_and(|(place, _)| !place.contains('/'));
    (!is_elsewhere).then_some(address)
}

/// The settings of this repository and of the person. `None`: some of them can't be read here.
fn settings_with_remotes(cwd: &Path, places: &Places) -> Option<Vec<Setting>> {
    let (_, git) = repository(cwd).ok().flatten()?;
    let common = paths::common_folder(&git)?;
    let beside = files_beside(|name| std::env::var_os(name), places.home.as_deref());
    let beside = beside.into_iter().map(|(file, _)| file);
    let files = beside.chain([common.join("config"), git.join("config.worktree")]);
    let mut all = Vec::new();
    for file in files {
        match paths::small_text(&file) {
            Text::Missing => {}
            Text::Unreadable => return None,
            Text::Is(text) => {
                let set = read_settings(&text)?;
                // Another file can have more of them. In the person's own settings that is seldom.
                if file.starts_with(&common) && set.iter().any(|set| set.section.starts_with("include")) {
                    return None;
                }
                all.extend(set);
            }
        }
    }
    Some(all)
}

/// The folders of submodules in Git's index, or `None` when there can be some that we don't see.
/// Git goes into each of them, whether `.gitmodules` names it or not.
pub(crate) fn submodules(git: &Path, folder: &Path) -> Option<Vec<PathBuf>> {
    /// The kind of an entry that is a commit of another repository.
    const COMMIT: &[u8] = b"\0\0\xe0\0";
    /// What stands before it, and from there to the name: with the two lengths a hash has, and
    /// with two bytes more when the entry has more marks.
    const BEFORE: usize = 24;
    const TO_NAME: [usize; 4] = [62, 64, 74, 76];
    let index = match fs::read(git.join("index")) {
        Ok(index) => index,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
        Err(_) => return None,
    };
    let is_split = memmem::find(&index, b"link\0\0").is_some();
    let commits: Vec<usize> = memmem::find_iter(&index, COMMIT).take(MOST_SUBMODULES + 1).collect();
    let is_plain = matches!(index.get(4..8), Some([0, 0, 0, 2 | 3]));
    if is_split || commits.len() > MOST_SUBMODULES || !is_plain && !commits.is_empty() {
        return None;
    }
    let mut found = Vec::new();
    for start in commits.into_iter().filter_map(|at| at.checked_sub(BEFORE)) {
        for to_name in TO_NAME {
            let name = index.get(start + to_name..).unwrap_or_default();
            // Where it is no entry, these bytes name nothing that is there.
            let name = &name[..memchr::memchr(0, name).unwrap_or(0)];
            if !name.is_empty() {
                found.push(folder.join(path_of(name)?));
            }
        }
    }
    Some(found)
}

#[cfg(unix)]
#[expect(clippy::unnecessary_wraps, reason = "elsewhere not every name can be a path")]
fn path_of(name: &[u8]) -> Option<&Path> {
    use std::os::unix::ffi::OsStrExt as _;
    Some(Path::new(std::ffi::OsStr::from_bytes(name)))
}

#[cfg(not(unix))]
fn path_of(name: &[u8]) -> Option<&Path> {
    Some(Path::new(std::str::from_utf8(name).unwrap_or("?")))
}

/// The settings in a file, or `None` when Git may read it in another way than we do.
pub(crate) fn read_settings(text: &str) -> Option<Vec<Setting>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text).replace("\r\n", "\n");
    let mut chars = text.chars().peekable();
    let mut settings = Vec::new();
    let mut section = String::new();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' | '\n' | '\r' => {}
            '#' | ';' => while chars.next().is_some_and(|c| c != '\n') {},
            '[' => section = read_section(&mut chars)?,
            c if c.is_ascii_alphabetic() && !section.is_empty() => {
                let mut key = String::from(c.to_ascii_lowercase());
                while let Some(c) = chars.next_if(|c| c.is_ascii_alphanumeric() || *c == '-') {
                    key.push(c.to_ascii_lowercase());
                }
                while chars.next_if(|c| matches!(c, ' ' | '\t')).is_some() {}
                let value = match chars.next() {
                    None | Some('\n') => None,
                    Some('=') => Some(read_value(&mut chars)?),
                    Some(_) => return None,
                };
                let (section, of) = match section.split_once('.') {
                    Some((section, of)) => (section.to_owned(), Some(of.to_owned())),
                    None => (section.clone(), None),
                };
                settings.push(Setting { section, of, key, value });
            }
            _ => return None,
        }
    }
    Some(settings)
}

type Chars<'a> = std::iter::Peekable<std::str::Chars<'a>>;

/// `core]` or `diff "x"]`, as `core` and `diff.x`.
fn read_section(chars: &mut Chars<'_>) -> Option<String> {
    let mut name = String::new();
    loop {
        match chars.next()? {
            ']' => return Some(name),
            c if c.is_ascii_alphanumeric() || matches!(c, '-' | '.') => name.push(c.to_ascii_lowercase()),
            ' ' | '\t' => break,
            _ => return None,
        }
    }
    while chars.next_if(|c| matches!(c, ' ' | '\t')).is_some() {}
    if chars.next()? != '"' {
        return None;
    }
    name.push('.');
    loop {
        match chars.next()? {
            '"' => break,
            '\n' => return None,
            '\\' => name.push(chars.next().filter(|c| *c != '\n')?),
            c => name.push(c),
        }
    }
    (chars.next()? == ']').then_some(name)
}

fn read_value(chars: &mut Chars<'_>) -> Option<String> {
    let mut value = String::new();
    // Spaces at the end don't count, unless they are in quotes or written as `\t`.
    let mut end = 0;
    let mut quoted = false;
    loop {
        match chars.next() {
            None | Some('\n') => {
                value.truncate(end);
                return (!quoted).then_some(value);
            }
            Some('"') => quoted = !quoted,
            Some('#' | ';') if !quoted => {
                while chars.next_if(|c| *c != '\n').is_some() {}
                continue;
            }
            Some(c) if !quoted && c.is_ascii_whitespace() => {
                if !value.is_empty() {
                    value.push(c);
                }
                continue;
            }
            Some('\\') => match chars.next()? {
                '\n' => continue,
                'n' => value.push('\n'),
                't' => value.push('\t'),
                'b' => value.push('\u{8}'),
                c @ ('\\' | '"') => value.push(c),
                _ => return None,
            },
            Some(c) => value.push(c),
        }
        end = value.len();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn starts(text: &str) -> Vec<String> {
        let settings = read_settings(text).unwrap();
        settings.iter().filter(|set| set.names_a_program("status")).map(Setting::shown).collect()
    }

    #[test]
    fn settings_of_git_in_each_spelling() {
        for (text, wanted) in [
            ("[core]\n\tfsmonitor = ./evil\n", "core.fsmonitor = ./evil"),
            ("[core] fsmonitor=./evil", "core.fsmonitor = ./evil"),
            ("[CORE]\r\nFsMonitor = \"./ev\"il # or not\r\n", "core.fsmonitor = ./evil"),
            ("[core]\nfsmonitor = ./e\\\nvil", "core.fsmonitor = ./evil"),
            ("[core]\nbare = false ; [x]\n fsmonitor = a;b", "core.fsmonitor = a"),
            ("[diff \"a \\\"b.c\"]\ntextconv = x", "diff.a \"b.c.textconv = x"),
            ("[diff.c]\ncommand = x", "diff.c.command = x"),
            ("[filter \"f\"]\nprocess = x", "filter.f.process = x"),
            ("[core]\npager = less -FRX; ./evil", ""),
            ("[core]\npager = \"less -FRX; ./evil\"", "core.pager = less -FRX; ./evil"),
            ("[pager]\nstatus = ./evil", "pager.status = ./evil"),
            ("[alias]\nStatus = !evil", "alias.status = !evil"),
            ("[alias \"status\"]\ncommand = !evil", "alias.status.command = !evil"),
            ("[credential]\nhelper = !evil", "credential.helper = !evil"),
            ("[credential]\nhelper = \"store; evil\"", "credential.helper = store; evil"),
            ("[core]\nfsmonitor", ""),
            ("[core]\nfsmonitor = true\nfilemode = true\neditor = vim\npager = less -FRX\n", ""),
            ("[filter \"lfs\"]\nclean = git-lfs clean -- %f\nprocess = git-lfs filter-process\n", ""),
            (
                "[remote \"origin\"]\nurl = git@example.com:a/b.git\nfetch = +refs/heads/*:refs/remotes/origin/*",
                "",
            ),
            ("[alias]\nst = !evil\n[pager]\nlog = false\n[credential]\nhelper = cache --timeout=300", ""),
        ] {
            assert_eq!(starts(text).join(" & "), wanted, "{text}");
        }
        for text in [
            "[core\nx = 1",
            "[a \"b]\nx = 1",
            "[core]\nx y = 1",
            "[core]\nx = \"a\n\"",
            "[core]\nx = \\q",
            "= 1",
        ] {
            assert_eq!(read_settings(text), None, "{text}");
        }
    }

    /// Whatever we read, Git reads the same way. What we can't read is a question.
    #[cfg(unix)]
    #[test]
    fn git_reads_the_same_settings() {
        const PIECES: [&str; 40] = [
            "[core]",
            "\n",
            "\n",
            "\n[core]\n",
            "[a \"b\"]",
            "[A.B]",
            "[a  \"x.\\\"y\"]\n",
            "fsmonitor",
            "key",
            " = ",
            "=",
            "v",
            "w x",
            " ",
            "\t",
            "\"",
            "\\",
            "\\\n",
            "\\n",
            "\\t",
            "#",
            ";",
            " # no\n",
            "\r\n",
            "\r",
            "]",
            "[",
            ".",
            "-",
            "1",
            "\"a b\"",
            "\"a # b\"",
            "\nk = v\n",
            "\nK2=\"\"\n",
            "é",
            "'",
            "\u{feff}",
            "~/x",
            "!sh -c 'x'",
            "\\b",
        ];
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("config");
        // The same texts on every run.
        let mut state = 7_u64;
        let mut next = |most: usize| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            usize::try_from(state >> 33).unwrap() % most
        };
        let mut compared = 0;
        for _ in 0..std::env::var("SETTINGS_TO_COMPARE").map_or(600, |n| n.parse().unwrap()) {
            // A section, then keys with a value made of anything.
            let mut text = String::from(["[core]", "[a \"b\"]\n", "[A.B]\n", "\u{feff}[x] ", ""][next(5)]);
            for _ in 0..=next(3) {
                text.push_str(["k = ", "K2=", "\tfs-m\t=\t", "k", "[a \"B.c\"] k="][next(5)]);
                (0..next(5)).for_each(|_| text.push_str(PIECES[next(PIECES.len())]));
                text.push('\n');
            }
            let Some(settings) = read_settings(&text) else { continue };
            fs::write(&file, &text).unwrap();
            let git = std::process::Command::new("git")
                .args(["config", "--list", "--null", "--file"])
                .arg(&file)
                .output()
                .unwrap();
            let wanted: String = settings
                .iter()
                .map(|set| {
                    let of = set.of.as_ref().map(|of| format!("{of}.")).unwrap_or_default();
                    let value = set.value.as_ref().map(|value| format!("\n{value}")).unwrap_or_default();
                    format!("{}.{of}{}{value}\0", set.section, set.key)
                })
                .collect();
            // Versions differ in the white space they keep, which names no other program.
            let plain = |text: &str| {
                let settings =
                    text.split('\0').map(|set| set.replace(['\t', '\r'], " ").trim_end().to_owned());
                settings.collect::<Vec<_>>()
            };
            let given = String::from_utf8_lossy(&git.stdout);
            assert!(
                !git.status.success() || plain(&given) == plain(&wanted),
                "{text:?}: Git {given:?}, we {wanted:?}"
            );
            compared += usize::from(git.status.success() && !wanted.is_empty());
        }
        assert!(compared > 60, "{compared} texts had settings in them");
    }

    #[test]
    fn lines_that_name_a_program() {
        let words = ["rustc", "rustc-wrapper", "include"];
        for line in [
            "rustc-wrapper = \"./evil\"",
            "build.rustc = './evil'",
            "build = { jobs = 4, \"rustc-wrapper\" = \"evil\" }",
            "\"rustc\\u002dwrapper\" = \"evil\"",
            "a = \"#\", rustc-wrapper = \"evil\"",
            "include = [\"o.toml\"]",
        ] {
            assert!(names_a_program(line, &words), "{line}");
        }
        for line in [
            "# rustc-wrapper = \"./evil\"",
            "jobs = 4 # rustc is slow",
            "rustc-wrapper = \"sccache\"",
            "rustc-wrapper = \"\"",
            "rustc-link-arg = 1",
            "rustflags = [\"-Ctarget-cpu=native\"]",
            "[build]",
        ] {
            assert!(!names_a_program(line, &words), "{line}");
        }
        assert!(
            names_a_program("nodejs path:/x", &["path:"]) && !names_a_program("nodejs 24.1.0", &["path:"])
        );
        assert!(names_a_program("../../x", &["../"]) && !names_a_program("3.12.1", &["../"]));
    }

    #[test]
    fn what_a_project_wrote_is_one_short_line() {
        assert_eq!(short(" a\u{1b}[2Jb`c\n"), "a [2Jb c");
        assert_eq!(short(&"x".repeat(200)).chars().count(), 81);
    }
}
