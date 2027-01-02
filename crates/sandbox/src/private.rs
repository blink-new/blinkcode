//! What no command in the sandbox can read, whatever the settings say.

use std::{
    collections::BTreeSet,
    ffi::OsStr,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};

use crate::{
    Grant,
    plan::{Kept, real},
};

/// Below the home folder, on every system. Not what a build reads that needs no sign-in, such as `.sentryclirc` or the
/// settings of Turborepo and Helm: closed, it is an error to them, and no empty file. The docs name those.
const HOME: &[&str] = &[
    // Keys and logins of tools.
    ".aws",
    ".azure",
    ".boto",
    ".cargo/credentials",
    ".cargo/credentials.toml",
    ".composer/auth.json",
    ".config/age",
    ".config/composer/auth.json",
    ".config/configstore",
    ".config/containers/auth.json",
    ".config/doctl",
    ".config/gcloud",
    ".config/gh",
    ".config/git/credentials",
    ".config/glab-cli",
    ".config/hcloud",
    ".config/heroku",
    ".config/hub",
    ".config/linode-cli",
    ".config/neonctl",
    ".config/netlify",
    ".config/ngrok",
    ".config/op",
    ".config/planetscale",
    ".config/rclone",
    ".config/scw",
    ".config/sops",
    ".config/stripe",
    ".databrickscfg",
    ".docker/config.json",
    ".fly",
    ".gem/credentials",
    ".git-credentials",
    ".gnupg",
    ".huggingface/token",
    ".cache/huggingface/token",
    ".kaggle",
    ".kube",
    ".local/share/com.vercel.cli",
    ".local/share/keyrings",
    ".local/share/uv/credentials",
    ".m2/settings-security.xml",
    ".my.cnf",
    ".mylogin.cnf",
    ".netrc",
    ".ngrok2",
    ".npmrc",
    ".oci",
    ".okta",
    ".password-store",
    ".pgpass",
    ".pulumi/credentials.json",
    ".pypirc",
    ".railway",
    ".s3cfg",
    ".snowflake",
    ".ssh",
    ".supabase",
    ".terraform.d/credentials.tfrc.json",
    ".terraformrc",
    ".vault-token",
    ".vercel",
    ".wrangler",
    // Our own sign-in and sessions, and the sign-in of other agents.
    ".config/blink",
    ".local/share/blinkcode",
    ".claude.json",
    ".claude/.credentials.json",
    ".codex/auth.json",
    ".config/github-copilot",
    ".config/cursor/auth.json",
    ".config/goose/secrets.yaml",
    ".config/io.datasette.llm/keys.json",
    ".gemini/oauth_creds.json",
    ".grok",
    ".local/share/amp/secrets.json",
    ".local/share/opencode/auth.json",
    ".qwen/oauth_creds.json",
    // What people typed, passwords among it.
    ".ash_history",
    ".bash_history",
    ".bash_sessions",
    ".config/nushell/history.sqlite3",
    ".config/nushell/history.txt",
    ".histfile",
    ".history",
    ".irb_history",
    ".ksh_history",
    ".lesshst",
    ".local/share/atuin",
    ".local/share/fish/fish_history",
    ".local/share/powershell/PSReadLine",
    ".local/share/xonsh",
    ".local/state/bash/history",
    ".local/state/nvim/shada",
    ".local/state/zsh/history",
    ".mongodb/mongosh",
    ".mysql_history",
    ".node_repl_history",
    ".pry_history",
    ".psql_history",
    ".python_history",
    ".rediscli_history",
    ".sh_history",
    ".sqlite_history",
    ".viminfo",
    ".zhistory",
    ".zsh_history",
    ".zsh_sessions",
    // Browsers and mail.
    ".authinfo",
    ".authinfo.gpg",
    ".config/aerc",
    ".config/isyncrc",
    ".config/msmtp",
    ".config/mutt",
    ".config/neomutt",
    ".floorp",
    ".librewolf",
    ".mbsyncrc",
    ".mozilla",
    ".msmtprc",
    ".mutt",
    ".muttrc",
    ".offlineimaprc",
    ".thunderbird",
    ".waterfox",
    ".zen",
    "Maildir",
];

#[cfg(target_os = "linux")]
const SYSTEM: &[&str] = &[
    ".config/1Password",
    ".config/Bitwarden",
    ".config/Bitwarden CLI",
    ".config/BraveSoftware",
    ".config/Code/User/globalStorage",
    ".config/Cursor/User/globalStorage",
    ".config/Element",
    ".config/Signal",
    ".config/Slack",
    ".config/VSCodium/User/globalStorage",
    ".config/Windsurf/User/globalStorage",
    ".config/chromium",
    ".config/discord",
    ".config/evolution",
    ".config/geary",
    ".config/google-chrome",
    ".config/google-chrome-beta",
    ".config/google-chrome-unstable",
    ".config/keepassxc",
    ".config/microsoft-edge",
    ".config/microsoft-edge-beta",
    ".config/microsoft-edge-dev",
    ".config/mozilla",
    ".config/opera",
    ".config/opera-beta",
    ".config/opera-developer",
    ".config/teams-for-linux",
    ".config/vivaldi",
    ".config/vivaldi-snapshot",
    ".local/share/TelegramDesktop",
    ".local/share/evolution",
    ".local/share/geary",
    ".var/app",
    "snap",
];

#[cfg(target_os = "macos")]
const SYSTEM: &[&str] = &[
    "Library/Accounts",
    "Library/Application Support/1Password",
    "Library/Application Support/AddressBook",
    "Library/Application Support/Arc",
    "Library/Application Support/Bitwarden",
    "Library/Application Support/Bitwarden CLI",
    "Library/Application Support/BraveSoftware",
    "Library/Application Support/CallHistoryDB",
    "Library/Application Support/Chromium",
    "Library/Application Support/Code/User/globalStorage",
    "Library/Application Support/Comet",
    "Library/Application Support/Cursor/User/globalStorage",
    "Library/Application Support/Dia",
    "Library/Application Support/Element",
    "Library/Application Support/Firefox",
    "Library/Application Support/Floorp",
    "Library/Application Support/Google/Chrome",
    "Library/Application Support/Google/Chrome Beta",
    "Library/Application Support/Google/Chrome Canary",
    "Library/Application Support/Google/Chrome Dev",
    "Library/Application Support/Microsoft Edge",
    "Library/Application Support/Microsoft Edge Beta",
    "Library/Application Support/Microsoft Edge Canary",
    "Library/Application Support/Microsoft Edge Dev",
    "Library/Application Support/Orion",
    "Library/Application Support/Signal",
    "Library/Application Support/Slack",
    "Library/Application Support/Telegram Desktop",
    "Library/Application Support/VSCodium/User/globalStorage",
    "Library/Application Support/Vivaldi",
    "Library/Application Support/Waterfox",
    "Library/Application Support/Windsurf/User/globalStorage",
    "Library/Application Support/com.apple.TCC",
    "Library/Application Support/com.operasoftware.Opera",
    "Library/Application Support/com.operasoftware.OperaGX",
    "Library/Application Support/discord",
    "Library/Application Support/io.datasette.llm/keys.json",
    "Library/Application Support/keepassxc",
    "Library/Application Support/librewolf",
    "Library/Application Support/ngrok",
    "Library/Application Support/nushell/history.sqlite3",
    "Library/Application Support/nushell/history.txt",
    "Library/Application Support/zen",
    "Library/Calendars",
    "Library/Containers",
    "Library/Cookies",
    "Library/Group Containers",
    "Library/HTTPStorages",
    "Library/IdentityServices",
    "Library/Keychains",
    "Library/Mail",
    "Library/Messages",
    "Library/Safari",
    "Pictures/Photos Library.photoslibrary",
];

/// Hidden in the folder of our settings, together with what is left of a half-written one. The
/// first holds keys of other providers, and `mcp add` can put a token into the second.
const BESIDE_SETTINGS: &[&str] = &["provider-keys.json", "settings.json"];

/// Shown of our data folder, for the skills of plugins that bring a script. Beside them is a list
/// of the addresses they come from, and an address can have a password in it.
const PLUGINS: &[&str] = &["plugins/cache", "plugins/data"];

/// Keys, logins, browsers and what people typed: hidden from every command in the sandbox.
/// Tools that read files themselves should hold to the same list.
pub fn private_places() -> Vec<PathBuf> {
    let below = || HOME.iter().chain(SYSTEM);
    let mut all: Vec<PathBuf> =
        homes().iter().flat_map(|home| below().map(|place| home.join(place))).collect();
    // Where the person has moved some of them.
    for (variable, usual) in [("XDG_CONFIG_HOME", ".config"), ("XDG_DATA_HOME", ".local/share")] {
        if let Some(folder) = folder(variable) {
            let moved = below().filter_map(|place| Path::new(place).strip_prefix(usual).ok());
            all.extend(moved.map(|place| folder.join(place)));
        }
    }
    all.extend(MOVED_BY.iter().filter_map(|variable| folder(variable)));
    if let Some(cargo) = folder("CARGO_HOME") {
        all.extend(["credentials", "credentials.toml"].map(|file| cargo.join(file)));
    }
    all.extend(folder("BLINKCODE_HOME").map(|own| own.join("data")));
    for folder in settings() {
        all.extend(BESIDE_SETTINGS.iter().map(|name| folder.join(name)));
        let there = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let is_draft = |name: &OsStr| BESIDE_SETTINGS.iter().any(|of| name.to_string_lossy().contains(of));
        all.extend(there.filter(|file| is_draft(&file.file_name())).map(|file| file.path()));
    }
    // Readable only by root, which is what we are in many containers.
    // SAFETY: only asks for a number.
    if unsafe { libc::getuid() } == 0 {
        all.extend(["/etc/shadow", "/etc/gshadow", "/etc/sudoers"].map(PathBuf::from));
    }
    // The disks of Windows and of other systems, brought in by WSL.
    #[cfg(target_os = "linux")]
    all.extend(["/mnt/wsl", "/mnt/wslg"].map(PathBuf::from));
    all
}

/// What can be read in the private places all the same.
pub(crate) fn shown(grants: &BTreeSet<Grant>) -> Vec<PathBuf> {
    let homes = homes();
    let mut data: Vec<_> = homes.iter().map(|home| home.join(".local/share/blinkcode")).collect();
    data.extend(folder("XDG_DATA_HOME").map(|folder| folder.join("blinkcode")));
    data.extend(folder("BLINKCODE_HOME").map(|own| own.join("data")));
    let parts = data.iter().flat_map(|data| PLUGINS.iter().map(|part| data.join(part)));
    let mut all: Vec<_> = parts.filter(|path| path.is_dir()).collect();
    if grants.contains(&Grant::KeychainGit) {
        let files = homes.iter().filter_map(|home| std::fs::read_dir(home.join(".ssh")).ok()).flatten();
        let public = files.flatten().map(|file| file.path()).filter(|path| {
            // Not a link, which could lead to the other half.
            path.extension() == Some(OsStr::new("pub")) && path.symlink_metadata().is_ok_and(|a| a.is_file())
        });
        all.extend(public);
    }
    all
}

/// The folders of our settings, wherever they lie.
fn settings() -> Vec<PathBuf> {
    let config = homes().into_iter().map(|home| home.join(".config")).chain(folder("XDG_CONFIG_HOME"));
    config.map(|config| config.join("blinkcode")).chain(folder("BLINKCODE_HOME")).collect()
}

/// The folders with what counts in every project: our settings, those of the person that all
/// agents share, and our cache with that of each project. Commands can read them, because the
/// scripts of skills lie there too.
pub(crate) fn kept() -> Vec<Kept> {
    let shared = homes().into_iter().flat_map(|home| [".claude", ".agents"].map(|name| home.join(name)));
    let folders = settings().into_iter().map(Kept::settings).chain(shared.map(Kept::shared));
    folders.chain([Kept::cache(crate::folders::cache())]).collect()
}

/// Takes those off the list that the caller names, and gives what is to be shown then: they, and
/// what was named inside a hidden place that stays.
pub(crate) fn open(hidden: &mut Vec<PathBuf>, readable: &[PathBuf], unreadable: &[PathBuf]) -> Vec<PathBuf> {
    // Looking up all of them takes a while, and nearly nobody names any.
    if readable.is_empty() {
        return Vec::new();
    }
    let around: Vec<_> = hidden.iter().chain(unreadable).map(|place| real(place)).collect();
    let mut named: Vec<_> = readable.iter().map(|place| real(place)).collect();
    hidden.retain(|place| !named.contains(&real(place)));
    named.retain(|path| around.iter().any(|place| path.starts_with(place)));
    named
}

/// The socket of the agent that holds the person's SSH keys.
pub(crate) fn ssh_agent() -> Option<PathBuf> {
    folder("SSH_AUTH_SOCK").and_then(|socket| socket.canonicalize().ok())
}

/// Each names the file or folder with a tool's keys, when it isn't at its usual place.
const MOVED_BY: &[&str] = &[
    "AWS_CONFIG_FILE",
    "AWS_SHARED_CREDENTIALS_FILE",
    "AZURE_CONFIG_DIR",
    "CLOUDSDK_CONFIG",
    "GNUPGHOME",
    "GOOGLE_APPLICATION_CREDENTIALS",
    "HISTFILE",
    "KUBECONFIG",
    "NETRC",
    "PASSWORD_STORE_DIR",
    "PGPASSFILE",
];

pub(crate) fn folder(variable: &str) -> Option<PathBuf> {
    std::env::var_os(variable).map(PathBuf::from).filter(|folder| is_usable(folder))
}

fn is_usable(folder: &Path) -> bool {
    folder.is_absolute() && folder != Path::new("/")
}

/// `HOME` is what tools go by.
pub(crate) fn home() -> Option<PathBuf> {
    folder("HOME").or_else(home_on_file)
}

/// Both, so that setting `HOME` to something else shows no keys and unprotects nothing.
pub fn homes() -> BTreeSet<PathBuf> {
    [folder("HOME"), home_on_file()].into_iter().flatten().collect()
}

/// What the system has in its list of users. It stays the same while we run.
fn home_on_file() -> Option<PathBuf> {
    static HOME: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    HOME.get_or_init(find_home_on_file).clone()
}

fn find_home_on_file() -> Option<PathBuf> {
    let mut space = vec![0; 16 * 1024];
    let mut found = std::ptr::null_mut();
    // SAFETY: the entry points into `space`, which is as long as we say and outlives the copy.
    let home = unsafe {
        let mut entry: libc::passwd = std::mem::zeroed();
        let me = libc::getuid();
        let size = space.len();
        libc::getpwuid_r(me, &raw mut entry, space.as_mut_ptr(), size, &raw mut found);
        if found.is_null() || entry.pw_dir.is_null() {
            return None;
        }
        PathBuf::from(OsStr::from_bytes(std::ffi::CStr::from_ptr(entry.pw_dir).to_bytes()))
    };
    is_usable(&home).then_some(home)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No variable can bring a key back into view. Alone in its process, so it may set one.
    #[test]
    fn another_home_hides_the_keys_of_both() {
        let real = home_on_file().expect("a home folder on file");
        // SAFETY: nothing else runs in this process.
        unsafe {
            std::env::set_var("HOME", "/elsewhere");
            std::env::set_var("XDG_CONFIG_HOME", "/moved");
            std::env::set_var("KUBECONFIG", "/keys/kube");
        }
        let places = private_places();
        for place in ["/elsewhere/.ssh", "/moved/gh", "/keys/kube"] {
            assert!(places.contains(&place.into()), "{place}");
        }
        assert!(places.contains(&real.join(".ssh")) && places.contains(&real.join(".config/blink")));
    }
}
