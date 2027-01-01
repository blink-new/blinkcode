use std::{collections::BTreeMap, fmt, path::PathBuf, time::Duration};

use blinkcode_config::Program;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::Error;

/// How to reach one server and what to take from it, read from an entry in the form of
/// `.mcp.json`. Variables such as `${TOKEN}` are still in it: they are filled in when the
/// server starts, so that lists and errors show the name and never the value.
#[derive(Debug, Clone, PartialEq)]
pub struct ServerConfig {
    pub transport: Transport,
    /// How long one call may take in all. Without it only silence ends a call.
    pub timeout: Option<Duration>,
    pub startup_timeout: Option<Duration>,
    /// Give the model these tools in full, also when tool search hides the others.
    pub always_load: bool,
    pub tools: ToolFilter,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Transport {
    Stdio(Launch),
    Http(Remote),
    /// The transport of 2024, one stream and a second address to post to.
    Sse(Remote),
}

#[derive(Clone, PartialEq, Eq)]
pub struct Launch {
    pub command: String,
    pub args: Vec<String>,
    /// Added to a small, safe part of the person's environment.
    pub env: BTreeMap<String, String>,
    pub cwd: Option<PathBuf>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Remote {
    pub url: String,
    /// The entry had no `type`, so a server that only speaks the old transport is tried too.
    pub guessed: bool,
    pub headers: BTreeMap<String, String>,
    /// A command that prints more headers as a JSON object, run for each connection.
    pub headers_helper: Option<String>,
    pub oauth: OAuthConfig,
}

/// For servers where the person had to register the program by hand.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct OAuthConfig {
    pub client_id: Option<String>,
    /// May be `${VARIABLE}`. `mcp add` keeps a typed secret in the keychain, never in a file.
    pub client_secret: Option<String>,
    pub callback_port: Option<u16>,
    pub scopes: Vec<String>,
    /// The one sign-in server to accept. Any other the MCP server names is refused.
    pub issuer: Option<String>,
    /// The sign-in server is inside the company network, at a private address.
    pub allow_private_addresses: bool,
}

/// Which of a server's tools to take, under the names the server gives them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolFilter {
    /// `None` takes all.
    pub only: Option<Vec<String>>,
    pub never: Vec<String>,
}

impl ToolFilter {
    pub fn allows(&self, tool: &str) -> bool {
        self.only.as_ref().is_none_or(|only| only.iter().any(|name| name == tool))
            && !self.never.iter().any(|name| name == tool)
    }
}

impl ServerConfig {
    /// Read an entry. The error names the key that is wrong and what belongs there.
    pub fn parse(name: &str, definition: &Value) -> Result<Self, Error> {
        let entry = Entry::new(name, definition)?;
        let kind = entry.text("type")?;
        let transport = match kind.as_deref() {
            Some("stdio") => Transport::Stdio(entry.launch()?),
            Some("http" | "streamable-http" | "streamableHttp") => Transport::Http(entry.remote(false)?),
            Some("sse") => Transport::Sse(entry.remote(false)?),
            Some(other) => {
                return Err(entry.wrong("type", &format!("is {other:?}. It can be stdio, http or sse")));
            }
            None if entry.has("command") => Transport::Stdio(entry.launch()?),
            None if entry.has("url") => Transport::Http(entry.remote(true)?),
            None => return Err(entry.wrong("command", "is missing. A server needs a command or a url")),
        };
        Ok(Self {
            transport,
            timeout: entry.millis("timeout")?,
            startup_timeout: entry.millis("startupTimeout")?,
            always_load: entry.flag("alwaysLoad")?,
            tools: ToolFilter {
                only: entry.has("enabledTools").then(|| entry.texts("enabledTools")).transpose()?,
                never: entry.texts("disabledTools")?,
            },
        })
    }

    /// The command line or the address, with variables by name and written-out secrets hidden.
    pub fn target(&self) -> String {
        match &self.transport {
            Transport::Stdio(launch) => {
                let args = hide_argument_secrets(&launch.args);
                Launch { args, ..launch.clone() }.command_line()
            }
            Transport::Http(remote) | Transport::Sse(remote) => hide_url_secrets(&remote.url),
        }
    }

    pub fn transport_name(&self) -> &'static str {
        match self.transport {
            Transport::Stdio(_) => "stdio",
            Transport::Http(_) => "http",
            Transport::Sse(_) => "sse",
        }
    }
}

impl Launch {
    /// As a person would type it, with nothing hidden: this is what they approve.
    pub fn command_line(&self) -> String {
        std::iter::once(&self.command)
            .chain(&self.args)
            .map(|word| quoted(word))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// Stands for one exact entry, whatever the order of its keys. An approval is tied to it.
pub(crate) fn fingerprint(value: &Value) -> String {
    fn write(value: &Value, out: &mut Sha256) {
        match value {
            Value::Object(map) => {
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort();
                out.update(b"{");
                for key in keys {
                    out.update(Value::String(key.clone()).to_string());
                    out.update(b":");
                    write(&map[key], out);
                    out.update(b",");
                }
                out.update(b"}");
            }
            Value::Array(items) => {
                out.update(b"[");
                for item in items {
                    write(item, out);
                    out.update(b",");
                }
                out.update(b"]");
            }
            simple => out.update(simple.to_string()),
        }
    }
    let mut hash = Sha256::new();
    write(value, &mut hash);
    hash.finalize().iter().take(16).map(|byte| format!("{byte:02x}")).collect()
}

/// `--api-key X`, `--api-key=X` and `Authorization: X` keep only their name. Variables stay,
/// because they show nothing.
fn hide_argument_secrets(args: &[String]) -> Vec<String> {
    let is_secret = |name: &str| {
        let name = name.to_ascii_lowercase();
        ["key", "token", "secret", "password", "auth", "cookie"].iter().any(|word| name.contains(word))
    };
    let is_variable = |value: &str| value.starts_with("${");
    let mut follows_secret_name = false;
    args.iter()
        .map(|arg| {
            let hide = std::mem::take(&mut follows_secret_name) && !arg.starts_with('-');
            if arg.starts_with("https://") || arg.starts_with("http://") {
                return hide_url_secrets(arg);
            }
            if let Some(at) = arg.find(['=', ':']) {
                let (name, value) = arg.split_at(at + 1);
                if (hide || is_secret(name)) && !is_variable(value.trim_start()) {
                    return format!("{name}…");
                }
            } else if arg.starts_with('-') {
                follows_secret_name = is_secret(arg);
            } else if hide && !is_variable(arg) {
                return "…".to_owned();
            }
            arg.clone()
        })
        .collect()
}

/// The name, password and every query value of an address are left out.
fn hide_url_secrets(url: &str) -> String {
    let (base, query) = url.split_once('?').map_or((url, None), |(base, query)| (base, Some(query)));
    let base = match base.split_once("://") {
        Some((scheme, rest)) => {
            let end = rest.find('/').unwrap_or(rest.len());
            match rest[..end].rfind('@') {
                Some(at) => format!("{scheme}://…@{}", &rest[at + 1..]),
                None => base.to_owned(),
            }
        }
        None => base.to_owned(),
    };
    let Some(query) = query else { return base };
    let query: Vec<String> = query
        .split('&')
        .map(|pair| match pair.split_once('=') {
            Some((key, value)) if !value.starts_with("${") => format!("{key}=…"),
            _ => pair.to_owned(),
        })
        .collect();
    format!("{base}?{}", query.join("&"))
}

fn quoted(word: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_./:=@%+,${}\\".contains(c);
    if !word.is_empty() && word.chars().all(plain) {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

struct Entry<'a> {
    name: &'a str,
    map: &'a Map<String, Value>,
}

impl<'a> Entry<'a> {
    fn new(name: &'a str, definition: &'a Value) -> Result<Self, Error> {
        match definition {
            Value::Object(map) => Ok(Self { name, map }),
            _ => Err(Error::Invalid(format!(
                "the MCP server {name:?} must be an object with a command or a url"
            ))),
        }
    }

    fn wrong(&self, key: &str, what: &str) -> Error {
        Error::Invalid(format!("the MCP server {:?}: {key:?} {what}", self.name))
    }

    fn has(&self, key: &str) -> bool {
        self.map.get(key).is_some_and(|value| !value.is_null())
    }

    fn text(&self, key: &str) -> Result<Option<String>, Error> {
        match self.map.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(text)) => Ok(Some(text.clone())),
            Some(_) => Err(self.wrong(key, "must be a text")),
        }
    }

    fn needed(&self, key: &str) -> Result<String, Error> {
        match self.text(key)? {
            Some(text) if !text.trim().is_empty() => Ok(text),
            _ => Err(self.wrong(key, "is missing")),
        }
    }

    fn flag(&self, key: &str) -> Result<bool, Error> {
        match self.map.get(key) {
            None | Some(Value::Null) => Ok(false),
            Some(Value::Bool(flag)) => Ok(*flag),
            Some(_) => Err(self.wrong(key, "must be true or false")),
        }
    }

    fn millis(&self, key: &str) -> Result<Option<Duration>, Error> {
        match self.map.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => match value.as_u64() {
                // Printed by several servers for tools that count seconds. Nothing answers in 60 ms.
                Some(seconds @ 1..1000) => Ok(Some(Duration::from_secs(seconds))),
                Some(millis @ 1000..) => Ok(Some(Duration::from_millis(millis))),
                _ => Err(self.wrong(key, "must be a number of milliseconds above 0")),
            },
        }
    }

    fn texts(&self, key: &str) -> Result<Vec<String>, Error> {
        let wrong = || self.wrong(key, "must be a list of texts");
        match self.map.get(key) {
            None | Some(Value::Null) => Ok(Vec::new()),
            Some(Value::Array(items)) => {
                items.iter().map(|item| item.as_str().map(str::to_owned).ok_or_else(wrong)).collect()
            }
            Some(_) => Err(wrong()),
        }
    }

    /// Numbers and flags are taken as text, because people write `"PORT": 3000`.
    fn pairs(&self, key: &str) -> Result<BTreeMap<String, String>, Error> {
        let wrong = || self.wrong(key, "must be an object of texts");
        match self.map.get(key) {
            None | Some(Value::Null) => Ok(BTreeMap::new()),
            Some(Value::Object(map)) => map
                .iter()
                .map(|(name, value)| match value {
                    Value::String(text) => Ok((name.clone(), text.clone())),
                    Value::Number(_) | Value::Bool(_) => Ok((name.clone(), value.to_string())),
                    _ => Err(wrong()),
                })
                .collect(),
            Some(_) => Err(wrong()),
        }
    }

    fn launch(&self) -> Result<Launch, Error> {
        Ok(Launch {
            command: self.needed("command")?,
            args: self.texts("args")?,
            env: self.pairs("env")?,
            cwd: self.text("cwd")?.map(PathBuf::from),
        })
    }

    fn remote(&self, guessed: bool) -> Result<Remote, Error> {
        let oauth = match self.map.get("oauth") {
            None | Some(Value::Null) => OAuthConfig::default(),
            Some(value) => Entry::new(self.name, value)?.oauth()?,
        };
        Ok(Remote {
            url: self.needed("url")?,
            guessed,
            headers: self.pairs("headers")?,
            headers_helper: self.text("headersHelper")?,
            oauth,
        })
    }

    fn oauth(&self) -> Result<OAuthConfig, Error> {
        let callback_port = match self.map.get("callbackPort") {
            None | Some(Value::Null) => None,
            Some(value) => match value.as_u64().and_then(|port| u16::try_from(port).ok()) {
                Some(port @ 1..) => Some(port),
                _ => return Err(self.wrong("callbackPort", "must be a port from 1 to 65535")),
            },
        };
        let scopes = match self.map.get("scopes") {
            Some(Value::String(text)) => text.split_whitespace().map(str::to_owned).collect(),
            _ => self.texts("scopes")?,
        };
        Ok(OAuthConfig {
            client_id: self.text("clientId")?,
            client_secret: self.text("clientSecret")?,
            callback_port,
            scopes,
            issuer: self.text("issuer")?,
            allow_private_addresses: self.flag("allowPrivateAddresses")?,
        })
    }
}

impl Launch {
    /// Whether a cleared program is this one. It isn't when the files changed since they were read.
    pub(crate) fn is(&self, program: &Program) -> bool {
        let cwd = self.cwd.as_ref().map(|cwd| cwd.to_string_lossy());
        self.command == program.command
            && Some(&self.args) == program.args.as_ref()
            && self.env == program.env
            && cwd.as_deref() == program.cwd.as_deref()
    }
}

// Printed by hand: a value in one of these is often a key, so only names are shown.

impl fmt::Debug for Launch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Launch")
            .field("command", &self.command)
            .field("args", &self.args.len())
            .field("env", &self.env.keys())
            .field("cwd", &self.cwd)
            .finish()
    }
}

impl fmt::Debug for Remote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Remote")
            .field("url", &hide_url_secrets(&self.url))
            .field("headers", &self.headers.keys())
            .field("oauth", &self.oauth)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for OAuthConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OAuthConfig")
            .field("client_id", &self.client_id)
            .field("scopes", &self.scopes)
            .field("issuer", &self.issuer)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn parse(definition: Value) -> Result<ServerConfig, Error> {
        ServerConfig::parse("files", &definition)
    }

    /// CC-790
    #[test]
    fn reads_the_public_mcp_json_form() {
        let config = parse(json!({
            "command": "npx", "args": ["-y", "a server"], "env": {"PORT": 3000, "KEY": "${KEY}"},
            "timeout": 1500, "startupTimeout": 30, "alwaysLoad": true, "enabledTools": ["read"], "unknown": 1
        }))
        .unwrap();
        assert_eq!(config.target(), "npx -y 'a server'");
        assert_eq!(config.timeout, Some(Duration::from_millis(1500)));
        assert_eq!(config.startup_timeout, Some(Duration::from_secs(30)), "too short for milliseconds");
        assert!(config.always_load);
        assert!(config.tools.allows("read") && !config.tools.allows("write"));
        let Transport::Stdio(launch) = config.transport else { panic!("not stdio") };
        assert_eq!(launch.env["PORT"], "3000");
    }

    /// CC-787
    #[test]
    fn a_url_alone_is_http_and_may_fall_back_to_sse() {
        for (kind, guessed) in [(None, true), (Some("http"), false), (Some("streamable-http"), false)] {
            let config = parse(json!({"type": kind, "url": "https://a.example/mcp"})).unwrap();
            let Transport::Http(remote) = config.transport else { panic!("not http") };
            assert_eq!(remote.guessed, guessed);
        }
    }

    #[test]
    fn a_mistake_is_named() {
        for (definition, message) in [
            (json!([]), "the MCP server \"files\" must be an object with a command or a url"),
            (
                json!({}),
                "the MCP server \"files\": \"command\" is missing. A server needs a command or a url",
            ),
            (
                json!({"type": "ws", "url": "x"}),
                "the MCP server \"files\": \"type\" is \"ws\". It can be stdio, http or sse",
            ),
            (json!({"type": "stdio", "url": "x"}), "the MCP server \"files\": \"command\" is missing"),
            (
                json!({"command": "a", "args": "b"}),
                "the MCP server \"files\": \"args\" must be a list of texts",
            ),
            (
                json!({"command": "a", "timeout": 0}),
                "the MCP server \"files\": \"timeout\" must be a number of milliseconds above 0",
            ),
            (
                json!({"url": "a", "oauth": {"callbackPort": 70000}}),
                "the MCP server \"files\": \"callbackPort\" must be a port from 1 to 65535",
            ),
        ] {
            assert_eq!(parse(definition).unwrap_err().to_string(), message);
        }
    }

    /// CC-815, SAFE-185
    #[test]
    fn neither_a_list_nor_debug_output_shows_a_secret() {
        let config = parse(json!({
            "url": "https://me:hunter2@a.example/mcp?key=hunter2&team=${TEAM}",
            "headers": {"Authorization": "Bearer hunter2"}, "oauth": {"clientSecret": "hunter2"}
        }))
        .unwrap();
        assert_eq!(config.target(), "https://…@a.example/mcp?key=…&team=${TEAM}");
        assert!(!format!("{config:?}").contains("hunter2"));
        let args = [
            "--key=hunter2",
            "--token",
            "hunter2",
            "--port",
            "80",
            "--secret",
            "${S}",
            "--header",
            "Authorization: Bearer hunter2",
            "https://me:hunter2@h.example/?k=hunter2",
        ];
        let stdio = parse(json!({"command": "a", "args": args, "env": {"K": "hunter2"}})).unwrap();
        assert!(!format!("{stdio:?}").contains("hunter2"));
        assert_eq!(
            stdio.target(),
            "a '--key=…' --token '…' --port 80 --secret ${S} --header 'Authorization:…' 'https://…@h.example/?k=…'"
        );
    }

    #[test]
    fn a_fingerprint_ignores_the_order_of_keys_and_nothing_else() {
        let first = fingerprint(&json!({"command": "a", "args": ["1", "2"]}));
        assert_eq!(first, fingerprint(&json!({"args": ["1", "2"], "command": "a"})));
        assert_ne!(first, fingerprint(&json!({"command": "a", "args": ["2", "1"]})));
        assert_ne!(first, fingerprint(&json!({"command": "a", "args": ["12"]})));
        assert_eq!(first.len(), 32);
    }
}
