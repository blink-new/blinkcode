use std::{
    env,
    path::{Path, PathBuf},
};

/// Select the person's shell without trusting it as an environment variable inside the child.
pub fn shell_path() -> PathBuf {
    let candidate = env::var_os("SHELL").map(PathBuf::from);
    candidate.filter(|path| path.is_absolute() && path.is_file()).unwrap_or_else(default_shell)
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
    let mut result = Vec::new();
    let inherited = ["PATH", "HOME", "USER", "LOGNAME", "LANG", "TERM", "COLORTERM", "TMPDIR"];
    for name in inherited {
        if let Some(value) = env::var_os(name)
            && let Some(value) = value.to_str()
        {
            result.push((name.to_owned(), value.to_owned()));
        }
    }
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
    if upper.starts_with("BLINK")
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
}
