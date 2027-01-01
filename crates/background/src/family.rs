//! Where a process comes from. The system says so, and not the process.

use std::{path::PathBuf, sync::OnceLock};

/// More generations than this are a circle, or none of our business.
const GENERATIONS: usize = 64;

/// Where a process comes from, as far as a session is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// A command of this session started it.
    Session(u32),
    /// None of its parents runs a session. A program that cuts itself loose from its parents looks
    /// like this too.
    Elsewhere,
    /// The system doesn't say: the process is gone, or it lies outside of what we can see, such as in
    /// another container.
    Unknown,
}

pub fn origin(process: u32) -> Origin {
    let Some(ours) = ours() else { return Origin::Unknown };
    let Some(mut at) =
        Some(process).filter(|process| *process != 0).and_then(about).map(|about| about.parent)
    else {
        return Origin::Unknown;
    };
    // SAFETY: it only reads a number of this process.
    let me = unsafe { libc::geteuid() };
    for _ in 0..GENERATIONS {
        if at <= 1 {
            return Origin::Elsewhere;
        }
        if at == std::process::id() {
            return Origin::Session(at);
        }
        // Further up the system may not show somebody else's process, such as the login.
        let Some(about) = about(at) else { return Origin::Elsewhere };
        let file = program(at).map(name_of);
        if about.is_called(ours) || file.as_ref() == Some(&ours.file) {
            return Origin::Session(at);
        }
        if about.user == me && about.word.is_none() && file.is_none() {
            return Origin::Unknown;
        }
        at = about.parent;
    }
    Origin::Unknown
}

/// What this program is called. An update puts another file in its place while it runs, and keeps the old one under
/// another name. So it is read before that, when the door opens, and the word it was started under stays.
#[derive(Debug, Clone, PartialEq)]
pub struct Ours {
    file: String,
    word: Option<String>,
}

pub fn ours() -> Option<&'static Ours> {
    static OURS: OnceLock<Option<Ours>> = OnceLock::new();
    let read = || {
        let file = name_of(std::env::current_exe().ok()?);
        Some(Ours { file, word: about(std::process::id()).and_then(|about| about.word) })
    };
    OURS.get_or_init(read).as_ref()
}

/// What the system says of a process, whosever it is.
#[derive(Debug, Clone, PartialEq)]
struct About {
    parent: u32,
    user: u32,
    /// The name of the file it was started from, cut by the system. It stays when the file goes or gets another name.
    word: Option<String>,
}

impl About {
    fn is_called(&self, ours: &Ours) -> bool {
        self.word.is_some() && self.word == ours.word
    }
}

fn name_of(program: PathBuf) -> String {
    let name = program.file_name().unwrap_or_default().to_string_lossy().into_owned();
    // So Linux says that the file is gone.
    name.trim_end_matches(" (deleted)").to_owned()
}

#[cfg(target_os = "linux")]
fn about(process: u32) -> Option<About> {
    let status = std::fs::read_to_string(format!("/proc/{process}/status")).ok()?;
    let row = |name: &str| status.lines().find_map(|line| line.strip_prefix(name)).map(str::trim);
    // Of its users the second one counts for what it may do.
    let user = row("Uid:")?.split_whitespace().nth(1)?.parse().ok()?;
    let word = row("Name:").filter(|word| !word.is_empty()).map(str::to_owned);
    Some(About { parent: row("PPid:")?.parse().ok()?, user, word })
}

/// The file it runs. `None` for a program of somebody else.
#[cfg(target_os = "linux")]
pub fn program(process: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{process}/exe")).ok()
}

#[cfg(target_os = "macos")]
fn about(process: u32) -> Option<About> {
    // As `ps` asks. The other way, `proc_pidinfo`, says nothing of a process of somebody else, and
    // `sudo` belongs to root. This is a `kinfo_proc`, which has had the same layout on every 64-bit Mac.
    const SIZE: usize = 648;
    const WORD: std::ops::Range<usize> = 243..260;
    const USER: usize = 420;
    const PARENT: usize = 560;
    let mut about = [0_u8; SIZE];
    let mut size = SIZE;
    let process = i32::try_from(process).ok()?;
    let mut which = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_PID, process];
    // SAFETY: the system writes at most `size` bytes into a buffer of that size.
    let done = unsafe {
        let nothing = std::ptr::null_mut();
        libc::sysctl(which.as_mut_ptr(), 4, about.as_mut_ptr().cast(), &mut size, nothing, 0)
    };
    let number = |at: usize| Some(u32::from_ne_bytes(about[at..at + 4].try_into().ok()?));
    let word = about[WORD].split(|byte| *byte == 0).next().filter(|word| !word.is_empty());
    let word = word.map(|word| String::from_utf8_lossy(word).into_owned());
    // It writes nothing about one that isn't there.
    (done == 0 && size == SIZE).then_some(())?;
    Some(About { parent: number(PARENT)?, user: number(USER)?, word })
}

#[cfg(target_os = "macos")]
pub fn program(process: u32) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let mut path = vec![0_u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let process = i32::try_from(process).ok()?;
    // SAFETY: the system writes at most as many bytes as the buffer has.
    let length = unsafe { libc::proc_pidpath(process, path.as_mut_ptr().cast(), path.len() as u32) };
    path.truncate(usize::try_from(length).ok().filter(|length| *length > 0)?);
    Some(std::ffi::OsString::from_vec(path).into())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn about(_: u32) -> Option<About> {
    None
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn program(_: u32) -> Option<PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `sudo` belongs to root, and what it starts must not look as if it came from nowhere.
    #[test]
    fn the_parents_of_processes_of_others_are_known() {
        let ps = std::process::Command::new("ps").args(["-A", "-o", "pid=,ppid=,uid="]).output().unwrap();
        let text = String::from_utf8(ps.stdout).unwrap();
        let rows: Vec<Vec<u32>> = text
            .lines()
            .map(|line| line.split_whitespace().filter_map(|word| word.parse().ok()).collect())
            .collect();
        // SAFETY: it only reads a number of this process.
        let me = unsafe { libc::geteuid() };
        let others = rows.iter().filter(|row| row.len() == 3 && row[2] != me && row[1] > 1);
        // One can end while we look.
        let (known, all) = others.fold((0, 0), |(known, all), row| {
            let is_known = about(row[0]).is_some_and(|about| (about.parent, about.user) == (row[1], row[2]));
            (known + u32::from(is_known), all + 1)
        });
        assert!(known * 2 >= all, "{known} of {all}");
    }

    #[test]
    fn a_process_knows_its_parents_and_its_program() {
        let mut child = std::process::Command::new("sleep").arg("60").spawn().unwrap();
        assert_eq!(about(child.id()).unwrap().parent, std::process::id());
        assert_eq!(program(std::process::id()), std::env::current_exe().ok());
        // This test is the program here, so its child comes from "a session".
        assert_eq!(origin(child.id()), Origin::Session(std::process::id()));
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(origin(std::process::id()), Origin::Elsewhere);
        // One that is gone, and what the system says of a process in another container.
        assert_eq!((origin(child.id()), origin(0)), (Origin::Unknown, Origin::Unknown));
        assert_eq!(name_of("/x/blinkcode (deleted)".into()), "blinkcode");
    }

    const STAYS: &str = "BLINKCODE_TEST_STAYS";

    /// What [`another_session_is_known_after_an_update`] starts.
    #[test]
    fn stays_for_a_moment() {
        if std::env::var_os(STAYS).is_some() {
            std::thread::sleep(std::time::Duration::from_secs(60));
        }
    }

    /// An update keeps the program that runs under another name, and a later one deletes it. Commands of a session that
    /// runs it are still that.
    #[test]
    fn another_session_is_known_after_an_update() {
        let folder = tempfile::tempdir().unwrap();
        let (program, kept) = (folder.path().join("plumcode"), folder.path().join("before-0.1.2"));
        std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
        let mut stays = std::process::Command::new(&program);
        stays.args(["--exact", "family::tests::stays_for_a_moment"]).env(STAYS, "1");
        let mut child = stays.stdout(std::process::Stdio::null()).spawn().unwrap();
        let plums = Ours { file: "plumcode".into(), word: Some("plumcode".into()) };
        let is_known = || about(child.id()).unwrap().is_called(&plums);
        // The system starts the program first and writes its name down right after.
        let since = std::time::Instant::now();
        while !is_known() {
            assert!(since.elapsed() < std::time::Duration::from_secs(20), "{:?}", about(child.id()));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        std::fs::rename(&program, &kept).unwrap();
        assert!(is_known(), "{:?}", about(child.id()));
        std::fs::remove_file(&kept).unwrap();
        assert!(is_known(), "{:?}", about(child.id()));
        child.kill().unwrap();
        child.wait().unwrap();
    }
}
