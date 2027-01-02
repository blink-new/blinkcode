//! Paths that lead to another computer.
//!
//! To look at one is to go there: Windows sends the person's sign-in along, and a Mac or Linux mounts what lies behind
//! `/net`. So whoever gets a path from a model or from a file of the project asks here before the disk, and looks only
//! after the answer. What the person has opened themselves, such as a project on a server, is no such place.

use std::{
    cell::RefCell,
    collections::HashSet,
    ffi::OsStr,
    fs::Metadata,
    hash::{BuildHasherDefault, Hasher},
    io,
    path::{Component, Path, PathBuf},
    sync::{PoisonError, RwLock},
};

/// Windows follows so many links in one path, and the others fewer. Behind more of them nobody looks.
const MOST_LINKS: usize = 63;

/// Whoever looks below one of these goes to another computer. The system mounts what lies there.
pub const OTHER_COMPUTERS: [&str; 2] = ["/net", "/afs"];

/// The folders on other computers where the person works, as their names.
static OPENED: RwLock<Vec<Vec<String>>> = RwLock::new(Vec::new());

/// Whether a path names a place on another computer: `\\host\share`, `//host/share` on Windows, `/net/host`. By its
/// letters alone.
pub fn is_on_another_computer(path: &Path) -> bool {
    if !can_name_one(path) {
        return false;
    }
    let text = path.to_string_lossy();
    if let Some(share) = share_of(&text).filter(|share| !share.is_empty()) {
        // `\\?\C:\x` is `C:\x`.
        let drive = share.strip_prefix(['?', '.']).map(|rest| rest.trim_start_matches(['\\', '/']));
        return !drive.is_some_and(|drive| {
            drive.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) && drive[1..].starts_with(':')
        });
    }
    if cfg!(windows) || !path.has_root() {
        return false;
    }
    // `/net/host/..` goes there as well.
    let mut names: Vec<&OsStr> = Vec::new();
    path.components().any(|part| {
        match part {
            Component::Normal(name) => names.push(name),
            Component::ParentDir => drop(names.pop()),
            _ => {}
        }
        matches!(of_this_disk(&names), [top, _] if is_gate(top))
    })
}

/// The folder behind which each name is another computer. A Mac takes its letters in any size.
fn is_gate(name: &OsStr) -> bool {
    let is =
        |gate: &str| if cfg!(target_os = "macos") { name.eq_ignore_ascii_case(gate) } else { name == gate };
    OTHER_COMPUTERS.iter().any(|gate| is(&gate[1..]))
}

/// On a Mac the whole disk stands in `/System/Volumes/Data` once more.
fn of_this_disk<'a, 'b>(names: &'a [&'b OsStr]) -> &'a [&'b OsStr] {
    let is_twin = |names: &[&OsStr]| {
        cfg!(target_os = "macos")
            && names
                .iter()
                .zip(["System", "Volumes", "Data"])
                .all(|(name, wanted)| name.eq_ignore_ascii_case(wanted))
    };
    match names.split_at_checked(3) {
        Some((first, rest)) if is_twin(first) => rest,
        _ => names,
    }
}

/// The person works in this folder: it is their project, their home folder, or one that they added. What lies below it
/// may be looked at, on whatever computer it is, and also where a link of this name leads.
pub fn open_to_look(folder: &Path) {
    let open = |place: &Path| {
        let names = names(place);
        let mut opened = OPENED.write().unwrap_or_else(PoisonError::into_inner);
        if !opened.contains(&names) {
            opened.push(names);
        }
    };
    if is_on_another_computer(folder) {
        open(folder);
    }
    for _ in 0..MOST_LINKS {
        let Some(place) = away(folder) else { break };
        open(&place);
    }
}

/// Whether anybody may look at a path before the person was asked. A link on the way has to be followed first, with
/// [`away`].
pub fn may_look(path: &Path) -> bool {
    let is_opened = || {
        let names = names(path);
        let opened = OPENED.read().unwrap_or_else(PoisonError::into_inner);
        opened.iter().any(|folder| names.starts_with(folder))
    };
    !is_on_another_computer(path) || is_opened()
}

/// Where a path leads to a place that nobody may look at yet, by its own letters or through a link on the way, with what
/// stands behind that.
pub fn away(path: &Path) -> Option<PathBuf> {
    if !can_name_one(path) && !matches!(walk(path, false), Walk::Unclear) {
        return None;
    }
    way(Path::new(""), path, may_look, |link| std::fs::read_link(link).ok())
}

/// Places behind whose names each program finds something else.
const OF_EACH_PROGRAM: [&str; 2] = ["/proc", "/dev/fd"];

/// Where a path of this folder leads, when that is another computer, or when nobody can tell because the way goes through
/// one of [`OF_EACH_PROGRAM`]. The folder itself has no link on its way.
pub fn away_from(folder: &Path, path: &Path) -> Option<PathBuf> {
    let is_known = |path: &Path| !OF_EACH_PROGRAM.iter().any(|place| path.starts_with(place));
    way(folder, path, |path| may_look(path) && is_known(path), |link| std::fs::read_link(link).ok())
}

/// Where a link of this folder leads, when another computer is there or right behind it, as behind one to `/`. Also when
/// nobody can tell. The folder itself has no link on its way.
pub fn link_away(folder: &Path, name: &OsStr) -> Option<PathBuf> {
    let behind = |to: &Path| to.join("net/x");
    // Nearly every link leads to a place without another one on the way.
    let is_here =
        std::fs::read_link(folder.join(name)).ok().and_then(|to| onto(folder, &to)).is_some_and(|to| {
            !OF_EACH_PROGRAM.iter().any(|place| to.starts_with(place))
                && !can_name_one(&to)
                && !is_on_another_computer(&behind(&to))
                && !matches!(walk(&to, false), Walk::Unclear)
        });
    if is_here { None } else { away_from(folder, &behind(Path::new(name))) }
}

/// A path as it goes on from a folder without a link on its way. `None`: it goes up behind a name, which can be a link.
fn onto(folder: &Path, path: &Path) -> Option<PathBuf> {
    let mut at = folder.to_owned();
    let mut has_name = false;
    for part in path.components() {
        match part {
            Component::ParentDir if has_name => return None,
            Component::ParentDir => drop(at.pop()),
            Component::CurDir => {}
            part => {
                has_name |= matches!(part, Component::Normal(_));
                at.push(part);
            }
        }
    }
    Some(at)
}

/// What stands at a path, with its links followed, when one may look there. `None`: it leads to another computer.
pub fn look(path: &Path) -> Option<io::Result<Metadata>> {
    if !can_name_one(path) {
        match walk(path, true) {
            Walk::There(Some(about)) => return Some(Ok(about)),
            Walk::Missing(error) => return Some(Err(error)),
            Walk::There(None) | Walk::Unclear => {}
        }
    }
    within_reach(path).map(std::fs::metadata)
}

/// Folders that were looked at in the work that is under way, by their letters, and that are no links.
type Known = HashSet<Box<[u8]>, BuildHasherDefault<Letters>>;

thread_local! {
    static HERE: RefCell<Option<Known>> = const { RefCell::new(None) };
}

/// Whether the system would call this path just the same, also when nothing stands there: there is no link on the way.
/// On Linux, where a name has one spelling.
pub fn is_its_real_name(path: &Path) -> bool {
    let text = path.as_os_str().as_encoded_bytes();
    let has_more = || text.windows(3).any(|part| part == b"/./" || part.starts_with(b"//"));
    cfg!(target_os = "linux")
        && !text.ends_with(b"/")
        && !text.ends_with(b"/.")
        && !has_more()
        && !can_name_one(path)
        && match walk(path, false) {
            Walk::There(_) => true,
            Walk::Missing(error) => error.kind() == io::ErrorKind::NotFound,
            Walk::Unclear => false,
        }
}

/// What came of going along a path whose letters name no other computer.
enum Walk {
    /// It is there, and no link is on the way.
    There(Option<Metadata>),
    /// It isn't, and no link is on the way.
    Missing(io::Error),
    /// Whoever wants to know has to follow it.
    Unclear,
}

/// Nearly every path has no link on its way, and each folder is looked at once. `again`: at the path itself also when it
/// is known, for what is there now.
#[cfg(unix)]
fn walk(path: &Path, again: bool) -> Walk {
    use std::os::unix::ffi::OsStrExt as _;
    let text = path.as_os_str().as_bytes();
    if text.first() != Some(&b'/') || text.windows(3).any(|part| part == b"/..") {
        return Walk::Unclear;
    }
    HERE.with_borrow_mut(|here| {
        let ends = (1..=text.len()).rev().filter(|end| *end == text.len() || text[*end] == b'/');
        let mut left: Vec<usize> = Vec::with_capacity(12);
        for end in ends {
            let is_wanted = again && end == text.len();
            if !is_wanted && here.as_ref().is_some_and(|here| here.contains(&text[..end])) {
                break;
            }
            left.push(end);
        }
        let mut last = None;
        for end in left.into_iter().rev() {
            match Path::new(OsStr::from_bytes(&text[..end])).symlink_metadata() {
                Ok(about) if about.is_symlink() => return Walk::Unclear,
                Ok(about) => {
                    here.as_mut().map(|here| here.insert(text[..end].into()));
                    last = Some(about);
                }
                // Nothing can lead anywhere behind it.
                Err(error) => return Walk::Missing(error),
            }
        }
        Walk::There(last)
    })
}

#[cfg(not(unix))]
fn walk(_: &Path, _: bool) -> Walk {
    Walk::Unclear
}

/// A quick sum of the letters of a path. Nobody chooses them to make two alike: the set lives for one decision.
#[derive(Default)]
struct Letters(u64);

impl Hasher for Letters {
    fn write(&mut self, bytes: &[u8]) {
        for eight in bytes.chunks(8) {
            let mut word = [0; 8];
            word[..eight.len()].copy_from_slice(eight);
            self.0 = (self.0.rotate_left(5) ^ u64::from_le_bytes(word)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

/// For work that comes by the same folders again and again and is over in no time, such as one decision: each of them is
/// followed once.
pub fn in_one_look<T>(work: impl FnOnce() -> T) -> T {
    struct Forget(Option<Known>);
    impl Drop for Forget {
        fn drop(&mut self) {
            HERE.set(self.0.take());
        }
    }
    // A piece of this work, which goes on with what is known.
    if HERE.with_borrow(Option::is_some) {
        return work();
    }
    let _before = Forget(HERE.replace(Some(Known::default())));
    work()
}

/// Whether the letters of a path, or of the place where a link leads, can name a gate at all.
fn can_name_one(path: &Path) -> bool {
    let text = path.as_os_str().as_encoded_bytes();
    let strokes = |letter: Option<&u8>, all: &[u8]| letter.is_some_and(|letter| all.contains(letter));
    let is_share = strokes(text.first(), br"/\") && strokes(text.get(1), br"/\?");
    is_share
        || text.iter().enumerate().any(|(at, letter)| match letter {
            b'n' | b'N' | b'a' | b'A' => text
                .get(at..at + 3)
                .is_some_and(|name| [b"net", b"afs"].iter().any(|gate| name.eq_ignore_ascii_case(*gate))),
            _ => false,
        })
}

/// The path, when one may look at it before anybody was asked. Who gets none goes on as if nothing were there.
pub fn within_reach<P: AsRef<Path>>(path: P) -> Option<P> {
    away(path.as_ref()).is_none().then_some(path)
}

/// `read_link` is asked only about places where one may look.
fn way(
    from: &Path,
    path: &Path,
    may_look: impl Fn(&Path) -> bool,
    read_link: impl Fn(&Path) -> Option<PathBuf>,
) -> Option<PathBuf> {
    let parts = |path: &Path| -> Vec<PathBuf> {
        path.components().rev().map(|part| PathBuf::from(part.as_os_str())).collect()
    };
    let with_rest =
        |at: &Path, rest: &[PathBuf]| rest.iter().rev().fold(at.to_owned(), |path, name| path.join(name));
    // Behind a link `..` is the folder around the place it leads to.
    let goes_up = path.components().any(|part| part == Component::ParentDir);
    let whole = from.join(path);
    if !goes_up && !may_look(&whole) {
        return Some(whole);
    }
    let (mut at, mut rest, mut links) = (from.to_owned(), parts(path), 0);
    while let Some(part) = rest.pop() {
        if part == Path::new("..") {
            at.pop();
            continue;
        }
        at.push(part);
        // On the way to an opened folder stands its computer, which is no place to look at.
        if !may_look(&at) {
            if may_look(&with_rest(&at, &rest)) {
                continue;
            }
            return Some(with_rest(&at, &rest));
        }
        if at.file_name().is_none() {
            continue;
        }
        let Some(target) = read_link(&at) else { continue };
        links += 1;
        if links > MOST_LINKS {
            return None;
        }
        at.pop();
        // `\\host\share` is one part, and has to stay whole.
        let led = with_rest(&target, &rest);
        if !may_look(&led) {
            return Some(led);
        }
        rest.extend(parts(&target));
    }
    None
}

/// What stands behind the two strokes of `\\host\share`. Windows takes each of them in either form, and `\??\` for
/// `\\?\`.
fn share_of(text: &str) -> Option<&str> {
    if !cfg!(windows) {
        return text.strip_prefix(r"\\");
    }
    let strokes = ['\\', '/'];
    let rest = text.strip_prefix(strokes)?;
    rest.strip_prefix(strokes).or_else(|| rest.strip_prefix('?').filter(|rest| rest.starts_with('?')))
}

/// The names of a path in their order, with `..` worked out. Those of a share in small letters, and without the long form
/// `\\?\UNC\`.
fn names(path: &Path) -> Vec<String> {
    let text = path.to_string_lossy();
    let all: Vec<String> = match share_of(&text) {
        Some(share) => {
            let mut all: Vec<String> = share.split(['\\', '/']).map(str::to_lowercase).collect();
            if all.len() > 2 && matches!(&*all[0], "?" | ".") && all[1] == "unc" {
                all.drain(..2);
            }
            all
        }
        None => {
            let all: Vec<&OsStr> = path.components().map(Component::as_os_str).collect();
            let (root, rest) = all.split_at(usize::from(path.has_root()).min(all.len()));
            let of_this_disk = of_this_disk(rest);
            let text = |name: &OsStr| name.to_string_lossy().into_owned();
            let gate =
                of_this_disk.first().filter(|name| is_gate(name)).map(|name| text(name).to_lowercase());
            let rest = if gate.is_some() { &of_this_disk[1..] } else { rest };
            let root = root.iter().map(|name| text(name));
            root.chain(gate).chain(rest.iter().map(|name| text(name))).collect()
        }
    };
    let mut names = Vec::new();
    for name in all {
        match name.as_str() {
            "" | "." => {}
            ".." => drop(names.pop()),
            _ => names.push(name),
        }
    }
    names
}
