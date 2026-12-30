#![cfg(target_os = "macos")]

use std::path::{Path, PathBuf};

use crate::{Grant, platform::CommandSpec};

pub(crate) fn command(
    shell: &Path,
    command: &str,
    cwd: &Path,
    writable: &[PathBuf],
    unreadable: &[PathBuf],
    network: bool,
    grants: &[Grant],
) -> Result<CommandSpec, String> {
    let profile = profile(cwd, writable, unreadable, network, grants);
    let mut args =
        vec!["-p".into(), profile, shell.to_string_lossy().into_owned(), "-c".into(), command.into()];
    // sandbox-exec takes the profile before the executable and does not accept an inherited
    // shell path as a separate option.  Keeping the arguments as strings avoids shell parsing.
    let _ = &mut args;
    Ok(CommandSpec {
        program: PathBuf::from("/usr/bin/sandbox-exec"),
        args,
        cwd: cwd.to_owned(),
        sandboxed: true,
    })
}

fn profile(
    cwd: &Path,
    writable: &[PathBuf],
    unreadable: &[PathBuf],
    network: bool,
    grants: &[Grant],
) -> String {
    let mut rules = vec![
        "(version 1)".into(),
        "(deny default)".into(),
        "(allow process-exec)".into(),
        "(allow process-fork)".into(),
        "(allow signal (target self))".into(),
        "(allow sysctl-read)".into(),
        "(allow mach-lookup)".into(),
        format!("(allow file-read* (subpath \"{}\"))", escape(cwd)),
        "(allow file-read* (subpath \"/usr\"))".into(),
        "(allow file-read* (subpath \"/bin\"))".into(),
        "(allow file-read* (subpath \"/sbin\"))".into(),
        "(allow file-read* (subpath \"/System\"))".into(),
        "(allow file-read* (subpath \"/Library\"))".into(),
        "(allow file-read* (subpath \"/private/tmp\"))".into(),
        "(allow file-write* (subpath \"/private/tmp\"))".into(),
    ];
    for path in writable {
        rules.push(format!("(allow file-write* (subpath \"{}\"))", escape(path)));
    }
    let protected = protected_paths(unreadable, writable, grants);
    for path in protected {
        rules.push(format!("(deny file-read* (subpath \"{}\"))", escape(&path)));
    }
    for path in protected_paths(&[], writable, grants) {
        rules.push(format!("(deny file-write* (subpath \"{}\"))", escape(&path)));
    }
    if grants.contains(&Grant::Docker) {
        rules.push("(allow file-read* file-write* (literal \"/var/run/docker.sock\"))".into());
    }
    if grants.contains(&Grant::KeychainGit) {
        rules.retain(|rule| !rule.contains("/Library/Keychains"));
    }
    if grants.contains(&Grant::Gpu) {
        rules.push("(allow device-read* device-write* (subpath \"/dev\"))".into());
    }
    if network {
        rules.push("(allow network*)".into());
    }
    rules.join("\n")
}

fn protected_paths(unreadable: &[PathBuf], writable: &[PathBuf], grants: &[Grant]) -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/Users"));
    let mut paths = unreadable.to_vec();
    paths.extend([
        home.join(".config/blink"),
        home.join(".aws"),
        home.join(".netrc"),
        home.join(".npmrc"),
        home.join(".gnupg"),
        home.join(".kube"),
        home.join(".config/gh"),
        home.join(".config/gcloud"),
        home.join(".config/google-chrome"),
        home.join(".config/BraveSoftware"),
        home.join(".mozilla"),
        home.join("Library/Keychains"),
        home.join("Library/Application Support/Google/Chrome"),
        home.join("Library/Application Support/Google/Chrome Beta"),
        home.join("Library/Application Support/BraveSoftware"),
        home.join("Library/Application Support/Firefox"),
        home.join("Library/Application Support/CloudDocs"),
        home.join(".local/share/blinkcode"),
    ]);
    if !grants.contains(&Grant::KeychainGit) {
        paths.extend([home.join(".ssh"), home.join(".local/share/keyrings"), home.join(".password-store")]);
    }
    for root in writable {
        paths.push(root.join(".git/config"));
        paths.push(root.join(".git/hooks"));
        paths.push(root.join(".blinkcode/settings.json"));
        paths.push(root.join(".blinkcode/settings.local.json"));
    }
    paths
}

fn escape(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"")
}
