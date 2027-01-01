//! What a command may do with which place, worked out once for every system.

use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    os::unix::ffi::OsStrExt,
    path::{Component, Path, PathBuf},
};

use crate::private;

/// In order of strength: of two rules for the same place the later one counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rule {
    Writable,
    /// Writable, but the folder itself stays where it is. Moving it away would take what is
    /// protected inside it along, and a new one could be put in its place.
    Pinned,
    ReadOnly,
    /// Not even readable.
    Hidden,
}

/// Read by programs that then run what it says, or by us to learn what may run.
const PROTECTED: &[&str] = &[".blinkcode", ".claude", ".agents", ".vscode", ".mcp.json"];

/// The same in the home folder, for a session that may write there, and what stands in for each that isn't
/// there. Git reads nothing any more, in no folder of the person, when `.gitconfig` is a folder. Of the first
/// three Bash only reads the first one it finds, so each leads on to the next.
const PROTECTED_AT_HOME: &[(&str, Filler)] = &[
    (".bash_profile", Filler::File(". ~/.bash_login\n")),
    (".bash_login", Filler::File(". ~/.profile\n")),
    (".profile", Filler::File("")),
    (".bash_logout", Filler::File("")),
    (".bashrc", Filler::File("")),
    (".zlogin", Filler::File("")),
    (".zlogout", Filler::File("")),
    (".zprofile", Filler::File("")),
    (".zshenv", Filler::File("")),
    (".zshrc", Filler::File("")),
    (".gitconfig", Filler::File("")),
    (".config/autostart", Filler::Folder),
    (".config/fish", Filler::Folder),
    (".config/git", Filler::Folder),
    (".config/systemd", Filler::Folder),
    (".local/share/blinkcode", Filler::Folder),
    #[cfg(target_os = "macos")]
    ("Library/LaunchAgents", Filler::Folder),
];

/// The same for more start-up files, folders that are usually in the `PATH`, and places of keys. What exists of the
/// keys is hidden anyway. Where one of these is a link, what it leads to is kept.
const ALSO_AT_HOME: &[(&str, Filler)] = &[
    (".bash_aliases", Filler::File("")),
    (".cargo/bin", Filler::Folder),
    (".cargo/config.toml", Filler::File("")),
    (".cargo/env", Filler::File("")),
    (".config/environment.d", Filler::Folder),
    (".config/nvim", Filler::Folder),
    // With an empty one the keys that the system sets are gone.
    (".inputrc", Filler::File("$include /etc/inputrc\n")),
    (".local/bin", Filler::Folder),
    (".nvm/nvm.sh", Filler::File("")),
    (".pam_environment", Filler::File("")),
    (".tmux.conf", Filler::File("")),
    (".vim", Filler::Folder),
    // Vim reads only the first one it finds, and its own defaults only without any.
    (
        ".vimrc",
        Filler::File("if filereadable($HOME.'/.vim/vimrc')|so ~/.vim/vimrc|else|ru defaults.vim|en\n"),
    ),
    (".xprofile", Filler::File("")),
    ("bin", Filler::Folder),
    (".aws", Filler::OwnFolder),
    (".docker", Filler::OwnFolder),
    (".gnupg", Filler::OwnFolder),
    (".kube", Filler::OwnFolder),
    (".netrc", Filler::OwnFile),
    (".npmrc", Filler::OwnFile),
    (".ssh", Filler::OwnFolder),
];

/// Kept only where it is. An empty one would end a session of the desktop as soon as it starts.
const WHEN_THERE: &str = ".xsession";

/// What of these isn't in this project. Without a repository that includes the one there could be.
#[cfg(target_os = "linux")]
pub fn missing_in(project: &Path) -> Vec<&'static str> {
    let all = PROTECTED.iter().chain(&[".git"]);
    let is_missing = |place: &Path| place.symlink_metadata().is_err() || crate::is_placeholder(place);
    all.copied().filter(|place| is_missing(&project.join(place))).collect()
}

/// The folder, the place in it, and what stands in for that.
pub type AtHome = (PathBuf, &'static str, Filler);

/// Each of those with the folder it lies in, also where a variable has moved some of them.
pub fn at_home() -> Vec<AtHome> {
    let homes = private::homes();
    let mut all: Vec<_> = homes
        .iter()
        .flat_map(|home| names_at_home().map(|(place, filler)| (home.clone(), place, filler)))
        .collect();
    let with_session = homes.iter().filter(|home| home.join(WHEN_THERE).symlink_metadata().is_ok());
    all.extend(with_session.map(|home| (home.clone(), WHEN_THERE, Filler::File(""))));
    // Zsh looks for its own files in another folder than the home folder when it is told to.
    for (variable, usual, name) in
        [("XDG_CONFIG_HOME", ".config/", ""), ("XDG_DATA_HOME", ".local/share/", ""), ("ZDOTDIR", "", ".z")]
    {
        if let Some(folder) = private::folder(variable) {
            let places =
                names_at_home().filter_map(|(place, filler)| Some((place.strip_prefix(usual)?, filler)));
            let places = places.filter(|(place, _)| place.starts_with(name));
            all.extend(places.map(|(place, filler)| (folder.clone(), place, filler)));
        }
    }
    all
}

fn names_at_home() -> impl Iterator<Item = (&'static str, Filler)> {
    PROTECTED_AT_HOME.iter().chain(ALSO_AT_HOME).copied()
}

/// Whether it has to be the file or folder itself.
fn has_to_be_itself(name: &str) -> bool {
    PROTECTED_AT_HOME.iter().any(|(place, _)| place.ends_with(name))
}

/// Where the person's shell looks for programs.
pub fn on_path() -> Vec<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).filter(|folder| folder.is_absolute()).collect()
}

/// What stands in the place of something that doesn't exist, where a system needs that to keep it
/// from being made. It means nothing to the programs that look there, inside or outside.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(target_os = "macos", allow(dead_code, reason = "Seatbelt goes by names"))]
pub enum Filler {
    /// Git leaves empty folders out.
    Folder,
    File(&'static str),
    /// For keys. A program that finds it may put one into it, so nobody else can open it.
    OwnFolder,
    OwnFile,
}

impl Filler {
    #[cfg(target_os = "linux")]
    pub fn is_file(self) -> bool {
        matches!(self, Self::File(_) | Self::OwnFile)
    }

    /// Whether this is all that one of these files says.
    #[cfg(target_os = "linux")]
    pub fn is_text(text: &[u8]) -> bool {
        let files = GIT.iter().chain(SETTINGS).map(|(_, filler, _)| *filler);
        let files = files.chain(names_at_home().map(|(_, filler)| filler));
        files.into_iter().any(|filler| matches!(filler, Self::File(ours) if ours.as_bytes() == text))
    }
}

/// Git reads these in the folder of a repository and runs what the settings in them say, or
/// follows them to the settings of another folder. A missing one is as good as what is given
/// here: a repository whose common part is in itself, and no settings.
const GIT: &[(&str, Filler, Yes)] = &[
    ("config", Filler::File(""), Yes::Opens),
    ("config.worktree", Filler::File(""), Yes::ChangesNothing),
    ("commondir", Filler::File(".\n"), Yes::ChangesNothing),
    ("hooks", Filler::Folder, Yes::Opens),
];

/// A folder with what counts in every project, for the person or for the sandbox itself.
pub struct Kept {
    folder: PathBuf,
    whole: Yes,
    /// What stays protected in it while somebody works right there.
    parts: &'static [(&'static str, Filler, Yes)],
    /// A folder in it with rules of its own.
    apart: Option<&'static str>,
}

/// Skills, commands, agents and output styles can bring hooks and a mode of their own, and those
/// of the person count without a question. The others tell the model what to do.
const SETTINGS: &[(&str, Filler, Yes)] = &[
    ("settings.json", Filler::File("{}\n"), Yes::ChangesNothing),
    ("AGENTS.md", Filler::File(""), Yes::Opens),
    ("CLAUDE.md", Filler::File(""), Yes::Opens),
    ("agents", Filler::Folder, Yes::Opens),
    ("commands", Filler::Folder, Yes::Opens),
    ("output-styles", Filler::Folder, Yes::Opens),
    ("rules", Filler::Folder, Yes::Opens),
    ("skills", Filler::Folder, Yes::Opens),
];

/// What is in the cache of a project runs there.
const CACHE: &[(&str, Filler, Yes)] = &[("sandbox", Filler::Folder, Yes::ChangesNothing)];

impl Kept {
    /// Ours. Naming it, or something in it, opens nothing. With `BLINKCODE_HOME` our data lies there
    /// too. It is hidden, and the program itself opens the folder for long outputs in it.
    pub fn settings(folder: PathBuf) -> Self {
        Self { folder, whole: Yes::ChangesNothing, parts: SETTINGS, apart: Some("data") }
    }

    /// The person's own for other agents too, which we read as well.
    pub fn shared(folder: PathBuf) -> Self {
        Self { folder, whole: Yes::Opens, parts: SETTINGS, apart: None }
    }

    pub fn cache(folder: PathBuf) -> Self {
        Self { folder, whole: Yes::ChangesNothing, parts: CACHE, apart: None }
    }
}

/// Whether the caller can open a protected place by naming it. What decides where Git finds its
/// settings can't be opened: who changes that needs no other place any more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Yes {
    Opens,
    ChangesNothing,
}

#[derive(Debug, Default)]
pub struct Plan {
    /// By their real paths, the outer before the inner, so that the more exact path counts.
    pub rules: Vec<(PathBuf, Rule)>,
    /// Protected places that don't exist. The command must not make them.
    pub missing: Vec<(PathBuf, Filler)>,
    /// Places in those, or in protected ones that exist, which the caller opened and which don't
    /// exist yet. The command may make these.
    pub opened: Vec<(PathBuf, Filler)>,
    /// The folders around them that don't exist yet either, the outer before the inner. The
    /// command may make them, and nothing else in them.
    pub around: Vec<PathBuf>,
}

pub struct Wanted<'a> {
    pub cwd: &'a Path,
    /// The places as the person saw them. See [`settled`].
    pub writable: &'a [PathBuf],
    /// Beats those, also where one of them names a place inside.
    pub read_only: &'a [PathBuf],
    pub hidden: &'a [PathBuf],
    /// Readable, though they lie in a hidden folder.
    pub shown: &'a [PathBuf],
    /// Writable, and nobody's project.
    pub ours: &'a [PathBuf],
    /// What [`at_home`] gives.
    pub at_home: &'a [AtHome],
    /// The folders of the `PATH`. They only count where the home folder is open too: in a project lie tools of its
    /// own, such as those of a virtual environment.
    pub on_path: &'a [PathBuf],
    pub kept: &'a [Kept],
    /// Whether something is only ours, put there to keep a missing place from being made.
    pub is_placeholder: &'a dyn Fn(&Path) -> bool,
    pub lookup: &'a Lookup,
}

impl Plan {
    pub fn new(wanted: &Wanted<'_>) -> Result<Self, String> {
        let mut plan = Self::default();
        let absolute = |path: &PathBuf| wanted.lookup.real(&wanted.cwd.join(path));
        let cwd = wanted.lookup.real(wanted.cwd);
        // By its name, and where that leads.
        let by_name = |path: &PathBuf| match (path.parent(), path.file_name()) {
            (Some(folder), Some(name)) => absolute(&folder.to_owned()).join(name),
            _ => absolute(path),
        };
        let fixed: Vec<_> =
            wanted.read_only.iter().flat_map(|path| [by_name(path), absolute(path)]).collect();
        let is_fixed = |path: &Path| fixed.iter().any(|place| path.starts_with(place));
        // What isn't there can't be written to. The command says so itself when it tries.
        let writable: Vec<_> = wanted.writable.iter().map(absolute).collect();
        let settle = |path: &PathBuf| Ok((settled(&wanted.cwd.join(path), &writable)?, kind(path)));
        let mut named = wanted.writable.iter().map(settle).collect::<Result<Vec<_>, String>>()?;
        named.retain(|(path, _)| !is_fixed(path));
        let roots: Vec<_> = named.iter().map(|(path, _)| path.clone()).filter(|root| root.exists()).collect();
        plan.rules.extend(roots.iter().map(|root| (root.clone(), Rule::Writable)));
        plan.rules.extend(wanted.ours.iter().map(|folder| (absolute(folder), Rule::Writable)));
        plan.rules.extend(wanted.shown.iter().map(|place| (absolute(place), Rule::ReadOnly)));
        plan.rules.extend(wanted.hidden.iter().map(|place| (absolute(place), Rule::Hidden)));
        plan.sort();

        let mut guard = Guard {
            wanted,
            asked: &plan,
            named: &named,
            found: Self::default(),
            closed: vec![],
            strict: true,
        };
        let temporary = [std::env::temp_dir(), "/tmp".into(), "/var/tmp".into()];
        let temporary = temporary.map(|folder| wanted.lookup.real(&folder));
        for root in roots.iter().filter(|root| root.is_dir()) {
            // The temporary folder isn't a project, unless the work happens right there.
            guard.strict = !temporary.contains(root) || *root == cwd;
            guard.project(root)?;
        }
        guard.strict = true;
        guard.homes(&roots, &cwd)?;
        for place in &fixed {
            guard.inside(&roots, place, Filler::Folder, Yes::ChangesNothing)?;
        }
        guard.elsewhere();
        // Whichever of its places was looked at first, one that is closed anywhere is closed.
        let mut opened = std::mem::take(&mut guard.found.opened);
        // Nor can one be made behind a link that leads nowhere.
        let leads_nowhere = |path: &Path| {
            path.ancestors()
                .skip(1)
                .find(|part| part.symlink_metadata().is_ok())
                .is_some_and(Path::is_symlink)
        };
        opened.retain(|(path, _)| !guard.closed.contains(path) && !leads_nowhere(path));
        let around = |path: &Path| -> Vec<_> {
            let missing = path.ancestors().skip(1).take_while(|folder| guard.is_missing(folder));
            missing.map(Path::to_owned).collect()
        };
        let around = opened.iter().flat_map(|(path, _)| around(path)).collect();
        let Guard { found, closed, .. } = guard;
        plan.rules.retain(|(path, rule)| *rule != Rule::Writable || !closed.contains(path));
        // The part of a repository that belongs to a worktree is opened without being named.
        let holds = |(path, rule): &(PathBuf, Rule)| *rule != Rule::Writable || !is_fixed(path);
        plan.rules.extend(found.rules.into_iter().filter(holds));
        plan.missing = found.missing;
        (plan.opened, plan.around) = (opened, around);
        plan.sort();
        plan.leave_out_needless();
        plan.pin();
        Ok(plan)
    }

    /// The rule that counts for a place: that of the nearest folder around it.
    pub fn rule(&self, place: &Path) -> Option<Rule> {
        self.rules.iter().rev().find(|(path, _)| place.starts_with(path)).map(|(_, rule)| *rule)
    }

    fn sort(&mut self) {
        // Counted once for each: there are hundreds, and this is done for every command.
        self.rules.sort_by_cached_key(|(path, rule)| (path.components().count(), path.clone(), *rule));
        self.rules.dedup_by(|later, earlier| {
            let same = later.0 == earlier.0;
            if same {
                earlier.1 = later.1;
            }
            same
        });
        self.missing.sort();
        self.missing.dedup();
        self.opened.sort();
        self.opened.dedup();
        self.around.sort();
        self.around.dedup();
    }

    /// What lies in a writable folder is writable without a rule of its own. On Linux each rule is
    /// a mount. A program that replaces a file, as Git does, can't replace a mount, and between
    /// our look and the mount a command that still runs could put a link there.
    fn leave_out_needless(&mut self) {
        let mut needed: Vec<(PathBuf, Rule)> = Vec::new();
        for (path, rule) in std::mem::take(&mut self.rules) {
            // Looked for only where it counts: comparing each of some hundred with all the others takes long.
            let around = || needed.iter().rev().find(|(outer, _)| path.starts_with(outer));
            if rule != Rule::Writable || around().is_none_or(|(_, around)| *around != Rule::Writable) {
                needed.push((path, rule));
            }
        }
        self.rules = needed;
    }

    /// Every folder around a protected or a hidden place stays where it is. Somewhere else, the
    /// next command would find it without its rule.
    fn pin(&mut self) {
        let paths = |wanted: fn(Rule) -> bool| {
            self.rules.iter().filter(move |(_, rule)| wanted(*rule)).map(|(path, _)| path)
        };
        let writable: Vec<_> = paths(|rule| rule == Rule::Writable).collect();
        let around: Vec<_> = paths(|rule| matches!(rule, Rule::ReadOnly | Rule::Hidden))
            .chain(self.missing.iter().map(|(path, _)| path))
            .flat_map(|place| place.ancestors().skip(1))
            // Few of the places to hide lie in a writable folder, and asking for the rule is slow.
            .filter(|folder| writable.iter().any(|root| folder.starts_with(root)))
            .filter(|folder| matches!(self.rule(folder), Some(Rule::Writable | Rule::Pinned)))
            .filter(|folder| folder.is_dir())
            .map(|folder| (folder.to_owned(), Rule::Pinned))
            .collect();
        self.rules.extend(around);
        self.sort();
    }
}

struct Guard<'a> {
    wanted: &'a Wanted<'a>,
    /// What the caller wants. Only that can open a hidden folder: something protected in it
    /// stays hidden, however exact its path is.
    asked: &'a Plan,
    /// What the caller wants to be writable, and what to make of each that doesn't exist.
    named: &'a [(PathBuf, Filler)],
    found: Plan,
    /// Named places that stay closed.
    closed: Vec<PathBuf>,
    /// Whether a place that is missing or a link matters here.
    strict: bool,
}

impl Guard<'_> {
    fn project(&mut self, root: &Path) -> Result<(), String> {
        for place in PROTECTED {
            self.place(root, Path::new(place), Filler::Folder, Yes::Opens)?;
        }
        let git = root.join(".git");
        if git.is_dir() && !git.is_symlink() && !(self.wanted.is_placeholder)(&git) {
            self.git(&git)?;
        } else {
            // Without a repository there is nothing to protect in it, so there can't be one. In
            // a worktree it is a file that says where the repository is.
            self.place(root, Path::new(".git"), Filler::Folder, Yes::ChangesNothing)?;
        }
        if let Some((_, entry)) = crate::repository::entry_of(root)
            && self.asked.rule(&entry) == Some(Rule::Writable)
        {
            // The part of the repository that belongs to this worktree.
            self.found.rules.push((entry.clone(), Rule::Writable));
            self.each(&entry, GIT)?;
            self.place(&entry, Path::new("gitdir"), Filler::File(""), Yes::ChangesNothing)?;
        }
        if is_git_folder(root) { self.git(root) } else { Ok(()) }
    }

    fn git(&mut self, folder: &Path) -> Result<(), String> {
        self.each(folder, GIT)?;
        // Each submodule and each worktree has settings of its own, and commands for this
        // project have no business there.
        ["modules", "worktrees"]
            .iter()
            .try_for_each(|others| self.place(folder, Path::new(others), Filler::Folder, Yes::ChangesNothing))
    }

    /// Each place that lies in a writable folder.
    fn homes(&mut self, roots: &[PathBuf], cwd: &Path) -> Result<(), String> {
        let lookup = self.wanted.lookup;
        // By its name, and where that leads.
        let mut places = BTreeMap::new();
        for (folder, name, filler) in self.wanted.at_home {
            let has_to_be_itself = has_to_be_itself(name);
            for place in [folder.join(name), lookup.real(folder).join(name)] {
                let real = lookup.real(&place);
                if !has_to_be_itself && !self.is_open_with(roots, &real, folder) {
                    continue;
                }
                if has_to_be_itself || place == real {
                    places.insert(place, *filler);
                }
                places.insert(real, *filler);
            }
        }
        for folder in self.wanted.on_path {
            let real = lookup.real(folder);
            if self.wanted.at_home.iter().any(|(home, _, _)| self.is_open_with(roots, &real, home)) {
                places.entry(real).or_insert(Filler::Folder);
            }
        }
        for (place, filler) in places {
            // A folder that is itself such a place was opened on purpose.
            self.inside(roots, &place, filler, Yes::Opens)?;
        }
        for Kept { folder, whole, parts, .. } in self.wanted.kept {
            let folder = lookup.real(folder);
            // Then the rest of it has to stay open. So it does for a project below it.
            let is_worked_in = cwd.starts_with(&folder);
            if !is_worked_in {
                self.close_if(&folder, *whole);
                self.inside(roots, &folder, Filler::Folder, *whole)?;
            }
            for (part, filler, yes) in *parts {
                let yes = if *whole == Yes::Opens { *whole } else { *yes };
                let part = folder.join(part);
                // People keep some of these in a project of their own and put a link here.
                let led = lookup.real(&part);
                if is_worked_in {
                    self.inside(roots, &part, *filler, yes)?;
                }
                if led != part {
                    self.inside(roots, &led, *filler, yes)?;
                }
            }
        }
        Ok(())
    }

    /// Whether the home folder is open by the same yes as this place.
    fn is_open_with(&self, roots: &[PathBuf], place: &Path, home: &Path) -> bool {
        let around = roots.iter().filter(|root| place.starts_with(root));
        let nearest = around.max_by_key(|root| root.components().count());
        nearest.is_some_and(|root| self.wanted.lookup.real(home).starts_with(root))
    }

    /// What the caller names where nothing around it is writable, and that doesn't exist yet. On Linux that has
    /// to be a file: a folder that was there already is no news to `mkdir`, and we would take it away again.
    fn elsewhere(&mut self) {
        let can_be_made = |filler: &Filler| {
            cfg!(target_os = "macos") || matches!(filler, Filler::File(_) | Filler::OwnFile)
        };
        for (path, filler) in self.named.iter().filter(|(_, filler)| can_be_made(filler)) {
            if self.is_missing(path) && !self.is_hidden(path) && self.rule(path) != Some(Rule::Writable) {
                self.found.opened.push((path.clone(), *filler));
            }
        }
    }

    /// Protects a place if it lies in a writable folder.
    fn inside(&mut self, roots: &[PathBuf], path: &Path, filler: Filler, yes: Yes) -> Result<(), String> {
        let inside = roots.iter().filter_map(|root| Some((root, path.strip_prefix(root).ok()?)));
        let inside = inside.filter(|(_, rest)| !rest.as_os_str().is_empty());
        match inside.max_by_key(|(root, _)| root.components().count()) {
            Some((root, rest)) => self.place(root, rest, filler, yes),
            None => Ok(()),
        }
    }

    fn each(&mut self, base: &Path, places: &[(&str, Filler, Yes)]) -> Result<(), String> {
        places.iter().try_for_each(|(place, filler, yes)| self.place(base, Path::new(place), *filler, *yes))
    }

    fn close(&mut self, place: &Path) {
        let apart = |kept: &Kept| Some(self.wanted.lookup.real(&kept.folder).join(kept.apart?));
        let apart: Vec<_> = self.wanted.kept.iter().filter_map(apart).collect();
        let is_apart = |named: &Path| {
            apart
                .iter()
                .any(|folder| folder != place && folder.starts_with(place) && named.starts_with(folder))
        };
        let inside = self.named.iter().filter(|(named, _)| named.starts_with(place) && !is_apart(named));
        self.closed.extend(inside.map(|(named, _)| named.clone()));
    }

    fn close_if(&mut self, place: &Path, yes: Yes) -> bool {
        let closes = yes == Yes::ChangesNothing;
        if closes {
            self.close(place);
        }
        closes
    }

    /// Lets the caller open this place, or some in it. `true` when nothing is left to protect.
    fn open(&mut self, place: &Path, yes: Yes) -> bool {
        if self.close_if(place, yes) {
            return false;
        }
        let mut is_open = false;
        for (named, filler) in self.named.iter().filter(|(named, _)| named.starts_with(place)) {
            // Hidden wins, also when what was named is the more exact path.
            if self.is_hidden(named) {
                self.closed.push(named.clone());
            } else if named == place {
                is_open = true;
            } else if self.is_missing(named) {
                self.found.opened.push((named.clone(), *filler));
            }
        }
        is_open
    }

    /// What counts for a place without the ones that stay closed.
    fn rule(&self, place: &Path) -> Option<Rule> {
        let counts = |(path, rule): &&(PathBuf, Rule)| {
            place.starts_with(path) && (*rule != Rule::Writable || !self.closed.contains(path))
        };
        self.asked.rules.iter().rev().find(counts).map(|(_, rule)| *rule)
    }

    /// A project in a hidden folder is open, and so is what was named in it.
    fn is_hidden(&self, path: &Path) -> bool {
        let is_open_in = |hidden: &Path| {
            let roots = self.asked.rules.iter().filter(|(_, rule)| *rule == Rule::Writable);
            roots.map(|(root, _)| root).any(|root| {
                root != hidden && root.starts_with(hidden) && root != path && path.starts_with(root)
            })
        };
        let hidden = self.wanted.hidden.iter();
        hidden
            .map(|hidden| self.wanted.lookup.real(&self.wanted.cwd.join(hidden)))
            .any(|hidden| path.starts_with(&hidden) && !is_open_in(&hidden))
    }

    fn is_missing(&self, path: &Path) -> bool {
        path.symlink_metadata().is_err() || (self.wanted.is_placeholder)(path)
    }

    /// Walks to the place without following links, since a link inside a writable folder can be
    /// replaced by something else.
    fn place(&mut self, base: &Path, place: &Path, filler: Filler, yes: Yes) -> Result<(), String> {
        if self.open(&base.join(place), yes) {
            return Ok(());
        }
        let mut path = base.to_owned();
        for part in place {
            path.push(part);
            if self.rule(&path) == Some(Rule::Hidden) {
                return Ok(());
            }
            let is_last = path == base.join(place);
            // Of a longer path the first part that is missing can't be made.
            let filler = if is_last { filler } else { Filler::Folder };
            let Ok(about) = path.symlink_metadata() else {
                return self.missing(path, filler);
            };
            if about.is_symlink() {
                return self.link(path);
            }
            if (self.wanted.is_placeholder)(&path) {
                return self.missing(path, filler);
            }
            // A file stays as it is, like a protected one.
            if !about.is_dir() {
                break;
            }
        }
        self.found.rules.push((path, Rule::ReadOnly));
        Ok(())
    }

    fn missing(&mut self, path: PathBuf, filler: Filler) -> Result<(), String> {
        if self.strict {
            self.found.missing.push((path, filler));
        }
        Ok(())
    }

    fn link(&mut self, path: PathBuf) -> Result<(), String> {
        // Seatbelt goes by names, so there a link can be kept as it is. A mount can't cover one.
        if cfg!(target_os = "macos") {
            let target = self.wanted.lookup.real(&path);
            if self.rule(&target) != Some(Rule::Hidden) {
                self.found.rules.push((target, Rule::ReadOnly));
            }
            self.found.rules.push((path, Rule::ReadOnly));
        } else if self.strict {
            return Err(format!(
                "{} is a symbolic link, which the sandbox can't keep a command from replacing. Put the \
                 folder or file itself there.",
                path.display()
            ));
        }
        Ok(())
    }
}

/// What a place is to be that doesn't exist yet: a folder when it is written as one, `skills/`.
fn kind(path: &Path) -> Filler {
    if path.as_os_str().as_bytes().ends_with(b"/") { Filler::Folder } else { Filler::File("") }
}

/// Where a place that was allowed really is. The person said yes to the path they saw. In a
/// folder that commands may write to, any part of it can have become a link since, to somewhere
/// they were never asked about. `writable` are the real paths of all that is allowed.
pub fn settled(path: &Path, writable: &[PathBuf]) -> Result<PathBuf, String> {
    let mut at = PathBuf::new();
    for part in path.components() {
        if part == Component::ParentDir {
            at.pop();
            continue;
        }
        let next = at.join(part);
        if !next.is_symlink() {
            at = next;
            continue;
        }
        let leads_to = real(&next);
        if writable.iter().any(|root| at.starts_with(root)) && can_change(&at) {
            return Err(format!(
                "{} is allowed, but {} is a symbolic link to {}, and commands can change that link. Allow \
                 that place itself, or remove the link.",
                path.display(),
                next.display(),
                leads_to.display()
            ));
        }
        at = leads_to;
    }
    Ok(at)
}

/// Not those of the system, such as `/tmp` on macOS, however much is allowed.
fn can_change(folder: &Path) -> bool {
    let name = std::ffi::CString::new(folder.as_os_str().as_bytes());
    // SAFETY: only asks, and the name ends with a zero byte.
    name.is_ok_and(|name| unsafe { libc::access(name.as_ptr(), libc::W_OK) } == 0)
}

fn is_git_folder(folder: &Path) -> bool {
    folder.join("HEAD").is_file() && folder.join("objects").is_dir() && folder.join("refs").is_dir()
}

/// Real paths, each looked up once. The places of one command lie in the same few folders, and
/// walking down to them each time took longer than anything else of ours. Made anew for each
/// command, since any folder can become something else.
#[derive(Default)]
pub struct Lookup(RefCell<HashMap<PathBuf, PathBuf>>);

impl Lookup {
    /// The same as [`real`].
    pub fn real(&self, path: &Path) -> PathBuf {
        if let Some(found) = self.0.borrow().get(path) {
            return found.clone();
        }
        let has_dots = path.components().any(|part| part == Component::ParentDir);
        let found = match (path.parent(), path.file_name()) {
            // Put together anew, because with a slash at its end a link looks like the folder behind it.
            (Some(folder), Some(name)) if !has_dots && !folder.join(name).is_symlink() => {
                self.real(folder).join(name)
            }
            _ => real(path),
        };
        self.0.borrow_mut().insert(path.to_owned(), found.clone());
        found
    }
}

/// The path without links and dots. Of a path that isn't there, as far as it is.
pub fn real(path: &Path) -> PathBuf {
    let mut rest = Vec::new();
    for known in path.ancestors() {
        if let Ok(mut real) = known.canonicalize() {
            let has_dots = rest.contains(&Component::ParentDir);
            for part in rest.iter().rev() {
                // Out of a folder that isn't there leads nothing yet, but it may come.
                match part {
                    Component::ParentDir => _ = real.pop(),
                    _ => real.push(part),
                }
            }
            // Behind the dots there can be places that exist again.
            return if has_dots { self::real(&real) } else { real };
        }
        match known.components().next_back() {
            Some(part @ (Component::Normal(_) | Component::ParentDir)) => rest.push(part),
            _ => break,
        }
    }
    path.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn plan(root: &Path, writable: &[&str], hidden: &[&str]) -> Result<Plan, String> {
        let at = |names: &[&str]| names.iter().map(|name| root.join(name)).collect::<Vec<_>>();
        Plan::new(&Wanted {
            cwd: root,
            writable: &at(writable),
            read_only: &[],
            hidden: &at(hidden),
            shown: &[],
            ours: &[],
            at_home: &[],
            on_path: &[],
            kept: &[],
            is_placeholder: &|_| false,
            lookup: &Lookup::default(),
        })
    }

    fn folder(dirs: &[&str]) -> (tempfile::TempDir, PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        dirs.iter().for_each(|dir| fs::create_dir_all(root.join(dir)).unwrap());
        (folder, root)
    }

    #[test]
    fn the_more_exact_path_counts() {
        let (_keep, root) = folder(&["a/b/c", "d"]);
        let plan = plan(&root, &["a", "a/b/c"], &["a/b", "d", "none"]).unwrap();
        let rule = |place: &str| plan.rule(&root.join(place));
        assert!(rule("a/x") <= Some(Rule::Pinned) && rule("a/x").is_some());
        assert_eq!(rule("a/b/x"), Some(Rule::Hidden));
        assert!(rule("a/b/c/x") <= Some(Rule::Pinned) && rule("a/b/c/x").is_some());
        assert_eq!(rule("d/x"), Some(Rule::Hidden));
        assert_eq!(rule("none"), Some(Rule::Hidden));
        assert_eq!(rule("other"), None);
        let both = super::Plan::new(&Wanted {
            cwd: &root,
            writable: &[root.join("d")],
            read_only: &[],
            hidden: &[root.join("d")],
            shown: &[],
            ours: &[],
            at_home: &[],
            on_path: &[],
            kept: &[],
            is_placeholder: &|_| false,
            lookup: &Lookup::default(),
        });
        assert_eq!(both.unwrap().rule(&root.join("d/x")), Some(Rule::Hidden), "a refusal wins a tie");
    }

    #[test]
    fn places_that_run_something_are_protected_there_or_not() {
        let (_keep, root) = folder(&["p/.git/hooks", "p/.claude", "q"]);
        fs::write(root.join("p/.git/config"), "").unwrap();
        let plan = plan(&root, &["p", "q"], &[]).unwrap();
        let rule = |place: &str| plan.rule(&root.join(place));
        for place in ["p/.git/config", "p/.git/hooks/pre-commit", "p/.claude/settings.json"] {
            assert_eq!(rule(place), Some(Rule::ReadOnly), "{place}");
        }
        assert_eq!(rule("p/.git"), Some(Rule::Pinned));
        assert_eq!(rule("p/.git/index"), Some(Rule::Pinned));
        let missing = |place: &str| plan.missing.iter().any(|(path, _)| *path == root.join(place));
        assert!(missing("p/.mcp.json") && missing("p/.vscode") && missing("q/.git") && missing("q/.claude"));
        assert!(!missing("p/.claude") && !missing("p/.git"));
    }

    /// A folder between a writable one and a protected place must not become writable by being
    /// kept in its place.
    #[test]
    fn keeping_a_folder_in_place_opens_nothing() {
        let (_keep, root) = folder(&["p/.claude/worktrees/w"]);
        let plan = plan(&root, &["p", "p/.claude/worktrees/w"], &[]).unwrap();
        assert_eq!(plan.rule(&root.join("p/.claude/worktrees/x")), Some(Rule::ReadOnly));
        assert_eq!(plan.rule(&root.join("p/.claude/worktrees/w/x")), Some(Rule::Pinned));
    }

    /// What is protected in a hidden folder must not bring it back.
    #[test]
    fn only_the_caller_opens_a_hidden_folder() {
        let (_keep, root) = folder(&["p/.git/hooks", "p/.git/modules", "p/.claude"]);
        fs::write(root.join("p/.git/config"), "").unwrap();
        let hidden = plan(&root, &["p"], &["p/.git"]).unwrap();
        for place in ["p/.git/config", "p/.git/hooks", "p/.git/modules", "p/.git/x"] {
            assert_eq!(hidden.rule(&root.join(place)), Some(Rule::Hidden), "{place}");
        }
        assert!(!hidden.missing.iter().any(|(path, _)| path.starts_with(root.join("p/.git"))));
        assert_eq!(hidden.rule(&root.join("p/.claude")), Some(Rule::ReadOnly));
    }

    /// Somebody hides their home folder and works in a project there.
    #[test]
    fn a_place_opens_in_a_project_that_lies_in_a_hidden_folder() {
        let (_keep, root) = folder(&["h/p/.vscode", "h/.vscode"]);
        let named = ["h/p", "h/p/.vscode/tasks.json", "h/.vscode/tasks.json"];
        let plan = plan(&root, &named, &["h"]).unwrap();
        assert_ne!(plan.rule(&root.join("h/p/x")), Some(Rule::Hidden));
        assert_eq!(plan.rule(&root.join("h/x")), Some(Rule::Hidden));
        let opened: Vec<_> = plan.opened.iter().map(|(path, _)| path.clone()).collect();
        assert_eq!(opened, [root.join("h/p/.vscode/tasks.json")]);
    }

    /// The first submodule or worktree of a repository would bring settings and hooks that nobody has seen.
    #[test]
    fn what_a_repository_has_not_yet_is_not_made() {
        let (_keep, root) = folder(&["p/.git/hooks"]);
        let plan = plan(&root, &["p"], &[]).unwrap();
        for name in ["modules", "worktrees"] {
            let place = (root.join("p/.git").join(name), Filler::Folder);
            assert!(plan.missing.contains(&place), "{name}: {:?}", plan.missing);
        }
    }

    #[test]
    fn a_link_in_the_place_of_a_protected_folder() {
        let (_keep, root) = folder(&["p", "elsewhere"]);
        std::os::unix::fs::symlink(root.join("elsewhere"), root.join("p/.claude")).unwrap();
        let plan = plan(&root, &["p"], &[]);
        if cfg!(target_os = "macos") {
            assert_eq!(plan.unwrap().rule(&root.join("elsewhere/x")), Some(Rule::ReadOnly));
        } else {
            assert!(plan.unwrap_err().contains(".claude is a symbolic link"));
        }
    }

    #[test]
    fn real_paths_of_things_that_are_not_there() {
        let (_keep, root) = folder(&["a"]);
        std::os::unix::fs::symlink(root.join("a"), root.join("link")).unwrap();
        assert_eq!(real(&root.join("link/x/y")), root.join("a/x/y"));
        let lookup = Lookup::default();
        for path in ["link/x/y", "link/x/z", "link/", "link", "link/.", "a/", "a/../link/x", "none/x", "."] {
            let path = root.join(path);
            assert_eq!(lookup.real(&path), real(&path), "{}", path.display());
            assert_eq!(Lookup::default().real(&path), real(&path), "alone: {}", path.display());
        }
        assert_eq!(real(Path::new("/")), Path::new("/"));
    }

    /// A folder that isn't there yet can be made, and then the dots lead out of it.
    #[test]
    fn dots_lead_out_of_no_opened_place() {
        let (_keep, root) = folder(&["p/.git/hooks", "p/.claude"]);
        fs::write(root.join("p/.git/config"), "").unwrap();
        let plan = plan(&root, &["p", "p/.claude/x/../../.git/commondir"], &[]).unwrap();
        assert!(plan.opened.is_empty(), "{:?} around {:?}", plan.opened, plan.around);
    }

    /// A yes is for the path the person saw, not for what a command made of it since.
    #[test]
    fn an_opened_place_that_became_a_link_opens_nothing() {
        let (_keep, root) = folder(&["p/.vscode", "home"]);
        fs::write(root.join("home/.zshrc"), "").unwrap();
        std::os::unix::fs::symlink(root.join("home/.zshrc"), root.join("p/.vscode/tasks.json")).unwrap();
        let plan = Plan::new(&Wanted {
            cwd: &root.join("p"),
            writable: &[root.join("p"), root.join("p/.vscode/tasks.json")],
            read_only: &[],
            hidden: &[],
            shown: &[],
            ours: &[],
            at_home: &[(root.join("home"), ".zshrc", Filler::File(""))],
            on_path: &[],
            kept: &[],
            is_placeholder: &|_| false,
            lookup: &Lookup::default(),
        });
        let why = plan.unwrap_err();
        assert!(why.contains("tasks.json is a symbolic link to") && why.contains("home/.zshrc"), "{why}");
    }

    /// Whichever of the two the walk comes to first.
    #[test]
    fn our_settings_in_a_place_that_can_be_opened_stay_closed() {
        let (_keep, root) = folder(&["p/.blinkcode"]);
        let plan = Plan::new(&Wanted {
            cwd: &root.join("p"),
            writable: &[root.join("p"), root.join("p/.blinkcode/agents/x.md")],
            read_only: &[],
            hidden: &[],
            shown: &[],
            ours: &[],
            at_home: &[],
            on_path: &[],
            kept: &[Kept::settings(root.join("p/.blinkcode"))],
            is_placeholder: &|_| false,
            lookup: &Lookup::default(),
        })
        .unwrap();
        assert!(plan.opened.is_empty(), "{:?}", plan.opened);
    }

    /// What is there runs in other projects.
    #[test]
    fn work_in_our_cache_opens_none_of_a_project() {
        let (_keep, root) = folder(&["cache/sandbox/project"]);
        let plan = Plan::new(&Wanted {
            cwd: &root.join("cache"),
            writable: &[root.join("cache")],
            read_only: &[],
            hidden: &[],
            shown: &[],
            ours: &[],
            at_home: &[],
            on_path: &[],
            kept: &[Kept::cache(root.join("cache"))],
            is_placeholder: &|_| false,
            lookup: &Lookup::default(),
        })
        .unwrap();
        assert_eq!(plan.rule(&root.join("cache/sandbox/project/x")), Some(Rule::ReadOnly));
    }

    /// A folder that was allowed is a project of its own, with places to protect, and stays put.
    #[test]
    fn a_file_in_a_writable_folder_needs_no_rule() {
        let (_keep, root) = folder(&["p/out", "p/.claude/skills", "p/secret/open"]);
        fs::write(root.join("p/file"), "").unwrap();
        fs::write(root.join("p/.mcp.json"), "").unwrap();
        let writable =
            ["p", "p/out", "p/file", "p/.claude/skills", "p/.mcp.json", "p/secret/open", "p/secret"];
        let plan = plan(&root, &writable, &["p/secret"]).unwrap();
        let has_rule = |place: &str| plan.rules.iter().any(|(path, _)| *path == root.join(place));
        for place in ["p", "p/out", "p/.claude", "p/.claude/skills", "p/secret", "p/secret/open"] {
            assert!(has_rule(place), "{place}: {:?}", plan.rules);
        }
        for place in ["p/file", "p/.mcp.json"] {
            assert!(!has_rule(place), "{place}: {:?}", plan.rules);
            assert!(plan.rule(&root.join(place)) <= Some(Rule::Pinned), "{place}");
        }
    }

    #[test]
    fn a_path_is_real_also_behind_dots_that_lead_nowhere_yet() {
        let (_keep, root) = folder(&["a/x", "b"]);
        std::os::unix::fs::symlink(root.join("a/x"), root.join("link")).unwrap();
        for (path, expected) in [
            ("none/../b", "b"),
            ("a/none/../../b/new", "b/new"),
            ("a/none/deep/../../../link", "a/x"),
            ("none/../link/new", "a/x/new"),
            ("link/../y", "a/y"),
            ("none/../../none", "../none"),
        ] {
            let expected = if let Some(up) = expected.strip_prefix("../") {
                root.parent().unwrap().join(up)
            } else {
                root.join(expected)
            };
            assert_eq!(real(&root.join(path)), expected, "{path}");
            assert_eq!(Lookup::default().real(&root.join(path)), expected, "{path}");
        }
    }

    /// Only a link that a command can have made is in doubt.
    #[test]
    fn a_link_counts_where_no_command_can_change_it() {
        let (_keep, root) = folder(&["p/out", "elsewhere", "links"]);
        let link = |to: &str, at: &str| {
            std::os::unix::fs::symlink(root.join(to), root.join(at)).unwrap();
            root.join(at)
        };
        let (project, inside) = (link("p", "links/p"), link("elsewhere", "p/changed"));
        let writable = [root.join("p"), root.join("elsewhere")];
        assert_eq!(settled(&project, &writable), Ok(root.join("p")));
        assert_eq!(settled(&project.join("out/new"), &writable), Ok(root.join("p/out/new")));
        assert_eq!(settled(&project.join("none/../out"), &writable), Ok(root.join("p/out")));
        for path in [inside.clone(), inside.join("new"), project.join("changed"), inside.join("../p")] {
            assert!(settled(&path, &writable).is_err(), "{}", path.display());
        }
        assert_eq!(settled(&inside, &writable[1..]), Ok(root.join("elsewhere")));
        // One of the system stays what it is, however much is allowed.
        if Path::new("/tmp").is_symlink() {
            assert_eq!(settled(Path::new("/tmp/x"), &["/".into()]), Ok("/private/tmp/x".into()));
        }
    }
}
