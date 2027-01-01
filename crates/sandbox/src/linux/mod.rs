//! Linux: bubblewrap makes the sandbox out of namespaces, and a seccomp filter closes what
//! namespaces leave open.

mod left_out;
mod mounts;
mod net;
mod placeholders;
mod ports;
mod reached;
mod seccomp;
mod sockets;
mod space;

use std::{
    ffi::{OsStr, OsString},
    fs::File,
    io::{self, Seek, Write},
    os::{
        fd::{FromRawFd, OwnedFd},
        unix::ffi::OsStrExt,
    },
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

pub use net::Session;
use placeholders::Placeholders;
pub use placeholders::is_placeholder;
use space::Space;
use tokio::{io::AsyncReadExt, net::unix::pipe};

use crate::{
    guard::Ticket,
    plan::{Filler, Lookup, Plan, Rule, Wanted},
    runner::Confined,
    spawn::{Launch, STATUS},
};

/// Only where the system puts it. One from the search path could be anybody's.
const BWRAP: &[&str] =
    &["/usr/bin/bwrap", "/bin/bwrap", "/usr/local/bin/bwrap", "/run/current-system/sw/bin/bwrap"];
const SETSID: &[&str] = &["/usr/bin/setsid", "/bin/setsid", "/run/current-system/sw/bin/setsid"];

fn installed(places: &[&'static str]) -> Option<&'static str> {
    places.iter().copied().find(|place| Path::new(place).is_file())
}

/// Whether a program outside listens on it.
pub fn is_taken(port: u16) -> bool {
    ports::is_taken(Path::new("/proc/self"), port)
}

/// Our ends of the pipes to bubblewrap.
pub struct Setup {
    status: pipe::Receiver,
    /// Bubblewrap waits with the command until this is closed.
    hold: Option<OwnedFd>,
    placeholders: Option<Placeholders>,
    net: Arc<net::Net>,
    /// Of programs outside, for this command.
    ports: Vec<Arc<ports::Port>>,
}

/// What stands around a command that runs.
pub struct Walls {
    space: Space,
    /// They are needed until the space is empty.
    placeholders: Option<Placeholders>,
    /// The network of a command that shares it with nobody ends with it.
    _net: net::Present,
    _ports: Vec<ports::Admitted>,
}

impl Drop for Walls {
    fn drop(&mut self) {
        if !self.space.is_alive()
            && let Some(placeholders) = &self.placeholders
        {
            placeholders.sandbox_has_ended();
        }
    }
}

impl Walls {
    pub fn group(&self) -> Option<i32> {
        Some(self.space.group)
    }

    pub fn is_alive(&self) -> Option<bool> {
        Some(self.space.is_alive())
    }

    /// Until something may have ended. The system says when, so this is never too long.
    pub fn pause(&self, longest: Duration) {
        if self.space.is_alive() {
            self.space.is_alive_after(longest);
        } else {
            // Bubblewrap itself is on its way out.
            std::thread::sleep(crate::running::PAUSE);
        }
    }

    pub fn kill(&self) {
        self.space.kill();
    }
}

pub async fn launch(confined: &mut Confined<'_>) -> Result<(Launch, Setup), String> {
    let bwrap = installed(BWRAP).ok_or(
        "the package `bubblewrap` is not installed (`sudo apt install bubblewrap` or the like does it)",
    )?;
    let system = |error: io::Error| error.to_string();
    let net = confined.session.net(bwrap, confined.network, confined.view.as_ref()).await?;
    if let Some(proxy) = net.proxy() {
        confined.reach_through(proxy.admit(confined.hosts.clone()).map_err(system)?);
    }
    let ports = confined.local_ports.iter().map(|port| net.open_port(*port)).collect::<Result<_, _>>()?;
    let lookup = Lookup::default();
    let shared = crate::folders::shared().map_err(|error| error.to_string())?;
    let locks = shared.join("locks");
    // Which places are missing, and that they stay so, is settled in one go. A command that can
    // write nowhere can make none of them. It still clears away what a killed run left, and where
    // none has been it leaves no file of ours behind.
    let turn = if confined.writable.is_empty() && !locks.join("made").is_dir() {
        None
    } else {
        Some(Placeholders::turn(&locks).map_err(|error| format!("{}: {error}", locks.display()))?)
    };
    if let Some(turn) = &turn {
        turn.sweep();
    }
    let mut hidden = confined.hidden.to_vec();
    // As a whole, also when the temporary folder of this session lies elsewhere.
    hidden.push(shared);
    // Nothing can be laid over what isn't there, and most of the list isn't.
    // What only stands in for a missing one has to stay as long as this command runs, so it is held like the others.
    hidden.retain(|place| {
        let place = confined.cwd.join(place);
        place.symlink_metadata().is_ok() && !turn.as_ref().is_some_and(|turn| turn.is_placeholder(&place))
    });
    hidden.extend(sockets::other_ways(Path::new("/proc"), &hidden, &lookup)?);
    let mut plan = Plan::new(&Wanted {
        cwd: confined.cwd,
        writable: confined.writable,
        read_only: confined.read_only,
        hidden: &hidden,
        shown: confined.shown,
        ours: confined.ours,
        at_home: confined.at_home,
        on_path: confined.on_path,
        kept: confined.kept,
        is_placeholder: &|place| turn.as_ref().is_some_and(|turn| turn.is_placeholder(place)),
        lookup: &lookup,
    })?;
    // Any `.git` can be made by a command, and lead to a repository that is hidden from it.
    let is_open = |place: &Path| match plan.rule(place) {
        Some(Rule::Writable | Rule::Pinned) => true,
        Some(Rule::Hidden) => false,
        // That of a worktree is a file, which stays as it is. Where it leads has to be open.
        _ => place.ends_with(".git") && place.is_file(),
    };
    let missing = left_out::settled(&plan.missing, confined.at_home, &is_open);
    let left_out = left_out::left_out(&missing, &is_open);
    plan.missing = missing;
    let around = plan.around.iter().map(|folder| (folder.clone(), Filler::Folder));
    let is_missing = |place: &Path| {
        place.symlink_metadata().is_err() || turn.as_ref().is_some_and(|turn| turn.is_placeholder(place))
    };
    // Something has to be there for a list to lie on. An empty one says nothing, and Git needs neither.
    let lists = left_out.keys().filter(|list| is_missing(list)).flat_map(|list| {
        let folder = list.parent().filter(|folder| is_missing(folder));
        let folder = folder.map(|folder| (folder.to_owned(), Filler::Folder));
        folder.into_iter().chain([(list.clone(), Filler::File(""))])
    });
    let missing = plan.missing.iter().cloned().chain(lists);
    let make: Vec<_> = missing.chain(around).chain(plan.opened.clone()).collect();
    let mut placeholders = match turn {
        Some(turn) => turn.hold(&make)?,
        None if make.is_empty() => Placeholders::default(),
        None => return Err("a place has to be kept from being made, and nothing is writable".into()),
    };

    let mut options = Options::default();
    options.add(["--unshare-user", "--unshare-ipc", "--unshare-pid", "--unshare-uts"]);
    // Root keeps its powers otherwise.
    options.add(["--unshare-cgroup-try", "--cap-drop", "ALL", "--new-session"]);
    mounts::add(&mut options, &plan, &placeholders.places, confined, &lookup)?;
    let is_there = |list: &Path| list.symlink_metadata().is_ok_and(|about| about.is_file());
    let left_out: Vec<_> = left_out.into_iter().filter(|(list, _)| is_there(list)).collect();
    options.add([OsStr::new("--chdir"), confined.cwd.as_os_str()]);
    for (name, value) in &confined.environment {
        options.add([OsStr::new("--setenv"), name, value]);
    }

    let (status, status_theirs) = crate::spawn::pipe().map_err(system)?;
    let (hold_theirs, hold) = crate::spawn::pipe().map_err(system)?;
    let filter = file("filter", &seccomp::filter()).map_err(system)?;
    let mut keep = vec![];
    let mut give = |options: &mut Options, name: &str, fd: OwnedFd| {
        let number = STATUS + 4 + keep.len() as i32;
        options.add([name, &number.to_string()]);
        keep.push((fd, number));
    };
    for (list, text) in left_out {
        options.add(["--perms", "0444"]);
        give(&mut options, "--ro-bind-data", file("exclude", &text).map_err(system)?);
        options.add([list]);
    }
    give(&mut options, "--info-fd", status_theirs);
    give(&mut options, "--block-fd", hold_theirs);
    give(&mut options, "--seccomp", filter);
    if let Some(lock) = placeholders.lock().map_err(system)? {
        // Stays open as long as anything runs in there, also when we don't.
        give(&mut options, "--sync-fd", lock);
    }
    let options = file("options", &options.0).map_err(system)?;
    let number = STATUS + 4 + keep.len() as i32;
    keep.push((options, number));

    // Bubblewrap starts in a session of its own, so a terminal has to be taken on inside.
    let mut command = vec![];
    if confined.terminal.is_some() {
        let setsid = installed(SETSID).ok_or(
            "`setsid` of the package `util-linux` is not installed, and a command in a terminal needs it",
        )?;
        command.extend([OsString::from(setsid), "-c".into()]);
    }
    command.extend(confined.command.iter().cloned());
    let mut args = vec!["--args".into(), number.to_string().into(), "--".into()];
    args.extend(crate::spawn::entrance("/bin/sh", command));
    // Its own variables are none: `LD_PRELOAD` would bring code in before the walls are up.
    let namespaces = net.namespaces().map_err(system)?;
    let (program, folder) = (PathBuf::from(bwrap), PathBuf::from("/"));
    let launch = Launch { program, args, folder, keep, namespaces, ..Launch::default() };
    let status = pipe::Receiver::from_owned_fd(status).map_err(system)?;
    Ok((launch, Setup { status, hold: Some(hold), placeholders: Some(placeholders), net, ports }))
}

impl Setup {
    /// Takes hold of the sandbox before anything runs in it. `None` when bubblewrap gave up.
    pub async fn enter(&mut self, _: Option<i32>, ticket: Option<&Ticket>) -> io::Result<Option<Walls>> {
        let Some(pid) = read_pid(&mut self.status).await? else { return Ok(None) };
        let space = match Space::open(pid) {
            // It gave up in between, and its own words say why.
            Err(error) if error.raw_os_error() == Some(libc::ESRCH) => return Ok(None),
            space => space?,
        };
        // The first process in there, before it goes on. When we end sooner than that, it finds nobody to
        // tell that it starts, and ends as well.
        if let Some(ticket) = ticket {
            ticket.note(pid);
        }
        let (net, ports) = (self.net.enter(pid), self.ports.iter().map(|port| port.admit(pid)).collect());
        drop(self.hold.take());
        Ok(Some(Walls { space, placeholders: self.placeholders.take(), _net: net, _ports: ports }))
    }
}

/// The first process of a new sandbox, as bubblewrap tells it: `{ "child-pid": 123, …`, where
/// what follows depends on the version. `None` when it gave up before that.
async fn read_pid(info: &mut pipe::Receiver) -> io::Result<Option<i32>> {
    let mut said = Vec::new();
    while !said.contains(&b'}') {
        if info.read_buf(&mut said).await? == 0 {
            return Ok(None);
        }
    }
    let said = String::from_utf8_lossy(&said);
    let pid = said.split_once("\"child-pid\":").and_then(|(_, rest)| {
        let rest = rest.trim_start();
        rest[..rest.find(|digit: char| !digit.is_ascii_digit())?].parse().ok()
    });
    pid.map(Some).ok_or_else(|| io::Error::other(format!("bubblewrap said {said}")))
}

/// Arguments as bubblewrap reads them from a file, each with a zero byte at its end. There is no
/// limit to their length, and no other program sees them.
#[derive(Default)]
pub struct Options(Vec<u8>);

impl Options {
    pub fn add<T: AsRef<OsStr>>(&mut self, options: impl IntoIterator<Item = T>) {
        for option in options {
            self.0.extend_from_slice(option.as_ref().as_bytes());
            self.0.push(0);
        }
    }
}

/// A file in memory, at its beginning.
fn file(name: &str, content: &[u8]) -> io::Result<OwnedFd> {
    let name = std::ffi::CString::new(name)?;
    // SAFETY: the name ends with a zero byte, and the new number is ours alone.
    let fd = unsafe {
        let fd = libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        OwnedFd::from_raw_fd(fd)
    };
    let mut file = File::from(fd);
    file.write_all(content)?;
    file.rewind()?;
    Ok(file.into())
}

/// Bubblewrap's own words, and what to do about the usual reasons.
pub fn explain(said: &str) -> String {
    explain_on(said, |file| std::fs::read_to_string(file).unwrap_or_default())
}

/// One sentence without its end. `read` gives what a file of the system says.
fn explain_on(said: &str, read: impl Fn(&str) -> String) -> String {
    let said = said.trim().trim_start_matches("bwrap: ");
    let on = |file: &str, value: &str| read(file).trim() == value;
    // It says one of these when it gets no user namespace, or one without any power.
    let is_refused =
        ["uid map", "new namespace", "user namespace", "RTM_NEWADDR"].iter().any(|w| said.contains(w));
    // Containers and sandboxes, ours too, filter the calls of what runs in them.
    let is_filtered = || read("/proc/self/status").lines().any(|line| line == "Seccomp:\t2");
    if said.contains("new namespace") && is_filtered() {
        return "the container or sandbox around this program allows no other one in it".into();
    }
    if is_refused && on("/proc/sys/kernel/apparmor_restrict_unprivileged_userns", "1") {
        return "AppArmor keeps bubblewrap from making a sandbox until you run `sudo apt install \
                apparmor-profiles && sudo ln -s /usr/share/apparmor/extra-profiles/bwrap-userns-restrict \
                /etc/apparmor.d/ && sudo apparmor_parser -r /etc/apparmor.d/bwrap-userns-restrict`"
            .into();
    }
    if is_refused
        && (on("/proc/sys/kernel/unprivileged_userns_clone", "0")
            || on("/proc/sys/user/max_user_namespaces", "0"))
    {
        return "user namespaces are switched off on this computer, and the sandbox is made of them".into();
    }
    match said {
        "" => "bubblewrap ended without a word".into(),
        old if old.contains("Unknown option") => {
            "its version of bubblewrap is too old, and 0.5 or a newer one is needed".into()
        }
        // Its first sentence. What follows are addresses to read more.
        other => {
            let first = other.split(". ").next().unwrap_or(other);
            format!("bubblewrap says: {}", first.trim_end_matches('.'))
        }
    }
}

fn check(result: libc::c_long) -> io::Result<libc::c_long> {
    if result < 0 { Err(io::Error::last_os_error()) } else { Ok(result) }
}

#[cfg(test)]
mod tests {
    use super::{explain, explain_on};

    /// SAFE-150, SAFE-151: a reason that isn't the real one sends the person the wrong way.
    #[test]
    fn a_failure_is_not_blamed_on_something_else() {
        assert_eq!(
            explain("bwrap: Can't read seccomp data: Bad file descriptor\n"),
            "bubblewrap says: Can't read seccomp data: Bad file descriptor"
        );
        assert!(explain("bwrap: Unknown option --perms\n").contains("too old"));
        assert_eq!(
            explain("bwrap: No permissions. See <https://deb.li/x> or more.\n"),
            "bubblewrap says: No permissions"
        );
        assert_eq!(explain(""), "bubblewrap ended without a word");
    }

    /// What bubblewrap says, what files of the system say, and what has to be in the reason.
    type Case<'a> = (&'a str, &'a [(&'a str, &'a str)], &'a str);

    /// Whatever the computer this runs on is like.
    #[test]
    fn each_reason_is_one_sentence_and_the_real_one() {
        let refused = "bwrap: No permissions to create new namespace, likely because of this. See x.";
        let half_refused = "bwrap: setting up uid map: Permission denied";
        let apparmor = ("/proc/sys/kernel/apparmor_restrict_unprivileged_userns", "1\n");
        let filtered = ("/proc/self/status", "Name:\tx\nSeccomp:\t2\nSeccomp_filters:\t1\n");
        let off = ("/proc/sys/user/max_user_namespaces", "0\n");
        let cases: [Case<'_>; 7] = [
            (refused, &[apparmor, filtered], "container or sandbox around"),
            (refused, &[filtered], "container or sandbox around"),
            (refused, &[apparmor], "AppArmor"),
            (half_refused, &[apparmor, filtered], "AppArmor"),
            (refused, &[off], "switched off"),
            (refused, &[], "bubblewrap says: No permissions"),
            ("bwrap: Can't mount proc: Not permitted", &[apparmor, filtered, off], "bubblewrap says: Can't"),
        ];
        for (said, files, expected) in cases {
            let read = |file: &str| {
                files.iter().find(|(name, _)| *name == file).map_or("", |(_, text)| text).to_owned()
            };
            let why = explain_on(said, read);
            assert!(why.contains(expected), "{why}");
            assert!(!why.contains(". ") && !why.ends_with('.'), "{why}");
        }
    }
}
