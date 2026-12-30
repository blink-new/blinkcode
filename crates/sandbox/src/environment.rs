use std::{
    env,
    path::{Path, PathBuf},
};

/// Select a predictable POSIX shell. A user's fish, nushell or command shell is never used to
/// interpret the command sent by the engine.
pub fn shell_path() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(path) = git_bash_path() {
            return path;
        }
        return PathBuf::from(r"C:\Windows\System32\cmd.exe");
    }
    #[cfg(not(target_os = "windows"))]
    {
        ["/bin/bash", "/usr/bin/bash", "/bin/zsh", "/usr/bin/zsh", "/bin/sh", "/usr/bin/sh"]
            .into_iter()
            .map(PathBuf::from)
            .find(|path| path.is_file())
            .unwrap_or_else(default_shell)
    }
}

#[cfg(target_os = "windows")]
fn git_bash_path() -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    for directory in env::split_paths(&path) {
        let git = directory.join("git.exe");
        let bash = directory.join("bash.exe");
        if git.is_file() && bash.is_file() && !bash.starts_with(r"C:\Windows\System32") {
            return Some(bash);
        }
    }
    None
}

fn default_shell() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        return env::var_os("COMSPEC")
            .map(PathBuf::from)
            .filter(|path| path.is_file())
            .unwrap_or_else(|| PathBuf::from("C:\\Windows\\System32\\cmd.exe"));
    }
    #[cfg(not(target_os = "windows"))]
    PathBuf::from("/bin/sh")
}

/// Return the small set of ambient values useful to a shell.  Credentials and Blink's own
/// settings are deliberately excluded even when the caller's process has them.
pub fn clean_environment(
    cwd: &Path,
    additions: &[(String, String)],
    terminal: bool,
) -> Vec<(String, String)> {
    let mut result = env::vars().filter(|(name, _)| safe_environment_name(name)).collect::<Vec<_>>();
    if !result.iter().any(|(name, _)| name == "PATH") {
        result.push(("PATH".into(), default_path()));
    }
    if terminal && !result.iter().any(|(name, _)| name == "TERM") {
        result.push(("TERM".into(), "xterm-256color".into()));
    }
    result.push(("PWD".into(), cwd.to_string_lossy().into_owned()));
    for (name, value) in additions {
        if safe_environment_name(name) {
            result.retain(|(existing, _)| existing != name);
            result.push((name.clone(), value.clone()));
        }
    }
    result
}

fn default_path() -> String {
    #[cfg(target_os = "windows")]
    {
        "C:\\Windows\\System32;C:\\Windows".into()
    }
    #[cfg(not(target_os = "windows"))]
    {
        "/usr/local/bin:/usr/bin:/bin".into()
    }
}

fn safe_environment_name(name: &str) -> bool {
    if name.is_empty() || name.bytes().any(|byte| byte == 0 || byte == b'=') {
        return false;
    }
    let upper = name.to_ascii_uppercase();
    if upper == "BASH_ENV"
        || upper == "ENV"
        || upper == "ZDOTDIR"
        || upper == "SSH_AUTH_SOCK"
        || upper == "SSH_AGENT_PID"
        || upper == "GPG_AGENT_INFO"
        || upper.ends_with("_SOCK")
        || upper == "LD_PRELOAD"
        || upper == "LD_LIBRARY_PATH"
        || upper == "DYLD_INSERT_LIBRARIES"
        || upper == "DYLD_LIBRARY_PATH"
        || upper == "PYTHONPATH"
        || upper == "PYTHONHOME"
        || upper == "RUBYOPT"
        || upper == "PERL5OPT"
        || upper == "NODE_OPTIONS"
        || upper.starts_with("BLINK")
        || upper.starts_with("AWS_")
        || upper.starts_with("GOOGLE_")
        || upper.starts_with("AZURE_")
        || upper.starts_with("GCP_")
    {
        return false;
    }
    if upper.contains("TOKEN")
        || upper.contains("SECRET")
        || upper.contains("PASSWORD")
        || upper.contains("PRIVATE")
        || upper.ends_with("_KEY")
        || upper == "KEY"
        || upper == "CREDENTIALS"
    {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SAFE-080: user supplied environment names that look like credentials never reach a child.
    #[test]
    fn clean_environment_drops_credential_names() {
        let env = clean_environment(
            Path::new("/tmp/project"),
            &[("API_TOKEN".into(), "secret".into()), ("FEATURE_FLAG".into(), "on".into())],
            false,
        );
        assert!(!env.iter().any(|(name, _)| name == "API_TOKEN"));
        assert!(env.iter().any(|(name, value)| name == "FEATURE_FLAG" && value == "on"));
    }

    /// SAFE-162: inherited proxy variables are retained for unconfined commands and replaced by
    /// the command proxy when a sandbox opts into network access.
    #[test]
    fn clean_environment_keeps_build_environment() {
        let env = clean_environment(
            Path::new("/tmp/project"),
            &[("CARGO_HOME".into(), "/cache/cargo".into()), ("HTTP_PROXY".into(), "http://proxy".into())],
            false,
        );
        assert!(env.iter().any(|(name, value)| name == "CARGO_HOME" && value == "/cache/cargo"));
        assert!(env.iter().any(|(name, value)| name == "HTTP_PROXY" && value == "http://proxy"));
    }
}
