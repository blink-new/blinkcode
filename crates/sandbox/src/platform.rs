use std::{
    path::{Path, PathBuf},
    process::ExitStatus,
};

use blinkcode_api::Confinement;

use crate::{Grant, capabilities::SandboxCapabilities};

pub(crate) fn command_argv(
    shell: &Path,
    command: &str,
    cwd: &Path,
    confinement: &Confinement,
    grants: &[Grant],
    capabilities: &SandboxCapabilities,
) -> Result<CommandSpec, String> {
    match confinement {
        Confinement::None => Ok(CommandSpec::plain(shell, command, cwd)),
        Confinement::Sandbox { writable, unreadable, network } => {
            if !capabilities.can_confine {
                return Err(capabilities.refusal());
            }
            #[cfg(target_os = "macos")]
            {
                crate::seatbelt::command(shell, command, cwd, writable, unreadable, *network, grants)
            }
            #[cfg(target_os = "linux")]
            {
                crate::linux::command(
                    shell,
                    command,
                    cwd,
                    writable,
                    unreadable,
                    *network,
                    grants,
                    capabilities,
                )
            }
            #[cfg(target_os = "windows")]
            {
                let _ = (shell, command, cwd, writable, unreadable, network, grants);
                Err(capabilities.refusal())
            }
            #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
            {
                let _ = (shell, command, cwd, writable, unreadable, network, grants);
                Err(capabilities.refusal())
            }
        }
    }
}

#[derive(Debug)]
pub(crate) struct CommandSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub sandboxed: bool,
    #[cfg(target_os = "linux")]
    pub seccomp: Option<std::fs::File>,
}

impl CommandSpec {
    fn plain(shell: &Path, command: &str, cwd: &Path) -> Self {
        #[cfg(target_os = "windows")]
        let args = vec!["/D".into(), "/S".into(), "/C".into(), command.into()];
        #[cfg(not(target_os = "windows"))]
        let args = vec!["-c".into(), command.into()];
        Self {
            program: shell.to_owned(),
            args,
            cwd: cwd.to_owned(),
            sandboxed: false,
            #[cfg(target_os = "linux")]
            seccomp: None,
        }
    }
}

pub(crate) fn exit_code(status: ExitStatus) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(1))
    }
    #[cfg(not(unix))]
    {
        status.code().unwrap_or(1)
    }
}
