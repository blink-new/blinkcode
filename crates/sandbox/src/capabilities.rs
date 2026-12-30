use std::{env, fs, path::PathBuf, time::Duration};

#[cfg(target_os = "linux")]
use std::{
    path::Path,
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
};

#[cfg(target_os = "linux")]
static SECCOMP_PROBE_ID: AtomicU64 = AtomicU64::new(1);

/// What the current host can enforce for a sandboxed command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxCapabilities {
    pub can_confine: bool,
    pub platform: &'static str,
    pub reason: Option<String>,
    pub helper: Option<PathBuf>,
    pub user_namespaces: bool,
    pub seccomp: bool,
}

impl SandboxCapabilities {
    pub fn refusal(&self) -> String {
        self.reason
            .clone()
            .unwrap_or_else(|| format!("{} cannot provide the requested command confinement", self.platform))
    }
}

pub fn detect_capabilities() -> SandboxCapabilities {
    #[cfg(target_os = "macos")]
    {
        let helper = PathBuf::from("/usr/bin/sandbox-exec");
        return if helper.is_file() {
            SandboxCapabilities {
                can_confine: true,
                platform: "macOS",
                reason: None,
                helper: Some(helper),
                user_namespaces: false,
                seccomp: false,
            }
        } else {
            SandboxCapabilities {
                can_confine: false,
                platform: "macOS",
                reason: Some(
                    "/usr/bin/sandbox-exec is not installed; refusing an unconfined fallback".into(),
                ),
                helper: None,
                user_namespaces: false,
                seccomp: false,
            }
        };
    }

    #[cfg(target_os = "linux")]
    {
        return linux_capabilities();
    }

    #[cfg(target_os = "windows")]
    {
        return SandboxCapabilities {
            can_confine: false,
            platform: "Windows",
            reason: Some("Windows job-object and restricted-token confinement is not available in this build; refusing an unconfined fallback".into()),
            helper: None,
            user_namespaces: false,
            seccomp: false,
        };
    }

    #[allow(unreachable_code)]
    SandboxCapabilities {
        can_confine: false,
        platform: env::consts::OS,
        reason: Some("this operating system has no command confinement implementation".into()),
        helper: None,
        user_namespaces: false,
        seccomp: false,
    }
}

#[cfg(target_os = "linux")]
fn linux_capabilities() -> SandboxCapabilities {
    let helper = ["/usr/bin/bwrap", "/bin/bwrap", "/usr/local/bin/bwrap"]
        .into_iter()
        .map(PathBuf::from)
        .find(|path| path.is_file());
    let user_namespaces = user_namespaces_available();
    let seccomp = helper.as_deref().is_some_and(seccomp_available);
    let in_docker = PathBuf::from("/.dockerenv").is_file()
        || fs::read_to_string("/proc/1/cgroup").is_ok_and(|value| {
            value.contains("docker") || value.contains("kubepods") || value.contains("containerd")
        });
    let privileged_container = in_docker && privileged_capabilities_present();
    let wsl1 = is_wsl1();

    let reason = if helper.is_none() {
        Some("bubblewrap (bwrap) is not installed; refusing an unconfined fallback".into())
    } else if wsl1 {
        Some("WSL1 does not provide the Linux namespace and seccomp boundary required by the sandbox".into())
    } else if !user_namespaces {
        Some("Linux user namespaces are disabled; enable them or use a kernel with user namespaces before running sandboxed commands".into())
    } else if !seccomp {
        Some("This host cannot confine commands because bubblewrap cannot install seccomp. In a Rig box, nested seccomp is refused, so a run there proves nothing about the sandbox.".into())
    } else if privileged_container {
        Some(
            "a privileged Docker container removes the host isolation boundary; refusing sandbox execution"
                .into(),
        )
    } else if in_docker && !container_sandbox_test_override() {
        Some(
            "inside Docker, sandbox capability is not trusted in this build; refusing an unconfined fallback"
                .into(),
        )
    } else {
        None
    };

    SandboxCapabilities {
        can_confine: reason.is_none(),
        platform: "Linux",
        reason,
        helper,
        user_namespaces,
        seccomp,
    }
}

#[cfg(test)]
fn container_sandbox_test_override() -> bool {
    env::var_os("BLINKCODE_ALLOW_CONTAINER_SANDBOX").is_some()
}

#[cfg(not(test))]
const fn container_sandbox_test_override() -> bool {
    false
}

#[cfg(target_os = "linux")]
fn user_namespaces_available() -> bool {
    if fs::read_to_string("/proc/sys/kernel/unprivileged_userns_clone")
        .ok()
        .is_some_and(|value| value.trim() == "0")
    {
        return false;
    }
    Command::new("/usr/bin/unshare")
        .args(["-Ur", "true"])
        .env_clear()
        .output()
        .is_ok_and(|output| output.status.success())
}

#[cfg(target_os = "linux")]
fn seccomp_available(helper: &Path) -> bool {
    use std::os::unix::{fs::OpenOptionsExt, io::AsRawFd};

    let path = env::temp_dir().join(format!(
        "blinkcode-seccomp-probe-{}-{}",
        std::process::id(),
        SECCOMP_PROBE_ID.fetch_add(1, Ordering::Relaxed)
    ));
    let Ok(mut file) = fs::OpenOptions::new().create_new(true).read(true).write(true).mode(0o600).open(&path)
    else {
        return false;
    };
    let mut bytes = Vec::with_capacity(8);
    bytes.extend_from_slice(&0x06_u16.to_ne_bytes());
    bytes.extend_from_slice(&[0, 0]);
    bytes.extend_from_slice(&0x7fff_0000_u32.to_ne_bytes());
    let result = std::io::Write::write_all(&mut file, &bytes).and_then(|_| {
        let flags = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETFD) };
        if flags == -1
            || unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETFD, flags & !libc::FD_CLOEXEC) } == -1
        {
            return Err(std::io::Error::last_os_error());
        }
        let fd = file.as_raw_fd().to_string();
        Command::new(helper)
            .args(["--unshare-user", "--ro-bind", "/", "/", "--seccomp", &fd, "--", "/usr/bin/true"])
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
    });
    let _ = fs::remove_file(path);
    result.is_ok_and(|status| status.success())
}

#[cfg(target_os = "linux")]
fn is_wsl1() -> bool {
    let release = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default().to_ascii_lowercase();
    let version = fs::read_to_string("/proc/version").unwrap_or_default().to_ascii_lowercase();
    (release.contains("microsoft") || version.contains("microsoft"))
        && !release.contains("microsoft-standard")
}

#[cfg(target_os = "linux")]
fn privileged_capabilities_present() -> bool {
    let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
    let Some(line) = status.lines().find(|line| line.starts_with("CapEff:")) else {
        return false;
    };
    let Some(value) = line.split_whitespace().nth(1).and_then(|value| u128::from_str_radix(value, 16).ok())
    else {
        return false;
    };
    let last_cap = fs::read_to_string("/proc/sys/kernel/cap_last_cap")
        .ok()
        .and_then(|value| value.trim().parse::<u32>().ok())
        .unwrap_or(63);
    let required = if last_cap >= 127 { u128::MAX } else { (1_u128 << (last_cap + 1)) - 1 };
    value & required == required
}

#[allow(dead_code)]
fn _capability_probe_timeout() -> Duration {
    Duration::from_secs(1)
}
