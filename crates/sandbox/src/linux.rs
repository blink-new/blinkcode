#![cfg(target_os = "linux")]

use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    os::unix::{
        fs::PermissionsExt,
        io::{AsRawFd, RawFd},
    },
    path::{Path, PathBuf},
};

use crate::{Grant, capabilities::SandboxCapabilities, platform::CommandSpec};

#[allow(clippy::too_many_arguments)]
pub(crate) fn command(
    shell: &Path,
    command: &str,
    cwd: &Path,
    writable: &[PathBuf],
    unreadable: &[PathBuf],
    network: bool,
    grants: &[Grant],
    capabilities: &SandboxCapabilities,
) -> Result<CommandSpec, String> {
    if !network
        && grants.iter().any(|grant| matches!(grant, Grant::Docker))
        && !Path::new("/var/run/docker.sock").exists()
    {
        return Err("the docker grant was requested but /var/run/docker.sock is absent".into());
    }
    let bwrap = capabilities.helper.clone().ok_or_else(|| capabilities.refusal())?;
    if writable.iter().any(|path| !path.exists()) {
        return Err("every writable sandbox folder must already exist".into());
    }
    let mut args = vec![
        "--die-with-parent".into(),
        "--new-session".into(),
        "--unshare-user".into(),
        "--unshare-pid".into(),
        "--unshare-uts".into(),
        "--unshare-ipc".into(),
        "--disable-userns".into(),
        "--assert-userns-disabled".into(),
        "--cap-drop".into(),
        "ALL".into(),
        "--proc".into(),
        "/proc".into(),
        "--dev".into(),
        "/dev".into(),
        "--ro-bind".into(),
        "/".into(),
        "/".into(),
        "--tmpfs".into(),
        "/tmp".into(),
    ];
    if !network {
        args.push("--unshare-net".into());
    }
    for path in writable {
        let path = path.to_string_lossy().into_owned();
        args.extend(["--bind".into(), path.clone(), path]);
    }
    for path in unreadable.iter().chain(protected_paths(cwd, writable, grants).iter()) {
        if path.is_dir() {
            args.extend(["--tmpfs".into(), path.to_string_lossy().into_owned()]);
        } else if path.exists() {
            args.extend(["--ro-bind".into(), "/dev/null".into(), path.to_string_lossy().into_owned()]);
        }
    }
    // A Docker socket is a host control plane.  It is replaced with /dev/null unless the
    // explicitly configured grant is present.
    let docker_socket = Path::new("/var/run/docker.sock");
    if docker_socket.exists() && !grants.contains(&Grant::Docker) {
        args.extend(["--ro-bind".into(), "/dev/null".into(), docker_socket.to_string_lossy().into_owned()]);
    } else if docker_socket.exists() && grants.contains(&Grant::Docker) {
        args.extend([
            "--bind".into(),
            docker_socket.to_string_lossy().into_owned(),
            docker_socket.to_string_lossy().into_owned(),
        ]);
    }
    if grants.contains(&Grant::Gpu) {
        args.extend(["--dev-bind".into(), "/dev".into(), "/dev".into()]);
    }
    let seccomp =
        seccomp_profile(network).map_err(|error| format!("could not create seccomp filter: {error}"))?;
    let seccomp_fd = seccomp.as_raw_fd().to_string();
    args.extend(["--seccomp".into(), seccomp_fd]);
    args.extend([
        "--chdir".into(),
        cwd.to_string_lossy().into_owned(),
        "--".into(),
        shell.to_string_lossy().into_owned(),
        "-c".into(),
        command.into(),
    ]);
    Ok(CommandSpec { program: bwrap, args, cwd: cwd.to_owned(), sandboxed: true, seccomp: Some(seccomp) })
}

fn seccomp_profile(network: bool) -> std::io::Result<File> {
    // bubblewrap consumes the raw sock_filter array from this descriptor. The filter is
    // deny-list based so unknown syscalls keep working on new kernels.
    let mut path = std::env::temp_dir();
    path.push(format!(
        "blinkcode-seccomp-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()
    ));
    let mut file = OpenOptions::new().create_new(true).read(true).write(true).open(&path)?;
    let _ = fs::remove_file(&path);
    let mut filters = Vec::new();
    filters.push(SockFilter::load_syscall());
    for syscall in denied_syscalls(network) {
        filters.push(SockFilter::jump_eq(syscall));
        filters.push(SockFilter::errno(libc::EPERM as u32));
    }
    filters.push(SockFilter::allow());
    for filter in filters {
        file.write_all(&filter.bytes())?;
    }
    file.flush()?;
    set_inheritable(file.as_raw_fd())?;
    Ok(file)
}

#[derive(Clone, Copy)]
struct SockFilter {
    code: u16,
    jt: u8,
    jf: u8,
    k: u32,
}
impl SockFilter {
    fn load_syscall() -> Self {
        Self { code: 0x20, jt: 0, jf: 0, k: 0 }
    }
    fn jump_eq(syscall: u32) -> Self {
        Self { code: 0x15, jt: 0, jf: 1, k: syscall }
    }
    fn errno(errno: u32) -> Self {
        Self { code: 0x06, jt: 0, jf: 0, k: 0x0005_0000 | errno }
    }
    fn allow() -> Self {
        Self { code: 0x06, jt: 0, jf: 0, k: 0x7fff_0000 }
    }
    fn bytes(self) -> [u8; 8] {
        let mut bytes = [0; 8];
        bytes[..2].copy_from_slice(&self.code.to_ne_bytes());
        bytes[2] = self.jt;
        bytes[3] = self.jf;
        bytes[4..].copy_from_slice(&self.k.to_ne_bytes());
        bytes
    }
}

#[cfg(target_arch = "x86_64")]
fn denied_syscalls(network: bool) -> Vec<u32> {
    let mut syscalls = vec![101, 250, 165, 166, 155, 272, 308, 425, 426, 427, 435, 442];
    if !network {
        // connect is the common escape to TCP, Unix and abstract sockets. Network-enabled
        // commands are forced through the short-lived proxy by their environment.
        syscalls.push(42);
    }
    syscalls
}
#[cfg(target_arch = "aarch64")]
fn denied_syscalls(network: bool) -> Vec<u32> {
    let mut syscalls = vec![117, 219, 40, 39, 41, 97, 268, 425, 426, 427, 435, 442];
    if !network {
        syscalls.push(203);
    }
    syscalls
}
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
fn denied_syscalls(_network: bool) -> Vec<u32> {
    Vec::new()
}

fn set_inheritable(fd: RawFd) -> std::io::Result<()> {
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
    if flags == -1 {
        return Err(std::io::Error::last_os_error());
    }
    if unsafe { libc::fcntl(fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC) } == -1 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

fn protected_paths(cwd: &Path, writable: &[PathBuf], grants: &[Grant]) -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/home"));
    let mut paths = vec![
        home.join(".config/blink"),
        home.join(".local/share/blinkcode"),
        home.join(".aws"),
        home.join(".netrc"),
        home.join(".npmrc"),
        home.join(".gnupg"),
        home.join(".kube"),
        home.join(".config/gh"),
        home.join(".config/gcloud"),
        home.join(".config/google-chrome"),
        home.join(".config/chromium"),
        home.join(".config/BraveSoftware"),
        home.join(".mozilla"),
        PathBuf::from("/var/run/docker.sock"),
    ];
    if !grants.contains(&Grant::KeychainGit) {
        paths.extend([home.join(".ssh"), home.join(".local/share/keyrings"), home.join(".password-store")]);
    }
    for root in writable {
        paths.extend([
            root.join(".git/config"),
            root.join(".git/hooks"),
            root.join(".blinkcode/settings.json"),
            root.join(".blinkcode/settings.local.json"),
        ]);
    }
    paths.push(cwd.join(".git/config"));
    paths
}

#[allow(dead_code)]
fn _mode(path: &Path) -> Option<u32> {
    fs::metadata(path).ok().map(|metadata| metadata.permissions().mode())
}
