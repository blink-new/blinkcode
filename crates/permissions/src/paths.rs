//! Paths, resolved before they are compared: symlinks, `..`, `~`, capital letters and Unicode.

use std::{
    cell::OnceCell,
    collections::VecDeque,
    ffi::OsStr,
    fs, io,
    path::{Component, Path, PathBuf},
};

use blinkcode_config::Config;
use unicode_normalization::UnicodeNormalization;

use crate::glob::{Pattern, Token};

/// The folders a decision depends on.
#[derive(Debug, Clone, Default)]
pub struct Places {
    /// The project, and the folders the person added to it.
    pub(crate) roots: Vec<PathBuf>,
    /// More folders to read from without a question, such as the full output of commands.
    pub(crate) readable: Vec<PathBuf>,
    /// Our own settings and data. Writing there is always a question.
    pub(crate) own: Vec<PathBuf>,
    pub(crate) home: Option<PathBuf>,
    /// Keys and logins. Nothing reads them, unless a rule names the file.
    pub(crate) private: Vec<PathBuf>,
    temp: Vec<PathBuf>,
}

impl Places {
    pub fn new(project: impl Into<PathBuf>, home: Option<PathBuf>) -> Self {
        let mut temp = vec![std::env::temp_dir()];
        if cfg!(unix) {
            temp.push("/tmp".into());
        }
        let mut temp: Vec<PathBuf> = temp.iter().map(|folder| real(folder)).collect();
        temp.dedup();
        Self {
            roots: vec![real(&project.into())],
            home: home.map(|home| real(&home)),
            temp,
            ..Self::default()
        }
    }

    /// The project, the folders the person added to it, and our own.
    pub fn from_config(config: &Config) -> Self {
        let (paths, project) = (config.paths(), config.project());
        let places = Self::new(&project.root, paths.home.clone())
            .with_folder(&project.cwd)
            .with_own(&paths.config)
            .with_own(&paths.data);
        let added = &config.settings().permissions.additional_directories;
        added.iter().fold(places, |places, folder| places.with_folder(paths.resolve(&project.cwd, folder)))
    }

    /// A folder outside the project that may be used like it.
    #[must_use]
    pub fn with_folder(mut self, folder: impl Into<PathBuf>) -> Self {
        self.roots.push(real(&folder.into()));
        self
    }

    /// A folder that may be read without a question.
    #[must_use]
    pub fn with_readable(mut self, folder: impl Into<PathBuf>) -> Self {
        self.readable.push(real(&folder.into()));
        self
    }

    /// A folder of our own settings or data, where writing is always a question.
    #[must_use]
    pub fn with_own(mut self, folder: impl Into<PathBuf>) -> Self {
        self.own.push(real(&folder.into()));
        self
    }

    /// Keys, logins and what else no tool may read: the list that the sandbox hides.
    #[must_use]
    pub fn with_private(mut self, places: impl IntoIterator<Item = PathBuf>) -> Self {
        self.private.extend(places.into_iter().map(|place| real(&place)));
        self
    }

    pub(crate) fn temp(&self) -> &Path {
        self.temp.first().map_or(Path::new("/tmp"), PathBuf::as_path)
    }

    /// `real` is resolved.
    pub(crate) fn in_project(&self, real: &Path) -> bool {
        self.roots.iter().any(|root| real.starts_with(root))
    }

    pub(crate) fn in_temp(&self, real: &Path) -> bool {
        self.temp.iter().any(|folder| real.starts_with(folder) && real != folder)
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
        if cfg!(windows) {
            let names = careless_names(real);
            return matches!(
                names.first().map(String::as_str),
                Some("windows" | "program files" | "program files (x86)")
            );
        }
        SYSTEM.iter().any(|folder| real.starts_with(folder)) && !real.starts_with("/usr/home")
            || self.home.iter().any(|home| KEPT.iter().any(|kept| real.starts_with(home.join(kept))))
    }

    /// Whether deleting this takes the disk, the home folder or a whole project with it.
    pub(crate) fn holds_everything(&self, real: &Path) -> bool {
        self.roots.iter().chain(&self.home).any(|place| place.starts_with(real))
    }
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
        Self { small: exact.iter().map(|name| name.to_lowercase()).collect(), exact }
    }
}

impl Spot {
    pub(crate) fn new(path: &Path) -> Self {
        Self::from_both(straight(path), real(path))
    }

    pub(crate) fn from_both(written: PathBuf, real: PathBuf) -> Self {
        Self { written, real, names: OnceCell::new() }
    }

    /// The names as written, and those of where it leads.
    pub(crate) fn names(&self) -> &[Names; 2] {
        self.names.get_or_init(|| [Names::of(&self.written), Names::of(&self.real)])
    }

    pub(crate) fn both(&self) -> impl Iterator<Item = &Path> {
        [self.written.as_path(), self.real.as_path()].into_iter()
    }
}

/// A path from a command, seen from a folder.
pub(crate) fn join(folder: &Path, text: &str) -> PathBuf {
    if cfg!(windows) {
        // Git Bash writes `C:\x` as `/c/x`.
        let bytes = text.as_bytes();
        if bytes.len() >= 2
            && bytes[0] == b'/'
            && bytes[1].is_ascii_alphabetic()
            && bytes.get(2).is_none_or(|c| *c == b'/')
        {
            return PathBuf::from(format!("{}:/{}", bytes[1] as char, text.get(3..).unwrap_or_default()));
        }
    }
    folder.join(text)
}

/// The folders `cd` may lead to: shells take `link/..` as written, the system follows the link.
pub(crate) fn cd(folder: &Path, text: &str) -> Vec<PathBuf> {
    let path = join(folder, text);
    let mut folders = vec![straight(&path)];
    let real = real(&path);
    if self::real(&folders[0]) != real {
        folders.push(real);
    }
    folders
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
    let mut path = path.to_path_buf();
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
        return straight(&path);
    }
    straight(&path)
}

/// Windows writes a resolved path as `\\?\C:\x`.
fn plain(path: PathBuf) -> PathBuf {
    if !cfg!(windows) {
        return path;
    }
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path,
    }
}

/// The names of a path, for comparing with a pattern. The drive of Windows is a name too.
pub(crate) fn names(path: &Path) -> Vec<String> {
    path.components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(name.to_string_lossy().nfc().collect()),
            Component::Prefix(prefix) => Some(prefix.as_os_str().to_string_lossy().to_lowercase()),
            Component::ParentDir => Some("..".to_owned()),
            Component::CurDir | Component::RootDir => None,
        })
        .collect()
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

/// Folders and files that decide what runs or what is allowed.
const PROTECTED: [&str; 60] = [
    ".git",
    ".blinkcode",
    ".claude",
    ".claude.json",
    ".agents",
    ".codex",
    ".cursor",
    ".gemini",
    ".opencode",
    ".vscode",
    ".idea",
    ".zed",
    ".husky",
    ".mcp.json",
    ".gitconfig",
    ".gitmodules",
    ".gitattributes",
    ".bashrc",
    ".bash_profile",
    ".bash_login",
    ".bash_logout",
    ".bash_aliases",
    ".profile",
    ".zshrc",
    ".zshenv",
    ".zprofile",
    ".zlogin",
    ".zlogout",
    ".kshrc",
    ".cshrc",
    ".tcshrc",
    ".login",
    ".inputrc",
    ".envrc",
    ".cargo",
    "rust-toolchain",
    "rust-toolchain.toml",
    ".npmrc",
    ".yarnrc",
    ".yarnrc.yml",
    ".yarn",
    ".pnpmfile.cjs",
    ".mvn",
    ".ripgreprc",
    ".tool-versions",
    ".mise.toml",
    "mise.toml",
    ".python-version",
    ".ruby-version",
    ".node-version",
    "global.json",
    ".ssh",
    ".gnupg",
    ".aws",
    ".kube",
    ".netrc",
    "launchagents",
    "launchdaemons",
    "autostart",
    "authorized_keys",
];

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
    PROTECTED.contains(&name)
}

/// `x.git/config`: a repository without a `.git` around its files.
fn is_in_bare_repository(path: &Path) -> bool {
    path.parent().is_some_and(|folder| {
        folder
            .ancestors()
            .take(3)
            .any(|folder| folder.join("HEAD").is_file() && folder.join("objects").is_dir())
    })
}

fn starts_programs(names: &[String]) -> bool {
    let holds = |parts: &[&str]| names.windows(parts.len()).any(|window| window == parts);
    holds(&[".config", "fish"])
        || holds(&[".config", "systemd"])
        || holds(&[".config", "git"])
        || holds(&["etc", "cron.d"])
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

/// Files that say where Git finds its settings: with one of them any folder becomes its own.
pub(crate) fn moves_git(path: &Path) -> bool {
    let names = careless_names(path);
    let last = names.last().map(String::as_str);
    matches!(last, Some("commondir" | "config.worktree" | "gitdir"))
        && names.iter().any(|name| name.ends_with(".git"))
        || last == Some(".git") && !path.is_dir()
}

/// A file with keys that stands in this folder, when it is one.
pub(crate) fn secret_in(folder: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(folder).ok()?;
    entries.flatten().map(|entry| entry.path()).find(|path| is_secret(path) && path.is_file())
}

/// Whether a pattern for names can stand for a file with keys.
pub(crate) fn may_name_a_secret(pattern: &Pattern) -> bool {
    const SOME: [&str; 14] = [
        ".env",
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

/// A path that leads to another computer: `\\host\share`, `//host/share`, `/net/host`.
pub(crate) fn is_elsewhere(path: &Path) -> bool {
    let text = path.to_string_lossy();
    text.starts_with(r"\\")
        || cfg!(windows) && text.starts_with("//")
        || matches!(path.components().nth(1), Some(Component::Normal(name)) if name == "net" || name == "afs")
            && path.has_root()
            && path.components().count() > 2
}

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

/// The folder of the repository around this one.
pub(crate) fn repository(folder: &Path) -> Option<PathBuf> {
    folder.ancestors().find(|folder| folder.join(".git").exists()).map(Path::to_path_buf)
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
    let is_one = |git: PathBuf| match is_repository(&git) {
        Some(true) => Repository::At(git),
        Some(false) => Repository::None,
        None => Repository::Unclear,
    };
    match fs::metadata(&git) {
        Err(error) if is_missing(&error) => Repository::None,
        Ok(about) if about.is_dir() => is_one(git),
        Ok(about) if about.is_file() => {
            let named = small_text(&git).known().and_then(|text| {
                text.strip_prefix("gitdir: ").map(|named| named.trim_end_matches(['\n', '\r']).to_owned())
            });
            named.map_or(Repository::Unclear, |named| is_one(join(folder, &named)))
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
        Text::Is(text) => Some(join(git, text.trim_end_matches(['\n', '\r']))),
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
    match fs::metadata(file) {
        Err(error) if is_missing(&error) => Text::Missing,
        // Reading a pipe would wait for ever.
        Ok(about) if about.is_file() && about.len() <= LARGEST => {
            fs::read_to_string(file).map_or(Text::Unreadable, Text::Is)
        }
        _ => Text::Unreadable,
    }
}

/// Goes through folders, the nearest first, and returns what `is_wanted`, without going into
/// it. The second value is the first folder that wasn't looked through, when there are too many.
pub(crate) fn walk(
    tops: &[PathBuf],
    most: usize,
    is_wanted: impl Fn(&Path) -> bool,
) -> (Vec<PathBuf>, Option<PathBuf>) {
    /// What builds make comes last: there is a lot of it, and little that a person wrote.
    const MADE: [&str; 9] =
        ["target", "dist", "build", "out", "vendor", "venv", ".venv", ".next", "__pycache__"];
    let mut next: VecDeque<PathBuf> = tops.iter().cloned().collect();
    let mut made = VecDeque::new();
    let mut found = Vec::new();
    let mut seen = 0;
    while let Some(folder) = next.pop_front().or_else(|| made.pop_front()) {
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            seen += 1;
            if seen > most {
                return (found, Some(folder));
            }
            let path = entry.path();
            if is_wanted(&path) {
                found.push(path);
            } else if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                match entry.file_name().to_str() {
                    Some(".git" | "node_modules") => {}
                    Some(name) if MADE.contains(&name) => made.push_back(path),
                    _ => next.push_back(path),
                }
            }
        }
    }
    (found, None)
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
                let Ok(entries) = fs::read_dir(folder.join(&path)) else { continue };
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
            let Ok(entries) = fs::read_dir(folder.join(path)) else { continue };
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
            "certs/server.pem",
            "/home/me/.ssh/id_ed25519",
            "/home/me/.aws/credentials",
        ] {
            assert!(is_secret(Path::new(path)), "{path}");
        }
        for path in [".env.example", "src/env.rs", "key.rs", "/home/me/.ssh/id_ed25519.pub", ".envrc.md"] {
            assert!(!is_secret(Path::new(path)), "{path}");
        }
    }

    /// SAFE-038: `..` and links are followed as the system does.
    #[cfg(unix)]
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

    #[test]
    fn a_walk_finds_the_nearest_first_and_says_where_it_stopped() {
        let folder = tempfile::tempdir().unwrap();
        let top = folder.path().to_path_buf();
        for file in
            ["a/.env", "a/b/c/.env", "target/.env", "node_modules/x/.env", ".git/.env", "a/n1", "a/n2"]
        {
            let path = top.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "x").unwrap();
        }
        let walked = |most: usize| walk(std::slice::from_ref(&top), most, |path| path.ends_with(".env"));
        let all = ["a/.env", "a/b/c/.env", "target/.env"].map(|file| top.join(file));
        assert_eq!(walked(100), (all.to_vec(), None));
        // Four at the top, four in `a`, one in `a/b` and one in `a/b/c`: `target` comes last.
        assert_eq!(walked(10), (all[..2].to_vec(), Some(top.join("target"))));
        assert_eq!(walked(4), (Vec::new(), Some(top.join("a"))));
    }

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
        assert_eq!(cd(&root.join("project"), "link/..").len(), 2);
    }
}
