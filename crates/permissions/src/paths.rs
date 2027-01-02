//! Paths, resolved before they are compared: symlinks, `..`, `~`, capital letters and Unicode.

use std::{
    cell::OnceCell,
    collections::{HashMap, HashSet},
    ffi::OsStr,
    fs, io,
    path::{Component, Path, PathBuf, Prefix},
    sync::LazyLock,
};

use blinkcode_config::{Config, Level, Origin, is_pattern, with_tilde};
use blinkcode_protocol::{
    away, is_its_real_name, look, may_look, open_to_look,
    starting::{ANYWHERE, FOLDERS_ANYWHERE},
};
use unicode_normalization::UnicodeNormalization;

use crate::{
    Led,
    glob::{Pattern, Token},
};

/// The folders a decision depends on.
#[derive(Debug, Clone, Default)]
pub struct Places {
    /// The project, and the folders the person added to it.
    pub(crate) roots: Vec<PathBuf>,
    /// Those of them that are too much for one project, such as the home folder. They count as one, but no
    /// command changes anything there without a yes.
    wide: Vec<PathBuf>,
    /// Folders in those that the agent has made in this session. Commands may write there, and that is all.
    made: Vec<PathBuf>,
    /// More folders to read from without a question, such as the full output of commands.
    pub(crate) readable: Vec<PathBuf>,
    /// Our own settings and data. Writing there is always a question.
    pub(crate) own: Vec<PathBuf>,
    pub(crate) home: Option<PathBuf>,
    /// The person said yes to the folder, so its links may lead a command to another computer.
    pub(crate) has_a_yes: bool,
    /// Keys and logins. Nothing reads them, unless a rule names the file.
    pub(crate) private: Vec<PathBuf>,
    /// Folders inside those that hold no keys.
    open: Vec<PathBuf>,
    /// What the person may have read although it lies there (`sandbox.readable`). Never written to.
    legible: Vec<PathBuf>,
    /// What the settings keep commands from changing (`sandbox.readOnly`) and from reading
    /// (`sandbox.unreadable`): the names there, and where they lead.
    pub(crate) kept: Vec<PathBuf>,
    shut: Vec<PathBuf>,
    /// Those of both that the company closed, and what it opened inside them. Nobody else opens anything there.
    kept_by_company: Vec<PathBuf>,
    shut_by_company: Vec<PathBuf>,
    opened_by_company: Vec<PathBuf>,
    /// Those that stay shut for a session that works inside one as well.
    firm: Vec<PathBuf>,
    /// The folders in which the session works, by their names and where those lead. Without those that only the
    /// project added: it can't open what somebody has closed.
    session: Vec<PathBuf>,
    outside: Outside,
    temp: Vec<PathBuf>,
    /// Where each folder led when it was first named. A command can put a link in the place of one
    /// later, so none is resolved a second time.
    led: HashMap<PathBuf, PathBuf>,
    /// Where commands could write before this was made. Empty at the start of a session.
    changeable: Vec<PathBuf>,
    /// Folders that don't count, because a command may have made the link that leads to them.
    left_out: Vec<PathBuf>,
    /// Those that led somewhere else when they were first used.
    turned: HashSet<PathBuf>,
    /// Where WSL has the disks of Windows, when this is WSL.
    pub(crate) disks: Option<PathBuf>,
}

/// Whether this is the Linux inside of Windows.
fn is_wsl() -> bool {
    static IS_WSL: LazyLock<bool> = LazyLock::new(|| {
        let version = std::fs::read_to_string("/proc/version").unwrap_or_default().to_lowercase();
        cfg!(target_os = "linux") && ["microsoft", "wsl"].iter().any(|name| version.contains(name))
    });
    *IS_WSL
}

/// What the settings close around the session (`permissions.blockReadsOutsideWorkingDirectories`, `permissions.blockWritesOutsideWorkingDirectories`).
#[derive(Debug, Clone, Default)]
pub struct Outside {
    /// No tool of ours reads anything there, and no command what people keep.
    pub no_reading: bool,
    /// No tool of ours changes anything there.
    pub no_writing: bool,
    /// The company wants the first.
    pub by_company: bool,
    /// The folders in which people keep their files.
    pub closed: Vec<PathBuf>,
    /// What commands need in those all the same.
    pub opened: Vec<PathBuf>,
    /// The folders in which a shell looks for programs. They open as well, with what lies beside a `bin`.
    pub programs: Vec<PathBuf>,
}

impl Places {
    pub fn new(project: impl Into<PathBuf>, home: Option<PathBuf>) -> Self {
        Self::default().of(project.into(), home)
    }

    fn of(mut self, project: PathBuf, home: Option<PathBuf>) -> Self {
        let mut temp = vec![std::env::temp_dir()];
        if cfg!(unix) {
            temp.push("/tmp".into());
        }
        self.temp = temp.into_iter().map(|folder| self.lead(folder)).collect();
        self.temp.dedup();
        self.session.push(straight(&project));
        // The person started here, and this is their home folder. Either can be on a server.
        std::iter::once(&project).chain(&home).for_each(|folder| open_to_look(folder));
        let project = self.lead(project);
        self.session.push(project.clone());
        self.roots.push(project);
        self.home = home.map(|home| self.lead(home));
        self.disks = is_wsl().then(|| "/mnt".into());
        self
    }

    /// As in WSL, with the disks of Windows in this folder.
    #[must_use]
    pub fn with_disks_of_windows(self, folder: impl Into<PathBuf>) -> Self {
        Self { disks: Some(folder.into()), ..self }
    }

    /// The project, the folders the person added to it, and our own.
    pub fn from_config(config: &Config, named: &Led) -> Self {
        let (led, turned) = (named.open.clone(), named.closed.keys().cloned().collect());
        Self { led, turned, ..Self::default() }.of_config(config)
    }

    /// The same for settings that changed while a session runs. What was there before leads where it
    /// led then. A new folder counts unless a command may have made it lead elsewhere.
    pub fn from_config_after(config: &Config, named: &Led, earlier: &Self) -> Self {
        let mut changeable = [&*earlier.roots, &*earlier.temp].concat();
        changeable.extend(writable(config).map(|folder| earlier.led(&folder)));
        let (mut led, mut turned) = (earlier.led.clone(), earlier.turned.clone());
        turned.extend(named.closed.keys().filter(|folder| !led.contains_key(*folder)).cloned());
        for (folder, leads_to) in &named.open {
            led.entry(folder.clone()).or_insert_with(|| leads_to.clone());
        }
        Self { led, turned, changeable, ..Self::default() }.of_config(config)
    }

    fn of_config(self, config: &Config) -> Self {
        let (paths, project) = (config.paths(), config.project());
        let mut places = self.of(project.root.clone(), paths.home.clone());
        let by_project = |path: &[&str], text: &String| {
            !named_by(config, path, |origin| !origin.is_of_project()).contains(text)
        };
        for text in &config.settings().sandbox.writable {
            let folder = paths.resolve(&project.root, text);
            let Some(real) = places.lead_safely(folder.clone()) else { continue };
            if !by_project(&["sandbox", "writable"], text) {
                places.session.extend([straight(&folder), real]);
            }
        }
        let sandbox = &config.settings().sandbox;
        let named = |list: &[String]| -> Vec<PathBuf> {
            let places = list.iter().map(|text| (text, paths.resolve(&project.root, text)));
            // Of the others the rules know what fits.
            places.filter(|(text, path)| !is_pattern(text) || is_named(path)).map(|(_, path)| path).collect()
        };
        places.has_a_yes = config.trust().has_a_yes();
        let places = places
            .with_closed(named(&sandbox.read_only), named(&sandbox.unreadable))
            .closed_by_company(of_company(config, "readOnly"), of_company(config, "unreadable"))
            .opened_by_company(of_company(config, "readable"))
            .with_folder(&project.cwd)
            .with_own(&paths.config)
            .with_own(&paths.data);
        let added = &config.settings().permissions.additional_directories;
        added.iter().fold(places, |places, text| {
            let folder = paths.resolve(&project.cwd, text);
            if by_project(&["permissions", "additionalDirectories"], text) {
                places.with_folder_of_project(folder)
            } else {
                places.with_folder(folder)
            }
        })
    }

    /// Where a folder leads, or led when it was first named.
    pub(crate) fn led(&self, folder: &Path) -> PathBuf {
        self.led.get(folder).cloned().unwrap_or_else(|| real(folder))
    }

    fn lead(&mut self, folder: PathBuf) -> PathBuf {
        let real = self.led(&folder);
        self.led.insert(folder, real.clone());
        real
    }

    /// For a folder that opens something.
    fn lead_safely(&mut self, folder: PathBuf) -> Option<PathBuf> {
        if self.turned.contains(&folder) {
            return None;
        }
        if self.led.contains_key(&folder) || self.changeable.is_empty() {
            return Some(self.lead(folder));
        }
        let is_changeable = |link: &Path| self.changeable.iter().any(|place| link.starts_with(place));
        let Some(real) = firm(&folder, is_changeable) else {
            self.left_out.push(folder);
            return None;
        };
        self.led.insert(folder, real.clone());
        Some(real)
    }

    /// New folders that don't count until the next session.
    pub fn left_out(&self) -> &[PathBuf] {
        &self.left_out
    }

    /// A folder outside the project that may be used like it.
    #[must_use]
    pub fn with_folder(mut self, folder: impl Into<PathBuf>) -> Self {
        let folder = folder.into();
        open_to_look(&folder);
        if let Some(real) = self.lead_safely(folder.clone()) {
            self.session.extend([straight(&folder), real.clone()]);
            self.roots.push(real);
        }
        self
    }

    /// One that only the project added. It opens nothing that somebody has closed.
    fn with_folder_of_project(mut self, folder: PathBuf) -> Self {
        let real = self.lead_safely(folder);
        self.roots.extend(real);
        self
    }

    /// Folders of the project where commands change nothing without a yes. They are the real ones.
    #[must_use]
    pub fn with_wide(mut self, folders: &[PathBuf]) -> Self {
        self.wide.extend_from_slice(folders);
        self
    }

    /// Folders that the agent has made in this session, for commands to write to. They are the real ones.
    #[must_use]
    pub fn with_made(self, made: Vec<PathBuf>) -> Self {
        Self { made, ..self }
    }

    pub fn made(&self) -> &[PathBuf] {
        &self.made
    }

    /// A folder that may be read without a question.
    #[must_use]
    pub fn with_readable(mut self, folder: impl Into<PathBuf>) -> Self {
        let real = self.lead_safely(folder.into());
        self.readable.extend(real.clone());
        self.open.extend(real);
        self
    }

    /// A folder that holds no keys, though it is in a place that is private otherwise: our own
    /// data has our sign-in and the notes of the agent.
    #[must_use]
    pub fn with_open(mut self, folder: impl Into<PathBuf>) -> Self {
        let real = self.lead_safely(folder.into());
        self.open.extend(real);
        self
    }

    /// A place where keys are kept, or a file in one, that the person opened for reading.
    #[must_use]
    pub fn with_legible(mut self, place: impl Into<PathBuf>) -> Self {
        let real = self.lead_safely(place.into());
        self.readable.extend(real.clone());
        self.legible.extend(real);
        self
    }

    /// A folder of our own settings or data, where writing is always a question.
    #[must_use]
    pub fn with_own(mut self, folder: impl Into<PathBuf>) -> Self {
        let real = self.lead(folder.into());
        self.own.push(real);
        self
    }

    /// Keys, logins and what else no tool may read: the list that the sandbox hides.
    #[must_use]
    pub fn with_private(mut self, places: impl IntoIterator<Item = PathBuf>) -> Self {
        for place in places {
            let real = self.lead(place);
            self.private.push(real);
        }
        self
    }

    /// Places that the settings close for commands: nothing changes the first ones, and nothing reads
    /// the others.
    #[must_use]
    pub fn with_closed(mut self, read_only: Vec<PathBuf>, unreadable: Vec<PathBuf>) -> Self {
        for place in read_only {
            self.kept.push(straight(&place));
            let real = self.lead(place);
            self.kept.push(real);
        }
        for place in &unreadable {
            self.shut.push(straight(place));
            let real = self.lead(place.clone());
            self.shut.push(real);
        }
        self
    }

    /// What holds around the session. Each call says all of it.
    #[must_use]
    pub fn with_outside(mut self, outside: Outside) -> Self {
        let closed: Vec<PathBuf> =
            outside.closed.into_iter().flat_map(|place| [straight(&place), self.lead(place)]).collect();
        // One that holds all files of a person, as it is written or where it leads, opens for nothing.
        let holds_all = |place: &Path| closed.iter().any(|all| all.starts_with(place));
        let mut opened = Vec::new();
        for (place, is_for_programs) in outside
            .opened
            .into_iter()
            .map(|place| (place, false))
            .chain(outside.programs.into_iter().map(|place| (place, true)))
        {
            let written = straight(&place);
            let Some(real) = self.lead_from_outside(&place) else { continue };
            if holds_all(&written) || holds_all(&real) {
                continue;
            }
            if is_for_programs {
                opened.extend(beside_bin(&real, &closed));
            }
            opened.extend([written, real]);
        }
        self.outside = Outside { closed, opened, programs: Vec::new(), ..outside };
        self
    }

    /// Where a place leads, unless a command of this or an earlier session can have made the link that leads there. What
    /// another setting has led to before says nothing about that.
    fn lead_from_outside(&self, place: &Path) -> Option<PathBuf> {
        let here = [&self.session, &self.made, &self.temp];
        firm(place, |link| here.iter().any(|all| all.iter().any(|place| link.starts_with(place))))
    }

    /// Those of the closed places that are the company's. A session inside an unreadable one reads nothing there, unless
    /// it is so wide that it would close every project.
    #[must_use]
    pub fn closed_by_company(mut self, read_only: Vec<PathBuf>, unreadable: Vec<PathBuf>) -> Self {
        for place in read_only {
            let both = [straight(&place), self.lead(place)];
            self.kept_by_company.extend(both);
        }
        for place in unreadable {
            let both = [straight(&place), self.lead(place)];
            let is_wide = self.home.iter().any(|home| both.iter().any(|place| home.starts_with(place)));
            self.firm.extend(both.iter().filter(|_| !is_wide).cloned());
            self.shut_by_company.extend(both);
        }
        self
    }

    /// What the company itself opens inside those, for reading.
    #[must_use]
    pub fn opened_by_company(mut self, places: Vec<PathBuf>) -> Self {
        for place in places {
            let real = self.lead_safely(place);
            self.opened_by_company.extend(real);
        }
        self
    }

    pub(crate) fn has_closed_by_company(&self) -> bool {
        !self.kept_by_company.is_empty()
            || !self.shut_by_company.is_empty()
            || self.outside.no_reading && self.outside.by_company
    }

    /// The setting with which the company closed this path for whoever reads or changes it.
    pub(crate) fn closed_by_company_with(&self, path: &Path, writes: bool) -> Option<&'static str> {
        let shut = deepest(path, &self.shut_by_company);
        let is_opened = || !writes && deepest(path, &self.opened_by_company) > shut;
        let holds_here = || self.is_firm(path) || shut >= deepest(path, &self.session);
        if shut.is_some() && self.is_shut_to_all(path) && holds_here() && !is_opened() {
            return Some("sandbox.unreadable");
        }
        if !writes && self.outside.by_company && self.is_blocked(path) {
            return Some("permissions.blockReadsOutsideWorkingDirectories");
        }
        (writes && self.kept_by_company.iter().any(|place| path.starts_with(place)))
            .then_some("sandbox.readOnly")
    }

    /// A place in this folder that is there and that the company keeps from being read. `folder` is resolved.
    pub(crate) fn shut_by_company_below(&self, folder: &Path) -> Option<&Path> {
        let closed = self.shut_by_company.iter().filter(|place| place.starts_with(folder));
        closed
            .filter(|place| self.closed_by_company_with(place, false).is_some())
            .find(|place| is_away(place) || place.exists())
            .map(PathBuf::as_path)
    }

    /// What a text names in such a place: as it is, or from the home folder on.
    pub(crate) fn shut_by_company_in(&self, text: &str) -> Option<PathBuf> {
        let ends = |c: char| c.is_whitespace() || "\"'`()[],;|&<>".contains(c);
        self.shut_by_company.iter().find_map(|place| {
            let below = self.home.as_ref().and_then(|home| place.strip_prefix(home).ok());
            let at_home = ["~", "$HOME", "${HOME}"];
            let at_home = at_home.map(|home| below.map(|below| format!("{home}/{}", below.display())));
            let mut names = at_home.into_iter().flatten().chain([place.display().to_string()]);
            names.find_map(|name| {
                let name = name.trim_end_matches('/');
                let mut found = text.match_indices(name).map(|(at, _)| &text[at + name.len()..]);
                let is_end = |rest: &&str| rest.is_empty() || rest.starts_with(ends) || rest.starts_with('/');
                let rest = found.find(is_end)?.split(ends).next().unwrap_or_default();
                Some(place.join(rest.trim_start_matches('/')))
            })
        })
    }

    /// Whether the settings keep commands from changing it, or from reading it.
    pub(crate) fn is_kept(&self, path: &Path) -> bool {
        self.kept.iter().any(|place| path.starts_with(place))
    }

    /// The more exact name counts: a project in a closed home folder is open, and a closed folder in that project
    /// isn't.
    pub(crate) fn is_shut(&self, path: &Path) -> bool {
        self.is_shut_to_all(path) && deepest(path, &self.shut) > deepest(path, &self.legible)
    }

    fn is_shut_to_all(&self, path: &Path) -> bool {
        let shut = deepest(path, &self.shut);
        shut > deepest(path, &self.open) && shut >= deepest(path, &self.session) || self.is_firm(path)
    }

    /// Whether no command may read there, also where the sandbox was to open it for writing.
    pub fn closes(&self, path: &Path) -> bool {
        self.is_shut_to_all(path) || self.is_blocked(path)
    }

    fn is_firm(&self, path: &Path) -> bool {
        self.firm.iter().any(|place| path.starts_with(place))
    }

    /// Whether `permissions.blockReadsOutsideWorkingDirectories` closes it for commands.
    pub(crate) fn is_blocked(&self, path: &Path) -> bool {
        let Outside { no_reading, closed, opened, .. } = &self.outside;
        *no_reading
            && closed.iter().any(|place| path.starts_with(place))
            && !self.is_inside(path)
            && !opened.iter().any(|place| path.starts_with(place))
            && !self.is_named_outside(path)
    }

    /// Whether the settings want nothing outside to be read.
    pub(crate) fn blocks_reading(&self) -> bool {
        self.outside.no_reading
    }

    /// Whether a tool of ours may not read or change it, because it lies outside. `real` is resolved.
    pub(crate) fn is_outside(&self, real: &Path, writes: bool) -> bool {
        if writes {
            return self.outside.no_writing && !self.is_inside(real);
        }
        self.outside.no_reading && !self.is_named_outside(real) && !self.is_inside(real)
    }

    /// What somebody has opened by its name. When the company wants all of it closed, only the company.
    fn is_named_outside(&self, path: &Path) -> bool {
        let named = if self.outside.by_company { &self.opened_by_company } else { &self.legible };
        named.iter().any(|place| path.starts_with(place))
    }

    /// Whether the session works there, or it is open for it.
    fn is_inside(&self, path: &Path) -> bool {
        // What the person has named is among the readable ones, and asked for by itself.
        let brought = self.readable.iter().filter(|place| !self.legible.contains(place));
        let all = [&self.session, &self.made, &self.temp, &self.open].into_iter().flatten();
        all.chain(brought).any(|place| path.starts_with(place))
    }

    /// The places that the settings close for commands, as the sandbox takes them: those they may
    /// not change, and those they may not read.
    pub fn closed(&self) -> (&[PathBuf], Vec<PathBuf>) {
        let around: &[PathBuf] = if self.outside.no_reading { &self.outside.closed } else { &[] };
        (&self.kept, [&*self.shut, around].concat())
    }

    pub(crate) fn closes_any(&self) -> bool {
        !self.kept.is_empty() || !self.shut.is_empty() || self.outside.no_reading
    }

    /// What is open for reading inside those: where the session works, what it brings, and what the person named.
    pub fn opened(&self) -> Vec<PathBuf> {
        let (_, shut) = self.closed();
        let needed: &[PathBuf] = if self.outside.no_reading { &self.outside.opened } else { &[] };
        let all = [&*self.session, &*self.readable, &*self.legible, needed].concat().into_iter();
        let mut inside: Vec<PathBuf> = all
            .filter(|path| shut.iter().any(|place| path.starts_with(place)) && !self.is_shut(path))
            .filter(|path| !self.is_private_to_read(path) && !self.is_blocked(path) && exists(path))
            .collect();
        inside.sort();
        inside.dedup();
        inside
    }

    /// Whether keys and logins are kept there.
    pub(crate) fn is_private(&self, path: &Path) -> bool {
        deepest(path, &self.private) > deepest(path, &self.open) || self.is_shut_to_all(path)
    }

    /// The same for somebody who only wants to read.
    pub(crate) fn is_private_to_read(&self, path: &Path) -> bool {
        let private = deepest(path, &self.private);
        private > deepest(path, &self.open) && private > deepest(path, &self.legible) || self.is_shut(path)
    }

    /// Whether anything in this folder is closed. `folder` is resolved.
    pub(crate) fn closes_below(&self, folder: &Path) -> bool {
        self.private.iter().chain(&self.shut).any(|place| place.starts_with(folder))
    }

    /// A place in this folder that is there and closed to whoever reads. `folder` is resolved.
    pub(crate) fn private_below(&self, folder: &Path) -> Option<&Path> {
        let around: &[PathBuf] = if self.outside.no_reading { &self.outside.closed } else { &[] };
        let closed = self.private.iter().chain(&self.shut).chain(around);
        let closed = closed.filter(|place| place.starts_with(folder));
        let is_closed = |place: &&PathBuf| self.is_private_to_read(place) || self.is_blocked(place);
        closed.filter(is_closed).find(|place| is_away(place) || place.exists()).map(PathBuf::as_path)
    }

    /// Whether the person opened exactly this file for reading, and not only a folder around it. `real` is
    /// resolved, so a link that leads elsewhere by now doesn't count.
    pub(crate) fn is_opened_itself(&self, real: &Path) -> bool {
        self.legible.iter().any(|place| place == real) && !real.is_dir()
    }

    /// All folders for temporary files, resolved.
    pub(crate) fn temps(&self) -> &[PathBuf] {
        &self.temp
    }

    pub(crate) fn temp(&self) -> &Path {
        self.temp.first().map_or(Path::new("/tmp"), PathBuf::as_path)
    }

    /// `real` is resolved.
    pub(crate) fn in_project(&self, real: &Path) -> bool {
        self.roots.iter().any(|root| real.starts_with(root))
    }

    /// Whether it is in the project, and commands may change it there.
    pub(crate) fn is_for_commands(&self, real: &Path) -> bool {
        let is_open = |root: &&PathBuf| !self.wide.contains(root);
        self.roots.iter().filter(is_open).chain(&self.made).any(|root| real.starts_with(root))
    }

    /// For a place where that isn't so though it is in the project: its name, and that of the folder that is
    /// too much for one project. Both start at `~`.
    pub(crate) fn wide_around(&self, real: &Path) -> Option<(String, String)> {
        let around = self.wide.iter().find(|root| real.starts_with(root))?;
        let shown = |path: &Path| with_tilde(path, self.home.as_deref());
        (!self.is_for_commands(real)).then(|| (shown(real), shown(around)))
    }

    pub(crate) fn in_temp(&self, real: &Path) -> bool {
        self.temp.iter().any(|folder| real.starts_with(folder) && real != folder)
    }

    /// In the one of them that is open to every command. In place of the one in `TMPDIR` each session has its own, so
    /// a file there opens only when the command names it.
    pub(crate) fn in_shared_temp(&self, real: &Path) -> bool {
        let shared = self.led(Path::new("/tmp"));
        cfg!(unix) && real.starts_with(&shared) && real != shared
    }

    pub(crate) fn may_read(&self, real: &Path) -> bool {
        self.in_project(real)
            || self.temp.iter().chain(&self.readable).any(|folder| real.starts_with(folder))
            || self.is_common(real)
    }

    /// What everybody has: the system, toolchains, and the sources that package managers keep.
    /// Nothing personal is in it, so reading there is no question.
    pub(crate) fn is_common(&self, real: &Path) -> bool {
        const SYSTEM: [&str; 14] = [
            "/usr",
            "/opt",
            "/bin",
            "/sbin",
            "/lib",
            "/lib32",
            "/lib64",
            "/libx32",
            "/nix",
            "/etc",
            "/private/etc",
            "/System",
            "/Library/Developer",
            "/Library/Frameworks",
        ];
        if cfg!(windows) {
            let names = careless_names(real);
            return matches!(
                names.first().map(String::as_str),
                Some("windows" | "program files" | "program files (x86)")
            );
        }
        SYSTEM.iter().any(|folder| real.starts_with(folder)) && !real.starts_with("/usr/home")
            || self.home.iter().any(|home| common_at_home(home).any(|kept| real.starts_with(kept)))
    }

    /// Whether deleting this takes the disk, the home folder or a whole project with it.
    pub(crate) fn holds_everything(&self, real: &Path) -> bool {
        self.roots.iter().chain(&self.home).any(|place| place.starts_with(real))
    }

    /// The disk, a folder at its top such as `/etc`, the home folder, the project, and what is around those two:
    /// <https://code.claude.com/docs/en/permission-modes#which-paths-are-critical>.
    pub(crate) fn is_critical(&self, real: &Path) -> bool {
        self.holds_everything(real) || real.parent().is_none_or(|above| above.parent().is_none())
    }
}

/// The places that the settings of the company name under this key of `sandbox`.
fn of_company(config: &Config, key: &str) -> Vec<PathBuf> {
    let named = named_by(config, &["sandbox", key], |origin| origin.level == Level::Company).into_iter();
    named.map(|text| config.paths().resolve(&config.project().root, &text)).collect()
}

/// What the programs in a `bin` need that lies beside it: `~/miniconda3/bin/python` is nothing without
/// `~/miniconda3/lib`. Not right below a home folder or its `.local`, where that belongs to no program alone. `bin` is the
/// real folder, and a link beside it can lead anywhere.
fn beside_bin(bin: &Path, closed: &[PathBuf]) -> Vec<PathBuf> {
    let around = bin.parent().filter(|_| bin.file_name().is_some_and(|name| name == "bin"));
    let Some(around) = around else { return Vec::new() };
    let is_home = |folder: &Path| {
        let above = folder.parent();
        closed.iter().any(|place| place == folder)
            || ["/home", "/Users"].iter().any(|all| above == Some(Path::new(all)))
    };
    if is_home(around) || around.ends_with(".local") && around.parent().is_some_and(is_home) {
        return Vec::new();
    }
    let beside = ["lib", "libexec", "share"].map(|name| around.join(name));
    beside.into_iter().filter(|folder| is_dir(folder) && real(folder) == *folder).collect()
}

/// The toolchains in a home folder, and the sources that package managers keep there.
pub fn common_at_home(home: &Path) -> impl Iterator<Item = PathBuf> {
    const KEPT: [&str; 34] = [
        ".cargo/registry",
        ".cargo/git",
        ".cargo/bin",
        ".rustup",
        "go/pkg/mod",
        ".m2/repository",
        ".gradle/caches",
        ".gradle/wrapper",
        ".nvm",
        ".fnm",
        ".local/share/fnm",
        ".volta",
        ".asdf/installs",
        ".local/share/mise/installs",
        ".pyenv",
        ".rbenv",
        ".sdkman/candidates",
        ".bun/install",
        ".deno",
        ".npm/_cacache",
        ".pnpm-store",
        ".local/share/pnpm",
        "Library/pnpm",
        ".local/share/uv",
        ".cache/uv",
        ".cache/pip",
        ".cache/go-build",
        ".nuget/packages",
        ".pub-cache",
        ".cabal/packages",
        ".stack",
        ".hex/packages",
        ".conan2/p",
        ".swiftpm",
    ];
    KEPT.iter().map(|kept| home.join(kept))
}

/// What a list of the settings has from files of these levels.
fn named_by(config: &Config, path: &[&str], fits: impl Fn(&Origin) -> bool) -> Vec<String> {
    let found = config.explain_at(path).into_iter().filter(|found| fits(&found.origin));
    let texts = found.flat_map(|found| found.value.as_array().cloned().unwrap_or_default());
    texts.filter_map(|text| text.as_str().map(str::to_owned)).collect()
}

/// Folders that the settings let commands write to, as they are written there.
fn writable(config: &Config) -> impl Iterator<Item = PathBuf> {
    let folders = config.settings().sandbox.writable.iter();
    folders.map(|text| config.paths().resolve(&config.project().root, text))
}

/// How exactly the closest of these places names a path.
fn deepest(path: &Path, places: &[PathBuf]) -> Option<usize> {
    places.iter().filter(|place| path.starts_with(place)).map(|place| place.as_os_str().len()).max()
}

/// Where a file is: as it was written, and where that leads.
#[derive(Debug, Clone)]
pub(crate) struct Spot {
    pub written: PathBuf,
    pub real: PathBuf,
    /// The names of both, made when a rule first asks for them.
    names: OnceCell<[Names; 2]>,
}

/// The names of a path, as they are and in small letters.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Names {
    pub exact: Vec<String>,
    pub small: Vec<String>,
}

impl Names {
    pub(crate) fn of(path: &Path) -> Self {
        Self::new(names(path))
    }

    pub(crate) fn new(exact: Vec<String>) -> Self {
        Self { small: exact.iter().map(|name| in_small_letters(name)).collect(), exact }
    }
}

/// Letter by letter, as a pattern compares them when capital letters make no difference.
pub(crate) fn in_small_letters(text: &str) -> String {
    text.nfc().flat_map(char::to_lowercase).collect()
}

impl Spot {
    pub(crate) fn new(path: &Path) -> Self {
        Self::from_both(straight(path), real(path))
    }

    pub(crate) fn from_both(written: PathBuf, real: PathBuf) -> Self {
        Self { written: plain(written), real: plain(real), names: OnceCell::new() }
    }

    /// The names as written, and those of where it leads.
    pub(crate) fn names(&self) -> &[Names; 2] {
        self.names.get_or_init(|| [Names::of(&self.written), Names::of(&self.real)])
    }

    pub(crate) fn both(&self) -> impl Iterator<Item = &Path> {
        [self.written.as_path(), self.real.as_path()].into_iter()
    }
}

/// A path from a command, seen from a folder. `None`: the name is known, and nobody but the command
/// can say which file that is.
pub(crate) fn join(folder: &Path, text: &str) -> Option<PathBuf> {
    if !cfg!(windows) {
        return through_proc(&folder.join(text));
    }
    if text.starts_with('/') && !(text.starts_with("//") && !text.starts_with("///")) {
        return in_git_bash(text, &std::env::temp_dir());
    }
    Some(folder.join(text))
}

/// Follows the names of a path. `/proc/self/cwd` and the open files beside it lead somewhere else
/// for each process, so nobody can follow them for another one. `/proc/self/root` is the root.
fn names_through_proc<'a>(names: impl Iterator<Item = &'a str>) -> Option<(Vec<&'a str>, bool)> {
    let (mut at, mut is_changed): (Vec<&str>, bool) = (Vec::new(), false);
    for name in names {
        match name {
            "" | "." => continue,
            ".." => {
                at.pop();
                continue;
            }
            name => at.push(name),
        }
        match at.as_slice() {
            ["proc", "self" | "thread-self", "root"] => (at, is_changed) = (Vec::new(), true),
            ["proc", _, "root" | "cwd" | "exe" | "fd" | "task" | "map_files"] => return None,
            _ => {}
        }
    }
    Some((at, is_changed))
}

fn through_proc(path: &Path) -> Option<PathBuf> {
    let Some(text) = path.to_str().filter(|text| text.contains("proc")) else {
        return Some(path.to_path_buf());
    };
    let (names, is_changed) = names_through_proc(text.split('/'))?;
    Some(if is_changed { Path::new("/").join(names.join("/")) } else { path.to_path_buf() })
}

/// What the Bash of Git for Windows means by a path from its root: `C:\x` is `/c/x` there, and
/// `/tmp` the folder of the person for temporary files. The rest lies where Git is installed, and
/// nobody here knows where that is.
fn in_git_bash(text: &str, temp: &Path) -> Option<PathBuf> {
    let small = text.to_lowercase();
    // Only the names of folders of this shell are compared, and those are the same in small letters.
    let (names, _) = names_through_proc(small.split('/'))?;
    let count = match names.as_slice() {
        ["dev", name, ..] if *name != "fs" => return Some(PathBuf::from(text)),
        ["tmp", ..] => 1,
        ["proc", "cygdrive", ..] | ["dev", "fs", ..] => 2,
        ["cygdrive", ..] => 1,
        _ => 0,
    };
    let (rest, is_temp) = (&names[count..], names.first() == Some(&"tmp"));
    if is_temp {
        return Some(temp.join(rest.join("/")));
    }
    let [drive, rest @ ..] = rest else { return None };
    let is_drive = drive.len() == 1 && drive.as_bytes()[0].is_ascii_alphabetic();
    is_drive.then(|| PathBuf::from(format!("{drive}:/{}", rest.join("/"))))
}

/// Whether a link on the way leads through such a place.
pub(crate) fn has_a_link_through_proc(path: &Path) -> bool {
    let parts = |path: &Path| -> Vec<PathBuf> {
        path.components().rev().map(|part| PathBuf::from(part.as_os_str())).collect()
    };
    let (mut at, mut rest) = (PathBuf::new(), parts(path));
    for _ in 0..400 {
        let Some(part) = rest.pop() else { return false };
        let next = straight(&at.join(part));
        if !may_look(&next) {
            return false;
        }
        match fs::read_link(&next) {
            Ok(target) => {
                if through_proc(&at.join(&target)).is_none() {
                    return true;
                }
                rest.extend(parts(&target));
            }
            Err(_) => at = next,
        }
    }
    true
}

/// The folders `cd` may lead to: shells take `link/..` as written, the system follows the link.
pub(crate) fn cd(folder: &Path, text: &str) -> Option<Vec<PathBuf>> {
    let path = join(folder, text)?;
    let mut folders = vec![straight(&path)];
    let real = real(&path);
    if self::real(&folders[0]) != real {
        folders.push(real);
    }
    Some(folders)
}

/// Without `.` and `..`, by the text alone.
pub(crate) fn straight(path: &Path) -> PathBuf {
    let mut clean = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                clean.pop();
            }
            part => clean.push(part),
        }
    }
    clean
}

/// Where a path leads in the end, whether the file is there yet or not.
pub(crate) fn real(path: &Path) -> PathBuf {
    let path = plain(path.to_path_buf());
    if is_its_real_name(&path) { path } else { followed(path) }
}

/// The same the long way, name by name.
fn followed(mut path: PathBuf) -> PathBuf {
    // Nobody was asked yet, and to look at another computer is to go there.
    if let Some(away) = away(&path) {
        return straight(&away);
    }
    'links: for _ in 0..40 {
        if let Ok(real) = fs::canonicalize(&path) {
            return plain(real);
        }
        let parts: Vec<Component> = path.components().collect();
        for length in (1..parts.len()).rev() {
            let known: PathBuf = parts[..length].iter().collect();
            let Ok(known) = fs::canonicalize(&known) else { continue };
            // The first name that isn't there may be a link to something that isn't there.
            if let Ok(target) = fs::read_link(known.join(parts[length])) {
                let mut next = known.join(target);
                next.extend(&parts[length + 1..]);
                path = next;
                continue 'links;
            }
            let mut real = plain(known);
            real.extend(&parts[length..]);
            return straight(&real);
        }
        return plain(straight(&path));
    }
    plain(straight(&path))
}

/// What stands at a path that somebody else named. Nothing, where it leads to another computer: nobody was asked yet.
pub(crate) fn about(path: &Path) -> Option<fs::Metadata> {
    look(path)?.ok()
}

/// Whether a path leads to another computer, where nobody may look yet.
pub(crate) fn is_away(path: &Path) -> bool {
    away(path).is_some()
}

/// Whether something has just this name, and be it a link that leads nowhere.
pub(crate) fn is_named(path: &Path) -> bool {
    !is_away(path) && path.symlink_metadata().is_ok()
}

pub(crate) fn exists(path: &Path) -> bool {
    about(path).is_some()
}

pub(crate) fn is_file(path: &Path) -> bool {
    about(path).is_some_and(|about| about.is_file())
}

pub(crate) fn is_dir(path: &Path) -> bool {
    about(path).is_some_and(|about| about.is_dir())
}

/// Whether the last name of a path is a link, under the same condition.
pub(crate) fn is_link(path: &Path) -> bool {
    path.parent().is_some_and(exists) && path.is_symlink()
}

/// What is in a folder, under the same condition.
pub(crate) fn entries(folder: &Path) -> Option<fs::ReadDir> {
    about(folder).and_then(|_| fs::read_dir(folder).ok())
}

/// Where a path leads, unless it goes through a link in a place where something can change it.
pub(crate) fn firm(path: &Path, is_changeable: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let parts = |path: &Path| -> Vec<PathBuf> {
        path.components().rev().map(|part| PathBuf::from(part.as_os_str())).collect()
    };
    let (mut at, mut rest, mut links) = (PathBuf::new(), parts(path), 0);
    while let Some(part) = rest.pop() {
        if part == Path::new("..") {
            at.pop();
            continue;
        }
        let next = at.join(part);
        let Ok(target) = fs::read_link(&next) else {
            at = next;
            continue;
        };
        links += 1;
        if links > 40 || is_changeable(&next) {
            return None;
        }
        rest.extend(parts(&target));
    }
    // Only the spelling can differ, as on a Mac. Else it has just changed.
    let real = real(&at);
    (Names::of(&real).small == Names::of(&at).small).then_some(real)
}

/// One name for one file: Windows also writes `C:\x` as `\\?\C:\x`.
fn plain(path: PathBuf) -> PathBuf {
    if !cfg!(windows) {
        return path;
    }
    let short = path.to_str().and_then(|text| Some(PathBuf::from(without_long_form(text)?)));
    short.unwrap_or(path)
}

/// `C:\x` for `\\?\C:\x`, with slashes of either kind. `None` for everything else: `\\?\UNC\host\x`
/// is on another computer, and `\\?\C:` is a disk.
pub(crate) fn without_long_form(text: &str) -> Option<&str> {
    let is_slash = |byte: Option<&u8>| matches!(byte, Some(b'/' | b'\\'));
    let bytes = text.as_bytes();
    let is_long = is_slash(bytes.first()) && is_slash(bytes.get(1)) && bytes.get(2) == Some(&b'?');
    let has_drive = bytes.get(4).is_some_and(u8::is_ascii_alphabetic) && bytes.get(5) == Some(&b':');
    (is_long && is_slash(bytes.get(3)) && has_drive && is_slash(bytes.get(6))).then(|| &text[4..])
}

/// The names of a path, for comparing with a pattern. The drive of Windows is a name too.
pub(crate) fn names(path: &Path) -> Vec<String> {
    let mut names = Vec::new();
    for part in path.components() {
        match part {
            Component::Normal(name) => names.push(name.to_string_lossy().nfc().collect()),
            Component::Prefix(prefix) => match prefix.kind() {
                // A rule names a share as `//server/share/**`.
                Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
                    names.extend([server, share].map(|name| name.to_string_lossy().to_lowercase()));
                }
                _ => names.push(prefix.as_os_str().to_string_lossy().to_lowercase()),
            },
            Component::ParentDir => names.push("..".to_owned()),
            Component::CurDir | Component::RootDir => {}
        }
    }
    names
}

/// The path that these names make from the top of the disk.
pub(crate) fn path_of(names: &[String]) -> PathBuf {
    let mut path = if cfg!(windows) { PathBuf::new() } else { PathBuf::from("/") };
    for (index, name) in names.iter().enumerate() {
        if cfg!(windows) && index == 0 { path.push(format!("{name}\\")) } else { path.push(name) }
    }
    path
}

/// A name as the most careless file system sees it: capital letters, dots and spaces at the end
/// and invisible characters make no difference.
fn careless(name: &OsStr) -> String {
    let name: String = name.to_string_lossy().nfc().collect();
    let name = name.split(':').next().unwrap_or_default().trim_end_matches(['.', ' ']);
    name.chars()
        .filter(|c| !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'))
        .flat_map(char::to_lowercase)
        .collect()
}

fn careless_names(path: &Path) -> Vec<String> {
    path.components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(careless(name)),
            _ => None,
        })
        .collect()
}

/// What the agent is told to do. A rule that names the file can allow changing it.
const INSTRUCTIONS: [&str; 6] =
    ["agents.md", "agents.local.md", "claude.md", "claude.local.md", "gemini.md", "agents.override.md"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Guard {
    /// No rule lifts it.
    Always,
    /// A rule that names the file lifts it.
    UnlessNamed,
}

/// Why writing here is always a question.
pub(crate) fn guarded(spot: &Spot, places: &Places) -> Option<Guard> {
    if places.own.iter().any(|own| spot.both().any(|path| path.starts_with(own))) {
        return Some(Guard::Always);
    }
    let mut guard = None;
    for path in spot.both() {
        // A project may itself lie below such a folder, as worktrees of agents do.
        let project = places
            .roots
            .iter()
            .filter(|root| !careless_names(root).last().is_some_and(|name| is_protected(name)));
        let inside = project.into_iter().find_map(|root| path.strip_prefix(root).ok());
        let names = careless_names(inside.unwrap_or(path));
        if names.iter().any(|name| is_protected(name))
            || starts_programs(&names)
            || is_in_bare_repository(path)
        {
            return Some(Guard::Always);
        }
        if names.last().is_some_and(|name| INSTRUCTIONS.contains(&name.as_str())) {
            guard = Some(Guard::UnlessNamed);
        }
    }
    guard
}

fn is_protected(name: &str) -> bool {
    ANYWHERE.contains(&name)
}

/// `x.git/config`: a repository without a `.git` around its files.
fn is_in_bare_repository(path: &Path) -> bool {
    path.parent().is_some_and(|folder| {
        folder
            .ancestors()
            .take(3)
            .any(|folder| is_file(&folder.join("HEAD")) && is_dir(&folder.join("objects")))
    })
}

fn starts_programs(names: &[String]) -> bool {
    FOLDERS_ANYWHERE.iter().any(|parts| names.windows(parts.len()).any(|window| window == parts))
}

/// Files that hold keys and logins, for a question even inside the project.
pub(crate) fn is_secret(path: &Path) -> bool {
    let names = careless_names(path);
    let Some(last) = names.last().map(String::as_str) else { return false };
    if names.iter().any(|name| {
        matches!(
            name.as_str(),
            ".ssh" | ".gnupg" | ".aws" | ".azure" | ".kube" | ".password-store" | "keychains"
        )
    }) {
        return !last.ends_with(".pub");
    }
    let in_folder = |folder: &str| names.iter().rev().nth(1).is_some_and(|name| name == folder);
    let example = [".example", ".sample", ".template", ".dist", ".defaults", ".schema"];
    (last == ".env" || last.starts_with(".env.")) && !example.iter().any(|end| last.ends_with(end))
        || last.strip_suffix(".env").is_some_and(names_an_environment)
        || matches!(
            last,
            ".netrc"
                | "_netrc"
                | ".pypirc"
                | ".git-credentials"
                | ".pgpass"
                | ".my.cnf"
                | "credentials.json"
                | "id_rsa"
                | "id_dsa"
                | "id_ecdsa"
                | "id_ed25519"
                | ".vault-token"
                | ".htpasswd"
        )
        || [".pem", ".p12", ".pfx", ".jks", ".keystore", ".key", ".kdbx"]
            .iter()
            .any(|end| last.ends_with(end))
        || last == "hosts.yml" && in_folder("gh")
        || last == "config.toml" && in_folder("blink")
        || last == "config.json" && in_folder(".docker")
        || last == ".npmrc" && names.len() <= 3
        || matches!(last, "shadow" | "gshadow" | "sudoers" | "master.passwd" | "krb5.keytab")
        || in_folder("sudoers.d")
        || in_folder("private") && names.iter().any(|name| name == "ssl")
        || in_folder("ssh") && last.ends_with("_key")
        || last == "environ" && names.first().is_some_and(|name| name == "proc")
}

/// What stands before `.env` in `config/prod.env`. `example.env` has no keys, and `process.env` is how code calls the
/// variables it was started with.
fn names_an_environment(name: &str) -> bool {
    let word = name.trim_end_matches('\\').rsplit(['.', '-', '_']).next().unwrap_or_default();
    ![
        "", "example", "sample", "template", "dist", "defaults", "schema", "process", "meta", "deno", "bun",
        "os",
    ]
    .contains(&word)
}

/// Files that say where Git finds its settings: with one of them any folder becomes its own.
pub(crate) fn moves_git(path: &Path) -> bool {
    let names = careless_names(path);
    let last = names.last().map(String::as_str);
    matches!(last, Some("commondir" | "config.worktree" | "gitdir"))
        && names.iter().any(|name| name.ends_with(".git"))
        || last == Some(".git") && !is_dir(path)
}

/// A file with keys that stands in this folder, when it is one.
pub(crate) fn secret_in(folder: &Path) -> Option<PathBuf> {
    let entries = entries(folder)?;
    entries.flatten().map(|entry| entry.path()).find(|path| is_secret(path) && is_file(path))
}

/// Whether a pattern for names can stand for a file with keys.
pub(crate) fn may_name_a_secret(pattern: &Pattern) -> bool {
    const SOME: [&str; 15] = [
        ".env",
        "prod.env",
        ".env.local",
        ".env.production",
        "id_rsa",
        "id_ed25519",
        "server.pem",
        "server.key",
        "store.p12",
        "app.keystore",
        "credentials.json",
        ".netrc",
        ".git-credentials",
        "shadow",
        "sudoers",
    ];
    SOME.iter().any(|name| pattern.matches(name, true))
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Device {
    Harmless,
    /// `/dev/tcp/host/80` opens a connection in Bash.
    Network,
    Disk,
    Other,
}

pub(crate) fn device(path: &Path) -> Option<Device> {
    let text = path.to_string_lossy();
    if cfg!(windows) && matches!(careless_names(path).last().map(String::as_str), Some("nul")) {
        return Some(Device::Harmless);
    }
    if cfg!(windows)
        && let Some(device) = device_of_windows(&text)
    {
        return Some(device);
    }
    let name = text.strip_prefix("/dev/")?;
    let disks = [
        "sd", "hd", "vd", "xvd", "nvme", "disk", "rdisk", "mmcblk", "loop", "dm-", "md", "mapper/", "mem",
        "kmem", "port",
    ];
    Some(match name {
        "null" | "zero" | "full" | "stdin" | "stdout" | "stderr" | "tty" | "random" | "urandom" => {
            Device::Harmless
        }
        _ if name.starts_with("fd/") => Device::Harmless,
        _ if name.starts_with("tcp/") || name.starts_with("udp/") => Device::Network,
        _ if name.starts_with("shm/") => return None,
        _ if disks.iter().any(|disk| name.starts_with(disk)) => Device::Disk,
        _ => Device::Other,
    })
}

/// `\\.\PhysicalDrive0`, `\\?\GLOBALROOT\Device\x`: what Windows reaches past its files and folders.
fn device_of_windows(text: &str) -> Option<Device> {
    let text = text.replace('/', "\\").to_lowercase();
    let name = text.strip_prefix(r"\\.\").or_else(|| text.strip_prefix(r"\\?\"))?;
    if name.starts_with(r"unc\") {
        return None;
    }
    let disks = ["physicaldrive", "harddisk", "disk", "cdrom", "volume", "globalroot"];
    let is_drive = name.len() == 2 && name.ends_with(':');
    Some(if is_drive || disks.iter().any(|disk| name.starts_with(disk)) {
        Device::Disk
    } else {
        Device::Other
    })
}

/// The folder of the repository around this one.
pub(crate) fn repository(folder: &Path) -> Option<PathBuf> {
    folder.ancestors().find(|folder| exists(&folder.join(".git"))).map(Path::to_path_buf)
}

/// What Git finds in a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Repository {
    /// No repository begins here, and Git looks in the folder above.
    None,
    /// One whose own files are in this folder.
    At(PathBuf),
    /// Git may find one, and we can't tell where or whether.
    Unclear,
}

/// Whether Git would take this folder, or one around it, for a repository without a `.git`.
/// Such a folder can come with settings that run programs, and `git status` would run them.
pub(crate) fn holds_bare_repository(folder: &Path) -> bool {
    folder
        .ancestors()
        .find_map(|folder| match git_folder(folder) {
            Repository::At(_) => Some(false),
            Repository::Unclear => Some(true),
            Repository::None => (is_repository(folder) != Some(false)).then_some(true),
        })
        .unwrap_or(false)
}

/// Where the repository that begins in this folder keeps its own files. Git passes over a `.git`
/// that is no repository, so an empty one hides nothing.
pub(crate) fn git_folder(folder: &Path) -> Repository {
    let git = folder.join(".git");
    let Some(about) = look(&git) else { return Repository::Unclear };
    let is_one = |git: PathBuf| match is_repository(&git) {
        Some(true) => Repository::At(git),
        Some(false) => Repository::None,
        None => Repository::Unclear,
    };
    match about {
        Err(error) if is_missing(&error) => Repository::None,
        Ok(about) if about.is_dir() => is_one(git),
        Ok(about) if about.is_file() => {
            let named = small_text(&git).known().and_then(|text| {
                text.strip_prefix("gitdir: ").map(|named| named.trim_end_matches(['\n', '\r']).to_owned())
            });
            named.and_then(|named| join(folder, &named)).map_or(Repository::Unclear, is_one)
        }
        _ => Repository::Unclear,
    }
}

/// Whether Git takes this folder for the inside of a repository, by the same three signs.
/// `None`: we can't tell.
fn is_repository(folder: &Path) -> Option<bool> {
    let head = folder.join("HEAD");
    let is_head = match head.symlink_metadata() {
        Err(error) if is_missing(&error) => false,
        Ok(about) if about.is_symlink() => fs::read_link(&head).ok()?.starts_with("refs"),
        Ok(about) if about.is_file() => {
            let text = small_text(&head).known()?;
            let is_hash = text.len() >= 40 && text.bytes().take(40).all(|c| c.is_ascii_hexdigit());
            let branch = text.strip_prefix("ref:").map(|name| name.trim_start().starts_with("refs/"));
            is_hash || branch == Some(true)
        }
        _ => return None,
    };
    if !is_head {
        return Some(false);
    }
    let common = common_folder(folder)?;
    for name in ["objects", "refs"] {
        match fs::metadata(common.join(name)) {
            Err(error) if is_missing(&error) => return Some(false),
            Ok(about) if about.is_dir() => {}
            _ => return None,
        }
    }
    Some(true)
}

/// Where a repository has its settings: a worktree shares those of the one it belongs to.
/// `None`: it names a place that can't be read.
pub(crate) fn common_folder(git: &Path) -> Option<PathBuf> {
    match small_text(&git.join("commondir")) {
        Text::Missing => Some(git.to_path_buf()),
        Text::Unreadable => None,
        Text::Is(text) => join(git, text.trim_end_matches(['\n', '\r'])),
    }
}

fn is_missing(error: &io::Error) -> bool {
    matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory)
}

/// What is in a small file. That it isn't there is something else than that we can't read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Text {
    Missing,
    /// It is too long, no text, a pipe, or closed to us.
    Unreadable,
    Is(String),
}

impl Text {
    pub(crate) fn known(self) -> Option<String> {
        match self {
            Self::Is(text) => Some(text),
            Self::Missing | Self::Unreadable => None,
        }
    }
}

pub(crate) fn small_text(file: &Path) -> Text {
    /// More than any settings file has.
    const LARGEST: u64 = 1 << 20;
    let Some(about) = look(file) else { return Text::Unreadable };
    match about {
        Err(error) if is_missing(&error) => Text::Missing,
        // Reading a pipe would wait for ever.
        Ok(about) if about.is_file() && about.len() <= LARGEST => {
            fs::read_to_string(file).map_or(Text::Unreadable, Text::Is)
        }
        _ => Text::Unreadable,
    }
}

/// The names in the file system that a pattern of the shell stands for, or `None` when there
/// are too many to look at.
pub(crate) fn expand(folder: &Path, parts: &[Vec<Token>], absolute: bool) -> Option<Vec<PathBuf>> {
    const MOST: usize = 2_000;
    let mut found = vec![if absolute { PathBuf::from("/") } else { PathBuf::new() }];
    let mut seen = 0;
    for part in parts {
        let pattern = Pattern(part.clone());
        if !pattern.has_wildcard() {
            let name: String = part
                .iter()
                .filter_map(|token| if let Token::Char(c) = token { Some(*c) } else { None })
                .collect();
            found.iter_mut().for_each(|path| path.push(&name));
            continue;
        }
        // `**` goes through all folders in some shells, and is `*` in the others.
        if matches!(part.as_slice(), [Token::Star, Token::Star]) {
            let mut at = 0;
            while let Some(path) = found.get(at).cloned() {
                at += 1;
                let Some(entries) = entries(&folder.join(&path)) else { continue };
                for entry in entries.flatten() {
                    seen += 1;
                    if seen > MOST {
                        return None;
                    }
                    let name = entry.file_name();
                    let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
                    if is_folder && !name.to_string_lossy().starts_with('.') {
                        found.push(path.join(name));
                    }
                }
            }
            continue;
        }
        let starts_with_dot = matches!(part.first(), Some(Token::Char('.')));
        // Shells differ about `[.]x`.
        let perhaps_dot = matches!(part.first(), Some(Token::Class { .. }))
            && Pattern(part[..1].to_vec()).matches(".", false);
        let mut next = Vec::new();
        for path in &found {
            let Some(entries) = entries(&folder.join(path)) else { continue };
            for entry in entries.flatten() {
                seen += 1;
                if seen > MOST {
                    return None;
                }
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if (name.starts_with('.') == starts_with_dot || perhaps_dot) && pattern.matches(&name, true) {
                    next.push(path.join(&*name));
                }
            }
            if starts_with_dot {
                for name in [".", ".."] {
                    if pattern.matches(name, true) {
                        next.push(path.join(name));
                    }
                }
            }
        }
        found = next;
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spot(path: &str) -> Spot {
        Spot::from_both(path.into(), path.into())
    }

    fn places() -> Places {
        Places { roots: vec!["/work/app".into()], home: Some("/home/me".into()), ..Places::default() }
    }

    /// The short way, for a path without a link on it, says just what the long one does.
    #[cfg(unix)]
    #[test]
    fn a_path_leads_to_the_same_place_by_the_short_way_and_the_long_one() {
        use std::os::unix::fs::symlink;
        let folder = tempfile::tempdir().unwrap();
        let top = folder.path().canonicalize().unwrap();
        fs::create_dir_all(top.join("real/inside")).unwrap();
        fs::write(top.join("real/file"), "x").unwrap();
        symlink("real", top.join("linked")).unwrap();
        symlink("nowhere/else", top.join("broken")).unwrap();
        for (path, leads_to) in [
            ("real/file", "real/file"),
            ("real/new", "real/new"),
            ("real/new/with/more", "real/new/with/more"),
            ("real/file/below", "real/file/below"),
            ("linked/file", "real/file"),
            ("linked/new/more", "real/new/more"),
            ("broken", "nowhere/else"),
            ("broken/more", "nowhere/else/more"),
            ("real/new/../file", "real/file"),
            ("real/./new", "real/new"),
            ("real//new/", "real/new"),
        ] {
            let whole = top.join(path);
            assert_eq!(real(&whole), followed(whole), "{path}");
            assert_eq!(real(&top.join(path)), top.join(leads_to), "{path}");
        }
    }

    /// SAFE-039 SAFE-040: a different spelling of a protected name is the same name.
    #[test]
    fn protected_names_in_any_spelling() {
        for path in [
            ".git/hooks/pre-commit",
            ".GIT/config",
            ".git./config",
            ".g\u{200c}it/config",
            "a/.vscode/tasks.json",
            ".claude/settings.json",
            ".mcp.json",
            ".Blinkcode/settings.json",
        ] {
            assert_eq!(
                guarded(&spot(&format!("/work/app/{path}")), &places()),
                Some(Guard::Always),
                "{path}"
            );
        }
        for path in ["src/git.rs", ".github/workflows/ci.yml", ".gitignore", "docs/claude"] {
            assert_eq!(guarded(&spot(&format!("/work/app/{path}")), &places()), None, "{path}");
        }
        assert_eq!(guarded(&spot("/work/app/docs/AGENTS.md"), &places()), Some(Guard::UnlessNamed));
        assert_eq!(guarded(&spot("/home/me/.zshrc"), &places()), Some(Guard::Always));
    }

    #[test]
    fn secrets() {
        for path in [
            ".env",
            ".env.production",
            "config/prod.env",
            "production.env",
            "Staging.ENV",
            "my-app.local.env",
            "certs/server.pem",
            "/home/me/.ssh/id_ed25519",
            "/home/me/.aws/credentials",
        ] {
            assert!(is_secret(Path::new(path)), "{path}");
        }
        for path in [
            ".env.example",
            "example.env",
            "config/prod.example.env",
            "my_sample.env",
            "process.env",
            "import.meta.env",
            // On Windows this is the file `.env` in a folder.
            if cfg!(windows) { "env" } else { r"process\.env" },
            "src/env.rs",
            "prod.env.md",
            "key.rs",
            "/home/me/.ssh/id_ed25519.pub",
            ".envrc.md",
        ] {
            assert!(!is_secret(Path::new(path)), "{path}");
        }
    }

    /// By the three signs that Git looks at, and a question where we can't see one of them.
    #[test]
    fn what_git_takes_for_a_repository() {
        let folder = tempfile::tempdir().unwrap();
        let git = folder.path().join(".git");
        let write = |file: &str, text: &[u8]| {
            let path = folder.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        let found = || git_folder(folder.path());
        assert_eq!(found(), Repository::None);
        for file in [".git/objects/x", ".git/refs/x"] {
            write(file, b"x");
        }
        assert_eq!(found(), Repository::None, "no HEAD");
        for (head, wanted) in [
            (&b"ref: refs/heads/main\n"[..], Repository::At(git.clone())),
            (b"ref:refs/x", Repository::At(git.clone())),
            (b"0123456789abcdef0123456789abcdef01234567\n", Repository::At(git.clone())),
            (b"ref: heads/main", Repository::None),
            (b"x\n", Repository::None),
            (b"ref: refs/heads/\xff", Repository::Unclear),
        ] {
            write(".git/HEAD", head);
            assert_eq!(found(), wanted, "{}", String::from_utf8_lossy(head));
        }
        write(".git/HEAD", b"ref: refs/heads/main\n");
        write(".git/commondir", b"\xff");
        assert_eq!(found(), Repository::Unclear);
        write(".git/commondir", b"../elsewhere\n");
        assert_eq!(found(), Repository::None, "nothing is there");
        write("elsewhere/objects", b"a file");
        assert_eq!(found(), Repository::Unclear);
        fs::remove_dir_all(&git).unwrap();
        for text in ["gitdir: \0", "nothing", "gitdir: gone"] {
            write(".git", text.as_bytes());
            assert_ne!(found(), Repository::At(git.clone()), "{text}");
        }
    }

    #[test]
    fn keys_among_thousands_of_files() {
        let folder = tempfile::tempdir().unwrap();
        for number in 0..2_500 {
            fs::write(folder.path().join(format!("{number}")), "").unwrap();
        }
        assert_eq!(secret_in(folder.path()), None);
        // Folders give their names in no order, so one of these comes late.
        let keys = ["a.pem", "b.pem", "c.pem", ".env", "id_rsa"].map(|name| folder.path().join(name));
        for key in &keys {
            fs::write(key, "").unwrap();
            assert_eq!(secret_in(folder.path()).as_ref(), Some(key));
            fs::remove_file(key).unwrap();
        }
    }

    /// The names Windows has for a file, a share and a disk. Only a file on a drive has two.
    #[test]
    fn the_long_names_of_windows() {
        for (long, short) in [
            (r"\\?\C:\Users\me", r"C:\Users\me"),
            (r"\\?\c:\users", r"c:\users"),
            ("//?/C:/Users/me", "C:/Users/me"),
            (r"\\?\D:\", r"D:\"),
        ] {
            assert_eq!(without_long_form(long), Some(short));
            assert_eq!(device_of_windows(short), None);
        }
        for other in [
            r"\\?\UNC\server\share\x",
            "//?/unc/server/share",
            r"\\server\share",
            r"\\.\C:\x",
            r"\\?\GLOBALROOT\Device\Harddisk0",
            r"\\?\C:",
            r"\\?\",
            r"\\?",
            "C:/x",
            "/c/x",
            "",
        ] {
            assert_eq!(without_long_form(other), None, "{other}");
        }
        for disk in [
            r"\\.\PhysicalDrive0",
            "//./physicaldrive1",
            r"\\.\C:",
            r"\\?\c:",
            r"\\?\GLOBALROOT\Device\Harddisk0",
            r"\\?\Volume{1}\",
        ] {
            assert_eq!(device_of_windows(disk), Some(Device::Disk), "{disk}");
        }
        assert_eq!(device_of_windows(r"\\.\pipe\x"), Some(Device::Other));
        for share in [r"\\?\UNC\server\share\x", r"\\server\share"] {
            assert_eq!(device_of_windows(share), None);
            assert!(blinkcode_protocol::is_on_another_computer(Path::new(share)));
        }
    }

    #[test]
    fn the_names_of_git_bash() {
        let read = |text: &str| in_git_bash(text, Path::new("temp"));
        for (text, path) in [
            ("/c/users/me", "c:/users/me"),
            ("/C/Users", "c:/users"),
            ("/d", "d:/"),
            ("/c//x", "c:/x"),
            ("///c/x", "c:/x"),
            ("/cygdrive/c/x", "c:/x"),
            ("/proc/cygdrive/c/x", "c:/x"),
            ("/PROC/Cygdrive/C/x", "c:/x"),
            ("/proc/self/root/c/x", "c:/x"),
            ("/proc/self/root/proc/self/root/tmp/x", "temp/x"),
            ("/dev/fs/C/x", "c:/x"),
            ("/usr/../c/x/./y/..", "c:/x"),
            ("/tmp/a/b", "temp/a/b"),
            ("/tmp", "temp/"),
            ("/dev/null", "/dev/null"),
        ] {
            assert_eq!(read(text).as_deref(), Some(Path::new(path)), "{text}");
        }
        for text in
            ["/usr/bin", "/etc/x", "/cd/x", "/tmpx", "/", "/é/x", "/cygdrive", "/dev/fs", "/proc/self/cwd/x"]
        {
            assert_eq!(read(text), None, "{text}");
        }
    }

    /// Our own folder isn't that of the command, so nobody here can follow these for it.
    #[cfg(unix)]
    #[test]
    fn names_that_only_the_command_can_follow() {
        let folder = Path::new("/work");
        for (at, text) in [
            ("/work", "/proc/self/cwd/a"),
            ("/work", "//proc//self/./cwd/../a"),
            ("/work", "../proc/thread-self/fd/3"),
            ("/work", "/proc/123/root/etc/passwd"),
            ("/proc", "self/cwd/a"),
            ("/proc/self", "cwd"),
            ("/work", "/proc/self/root/proc/self/cwd/a"),
        ] {
            assert_eq!(join(Path::new(at), text), None, "{at}: {text}");
        }
        for (text, path) in [
            ("/proc/self/root/etc/x", "/etc/x"),
            ("/proc/cpuinfo", "/proc/cpuinfo"),
            ("/proc/self/status", "/proc/self/status"),
            ("proc/self/cwd", "/work/proc/self/cwd"),
            ("process/a", "/work/process/a"),
        ] {
            assert_eq!(join(folder, text).as_deref(), Some(Path::new(path)), "{text}");
        }
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name);
        std::os::unix::fs::symlink("/proc/self/cwd", at("here")).unwrap();
        std::os::unix::fs::symlink("here/x", at("two")).unwrap();
        std::os::unix::fs::symlink("/etc", at("etc")).unwrap();
        for (name, is_through) in [("here/a", true), ("two", true), ("etc/x", false), ("none/x", false)] {
            assert_eq!(has_a_link_through_proc(&at(name)), is_through, "{name}");
        }
    }

    /// The settings are read again while a session runs, and a command had time to change folders.
    #[cfg(unix)]
    #[test]
    fn a_folder_is_resolved_once() {
        use std::os::unix::fs::symlink;
        let folder = tempfile::tempdir().unwrap();
        let top = real(folder.path());
        let at = |name: &str| top.join(name);
        for name in ["project/sub", "project/new", "mine", "private", "elsewhere"] {
            fs::create_dir_all(at(name)).unwrap();
        }
        symlink(at("mine"), at("by-hand")).unwrap();
        // The folders of a test lie where commands can write, so this has only one such place.
        let first = Places { temp: Vec::new(), ..Places::new(at("project"), None) };
        let first = first.with_folder(at("project/sub")).with_readable(at("by-hand"));
        assert_eq!(first.readable, [at("mine")]);

        fs::remove_dir(at("project/sub")).unwrap();
        symlink(at("private"), at("project/sub")).unwrap();
        symlink(at("private"), at("project/link")).unwrap();
        symlink(at("project/link"), at("two-steps")).unwrap();
        fs::remove_file(at("by-hand")).unwrap();
        symlink(at("private"), at("by-hand")).unwrap();
        symlink(at("elsewhere"), at("later")).unwrap();
        let again = Places { led: first.led.clone(), changeable: first.roots.clone(), ..Places::default() }
            .with_folder(at("project"))
            .with_folder(at("project/sub"))
            .with_readable(at("by-hand"));
        assert_eq!((&again.roots, &again.readable), (&first.roots, &first.readable));

        let more = ["project/new", "project/link", "project/link/below", "two-steps", "later", "not-there"];
        let again = more.iter().fold(again, |places, name| places.with_folder(at(name)));
        assert_eq!(again.roots[2..], [at("project/new"), at("elsewhere"), at("not-there")]);
        assert_eq!(again.left_out(), [at("project/link"), at("project/link/below"), at("two-steps")]);
    }

    /// SAFE-038: `..` and links are followed as the system does.
    #[cfg(unix)]
    #[test]
    fn a_path_leads_where_the_system_goes() {
        let folder = tempfile::tempdir().unwrap();
        let root = real(folder.path());
        fs::create_dir_all(root.join("project/src")).unwrap();
        fs::create_dir_all(root.join("elsewhere/deep")).unwrap();
        let link = |target: &str, name: &str| {
            std::os::unix::fs::symlink(root.join(target), root.join("project").join(name)).unwrap();
        };
        link("elsewhere/deep", "link");
        link("elsewhere/not-yet", "dangling");
        let at = |text: &str| real(&root.join("project").join(text));
        assert_eq!(at("src/../a"), root.join("project/a"));
        assert_eq!(at("link/../a"), root.join("elsewhere/a"), "the link is followed before `..`");
        assert_eq!(at("dangling"), root.join("elsewhere/not-yet"));
        assert_eq!(at("dangling/x"), root.join("elsewhere/not-yet/x"));
        assert_eq!(at("none/../../x"), root.join("x"));
        assert_eq!(cd(&root.join("project"), "link/..").map(|folders| folders.len()), Some(2));
    }
}
