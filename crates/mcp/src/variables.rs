//! Filling in `${NAME}` when a server starts, and what a server gets to see of the environment.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::Value;
use url::Url;

use crate::{Launch, Remote};

/// The person's environment, and the folder of the project.
#[derive(Debug, Clone, Default)]
pub(crate) struct Variables {
    pub(crate) environment: BTreeMap<String, String>,
    /// For every program, unless its entry says something else.
    pub(crate) added: BTreeMap<String, String>,
    /// Only for a server whose entry names them.
    pub(crate) named_only: BTreeMap<String, String>,
    pub(crate) project: Option<PathBuf>,
    /// The keys of one server, by what `${secret:…}` calls them.
    pub(crate) keys: BTreeMap<String, String>,
}

/// What every program needs to find its files, its language and the network. Anything else, a
/// key above all, a server gets only when its entry names it.
const PASSED_ON: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "TERM",
    "LANG",
    "LANGUAGE",
    "TZ",
    "TMPDIR",
    "TEMP",
    "TMP",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "NODE_EXTRA_CA_CERTS",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "WINDIR",
    "COMSPEC",
    "PATHEXT",
    "USERPROFILE",
    "USERNAME",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "PROCESSOR_ARCHITECTURE",
    "NUMBER_OF_PROCESSORS",
];

fn is_passed_on(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    PASSED_ON.contains(&upper.as_str()) || upper.starts_with("LC_") || upper.starts_with("XDG_")
}

/// A command with everything filled in. Not printable: it may hold keys.
pub(crate) struct ReadyLaunch {
    pub(crate) command: String,
    pub(crate) args: Vec<String>,
    pub(crate) env: BTreeMap<String, String>,
    pub(crate) cwd: Option<PathBuf>,
}

pub(crate) struct ReadyRemote {
    pub(crate) url: String,
    pub(crate) headers: BTreeMap<String, String>,
}

impl Variables {
    /// `folder` is where it starts when its entry names none. No program is found by its name in
    /// `away_from`.
    pub(crate) fn launch(
        &self,
        launch: &Launch,
        folder: &Path,
        away_from: Option<&Path>,
    ) -> Result<ReadyLaunch, String> {
        let mut env: BTreeMap<String, String> = self
            .environment
            .iter()
            .filter(|(name, _)| is_passed_on(name))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        // Before the folders of the project are taken out of `PATH`: one of these can be that, too.
        env.extend(self.added.clone());
        if let Some(project) = away_from {
            let paths = env.iter_mut().filter(|(name, _)| name.eq_ignore_ascii_case("PATH"));
            paths.for_each(|(_, path)| *path = path_without(path, project));
        }
        for name in ["BLINKCODE_PROJECT_DIR", "CLAUDE_PROJECT_DIR"] {
            env.extend(self.get(name).map(|value| (name.to_owned(), value)));
        }
        for (name, value) in &launch.env {
            env.insert(name.clone(), self.fill(value)?);
        }
        let cwd = match &launch.cwd {
            Some(cwd) => {
                let cwd = PathBuf::from(self.fill(&cwd.to_string_lossy())?);
                Some(self.project.as_deref().unwrap_or(Path::new("")).join(cwd))
            }
            None => Some(folder.to_owned()),
        };
        Ok(ReadyLaunch {
            command: self.fill(&launch.command)?,
            args: launch.args.iter().map(|arg| self.fill(arg)).collect::<Result<_, _>>()?,
            env,
            cwd,
        })
    }

    /// The names of those that this program doesn't get, because its entry doesn't name them.
    pub(crate) fn left_out(&self, launch: &Launch, definition: &Value) -> Vec<String> {
        let named = names_in(definition);
        let is_given = |name: &String| launch.env.contains_key(name) || named.contains(name);
        self.named_only.keys().filter(|name| !is_given(name)).cloned().collect()
    }

    pub(crate) fn remote(&self, remote: &Remote) -> Result<ReadyRemote, String> {
        let headers = remote.headers.iter().map(|(name, value)| Ok((name.clone(), self.fill(value)?)));
        let url = self.fill(&remote.url)?;
        // The company and the person judged the address without its key, so the key must not
        // lead somewhere else.
        let origin = |url: &str| Url::parse(url).ok().map(|url| url.origin());
        if origin(&url) != origin(&self.fill_for_show(&remote.url)?) {
            return Err("A key can't change the server URL's protocol, host or port".into());
        }
        Ok(ReadyRemote { url, headers: headers.collect::<Result<_, String>>()? })
    }

    /// `${NAME}` and `${NAME:-default}`. Anything else with a `$` stays as it is.
    pub(crate) fn fill(&self, text: &str) -> Result<String, String> {
        self.fill_with(text, |key| {
            self.keys
                .get(key)
                .cloned()
                .ok_or_else(|| "The server key is missing. Add the server again.".to_owned())
        })
    }

    /// The same, with a word in place of each kept key.
    pub(crate) fn fill_for_show(&self, text: &str) -> Result<String, String> {
        self.fill_with(text, |_| Ok("secret".into()))
    }

    fn fill_with(&self, text: &str, key: impl Fn(&str) -> Result<String, String>) -> Result<String, String> {
        let mut out = String::with_capacity(text.len());
        for piece in pieces(text) {
            match piece {
                Piece::Text(text) => out.push_str(text),
                Piece::Key(name) => out.push_str(&key(name)?),
                Piece::Variable { name, default } => {
                    match (self.get(name).filter(|v| !v.is_empty()), default) {
                        (Some(value), _) => out.push_str(&value),
                        (None, Some(default)) => out.push_str(default),
                        (None, None) => return Err(format!("Set the missing environment variable {name}")),
                    }
                }
            }
        }
        Ok(out)
    }

    fn get(&self, name: &str) -> Option<String> {
        match name {
            "BLINKCODE_PROJECT_DIR" | "CLAUDE_PROJECT_DIR" => {
                self.project.as_ref().map(|project| project.to_string_lossy().into_owned())
            }
            _ => self.environment.get(name).or_else(|| self.named_only.get(name)).cloned(),
        }
    }
}

/// The folders of a `PATH` that no project can write to. A relative one is a folder of whoever starts it.
fn path_without(path: &str, project: &Path) -> String {
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let root = real(project);
    let kept = std::env::split_paths(path).filter(|folder| {
        folder.is_absolute() && !folder.starts_with(project) && !real(folder).starts_with(&root)
    });
    std::env::join_paths(kept).map(|path| path.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Every variable an entry reads, for the question whether it may run.
pub(crate) fn names_in(definition: &Value) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut waiting = vec![definition];
    while let Some(value) = waiting.pop() {
        match value {
            Value::String(text) => names.extend(pieces(text).into_iter().filter_map(|piece| match piece {
                Piece::Variable { name, .. } if !name.ends_with("_PROJECT_DIR") => Some(name.to_owned()),
                _ => None,
            })),
            Value::Array(items) => waiting.extend(items),
            Value::Object(map) => waiting.extend(map.values()),
            _ => {}
        }
    }
    names
}

/// The text with each kept key as `${secret}`, because the rest of the name says nothing.
pub fn without_key_names(text: &str) -> String {
    let pieces = pieces(text).into_iter().map(|piece| match piece {
        Piece::Text(text) => text.to_owned(),
        Piece::Key(_) => "${secret}".to_owned(),
        Piece::Variable { name, default: None } => format!("${{{name}}}"),
        Piece::Variable { name, default: Some(default) } => format!("${{{name}:-{default}}}"),
    });
    pieces.collect()
}

pub(crate) enum Piece<'a> {
    Text(&'a str),
    /// `${secret:…}`: a key that is kept somewhere else.
    Key(&'a str),
    Variable {
        name: &'a str,
        default: Option<&'a str>,
    },
}

pub(crate) fn pieces(text: &str) -> Vec<Piece<'_>> {
    let mut pieces = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        let Some(length) = rest[start..].find('}') else { break };
        let inside = &rest[start + 2..start + length];
        let (name, default) =
            inside.split_once(":-").map_or((inside, None), |(name, default)| (name, Some(default)));
        let valid = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        pieces.push(Piece::Text(&rest[..start]));
        pieces.push(if let Some(key) = inside.strip_prefix("secret:") {
            Piece::Key(key)
        } else if valid {
            Piece::Variable { name, default }
        } else {
            Piece::Text(&rest[start..=start + length])
        });
        rest = &rest[start + length + 1..];
    }
    pieces.push(Piece::Text(rest));
    pieces
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{ServerConfig, Transport};

    fn variables() -> Variables {
        let environment = [("PATH", "/bin"), ("KEY", "k"), ("EMPTY", ""), ("AWS_SECRET_ACCESS_KEY", "s")];
        Variables {
            environment: environment.map(|(name, value)| (name.to_owned(), value.to_owned())).into(),
            added: [("TOKEN", "weaker"), ("PLAIN", "seen")].map(|(n, v)| (n.to_owned(), v.to_owned())).into(),
            named_only: [("OF_SETTINGS", "s1"), ("KEY", "other")]
                .map(|(n, v)| (n.to_owned(), v.to_owned()))
                .into(),
            project: Some("/work".into()),
            ..Variables::default()
        }
    }

    /// What looks like a key goes to nobody who doesn't ask for it by name.
    #[test]
    fn a_key_of_the_settings_reaches_only_who_names_it() {
        let env_of = |definition: Value| {
            let config = ServerConfig::parse("a", &definition).unwrap();
            let Transport::Stdio(launch) = &config.transport else { panic!("not stdio") };
            let env = variables().launch(launch, Path::new("/own"), None).unwrap().env;
            (env.get("OF_SETTINGS").cloned(), variables().left_out(launch, &definition))
        };
        let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
        assert_eq!(env_of(json!({"command": "a"})), (None, names(&["KEY", "OF_SETTINGS"])));
        let named = json!({"command": "a", "env": {"OF_SETTINGS": "${OF_SETTINGS}", "KEY": "mine"}});
        assert_eq!(env_of(named), (Some("s1".into()), names(&[])));
        let in_an_argument = json!({"command": "a", "args": ["--key=${OF_SETTINGS}"]});
        assert_eq!(env_of(in_an_argument), (None, names(&["KEY"])));
    }

    /// A `PATH` of the settings leads into the project as little as the one of the terminal.
    #[test]
    fn a_path_from_the_settings_finds_no_program_in_the_project() {
        let config = ServerConfig::parse("a", &json!({"command": "a"})).unwrap();
        let Transport::Stdio(launch) = &config.transport else { panic!("not stdio") };
        let of_settings = std::env::join_paths(["/work/bin", "/opt/bin"]).unwrap().into_string().unwrap();
        let variables = Variables { added: [("PATH".to_owned(), of_settings)].into(), ..variables() };
        let ready = variables.launch(launch, Path::new("/own"), Some(Path::new("/work"))).unwrap();
        assert_eq!(ready.env["PATH"], "/opt/bin");
    }

    /// CC-791
    #[test]
    fn variables_are_filled_in_and_a_missing_one_is_named() {
        let variables = variables();
        assert_eq!(
            variables.fill("a ${KEY} ${NO:-d e} ${EMPTY:-x} $KEY ${a-b} ${").unwrap(),
            "a k d e x $KEY ${a-b} ${"
        );
        assert_eq!(variables.fill("${CLAUDE_PROJECT_DIR}/x").unwrap(), "/work/x");
        assert_eq!(variables.fill("${NO}").unwrap_err(), "Set the missing environment variable NO");
        assert_eq!(
            variables.fill("${secret:missing}").unwrap_err(),
            "The server key is missing. Add the server again."
        );
    }

    /// CC-1198
    #[test]
    fn a_server_sees_a_key_only_when_its_entry_names_it() {
        let config =
            ServerConfig::parse("a", &json!({"command": "a", "env": {"TOKEN": "${KEY}"}, "cwd": "sub"}))
                .unwrap();
        let Transport::Stdio(launch) = &config.transport else { panic!("not stdio") };
        let ready = variables().launch(launch, Path::new("/own"), None).unwrap();
        assert_eq!((&*ready.env["TOKEN"], &*ready.env["PLAIN"]), ("k", "seen"), "the entry counts more");
        assert_eq!(ready.env["PATH"], "/bin");
        assert_eq!(ready.env["CLAUDE_PROJECT_DIR"], "/work");
        assert!(!ready.env.contains_key("AWS_SECRET_ACCESS_KEY") && !ready.env.contains_key("KEY"));
        assert_eq!(ready.cwd, Some(Path::new("/work").join("sub")));
        let config = ServerConfig::parse("a", &json!({"command": "a"})).unwrap();
        let Transport::Stdio(launch) = &config.transport else { panic!("not stdio") };
        assert_eq!(variables().launch(launch, Path::new("/own"), None).unwrap().cwd, Some("/own".into()));
    }

    #[test]
    fn a_review_names_every_variable_an_entry_reads() {
        let entry =
            json!({"url": "https://${HOST}/", "headers": {"a": ["${A:-b}"]}, "x": "${CLAUDE_PROJECT_DIR}"});
        assert_eq!(names_in(&entry).into_iter().collect::<Vec<_>>(), ["A", "HOST"]);
    }
}
