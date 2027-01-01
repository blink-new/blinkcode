//! What `blinkcode mcp add`, `add-json`, `remove` and `reset` do. `list` and `get` show
//! [`Mcp::servers`](crate::Mcp::servers); `login` and `logout` are [`Mcp::sign_in`](crate::Mcp::sign_in)
//! and [`Mcp::sign_out`](crate::Mcp::sign_out).

use std::path::PathBuf;

use serde_json::{Map, Value, json};

use crate::{
    Error, Kept, Keys, Scope, ServerConfig, ServerEntry, Settings,
    find_keys::{has_keys, replace_keys},
    keys::has_references,
};

/// The arguments of `blinkcode mcp add`. Can't be printed, because its values are often keys.
#[derive(Clone, Default)]
pub struct NewServer {
    /// `stdio`, `http` or `sse`. Without it, an address means `http` and the rest a command.
    pub transport: Option<String>,
    /// The command with its arguments, or the address alone.
    pub target: Vec<String>,
    /// Each `NAME=value`.
    pub env: Vec<String>,
    /// Each `Name: value`.
    pub headers: Vec<String>,
    pub client_id: Option<String>,
    pub callback_port: Option<u16>,
}

/// Where a new server went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Added {
    pub file: PathBuf,
    /// Where its keys are, when somebody wrote one out. The file holds only a reference.
    pub kept: Option<Kept>,
    /// The command line of one that is a program, without its keys.
    pub runs: Option<String>,
}

/// Add a server. Fails when the scope already has that name.
pub async fn add(
    settings: &dyn Settings,
    keys: &Keys,
    scope: Scope,
    name: &str,
    server: &NewServer,
) -> Result<Added, Error> {
    add_json(settings, keys, scope, name, &definition(server)?).await
}

/// The same with an entry in the form of `.mcp.json`.
pub async fn add_json(
    settings: &dyn Settings,
    keys: &Keys,
    scope: Scope,
    name: &str,
    entry: &Value,
) -> Result<Added, Error> {
    check_name(name)?;
    check_scope(scope)?;
    ServerConfig::parse(name, entry)?;
    if settings.servers().iter().any(|other| other.scope == scope && other.name == name) {
        return Err(Error::Invalid(format!(
            "An MCP server named {name:?} already exists. Remove it first with `blinkcode mcp remove {name}`."
        )));
    }
    if has_references(entry) {
        return Err(Error::Invalid(
            "This key reference belongs to another server entry. Provide the key itself or use an environment variable.".into(),
        ));
    }
    if scope == Scope::Project && has_keys(entry) {
        return Err(Error::Invalid(format!(
            "This entry contains a key, and the file is shared with everyone on the project. Store the key in an \
             environment variable and use its name here.\n  {}",
            line_with_variables(name, entry)
        )));
    }
    let (entry, kept) = match keys.keep(name, entry).await? {
        Some((entry, kept)) => (entry, Some(kept)),
        None => (entry.clone(), None),
    };
    let written = settings.write_server(scope, name, Some(&entry));
    let file = match written {
        Ok(file) => file,
        Err(error) => {
            // Nothing refers to it.
            keys.forget(scope, &entry).await.ok();
            return Err(error);
        }
    };
    let config = ServerConfig::parse(name, &entry).ok();
    let runs = config.filter(|config| config.transport_name() == "stdio").map(|config| config.target());
    // The person has just written it, so they needn't be asked about it.
    let entry = ServerEntry { name: name.to_owned(), scope, definition: entry, file: None, approved: false };
    settings.change_choices(&mut |choices| {
        choices.refused_servers.remove(name);
        choices.approved_servers.insert(name.to_owned(), entry.fingerprint());
    })?;
    Ok(Added { file, kept, runs })
}

/// The command that adds this server for the project, with `${NAME}` for each key.
fn line_with_variables(name: &str, entry: &Value) -> String {
    let own: String =
        name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { '_' }).collect();
    let mut count = 0;
    let entry = replace_keys(entry, &mut |variable, _| match variable {
        Some(variable) => format!("${{{variable}}}"),
        None => {
            count += 1;
            if count == 1 { format!("${{{own}_KEY}}") } else { format!("${{{own}_KEY_{count}}}") }
        }
    });
    let start = "blinkcode mcp add";
    let texts = |field: &str| -> Vec<(String, String)> {
        let pairs = entry[field].as_object().into_iter().flatten();
        pairs
            .map(|(name, value)| (name.clone(), value.as_str().map_or(value.to_string(), str::to_owned)))
            .collect()
    };
    let known = ["type", "command", "args", "env", "url", "headers"];
    let is_simple = entry.as_object().is_some_and(|entry| entry.keys().all(|key| known.contains(&&**key)));
    let mut words: Vec<String> = Vec::new();
    match (entry["url"].as_str(), entry["command"].as_str()) {
        (Some(url), _) if is_simple => {
            if entry["type"] == "sse" {
                words.push("--transport sse".into());
            }
            words.push(name.into());
            words.push(in_quotes(url));
            words.extend(
                texts("headers")
                    .iter()
                    .map(|(name, value)| format!("--header {}", in_quotes(&format!("{name}: {value}")))),
            );
        }
        (None, Some(command)) if is_simple => {
            words.push(name.into());
            words.extend(
                texts("env")
                    .iter()
                    .map(|(name, value)| format!("--env {}", in_quotes(&format!("{name}={value}")))),
            );
            words.push("--".into());
            words.push(in_quotes(command));
            let args = entry["args"].as_array().into_iter().flatten();
            words.extend(args.filter_map(Value::as_str).map(in_quotes));
        }
        _ => return format!("{start}-json --scope project {name} {}", in_quotes(&entry.to_string())),
    }
    format!("{start} --scope project {}", words.join(" "))
}

/// For a shell, which must not fill in the variables itself.
fn in_quotes(word: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_./:=@%+,".contains(c);
    if !word.is_empty() && word.chars().all(plain) {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// Remove a server and forget its keys. Without a scope the name must be in one place only.
pub async fn remove(
    settings: &dyn Settings,
    keys: &Keys,
    scope: Option<Scope>,
    name: &str,
) -> Result<PathBuf, Error> {
    let servers = settings.servers();
    let found: Vec<Scope> = servers
        .iter()
        .filter(|entry| entry.name == name && scope.is_none_or(|scope| scope == entry.scope))
        .map(|entry| entry.scope)
        .collect();
    match found[..] {
        [] => {
            let mut known: Vec<String> = servers.into_iter().map(|entry| entry.name).collect();
            known.sort();
            known.dedup();
            Err(Error::UnknownServer { name: name.to_owned(), known })
        }
        [scope] => {
            check_scope(scope)?;
            let entry = servers.iter().find(|entry| entry.name == name && entry.scope == scope);
            let file = settings.write_server(scope, name, None)?;
            if let Some(entry) = entry {
                keys.forget(scope, &entry.definition).await?;
            }
            Ok(file)
        }
        _ => {
            let places: Vec<&str> = found.iter().map(|scope| scope_name(*scope)).collect();
            Err(Error::Invalid(format!(
                "{name:?} is configured in multiple places. Choose one with `--scope {}`.",
                places.join("` or `--scope ")
            )))
        }
    }
}

/// Forget which servers of this project were approved or refused, so that each is asked about
/// again.
pub fn reset(settings: &dyn Settings) -> Result<(), Error> {
    settings.change_choices(&mut |choices| {
        choices.approved_servers.clear();
        choices.refused_servers.clear();
    })
}

fn definition(server: &NewServer) -> Result<Value, Error> {
    let Some((first, rest)) = server.target.split_first() else {
        return Err(Error::Invalid(
            "Enter a command or URL, such as `blinkcode mcp add files -- npx server`".into(),
        ));
    };
    let is_address = first.starts_with("https://") || first.starts_with("http://");
    let transport = match server.transport.as_deref() {
        Some(transport) => transport,
        None if is_address => "http",
        None => "stdio",
    };
    if transport == "stdio" {
        if let Some(flag) =
            [("a header", !server.headers.is_empty()), ("a client id", server.client_id.is_some())]
                .iter()
                .find_map(|(what, given)| given.then_some(*what))
        {
            return Err(Error::Invalid(format!("Only remote servers support {flag}")));
        }
        let mut entry = json!({"type": "stdio", "command": first, "args": rest});
        if !server.env.is_empty() {
            entry["env"] = Value::Object(pairs(&server.env, '=', "KEY=value")?);
        }
        return Ok(entry);
    }
    if !is_address {
        return Err(Error::Invalid(format!(
            "Invalid server URL {first:?}. Start it with https:// or http://."
        )));
    }
    if !rest.is_empty() {
        return Err(Error::Invalid(
            "Remote servers don't accept command arguments. Use `--header` to set a header.".into(),
        ));
    }
    if !server.env.is_empty() {
        return Err(Error::Invalid("Only local server commands accept environment variables".into()));
    }
    let mut entry = json!({"type": transport, "url": first});
    if !server.headers.is_empty() {
        entry["headers"] = Value::Object(pairs(&server.headers, ':', "Name: value")?);
    }
    let mut oauth = Map::new();
    if let Some(client_id) = &server.client_id {
        oauth.insert("clientId".into(), json!(client_id));
    }
    if let Some(port) = server.callback_port {
        oauth.insert("callbackPort".into(), json!(port));
    }
    if !oauth.is_empty() {
        entry["oauth"] = Value::Object(oauth);
    }
    Ok(entry)
}

/// The value itself is left out of the error: it is often a key.
fn pairs(given: &[String], separator: char, form: &str) -> Result<Map<String, Value>, Error> {
    given
        .iter()
        .map(|pair| match pair.split_once(separator) {
            Some((name, value)) if !name.trim().is_empty() => {
                Ok((name.trim().to_owned(), json!(value.trim())))
            }
            _ => Err(Error::Invalid(format!("Use the format `{form}`"))),
        })
        .collect()
}

/// A tool is `mcp__server__tool`, so `__` in a name would let one server pass for another.
fn check_name(name: &str) -> Result<(), Error> {
    let fits = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
    if name.is_empty() || name.len() > 64 || !name.chars().all(fits) || name.contains("__") {
        return Err(Error::Invalid(format!(
            "{name:?} can't be the name of a server. Use up to 64 letters, digits, `-`, `.` and single `_`"
        )));
    }
    Ok(())
}

fn check_scope(scope: Scope) -> Result<(), Error> {
    match scope {
        Scope::Local | Scope::Project | Scope::User => Ok(()),
        Scope::Managed => {
            Err(Error::Invalid("Your company manages this server, so it can't be changed here".into()))
        }
        Scope::Session => {
            Err(Error::Invalid("This server was specified on the command line and isn't saved".into()))
        }
        Scope::Plugin => Err(Error::Invalid(
            "A plugin provides this server. Disable the server or remove the plugin.".into(),
        )),
    }
}

fn scope_name(scope: Scope) -> &'static str {
    match scope {
        Scope::Managed => "managed",
        Scope::Session => "session",
        Scope::Local => "local",
        Scope::Project => "project",
        Scope::User => "user",
        Scope::Plugin => "plugin",
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::Choices;

    #[derive(Default)]
    struct Memory(Mutex<(Vec<ServerEntry>, Choices)>);

    impl Settings for Memory {
        fn servers(&self) -> Vec<ServerEntry> {
            self.0.lock().unwrap().0.clone()
        }
        fn project_is_trusted(&self) -> bool {
            true
        }
        fn choices(&self) -> Choices {
            self.0.lock().unwrap().1.clone()
        }
        fn change_choices(&self, change: &mut dyn FnMut(&mut Choices)) -> Result<(), Error> {
            change(&mut self.0.lock().unwrap().1);
            Ok(())
        }
        fn write_server(&self, scope: Scope, name: &str, entry: Option<&Value>) -> Result<PathBuf, Error> {
            let servers = &mut self.0.lock().unwrap().0;
            servers.retain(|other| (other.scope, other.name.as_str()) != (scope, name));
            servers.extend(entry.map(|definition| ServerEntry {
                name: name.into(),
                scope,
                definition: definition.clone(),
                file: None,
                approved: false,
            }));
            Ok(PathBuf::from("settings"))
        }
        fn clear_to_start(&self, _: &ServerEntry) -> Result<blinkcode_config::Cleared, crate::Refusal> {
            Err("nothing starts here".to_owned().into())
        }
    }

    /// Nothing here has one to keep.
    fn keys() -> Keys {
        Keys::new(crate::SecretPlace::new(None, std::path::Path::new("/nowhere")))
    }

    fn words(text: &str) -> Vec<String> {
        text.split(' ').map(str::to_owned).collect()
    }

    /// CC-786, CC-787, CX-029
    #[tokio::test]
    async fn adds_a_command_and_an_address() {
        let settings = Memory::default();
        let command =
            NewServer { target: words("npx server -v"), env: vec!["A=b=c".into()], ..Default::default() };
        add(&settings, &keys(), Scope::Local, "one", &command).await.unwrap();
        let address = NewServer {
            target: words("https://a.example/mcp"),
            headers: vec!["X-Team: blue: 1".into()],
            client_id: Some("me".into()),
            ..Default::default()
        };
        add(&settings, &keys(), Scope::User, "two", &address).await.unwrap();
        let entries = settings.servers();
        assert_eq!(
            entries[0].definition,
            json!({"type": "stdio", "command": "npx", "args": ["server", "-v"], "env": {"A": "b=c"}})
        );
        assert_eq!(
            entries[1].definition,
            json!({"type": "http", "url": "https://a.example/mcp", "headers": {"X-Team": "blue: 1"}, "oauth": {"clientId": "me"}})
        );
    }

    #[tokio::test]
    async fn a_wrong_add_changes_nothing_and_shows_no_value() {
        let settings = Memory::default();
        let try_add = async |name: &str, server: NewServer| {
            add(&settings, &keys(), Scope::User, name, &server).await.unwrap_err().to_string()
        };
        let target = words("npx");
        assert!(
            try_add("a b", NewServer { target: target.clone(), ..Default::default() })
                .await
                .contains("can't be the name")
        );
        assert!(
            try_add("a__b", NewServer { target: target.clone(), ..Default::default() })
                .await
                .contains("single `_`")
        );
        assert!(try_add("a", NewServer::default()).await.contains("Enter a command or URL"));
        let secret = NewServer { target: target.clone(), env: vec!["hunter2".into()], ..Default::default() };
        assert_eq!(try_add("a", secret).await, "Use the format `KEY=value`");
        let http = NewServer { transport: Some("http".into()), target, ..Default::default() };
        assert!(try_add("a", http).await.contains("Invalid server URL"));
        assert!(settings.servers().is_empty());
    }

    /// CC-789
    #[tokio::test]
    async fn a_name_in_two_places_needs_a_scope_to_be_removed() {
        let settings = Memory::default();
        let entry = json!({"command": "a"});
        add_json(&settings, &keys(), Scope::User, "a", &entry).await.unwrap();
        add_json(&settings, &keys(), Scope::Project, "a", &entry).await.unwrap();
        assert!(
            add_json(&settings, &keys(), Scope::User, "a", &entry)
                .await
                .unwrap_err()
                .to_string()
                .contains("already")
        );
        assert!(
            remove(&settings, &keys(), None, "a")
                .await
                .unwrap_err()
                .to_string()
                .contains("--scope user` or `--scope project")
        );
        remove(&settings, &keys(), Some(Scope::User), "a").await.unwrap();
        remove(&settings, &keys(), None, "a").await.unwrap();
        assert_eq!(
            remove(&settings, &keys(), None, "a").await.unwrap_err().to_string(),
            "No MCP server named \"a\""
        );
    }

    #[tokio::test]
    async fn a_company_server_stays() {
        let settings = Memory::default();
        settings.write_server(Scope::Managed, "a", Some(&json!({"command": "a"}))).unwrap();
        assert!(
            remove(&settings, &keys(), None, "a").await.unwrap_err().to_string().contains("Your company")
        );
    }

    /// CC-792
    #[test]
    fn reset_forgets_approvals_and_keeps_the_switches() {
        let settings = Memory::default();
        settings
            .change_choices(&mut |choices| {
                choices.approved_servers.insert("a".into(), "1".into());
                choices.refused_servers.insert("b".into(), "2".into());
                choices.disabled_servers.insert("c".into());
            })
            .unwrap();
        reset(&settings).unwrap();
        let choices = settings.choices();
        assert!(choices.approved_servers.is_empty() && choices.refused_servers.is_empty());
        assert!(choices.disabled_servers.contains("c"));
    }

    /// A saved key belongs to one server. A different address needs a new entry.
    #[tokio::test]
    async fn a_changed_address_explains_how_to_replace_the_key() {
        let folder = tempfile::tempdir().unwrap();
        let keys = Keys::new(crate::SecretPlace::new(None, folder.path()));
        let settings = Memory::default();
        let definition = json!({"url": "https://a.example/mcp", "headers": {"X-Api-Key": "test"}});
        add_json(&settings, &keys, Scope::User, "docs", &definition).await.unwrap();
        let mut entry = settings.servers().remove(0);
        entry.definition["url"] = json!("https://b.example/mcp");
        let server = ServerConfig::parse(&entry.name, &entry.definition).unwrap();
        assert_eq!(
            keys.read(&entry, &server.transport).await.unwrap_err(),
            "The saved key belongs to a different server, address or program. Add the server again."
        );
    }

    /// A shell must not fill in the variables of a line we propose.
    #[tokio::test]
    async fn a_key_for_the_project_is_refused_with_a_line_to_use() {
        let settings = Memory::default();
        let refused = async |entry: Value| {
            let added = add_json(&settings, &keys(), Scope::Project, "my-docs", &entry).await;
            let said = added.unwrap_err().to_string();
            assert!(!said.contains("hunter2"), "{said}");
            said.lines().last().unwrap().trim().to_owned()
        };
        assert_eq!(
            refused(json!({"type": "http", "url": "https://a.example/mcp?key=hunter2", "headers": {"Authorization": "Bearer hunter2"}})).await,
            "blinkcode mcp add --scope project my-docs 'https://a.example/mcp?key=${MY_DOCS_KEY_2}' --header 'Authorization: Bearer ${MY_DOCS_KEY}'"
        );
        assert_eq!(
            refused(json!({"command": "npx", "args": ["a server"], "env": {"DOCS_TOKEN": "hunter2"}})).await,
            "blinkcode mcp add --scope project my-docs --env 'DOCS_TOKEN=${DOCS_TOKEN}' -- npx 'a server'"
        );
        let more = refused(json!({"command": "npx", "env": {"A_KEY": "hunter2"}, "timeout": 5})).await;
        assert!(more.starts_with("blinkcode mcp add-json --scope project my-docs '{"), "{more}");
        assert!(settings.servers().is_empty());
    }
}
