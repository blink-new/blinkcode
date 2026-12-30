use std::{env, fs, path::PathBuf, process::Command, time::Duration};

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
    let seccomp = seccomp_available();
    let in_docker = PathBuf::from("/.dockerenv").is_file()
        || fs::read_to_string("/proc/1/cgroup").is_ok_and(|value| {
            value.contains("docker") || value.contains("kubepods") || value.contains("containerd")
        });

    let reason = if helper.is_none() {
        Some("bubblewrap (bwrap) is not installed; refusing an unconfined fallback".into())
    } else if !user_namespaces {
        Some("Linux user namespaces are disabled; enable them or use a kernel with user namespaces before running sandboxed commands".into())
    } else if !seccomp {
        Some("this Linux kernel does not expose seccomp filtering; refusing an unsafe fallback".into())
    } else if in_docker && env::var_os("BLINKCODE_ALLOW_CONTAINER_SANDBOX").is_none() {
        Some(
            "inside Docker, sandbox capability is not trusted without BLINKCODE_ALLOW_CONTAINER_SANDBOX=1"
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
fn seccomp_available() -> bool {
    // PR_GET_SECCOMP returns 0, 1 or 2 on kernels that implement the interface.
    // The bwrap invocation also installs a filter, so this check only rejects old kernels.
    let output = Command::new("/usr/bin/prctl").args(["--get-no-new-privs"]).env_clear().output();
    output.is_err()
        || output.is_ok_and(|value| !value.status.success())
        || PathBuf::from("/proc/sys/kernel/seccomp/actions_avail").is_file()
}

#[allow(dead_code)]
fn _capability_probe_timeout() -> Duration {
    Duration::from_secs(1)
}
