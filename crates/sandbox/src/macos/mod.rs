//! macOS: Seatbelt, the sandbox of the system, through `sandbox-exec`.

mod servers;

use std::{
    collections::BTreeSet,
    ffi::OsString,
    fmt::Write,
    io,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use tokio::net::TcpListener;

use crate::{
    Grant,
    plan::{Plan, Rule, Wanted, real},
    proxy::{Policy as Hosts, Proxy},
    runner::Confined,
    spawn::{Launch, STATUS, entrance},
};

/// Never looked up in the search path. If this one is not the system's, nothing is.
const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";
const POLICY: &str = include_str!("policy.sbpl");
const DOCKER: &str = "/var/run/docker.sock";

/// What the commands of a session share.
#[derive(Debug, Default)]
pub struct Session {
    groups: Groups,
    proxy: tokio::sync::OnceCell<(u16, Proxy)>,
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
    async fn proxy(&self, policy: &Hosts) -> Result<u16, String> {
        let start = async || {
            let listener = TcpListener::bind("127.0.0.1:0").await?;
            let port = listener.local_addr()?.port();
            Ok::<_, io::Error>((port, Proxy::start(listener, policy.clone())))
        };
        let started = self.proxy.get_or_try_init(start).await;
        started.map(|(port, _)| *port).map_err(|error| format!("there is no way to the network: {error}"))
    }
}

pub struct Setup {
    groups: Groups,
}

/// Seatbelt holds for a process and all it starts, for good. There is nothing to watch.
pub struct Walls {
    groups: Groups,
    group: i32,
}

impl Setup {
    pub async fn enter(&mut self, first: Option<i32>) -> io::Result<Option<Walls>> {
        Ok(first.map(|group| {
            self.groups.get().insert(group);
            Walls { groups: self.groups.clone(), group }
        }))
    }
}

impl Walls {
    pub fn group(&self) -> Option<i32> {
        Some(self.group)
    }

    pub fn is_alive(&self) -> Option<bool> {
        None
    }

    pub fn kill(&self) {}
}

impl Drop for Walls {
    fn drop(&mut self) {
        self.groups.get().remove(&self.group);
    }
}

pub async fn launch(confined: &mut Confined<'_>) -> Result<(Launch, Setup), String> {
    if confined.grants.contains(&Grant::Gpu) {
        return Err(
            "the grant for the graphics card works only on Linux so far. Take it out of the settings".into(),
        );
    }
    let plan = Plan::new(&Wanted {
        cwd: confined.cwd,
        writable: confined.writable,
        hidden: confined.hidden,
        ours: confined.ours,
        home: confined.home.as_deref(),
        is_placeholder: &|_| false,
    })?;
    let mut policy = Policy::default();
    policy.folders(&plan);
    policy.sockets(confined);
    if let Some(terminal) = confined.terminal {
        let name = crate::spawn::name_of_terminal(terminal).map_err(|error| error.to_string())?;
        let name = policy.path(&name);
        let _ =
            writeln!(policy.rules, "(allow file-write* file-ioctl (literal {name}) (literal \"/dev/tty\"))");
    }
    policy.servers(&confined.session.groups)?;
    if let Some(hosts) = confined.network {
        // The one port of ours that is open again.
        let port = confined.session.proxy(hosts).await?;
        let _ = writeln!(policy.rules, "(allow network-outbound (remote tcp \"localhost:{port}\"))");
        confined.reach_through(port);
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
    };
    Ok((launch, Setup { groups: confined.session.groups.clone() }))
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

    fn folders(&mut self, plan: &Plan) {
        for (path, rule) in &plan.rules {
            let name = self.path(path);
            let _ = match rule {
                // Reading is opened again, in case this lies in a hidden folder.
                Rule::Writable => writeln!(self.rules, "(allow file-read* file-write* (subpath {name}))"),
                // Moving a folder counts as removing its name.
                Rule::Pinned => writeln!(
                    self.rules,
                    "(allow file-read* file-write* (subpath {name}))\n(deny file-write-unlink (literal {name}))"
                ),
                Rule::ReadOnly => writeln!(self.rules, "(deny file-write* (subpath {name}))"),
                // That it is there may be seen, or `ls` in the folder above fails.
                Rule::Hidden => writeln!(
                    self.rules,
                    "(deny file-read* file-write* (subpath {name}))\n(allow file-read-metadata (literal {name}))"
                ),
            };
        }
        for path in &plan.missing {
            let _ = writeln!(self.rules, "(deny file-write* (regex #\"{}\"))", spelled_any_way(path));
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
        let mut open = Vec::new();
        if confined.grants.contains(&Grant::Docker) {
            open.push(PathBuf::from(DOCKER));
        }
        if confined.grants.contains(&Grant::KeychainGit) {
            open.extend(std::env::var_os("SSH_AUTH_SOCK").map(PathBuf::from));
            open.extend(confined.home.as_ref().map(|home| home.join(".gnupg")));
        }
        for socket in open {
            let name = self.path(&real(&socket));
            let _ = writeln!(self.rules, "(allow network-outbound (remote unix-socket (subpath {name})))");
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

/// A pattern for the path and all below it, however its last part is written. A disk that
/// ignores case takes `.Claude` for `.claude`, and two letters outside ASCII for `k` and `s`.
fn spelled_any_way(path: &Path) -> String {
    let mut pattern = String::from("^");
    let last = path.file_name().unwrap_or_default().len();
    let bytes = path.as_os_str().as_bytes();
    let (before, name) = bytes.split_at(bytes.len() - last);
    before.iter().for_each(|byte| exactly(&mut pattern, *byte));
    for byte in name {
        match byte.to_ascii_lowercase() {
            b'k' => pattern.push_str("([kK]|\u{212a})"),
            b's' => pattern.push_str("([sS]|\u{17f})"),
            letter @ b'a'..=b'z' => {
                let _ = write!(pattern, "[{}{}]", letter as char, letter.to_ascii_uppercase() as char);
            }
            _ => exactly(&mut pattern, *byte),
        }
    }
    pattern.push_str("(/|$)");
    pattern
}

/// Any byte that could mean something in a pattern, or end it, stands for itself.
fn exactly(pattern: &mut String, byte: u8) {
    match byte {
        b'/' | b'-' | b'_' | b' ' | b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z' => pattern.push(byte as char),
        // One letter in brackets is only itself.
        b'!'..=b'~' if !matches!(byte, b'"' | b'\\' | b'^' | b']' | b'[') => {
            let _ = write!(pattern, "[{}]", byte as char);
        }
        // Too odd for a pattern. Any letter at this place is refused with it.
        _ => pattern.push('.'),
    }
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

    #[test]
    fn a_path_in_a_pattern_is_only_itself() {
        assert_eq!(spelled_any_way(Path::new("/a.b/c (d)/.mcp")), "^/a[.]b/c [(]d[)]/[.][mM][cC][pP](/|$)");
        assert_eq!(spelled_any_way(Path::new("/q\"\\é/.a")), "^/q..../[.][aA](/|$)");
    }
}
