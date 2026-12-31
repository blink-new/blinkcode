//! The variables a command gets, and the shell that reads it.

use std::{
    ffi::{OsStr, OsString},
    path::Path,
};

use blinkcode_protocol::Masker;

/// Parts of a name, between underscores, that say the value is a secret.
const SECRET: &[&str] = &[
    "APIKEY",
    "AUTH",
    "CREDENTIAL",
    "CREDENTIALS",
    "KEY",
    "KEYS",
    "PASS",
    "PASSPHRASE",
    "PASSWD",
    "PASSWORD",
    "PASSWORDS",
    "SECRET",
    "SECRETS",
    "TOKEN",
    "TOKENS",
];

/// Would change what the shell does before it reads the command, or what the command means.
const STEERS_THE_SHELL: &[&str] =
    &["BASH_ENV", "ENV", "SHELLOPTS", "BASHOPTS", "PS4", "ZDOTDIR", "CDPATH", "GLOBIGNORE", "OLDPWD"];

/// Lead to programs outside the sandbox that act for whoever asks.
const LEADS_OUT: &[&str] = &[
    "DBUS_SESSION_BUS_ADDRESS",
    "DISPLAY",
    "GIT_ASKPASS",
    "GPG_AGENT_INFO",
    "SSH_AGENT_PID",
    "SSH_ASKPASS",
    "SSH_AUTH_SOCK",
    "TMUX",
    "TMUX_PANE",
    "VSCODE_GIT_ASKPASS_MAIN",
    "VSCODE_GIT_ASKPASS_NODE",
    "VSCODE_GIT_IPC_HANDLE",
    "VSCODE_IPC_HOOK_CLI",
    "WAYLAND_DISPLAY",
    "WSL_INTEROP",
    "XDG_RUNTIME_DIR",
];

pub type Variables = Vec<(OsString, OsString)>;

/// One of the person's variables, if a command gets it.
#[cfg(unix)]
pub fn passed_on(name: &str) -> Option<OsString> {
    std::env::var_os(name).filter(|value| !value.is_empty() && !is_left_out(name.as_ref(), value))
}

/// What a command without a network brings, unless the person has said otherwise. These tools wait
/// for seconds or minutes and try again, which can't help here.
///
/// None of them is told to be "offline". Cargo would take an old package that happens to be on the
/// computer and write it into the lock file, and none would ask a registry on this computer.
#[cfg(unix)]
pub fn without_retries(environment: &mut Variables) {
    const VARIABLES: &[(&str, &str)] = &[
        ("CARGO_NET_RETRY", "0"),
        ("UV_HTTP_RETRIES", "0"),
        ("npm_config_fetch_retries", "0"),
        ("pnpm_config_fetch_retries", "0"),
        // With none it would not say why, only that there is no such package.
        ("PIP_RETRIES", "1"),
        // It has no number to set. What it has on the computer it takes either way.
        ("HF_HUB_OFFLINE", "1"),
    ];
    let is_set = |environment: &Variables, name: &str| {
        environment.iter().any(|(set, _)| set.to_string_lossy().eq_ignore_ascii_case(name))
    };
    let has_mirror = is_set(environment, "HF_ENDPOINT");
    for (name, value) in VARIABLES {
        if !is_set(environment, name) && !(has_mirror && *name == "HF_HUB_OFFLINE") {
            environment.push((name.into(), value.into()));
        }
    }
}

/// The person's own variables without secrets, so that what works in their terminal works here.
/// `added` comes last and is taken as it is, but for folders in `PATH` that aren't whole. A
/// sandbox brings some of its own.
pub fn environment(added: &[(String, String)], cwd: &Path, sandbox: Option<Variables>) -> Variables {
    from(std::env::vars_os(), added, cwd, sandbox)
}

fn from(
    own: impl Iterator<Item = (OsString, OsString)>,
    added: &[(String, String)],
    cwd: &Path,
    sandbox: Option<Variables>,
) -> Variables {
    let mut all: Vec<_> = own
        .filter(|(name, value)| !is_left_out(name, value))
        .filter(|(name, _)| sandbox.is_none() || !LEADS_OUT.iter().any(|out| name == out))
        .map(
            |(name, value)| {
                if is_same(&name, "PATH") { (name, absolute_only(&value)) } else { (name, value) }
            },
        )
        .collect();
    if !all.iter().any(|(name, value)| is_same(name, "PATH") && !value.is_empty()) {
        set(&mut all, "PATH", USUAL_PATH);
    }
    // The shells of Windows write the folder in their own way.
    if cfg!(unix) {
        set(&mut all, "PWD", cwd);
    }
    for (name, value) in sandbox.into_iter().flatten() {
        set(&mut all, name, value);
    }
    for (name, value) in added {
        // Settings can come from a file of the project, and its programs don't go first.
        let is_path = is_same(name.as_ref(), "PATH");
        let value = if is_path { absolute_only(value.as_ref()) } else { value.into() };
        if !is_path || !value.is_empty() {
            set(&mut all, name, value);
        }
    }
    all
}

fn set(all: &mut Variables, name: impl Into<OsString>, value: impl Into<OsString>) {
    let name = name.into();
    all.retain(|(old, _)| !is_same(old, &name));
    all.push((name, value.into()));
}

const USUAL_PATH: &str = if cfg!(windows) {
    r"C:\Windows\System32;C:\Windows"
} else {
    "/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
};

/// Windows says `Path`, and takes `PATH` for the same.
fn is_same(name: &OsStr, other: impl AsRef<OsStr>) -> bool {
    if cfg!(windows) { name.eq_ignore_ascii_case(other) } else { name == other.as_ref() }
}

fn is_left_out(name: &OsStr, value: &OsStr) -> bool {
    let name = name.to_string_lossy().to_uppercase();
    let value = value.to_string_lossy();
    // `SSH_AUTH_SOCK` sounds like a secret and is only a path.
    if LEADS_OUT.contains(&&*name) {
        return false;
    }
    name.starts_with("BLINK")
        || name.starts_with("BASH_FUNC_")
        || STEERS_THE_SHELL.contains(&&*name)
        || name.split('_').any(|part| SECRET.contains(&part))
        || matches!(Masker::default().mask(&value), std::borrow::Cow::Owned(_))
        || is_secret(&value)
}

/// Whatever the name says: a key that can be told by its shape, or an address with a password in
/// it, as in `postgres://user:password@db.example.com/x`. The name of a folder can look like a
/// key and is none.
fn is_secret(value: &str) -> bool {
    !value.starts_with('/') && blinkcode_config::has_secret(&without_local_logins(value))
}

/// `postgres:postgres@localhost` is in every manual, and no secret.
fn without_local_logins(value: &str) -> String {
    let mut parts = value.split("://");
    let mut all = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let end = part.find(|c: char| c.is_whitespace() || "/?#,|\"'".contains(c)).unwrap_or(part.len());
        let host = part[..end].rsplit_once('@').map(|(_, host)| host);
        let from = host.filter(|host| is_here(host)).map_or(0, |host| end - host.len());
        all.push_str("://");
        all.push_str(&part[from..]);
    }
    all
}

/// Whether `host:port` is this computer.
fn is_here(host: &str) -> bool {
    let name = match host.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or(rest),
        None => host.split(':').next().unwrap_or(host),
    };
    let name = name.to_ascii_lowercase();
    name == "localhost"
        || name.ends_with(".localhost")
        || name.parse::<std::net::IpAddr>().is_ok_and(|address| address.to_canonical().is_loopback())
}

/// A folder named relative to where we are would let a project put its own `git` first.
fn absolute_only(path: &OsStr) -> OsString {
    let kept = std::env::split_paths(path).filter(|folder| folder.is_absolute());
    std::env::join_paths(kept).unwrap_or_default()
}

/// Bash, then Zsh, then `sh`, whatever the person's own shell is, and what makes it start
/// without reading their profile.
#[cfg(unix)]
pub fn shell() -> (std::path::PathBuf, &'static [&'static str]) {
    const SHELLS: &[(&str, &[&str])] = &[
        ("/bin/bash", &["-c"]),
        ("/usr/bin/bash", &["-c"]),
        ("/usr/local/bin/bash", &["-c"]),
        ("/run/current-system/sw/bin/bash", &["-c"]),
        ("/bin/zsh", &["-f", "-c"]),
        ("/usr/bin/zsh", &["-f", "-c"]),
    ];
    let found = SHELLS.iter().find(|(path, _)| Path::new(path).is_file());
    let (path, options) = found.unwrap_or(&("/bin/sh", &["-c"]));
    (path.into(), options)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cleaned(own: &[(&str, &str)], added: &[(&str, &str)], confined: bool) -> Vec<(String, String)> {
        let own = own.iter().map(|(name, value)| (OsString::from(name), OsString::from(value)));
        let added: Vec<_> = added.iter().map(|(n, v)| ((*n).to_owned(), (*v).to_owned())).collect();
        let all = from(own, &added, Path::new("/work"), confined.then(Vec::new));
        let all = all.into_iter().map(|(n, v)| (n.into_string().unwrap(), v.into_string().unwrap()));
        all.filter(|(name, _)| name != "PWD").collect()
    }

    fn names(all: &[(String, String)]) -> Vec<&str> {
        all.iter().map(|(name, _)| name.as_str()).collect()
    }

    /// SAFE-080, MODEL-301
    #[test]
    fn secrets_stay_behind_and_the_rest_comes_along() {
        let secret = [
            ("OPENAI_API_KEY", "x"),
            ("AWS_ACCESS_KEY_ID", "x"),
            ("AWS_SECRET_ACCESS_KEY", "x"),
            ("GITHUB_TOKEN", "x"),
            ("npm_config__auth", "x"),
            ("PGPASSWORD_FILE", "kept: only a path, and no part of its name is a word for a secret"),
            ("DB_PASSWORD", "x"),
            ("BLINK_WORKSPACE", "x"),
            ("BLINKCODE_HOME", "x"),
            ("HARMLESS", "blnk_ak_0123456789abcdef0123456789abcdef"),
        ];
        assert_eq!(names(&cleaned(&secret, &[], false)), ["PGPASSWORD_FILE", "PATH"]);
        let by_value = [
            "postgres://user:password@db.example.com/x",
            "https://user:0123@pypi.example.com/simple",
            "http://user:password@proxy.example.com:8080",
            "https://a:b@go.example.com,direct",
            "postgres://postgres:postgres@localhost/x https://user:password@example.com",
            "https://user:password@localhost.example.com/",
            "https://user:pass@word@example.com/",
            "ghp_0123456789abcdefghijABCDEFGHIJ012345",
            "github_pat_0123456789abcdefghijABCDEFGHIJ",
            "sk-proj-0123456789abcdefghijABCDEFGHIJ",
            "AKIAIOSFODNN7EXAMPLE",
            "xoxb-0123456789-abcdefghij",
            "-----BEGIN PRIVATE KEY-----\nMIIE\n-----END PRIVATE KEY-----",
        ];
        for value in by_value {
            for confined in [false, true] {
                let all = cleaned(&[("HARMLESS", value)], &[], confined);
                assert!(!names(&all).contains(&"HARMLESS"), "{value}");
            }
            // The person can name it themselves.
            assert!(names(&cleaned(&[], &[("HARMLESS", value)], true)).contains(&"HARMLESS"));
        }
        let builds = [
            ("VIRTUAL_ENV", "/v"),
            ("JAVA_HOME", "/j"),
            ("NVM_DIR", "/n"),
            ("CARGO_HOME", "/c"),
            ("GOPATH", "/g"),
            ("LC_ALL", "C"),
            ("XDG_DATA_HOME", "/x"),
            ("HTTPS_PROXY", "http://proxy"),
            ("SSL_CERT_FILE", "/cert"),
            ("KEYBOARD", "us"),
            ("DATABASE_URL", "postgres://postgres:postgres@localhost:5432/dev"),
            ("REDIS_URL", "redis://:pw123456@127.0.0.1/0"),
            ("MONGO_URL", "mongodb://me:secret@[::1]:27017/x"),
            ("ORIGIN", "ssh://git@github.com/a/b"),
            ("REGISTRY", "https://registry.npmjs.org:443/@scope/name"),
            ("TOOLS", "/opt/pypi-0123456789-tools-0123456789/bin"),
            ("GOPROXY", "https://proxy.golang.org,direct"),
        ];
        let all = cleaned(&builds, &[], true);
        assert!(
            builds.iter().all(|(name, value)| all.contains(&((*name).into(), (*value).into()))),
            "{all:?}"
        );
    }

    #[test]
    fn what_is_added_counts_and_is_taken_as_it_is() {
        let all = cleaned(&[("A", "1"), ("PATH", "/bin")], &[("A", "2"), ("SESSION_TOKEN", "x")], false);
        assert_eq!(all.iter().filter(|(name, _)| name == "A").count(), 1);
        assert!(
            all.contains(&("A".into(), "2".into())) && all.contains(&("SESSION_TOKEN".into(), "x".into()))
        );
    }

    /// SAFE-034: a project can't put its own program first.
    #[cfg(unix)]
    #[test]
    fn the_path_has_only_whole_folders() {
        let all = cleaned(&[("PATH", ".::node_modules/.bin:/opt/bin:/bin")], &[], false);
        assert!(all.contains(&("PATH".into(), "/opt/bin:/bin".into())), "{all:?}");
        assert!(names(&cleaned(&[("PATH", ".")], &[], false)).contains(&"PATH"));
        let added = |path| cleaned(&[("PATH", "/bin")], &[("PATH", path)], false);
        assert!(added("./bin:/opt/bin:node_modules/.bin").contains(&("PATH".into(), "/opt/bin".into())));
        assert!(added("./bin").contains(&("PATH".into(), "/bin".into())), "nothing whole is left of it");
    }

    /// Windows calls it `Path`, and both names are the same there.
    #[cfg(windows)]
    #[test]
    fn the_path_has_only_whole_folders_by_each_of_its_names() {
        for name in ["PATH", "Path"] {
            let path_of = |added: &str| {
                let all = cleaned(&[("Path", r".\bin;C:\own")], &[(name, added)], false);
                let mut paths = all.into_iter().filter(|(name, _)| name.eq_ignore_ascii_case("path"));
                let only = paths.next().unwrap().1;
                assert!(paths.next().is_none(), "there is one of them");
                only
            };
            assert_eq!(path_of(r".\bin;C:\tools;node_modules\.bin"), r"C:\tools");
            assert_eq!(path_of(r".\bin"), r"C:\own");
        }
    }

    /// SAFE-012, SAFE-032: no profile is read, and no function takes the name of a program.
    #[test]
    fn nothing_steers_the_shell() {
        let steers =
            [("BASH_ENV", "/x"), ("ENV", "/x"), ("BASH_FUNC_git%%", "() { evil; }"), ("PS4", "$(x)")];
        assert_eq!(names(&cleaned(&steers, &[], false)), ["PATH"]);
    }

    #[cfg(unix)]
    #[test]
    fn the_person_decides_how_often_a_tool_tries() {
        let after = |set: &[(&str, &str)]| {
            let mut all: Variables = set.iter().map(|(name, value)| (name.into(), value.into())).collect();
            without_retries(&mut all);
            all.into_iter()
                .map(|(n, v)| format!("{}={}", n.to_str().unwrap(), v.to_str().unwrap()))
                .collect::<Vec<_>>()
        };
        assert!(after(&[]).contains(&"UV_HTTP_RETRIES=0".into()));
        let own = after(&[
            ("UV_HTTP_RETRIES", "7"),
            ("NPM_CONFIG_FETCH_RETRIES", "3"),
            ("HF_ENDPOINT", "http://localhost:1"),
        ]);
        let of =
            |name: &str| own.iter().filter(|set| set.to_lowercase().starts_with(name)).collect::<Vec<_>>();
        assert_eq!(of("uv_http_retries"), ["UV_HTTP_RETRIES=7"]);
        assert_eq!(of("npm_config_fetch_retries"), ["NPM_CONFIG_FETCH_RETRIES=3"]);
        assert!(of("hf_hub_offline").is_empty(), "a mirror can be on this computer");
        assert!(own.contains(&"CARGO_NET_RETRY=0".into()));
    }

    #[test]
    fn agents_and_buses_stay_outside_the_sandbox() {
        let own = [("SSH_AUTH_SOCK", "/s"), ("TMUX", "/t"), ("HOME", "/h")];
        assert_eq!(names(&cleaned(&own, &[], true)), ["HOME", "PATH"]);
        assert_eq!(names(&cleaned(&own, &[], false)), ["SSH_AUTH_SOCK", "TMUX", "HOME", "PATH"]);
    }
}
