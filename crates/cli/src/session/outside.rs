//! What `permissions.blockReadsOutsideWorkingDirectories` and `permissions.blockWritesOutsideWorkingDirectories` close, and
//! what commands need there all the same.

use std::path::{Path, PathBuf};

use blinkcode_config::{Config, Level, git, has_secret, with_tilde};
use blinkcode_permissions::{Outside, common_at_home};

use super::wide;

/// Where people keep files, beside their home folder.
const PEOPLE: [&str; 8] = ["/Users", "/home", "/root", "/Volumes", "/mnt", "/media", "/run/media", "/srv"];

pub fn of(config: &Config) -> Outside {
    let set = &config.settings().permissions;
    let by_company = config
        .explain("permissions.blockReadsOutsideWorkingDirectories")
        .iter()
        .any(|one| one.origin.level == Level::Company && one.value.as_bool() == Some(true));
    let outside = Outside {
        no_reading: set.block_reads_outside,
        no_writing: set.block_writes_outside,
        by_company,
        ..Outside::default()
    };
    if !outside.no_reading {
        return outside;
    }
    let homes = wide::homes(config);
    let people = PEOPLE.into_iter().map(PathBuf::from).filter(|folder| folder.is_dir());
    let closed: Vec<PathBuf> = people.chain(homes.iter().cloned()).collect();
    let common = homes.iter().flat_map(|home| common_at_home(home));
    let opened = common.chain(installed(&homes)).chain(of_git(config, &homes)).filter(|path| path.exists());
    Outside { opened: opened.collect(), programs: on_path(), closed, ..outside }
}

/// The folders of the `PATH` that Blink Code was started with, and not of one that settings name.
fn on_path() -> Vec<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).filter(|folder| folder.is_absolute() && folder.is_dir()).collect()
}

/// What installers keep in the home folder for programs, and nobody else anything. On a Mac some lie in `Library`.
fn installed(homes: &[PathBuf]) -> Vec<PathBuf> {
    const PLACES: [&str; 14] = [
        ".asdf/bin",
        ".asdf/lib",
        ".asdf/plugins",
        ".cache/Cypress",
        ".cache/ms-playwright",
        ".cache/node/corepack",
        ".cache/puppeteer",
        ".local/pipx",
        ".local/share/pipx",
        // Versions for asdf, and nothing else.
        ".tool-versions",
        "Library/Application Support/pipx",
        "Library/Caches/Cypress",
        "Library/Caches/ms-playwright",
        "Library/Python",
    ];
    let mut all: Vec<PathBuf> =
        homes.iter().flat_map(|home| PLACES.iter().map(|place| home.join(place))).collect();
    for home in homes {
        // `pip install --user`. What else lies there belongs to others.
        let there = std::fs::read_dir(home.join(".local/lib")).into_iter().flatten().flatten();
        all.extend(
            there.filter(|one| one.file_name().to_string_lossy().starts_with("python")).map(|one| one.path()),
        );
        all.extend(CARGO.map(|name| home.join(name)).into_iter().filter(|file| !has_token(file)));
    }
    all.extend(of_brew(homes));
    all
}

/// Homebrew on Linux has a home folder for itself, and its programs are links from one folder in it to another. When it
/// is the one of the person, other things of theirs lie there.
fn of_brew(homes: &[PathBuf]) -> Option<PathBuf> {
    let brew = Path::new("/home/linuxbrew/.linuxbrew");
    (!homes.iter().any(|home| brew.starts_with(home))).then(|| brew.to_owned())
}

const CARGO: [&str; 2] = [".cargo/config.toml", ".cargo/config"];

/// The settings of cargo with a key in them, now, by their names and where those lead. Not when the person has opened them
/// by name.
pub fn cargo_with_a_token(config: &Config) -> Vec<PathBuf> {
    if !config.settings().permissions.block_reads_outside {
        return Vec::new();
    }
    let all = wide::homes(config).into_iter().flat_map(|home| CARGO.map(|name| home.join(name)));
    let named: Vec<PathBuf> = super::walls::readable(config).iter().map(|place| real(place)).collect();
    let closed = all.filter(|file| file.is_file() && has_token(file) && !named.contains(&real(file)));
    closed.flat_map(|file| [real(&file), file]).collect()
}

/// Whether somebody has written a key into the settings of cargo. One that can't be read counts as if, and so does what is
/// no normal file: whoever reads a pipe waits for ever.
fn has_token(file: &Path) -> bool {
    let text = file.is_file().then(|| std::fs::read_to_string(file).ok()).flatten();
    text.is_none_or(|text| {
        let small = text.to_lowercase();
        small.contains("token") || small.contains("secret") || has_secret(&text)
    })
}

/// What stays closed to commands although a program may need it, in sentences for `doctor`. Else the one of the system runs
/// in its place, or none, and nobody knows why.
pub fn kept_closed(config: &Config, closes: impl Fn(&Path) -> bool) -> Vec<String> {
    const SETTING: &str = "`permissions.blockReadsOutsideWorkingDirectories`";
    if !config.settings().permissions.block_reads_outside {
        return Vec::new();
    }
    let shown = |path: &Path| with_tilde(path, config.paths().home.as_deref());
    let mut says = Vec::new();
    for folder in on_path() {
        if closes(&folder) || closes(&real(&folder)) {
            says.push(format!(
                "Commands find no program in {}, a folder of your PATH that your settings close ({SETTING}). One of \
                 the same name elsewhere runs in its place.",
                shown(&folder)
            ));
            continue;
        }
        let there = std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|one| one.path());
        let mut lost =
            there.filter(|program| program.is_symlink() && program.exists() && closes(&real(program)));
        if let Some(program) = lost.next() {
            let more = lost.count();
            let more =
                if more == 0 { String::new() } else { format!(" The same goes for {more} more there.") };
            says.push(format!(
                "Commands can't start {}: it leads to {}, which your settings close ({SETTING}).{more}",
                shown(&program),
                shown(&real(&program))
            ));
        }
    }
    for file in cargo_with_a_token(config).chunks(2).filter_map(|both| both.last()) {
        says.push(format!(
            "Commands don't read {}, because a token stands in it ({SETTING}). Move it to credentials.toml with \
             `cargo login`, and the rest counts again.",
            shown(file)
        ));
    }
    says
}

fn real(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_owned())
}

/// The person's settings for Git, or no commit would have a name. Not one that lies where commands write: it could name
/// any file.
fn of_git(config: &Config, homes: &[PathBuf]) -> Vec<PathBuf> {
    let root = &config.project().root;
    let usual = homes.iter().flat_map(|home| {
        [".gitconfig", ".config/git/config", ".config/git/ignore", ".config/git/attributes"]
            .map(|name| home.join(name))
    });
    let is_fixed = |path: &PathBuf| {
        let real = real(path);
        !real.starts_with(root)
            && !real.starts_with(std::env::temp_dir())
            && !real.starts_with(Path::new("/tmp"))
    };
    usual.chain(git::files_of_the_person(root)).filter(is_fixed).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn homebrew_opens_unless_somebody_lives_there() {
        let of = |homes: &[&str]| of_brew(&homes.iter().map(PathBuf::from).collect::<Vec<_>>());
        assert_eq!(of(&["/home/me"]), Some("/home/linuxbrew/.linuxbrew".into()));
        for homes in [&["/home/linuxbrew"][..], &["/home/me", "/home/linuxbrew"], &["/home"]] {
            assert_eq!(of(homes), None, "{homes:?}");
        }
    }
}
