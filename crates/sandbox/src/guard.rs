//! Ends what runs when we are killed, so that nothing goes on for nobody.
//!
//! A small shell waits at a pipe that only we hold open. It has one for the whole program, and does
//! nothing until we are gone, however that happened. What runs then stands in our notes: a line with
//! `+` before a command begins, and one with `-` when it has ended or was let go on purpose. A second
//! `+` with the same number takes the place of the first.
//!
//! Whoever kills us may kill that shell too. So the notes are locked as long as we live, and the next
//! program that finds some without a lock ends what they name.

use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Read, Write},
    os::{
        fd::{AsRawFd, RawFd},
        unix::{ffi::OsStrExt, fs::OpenOptionsExt, process::CommandExt},
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Mutex, OnceLock, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use blinkcode_api::Start as _;

/// Asks first, and after a second no more. A command in the sandbox of Linux ends with the first
/// process in there, which has the number of the group.
const SCRIPT: &str = r#"
trap '' HUP INT TERM
while read -r _; do :; done
left=
while read -r what group; do
  one=${what#?}
  case $left in *" $one:"*)
    rest=${left#*" $one:"}
    left=${left%%" $one:"*}
    case $rest in *' '*) left="$left ${rest#* }" ;; esac
  esac
  case $what in +*) left="$left $one:$group" ;; esac
done < "$1"
alive() {
  still=
  for one in $left; do kill -s 0 -- "-${one#*:}" && still="$still $one"; done
  left=$still
  [ -n "$left" ]
}
if alive; then
  for one in $left; do kill -s TERM -- "-${one#*:}"; kill -s CONT -- "-${one#*:}"; done
  for try in 1 2 3 4 5 6 7 8 9 10; do alive || break; sleep 0.1; done
  for one in $left; do kill -s KILL -- "-${one#*:}" "${one#*:}"; done
fi
rm -f -- "$1"
"#;

struct Guard {
    notes: File,
    path: PathBuf,
    /// With our end of its pipe.
    shell: Mutex<Child>,
}

impl Guard {
    fn new(folder: &Path) -> io::Result<Self> {
        std::fs::create_dir_all(folder)?;
        end_what_is_left(folder);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let name = format!("{}{}-{:x}", own_names(), std::process::id(), now.as_nanos());
        // Nobody finds it before it is locked.
        let (draft, path) = (folder.join(format!(".{name}")), folder.join(name));
        let notes = File::options().append(true).create_new(true).mode(0o600).open(&draft)?;
        notes.try_lock()?;
        std::fs::rename(draft, &path)?;
        let shell = Mutex::new(start_shell(&path, Stdio::piped())?);
        Ok(Self { notes, path, shell })
    }

    /// Somebody may have ended it.
    fn look_after_shell(&self) {
        let mut shell = self.shell.lock().unwrap_or_else(PoisonError::into_inner);
        if !matches!(shell.try_wait(), Ok(None))
            && let Ok(new) = start_shell(&self.path, Stdio::piped())
        {
            *shell = new;
        }
    }

    fn write(&self, line: &str) {
        // One call for each line, so that lines of several commands never mix.
        let _ = (&self.notes).write_all(line.as_bytes());
    }
}

fn start_shell(notes: &Path, input: Stdio) -> io::Result<Child> {
    crate::spawn::close_on_exec()?;
    let mut shell = Command::new("/bin/sh");
    shell
        .args(["-c", SCRIPT, "blinkcode"])
        .arg(notes)
        .stdin(input)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // It runs outside the sandbox, so its programs are those of the system.
    shell.env_clear().env("PATH", "/usr/bin:/bin:/run/current-system/sw/bin").current_dir("/");
    // What is typed in our terminal, or sent to our group, isn't meant for it.
    shell.process_group(0).start()
}

/// The one of this program. Where there is no place for notes, commands start without.
fn guard() -> Option<&'static Guard> {
    static GUARD: OnceLock<Option<Guard>> = OnceLock::new();
    GUARD.get_or_init(|| Guard::new(&crate::folders::shared().ok()?.join("running")).ok()).as_ref()
}

/// Stands for a command in the notes, for as long as this lives.
pub struct Ticket {
    guard: &'static Guard,
    number: u32,
}

impl Ticket {
    /// Before a command starts.
    pub fn new() -> Option<Self> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let guard = guard()?;
        guard.look_after_shell();
        Some(Self { guard, number: COUNT.fetch_add(1, Ordering::Relaxed) })
    }

    /// Of the sandbox, whose first process we didn't start ourselves. Until then the one that builds
    /// it stands in the notes.
    #[cfg(target_os = "linux")]
    pub fn note(&self, group: i32) {
        self.guard.write(&format!("+{} {group}\n", self.number));
    }

    /// For the process itself to note, after the fork and before it is another program. So there is
    /// no moment in which it runs and we could go without a note of it.
    pub fn in_child(&self) -> InChild {
        let mut line = [0; LINE];
        let start = format!("+{} ", self.number);
        line[..start.len()].copy_from_slice(start.as_bytes());
        InChild { notes: self.guard.notes.as_raw_fd(), line, start: start.len() }
    }
}

/// A process group that isn't ready yet. When nobody waits for it any more, it ends: bubblewrap
/// can't tell us about its child then, dies of that, and the child would wait for it for ever.
pub struct Unready(Option<i32>);

impl Unready {
    pub fn new(child: &tokio::process::Child) -> Self {
        Self(child.id().and_then(|id| i32::try_from(id).ok()))
    }

    pub fn group(&self) -> Option<i32> {
        self.0
    }

    /// From here on it has somebody else to end it.
    pub fn done(mut self) {
        self.0 = None;
    }
}

impl Drop for Unready {
    fn drop(&mut self) {
        if let Some(group) = self.0 {
            // SAFETY: a signal to a group we made, whose leader is not cleared away yet.
            unsafe { libc::kill(-group, libc::SIGKILL) };
        }
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.guard.write(&format!("-{}\n", self.number));
    }
}

/// Two numbers of at most ten digits, and what is between them.
const LINE: usize = 24;

pub struct InChild {
    notes: RawFd,
    line: [u8; LINE],
    start: usize,
}

impl InChild {
    /// Only does what is allowed after a fork.
    pub fn write(&self) {
        let (mut line, mut at) = (self.line, self.start);
        let mut digits = [0; 10];
        // SAFETY: only asks for a number.
        let mut group = unsafe { libc::getpid() }.unsigned_abs();
        let mut count = 0;
        while group > 0 {
            digits[count] = b'0' + (group % 10) as u8;
            group /= 10;
            count += 1;
        }
        for digit in digits[..count].iter().rev() {
            line[at] = *digit;
            at += 1;
        }
        line[at] = b'\n';
        // SAFETY: the text is at least that long. The file is open as long as the program.
        unsafe { libc::write(self.notes, line.as_ptr().cast(), at + 1) };
    }
}

/// How the names of our notes begin: with the namespace in which the numbers of processes count. A
/// container can share `/tmp` with the computer around it, and there the same number is another
/// process.
fn own_names() -> String {
    // `pid:[4026531836]`. macOS has only one.
    let space = std::fs::read_link("/proc/self/ns/pid").unwrap_or_default();
    let number: String = space.to_string_lossy().chars().filter(char::is_ascii_digit).collect();
    format!("in{number}-")
}

/// Of programs that are gone and whose shell is gone too.
fn end_what_is_left(folder: &Path) {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let own = own_names();
    for file in files.filter(|file| file.file_name().as_bytes().starts_with(own.as_bytes())) {
        let _ = end_what_is_noted(&file.path());
    }
}

fn end_what_is_noted(path: &Path) -> io::Result<()> {
    let mut notes = File::options().read(true).append(true).open(path)?;
    if notes.try_lock().is_err() {
        return Ok(());
    }
    let last = notes.metadata()?.modified()?;
    let mut text = String::new();
    notes.read_to_string(&mut text)?;
    let noted_ago = SystemTime::now().duration_since(last).unwrap_or_default();
    // A number can belong to others by now. They are younger than the last note.
    let is_ours = |group: i32| age::oldest(group).is_some_and(|age| age + SLACK >= noted_ago);
    let (left, others): (Vec<_>, Vec<_>) =
        still_noted(&text).into_iter().partition(|(_, group)| is_ours(*group));
    if left.is_empty() {
        return std::fs::remove_file(path);
    }
    let others: String = others.iter().map(|(number, _)| format!("-{number}\n")).collect();
    notes.write_all(others.as_bytes())?;
    let mut shell = start_shell(path, Stdio::null())?;
    std::thread::spawn(move || shell.wait());
    Ok(())
}

/// Clocks count in hundredths of a second, or worse.
const SLACK: Duration = Duration::from_millis(50);

fn still_noted(text: &str) -> BTreeMap<u32, i32> {
    let mut left = BTreeMap::new();
    for line in text.lines() {
        if let Some((number, group)) = line.strip_prefix('+').and_then(|line| line.split_once(' ')) {
            if let (Ok(number), Ok(group @ 2..)) = (number.parse(), group.parse()) {
                left.insert(number, group);
            }
        } else if let Some(Ok(number)) = line.strip_prefix('-').map(str::parse) {
            left.remove(&number);
        }
    }
    left
}

#[cfg(target_os = "linux")]
mod age {
    use std::time::Duration;

    /// How long the oldest process of a group has been running.
    pub fn oldest(group: i32) -> Option<Duration> {
        let up: f64 = std::fs::read_to_string("/proc/uptime").ok()?.split(' ').next()?.parse().ok()?;
        // SAFETY: only asks for a number.
        let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) } as f64;
        let start = |entry: std::fs::DirEntry| {
            let about = std::fs::read_to_string(entry.path().join("stat")).ok()?;
            // The name comes before, and can have anything in it.
            let facts: Vec<_> = about.rsplit_once(") ")?.1.split(' ').collect();
            (facts.get(2)?.parse() == Ok(group)).then(|| facts.get(19)?.parse::<f64>().ok())?
        };
        let all = std::fs::read_dir("/proc").ok()?.flatten().filter_map(start);
        let oldest = all.reduce(f64::min)?;
        Duration::try_from_secs_f64(up - oldest / ticks).ok()
    }
}

#[cfg(target_os = "macos")]
mod age {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    const PROC_PGRP_ONLY: u32 = 2;

    /// How long the oldest process of a group has been running.
    pub fn oldest(group: i32) -> Option<Duration> {
        let mut all = [0_i32; 1024];
        // SAFETY: the system writes no more than there is room for.
        let size = unsafe {
            let room = size_of_val(&all) as i32;
            libc::proc_listpids(PROC_PGRP_ONLY, group.unsigned_abs(), all.as_mut_ptr().cast(), room)
        };
        let count = usize::try_from(size).ok()? / size_of::<i32>();
        let oldest = all[..count].iter().filter_map(|process| start(*process)).min()?;
        SystemTime::now().duration_since(oldest).ok()
    }

    fn start(process: i32) -> Option<SystemTime> {
        // SAFETY: numbers only, for which zero is a value.
        let mut about: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = size_of_val(&about) as i32;
        // SAFETY: the struct belongs to this question, and is as long as we say.
        let filled =
            unsafe { libc::proc_pidinfo(process, libc::PROC_PIDTBSDINFO, 0, (&raw mut about).cast(), size) };
        let start = Duration::new(about.pbi_start_tvsec, about.pbi_start_tvusec as u32 * 1000);
        (filled == size).then(|| UNIX_EPOCH + start)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    /// A command that asks to be ended politely gets the time, and says so.
    fn start(folder: &Path, name: &str) -> Child {
        let script =
            format!("trap 'touch {name}.asked; exit' TERM; touch {name}; while :; do sleep 0.05; done");
        let mut command = Command::new("/bin/sh");
        let child = command.args(["-c", &script]).current_dir(folder).process_group(0).spawn().unwrap();
        while !folder.join(name).exists() {
            std::thread::sleep(Duration::from_millis(5));
        }
        child
    }

    fn ends(mut child: Child) -> bool {
        let end = Instant::now() + Duration::from_secs(10);
        while Instant::now() < end {
            if child.try_wait().unwrap().is_some() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        goes_on(child);
        false
    }

    /// Right now, and ends it.
    fn goes_on(mut child: Child) -> bool {
        let runs = child.try_wait().unwrap().is_none();
        child.kill().unwrap();
        child.wait().unwrap();
        runs
    }

    #[test]
    fn the_shell_ends_what_is_still_noted_and_nothing_else() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let [a, b, c, d] = ["a", "b", "c", "d"].map(|name| start(folder, name));
        let notes = folder.join("notes");
        let [first, second, third, fourth] = [&a, &b, &c, &d].map(Child::id);
        // The first note with the number 0 is about one that only built the sandbox.
        let text = format!("+0 {second}\n+0 {first}\n+1 {second}\n+10 {third}\n-1\n+2 {fourth}\n-10\n");
        std::fs::write(&notes, &text).unwrap();
        assert_eq!(still_noted(&text), [(0, a.id() as i32), (2, d.id() as i32)].into());
        let mut shell = start_shell(&notes, Stdio::piped()).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(!folder.join("a.asked").exists(), "we are there");
        drop(shell.stdin.take());
        assert!(ends(a) && ends(d) && ends(shell));
        assert!(folder.join("a.asked").exists() && folder.join("d.asked").exists());
        assert!(!notes.exists());
        assert!(goes_on(b) && goes_on(c), "they were let go, or are done");
    }

    #[test]
    fn one_that_does_not_listen_ends_too() {
        let folder = tempfile::tempdir().unwrap();
        let script = "trap '' TERM; touch up; while :; do sleep 0.05; done";
        let mut command = Command::new("/bin/sh");
        let child = command.args(["-c", script]).current_dir(&folder).process_group(0).spawn().unwrap();
        while !folder.path().join("up").exists() {
            std::thread::sleep(Duration::from_millis(5));
        }
        let notes = folder.path().join("notes");
        std::fs::write(&notes, format!("+7 {}\n", child.id())).unwrap();
        let shell = start_shell(&notes, Stdio::null()).unwrap();
        assert!(ends(child) && ends(shell));
    }

    /// The program and its shell were killed. Whoever comes next ends what they left, unless the
    /// number belongs to somebody else by now.
    #[test]
    fn the_next_program_ends_what_nobody_ended() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let [left, other, held, away] = ["left", "other", "held", "away"].map(|name| start(folder, name));
        let running = folder.join("running");
        std::fs::create_dir(&running).unwrap();
        let ours = |name: &str| running.join(format!("{}{name}", own_names()));
        let note = |file: PathBuf, child: &Child| {
            std::fs::write(&file, format!("+0 {}\n", child.id())).unwrap();
            File::options().write(true).open(file).unwrap()
        };
        note(ours("1-a"), &left);
        // Noted long before this process began.
        note(ours("2-b"), &other).set_modified(SystemTime::now() - Duration::from_secs(60)).unwrap();
        let theirs = note(ours("3-c"), &held);
        theirs.lock().unwrap();
        // Of a container, where this number means another process.
        note(running.join("in1-4-d"), &away);
        end_what_is_left(&running);
        assert!(ends(left));
        let end = Instant::now() + Duration::from_secs(10);
        while ours("1-a").exists() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(300));
        assert!(goes_on(other), "it has the number of one that is gone");
        assert!(goes_on(held), "its program lives");
        assert!(goes_on(away), "nobody here knows what the number means there");
        assert_eq!(std::fs::read_dir(&running).unwrap().count(), 2);
    }
}
