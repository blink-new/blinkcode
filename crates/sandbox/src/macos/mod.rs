//! macOS: Seatbelt, the sandbox of the system, through `sandbox-exec`.

mod patterns;
mod servers;

use std::{
    collections::BTreeSet,
    ffi::OsString,
    fmt::Write,
    io,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use blinkcode_protocol::OTHER_COMPUTERS;
use patterns::{exactly, itself};
use tokio::net::TcpSocket;

use crate::{
    doors::{self, Note},
    guard::Ticket,
    plan::{Lookup, Plan, Rule, Wanted, real},
    private::homes,
    proxy::{Policy as Hosts, Proxy},
    runner::Confined,
    spawn::{Launch, STATUS, entrance},
};

/// Never looked up in the search path. If this one is not the system's, nothing is.
const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";
const POLICY: &str = include_str!("policy.sbpl");

/// What the commands of a session share.
#[derive(Debug, Default)]
pub struct Session {
    groups: Groups,
    door: tokio::sync::Mutex<Option<Door>>,
}

/// Every proxy of ours listens on one of these, whichever session, person and version it belongs
/// to. A policy closes all of them but the command's own. So one that opens later, for commands
/// that may reach more, is no way out for those that run already. The system gives none of these
/// to a program that asks for any port.
const DOORS: std::ops::Range<u16> = 42_600..42_664;

/// The one of this session, once a command may use the network.
#[derive(Debug)]
struct Door(Proxy);

impl Door {
    fn open(hosts: &Hosts) -> io::Result<Self> {
        let known = doors::still_known(&notes()?);
        let listener = DOORS.into_iter().filter(|port| !known.contains(port)).find_map(|port| {
            let socket = TcpSocket::new_v4().ok()?;
            socket.bind((std::net::Ipv4Addr::LOCALHOST, port).into()).ok()?;
            socket.listen(CALLERS_WAITING).ok()
        });
        Proxy::start(listener.ok_or(io::ErrorKind::AddrInUse)?, hosts.clone()).map(Self)
    }

    /// Its port, and its address for the command.
    fn way(&self) -> (u16, String) {
        (self.0.port(), self.0.address())
    }
}

/// Who still knows which port. No command can read or change it.
fn notes() -> io::Result<PathBuf> {
    Ok(crate::folders::shared()?.join("doors"))
}

/// The process groups of the commands that run. They may talk to each other's servers.
#[derive(Debug, Default, Clone)]
struct Groups(Arc<Mutex<BTreeSet<i32>>>);

impl Groups {
    fn get(&self) -> std::sync::MutexGuard<'_, BTreeSet<i32>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Session {
    /// The way to the proxy, which listens from now on.
    async fn open_door(&self, hosts: &Hosts) -> io::Result<(u16, String)> {
        let mut door = self.door.lock().await;
        if let Some(door) = &*door {
            return Ok(door.way());
        }
        Ok(door.insert(Door::open(hosts)?).way())
    }
}

const CALLERS_WAITING: u32 = 128;

pub struct Setup {
    groups: Groups,
    /// Of a command that has one for itself. It closes when the command ends.
    door: Option<Door>,
    /// The port that the command may connect to.
    port: Option<u16>,
}

/// Seatbelt holds for a process and all it starts, for good. There is nothing to watch.
pub struct Walls {
    groups: Groups,
    group: i32,
    _door: Option<Door>,
    _note: Option<Note>,
}

impl Setup {
    pub async fn enter(&mut self, first: Option<i32>, _: Option<&Ticket>) -> io::Result<Option<Walls>> {
        let Some(group) = first else { return Ok(None) };
        let note = self.port.map(|port| Note::new(&notes()?, port, group)).transpose()?;
        self.groups.get().insert(group);
        Ok(Some(Walls { groups: self.groups.clone(), group, _door: self.door.take(), _note: note }))
    }
}

impl Walls {
    pub fn group(&self) -> Option<i32> {
        Some(self.group)
    }

    pub fn is_alive(&self) -> Option<bool> {
        None
    }

    /// Nobody counts here what the policy refused.
    pub fn tried_to_reach_out(&self) -> Option<bool> {
        None
    }

    pub fn pause(&self, longest: Duration) {
        std::thread::sleep(crate::running::PAUSE.min(longest));
    }

    pub fn kill(&self) {}
}

impl Drop for Walls {
    fn drop(&mut self) {
        self.groups.get().remove(&self.group);
    }
}

pub async fn launch(confined: &mut Confined<'_>) -> Result<(Launch, Setup), String> {
    let plan = Plan::new(&Wanted {
        cwd: confined.cwd,
        writable: confined.writable,
        read_only: confined.read_only,
        hidden: confined.hidden,
        shown: confined.shown,
        ours: confined.ours,
        at_home: confined.at_home,
        on_path: confined.on_path,
        kept: confined.kept,
        is_placeholder: &|_| false,
        lookup: &Lookup::default(),
    })?;
    let mut policy = Policy::default();
    let homes = homes().iter().map(|home| real(home)).collect();
    policy.folders(&plan, &homes, &OTHER_COMPUTERS.map(|folder| real(Path::new(folder))));
    policy.sockets(confined);
    if let Some(terminal) = confined.terminal {
        let name = crate::spawn::name_of_terminal(terminal).map_err(|error| error.to_string())?;
        let name = policy.path(&name);
        let _ = writeln!(
            policy.rules,
            "(allow file-read* file-write* file-ioctl (literal {name}) (literal \"/dev/tty\"))"
        );
    }
    let (mut door, mut known) = (None, None);
    if confined.network.is_some_and(Hosts::is_for_one) {
        // Another command's server could send on what it is told.
        policy.rules.push_str("(deny network-outbound (remote ip \"localhost:*\"))\n");
    } else {
        policy.servers(&confined.session.groups)?;
    }
    policy.doors();
    if let Some(hosts) = confined.network {
        let way = if hosts.is_for_one() {
            Door::open(hosts).map(|own| door.insert(own).way())
        } else {
            confined.session.open_door(hosts).await
        };
        let (port, address) = way.map_err(|error| format!("there is no port for the proxy: {error}"))?;
        let _ = writeln!(policy.rules, "(allow network-outbound (remote ip \"localhost:{port}\"))");
        confined.reach_through(&address);
        known = Some(port);
    }
    // Two commands to the disk that change a file which is only open for reading.
    policy.rules.push_str("(deny system-fcntl (fcntl-command 80 110))\n");

    let mut args: Vec<OsString> = vec!["-p".into(), format!("{POLICY}\n{}", policy.rules).into()];
    args.extend(policy.values);
    args.push("--".into());
    args.extend(entrance("/bin/dash", confined.command.iter().cloned()));
    let launch = Launch {
        program: SANDBOX_EXEC.into(),
        args,
        environment: confined.environment.clone(),
        folder: confined.cwd.to_owned(),
        keep: vec![],
        terminal: confined.terminal.map(|_| STATUS + 1),
        noted: None,
    };
    Ok((launch, Setup { groups: confined.session.groups.clone(), door, port: known }))
}

#[derive(Default)]
struct Policy {
    rules: String,
    /// Paths go in as values, so no character in one can end up as a rule.
    values: Vec<OsString>,
}

impl Policy {
    fn path(&mut self, path: &Path) -> String {
        let name = format!("PATH_{}", self.values.len());
        let mut value = format!("-D{name}=").into_bytes();
        value.extend_from_slice(path.as_os_str().as_bytes());
        self.values.push(OsString::from_vec(value));
        format!("(param \"{name}\")")
    }

    /// `mounting`: where the system mounts another computer as soon as somebody looks up its name.
    fn folders(&mut self, plan: &Plan, homes: &BTreeSet<PathBuf>, mounting: &[PathBuf]) {
        let mut hidden = Vec::new();
        for (path, rule) in &plan.rules {
            if *rule == Rule::Hidden {
                if mounting.contains(path) {
                    self.look_up(false, &[], path);
                }
                hidden.push(path.as_path());
                continue;
            }
            // Before what lies inside.
            self.hide(&std::mem::take(&mut hidden), homes);
            // From a hidden folder down to here each one can be looked at, and not read: `mkdir -p`
            // and `realpath` ask all of them.
            let way = path.ancestors().skip(1).take_while(|folder| plan.rule(folder) == Some(Rule::Hidden));
            for folder in way {
                let folder = self.path(folder);
                let _ = writeln!(self.rules, "(allow file-read-metadata (literal {folder}))");
            }
            if mounting.iter().any(|folder| path.starts_with(folder)) {
                let way: Vec<&Path> = path.ancestors().skip(1).collect();
                self.look_up(true, &way, path);
            }
            let name = self.path(path);
            let _ = match rule {
                // Reading is opened again, in case this lies in a hidden folder. The folder itself
                // stays where it is, or something else could be put in its place for the next
                // command. Moving it counts as removing its name.
                Rule::Writable | Rule::Pinned => writeln!(
                    self.rules,
                    "(allow file-read* file-write* (subpath {name}))\n\
                     (deny file-write-unlink (require-all (literal {name}) (vnode-type DIRECTORY)))"
                ),
                Rule::ReadOnly | Rule::Hidden => writeln!(
                    self.rules,
                    "(allow file-read* (subpath {name}))\n(deny file-write* (subpath {name}))"
                ),
            };
        }
        self.hide(&hidden, homes);
        for (path, _) in &plan.missing {
            let _ = writeln!(self.rules, "(deny file-write* (regex #\"^{}(/|$)\"))", spelled_any_way(path));
        }
        for folder in &plan.around {
            let name = self.path(folder);
            let _ = writeln!(
                self.rules,
                "(allow file-write-create (require-all (literal {name}) (vnode-type DIRECTORY)))"
            );
        }
        for (path, _) in &plan.opened {
            let name = self.path(path);
            let _ = writeln!(self.rules, "(allow file-write* (subpath {name}))");
        }
    }

    /// Whether a name below this folder may be looked up. The other rules only count when that is done, and by then the
    /// system has been at the other computer. A macOS that doesn't know the word leaves the rule out.
    fn look_up(&mut self, may: bool, way: &[&Path], path: &Path) {
        let (what, below) = if may { ("allow", "(/|$)") } else { ("deny", "/") };
        let way: String = way.iter().map(|folder| format!(" (literal {})", self.path(folder))).collect();
        let path = exactly(&path.to_string_lossy());
        let _ = writeln!(
            self.rules,
            "(when (defined? 'file-test-existence) ({what} file-test-existence{way} (regex #\"^{path}{below}\")))"
        );
    }

    /// A hundred paths in a few patterns take a tenth of the time of a hundred rules.
    fn hide(&mut self, paths: &[&Path], homes: &BTreeSet<PathBuf>) {
        let all = |paths: &[&Path], end: &str| -> String {
            let patterns = patterns::of(paths, homes).into_iter();
            patterns.map(|pattern| format!(" (regex #\"^{pattern}{end}\")")).collect()
        };
        if !paths.is_empty() {
            let _ = writeln!(self.rules, "(deny file-read* file-write*{})", all(paths, "(/|$)"));
        }
        // That one is there may be seen, or `ls` in the folder above fails. Most of them aren't there, and then the
        // system says so before it comes to a rule.
        let there: Vec<&Path> =
            paths.iter().copied().filter(|path| path.symlink_metadata().is_ok()).collect();
        if !there.is_empty() {
            let _ = writeln!(self.rules, "(allow file-read-metadata{})", all(&there, "$"));
        }
    }

    /// Any program that listens on a Unix socket somewhere else belongs to the computer outside.
    fn sockets(&mut self, confined: &Confined<'_>) {
        let own = self.path(&confined.temporary.own);
        let _ = writeln!(
            self.rules,
            "(allow network-bind (local unix-socket (subpath {own})))\n\
             (allow network-outbound (remote unix-socket (subpath {own})))"
        );
        for socket in confined.sockets {
            let name = self.path(socket);
            let _ = writeln!(self.rules, "(allow network-outbound (remote unix-socket (literal {name})))");
        }
    }

    /// Nor may a command take one of them, or none would be left one day.
    fn doors(&mut self) {
        for (what, side) in [("network-outbound", "remote ip \"localhost"), ("network-bind", "local ip \"*")]
        {
            let _ = write!(self.rules, "(deny {what}");
            for port in DOORS {
                let _ = write!(self.rules, " ({side}:{port}\")");
            }
            self.rules.push_str(")\n");
        }
    }

    /// Without a network of its own a command would reach every server on this computer:
    /// databases, a proxy, other people's tests. Those that listen now are closed to it.
    fn servers(&mut self, groups: &Groups) -> Result<(), String> {
        let groups = groups.get().clone();
        let ports = servers::ports_of_others(&groups)
            .map_err(|error| format!("the servers on this computer can't be listed: {error}"))?;
        let Some(ports) = ports else {
            self.rules.push_str("(deny network-outbound (remote ip \"localhost:*\"))\n");
            return Ok(());
        };
        for (kind, ports) in [("tcp", ports.tcp), ("udp", ports.udp)] {
            if ports.is_empty() {
                continue;
            }
            self.rules.push_str("(deny network-outbound");
            for port in ports {
                let _ = write!(self.rules, " (remote {kind} \"localhost:{port}\")");
            }
            self.rules.push_str(")\n");
        }
        Ok(())
    }
}

/// A pattern for the path however its last part is written. A disk that ignores case takes
/// `.Claude` for `.claude`, and two letters outside ASCII for `k` and `s`.
fn spelled_any_way(path: &Path) -> String {
    let mut pattern = exactly(&path.parent().unwrap_or(path).to_string_lossy());
    if !pattern.ends_with('/') {
        pattern.push('/');
    }
    for letter in path.file_name().unwrap_or_default().to_string_lossy().chars() {
        match letter.to_ascii_lowercase() {
            'k' => pattern.push_str("([kK]|\u{212a})"),
            's' => pattern.push_str("([sS]|\u{17f})"),
            small @ 'a'..='z' => {
                let _ = write!(pattern, "[{small}{}]", small.to_ascii_uppercase());
            }
            _ => itself(&mut pattern, letter),
        }
    }
    pattern
}

pub fn explain(said: &str) -> String {
    let said = said.trim().trim_start_matches("sandbox-exec: ");
    if said.contains("sandbox_apply") {
        return "Blink Code itself runs in a sandbox, and macOS allows no second one inside".into();
    }
    if said.is_empty() {
        "sandbox-exec ended without a word".into()
    } else {
        format!("sandbox-exec says: {said}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::private::private_places;

    #[test]
    fn a_path_in_a_pattern_is_only_itself() {
        assert_eq!(spelled_any_way(Path::new("/a.b/c (d)/.mcp")), "/a[.]b/c [(]d[)]/[.][mM][cC][pP]");
        assert_eq!(exactly("/q\"\\ü|/$x"), "/q..ü[|]/[$]x");
    }

    /// Every place of ours and three near each, as real files in two home folders: exactly the places are closed, and
    /// what lies in them.
    #[test]
    fn exactly_the_hidden_places_are_closed() {
        let top = tempfile::tempdir().unwrap();
        let top = top.path().canonicalize().unwrap();
        let homes: BTreeSet<PathBuf> = ["me", "me too (2)"].iter().map(|name| top.join(name)).collect();
        let own = crate::private::homes().into_iter().next().unwrap();
        let mut names: BTreeSet<PathBuf> = private_places()
            .iter()
            .filter_map(|place| Some(place.strip_prefix(&own).ok()?.to_owned()))
            .collect();
        names.extend(["q\"x", "[a]^.b", "gr\u{fc}n", "a b/c"].map(PathBuf::from));
        assert!(names.len() > 150, "{}", names.len());
        let mut hidden = Vec::new();
        for (index, name) in homes
            .iter()
            .flat_map(|home| names.iter().enumerate().map(move |(at, name)| (at, home.join(name))))
        {
            // One of them lies in the first home only.
            if index > 0 || name.starts_with(top.join("me")) {
                hidden.push((name, Rule::Hidden));
            }
        }
        let is_hidden = |path: &Path| hidden.iter().any(|(place, _)| path.starts_with(place));
        let mut files = Vec::new();
        for home in &homes {
            for name in &names {
                let text = home.join(name).to_str().unwrap().to_owned();
                for path in [
                    text.clone(),
                    format!("{text}/in"),
                    format!("{text}x"),
                    format!("{text}.old"),
                    text[..text.len() - 1].into(),
                ] {
                    let path = PathBuf::from(path);
                    std::fs::create_dir_all(path.parent().unwrap()).ok();
                    if std::fs::write(&path, "open\n").is_ok() {
                        files.push(path);
                    }
                }
            }
        }
        let mut policy = Policy::default();
        let mut plan = Plan { rules: hidden.clone(), ..Plan::default() };
        plan.rules.sort();
        policy.folders(&plan, &homes, &[]);
        let done = std::process::Command::new(SANDBOX_EXEC)
            .args(["-p".into(), format!("(version 1)\n(allow default)\n{}", policy.rules)])
            .args(policy.values)
            .args([
                "/bin/bash",
                "-c",
                r#"for f in "$@"; do { read -r x < "$f"; } 2>/dev/null && printf '%s\0' "$f"; done"#,
                "-",
            ])
            .args(&files)
            .output()
            .unwrap();
        let open: BTreeSet<PathBuf> =
            String::from_utf8(done.stdout).unwrap().split_terminator('\0').map(PathBuf::from).collect();
        let wanted: BTreeSet<PathBuf> = files.iter().filter(|path| !is_hidden(path)).cloned().collect();
        assert!(
            wanted.len() > 300 && files.len() > wanted.len() + 300,
            "{} of {}",
            wanted.len(),
            files.len()
        );
        assert_eq!(open, wanted, "{}", String::from_utf8_lossy(&done.stderr));
    }
}
