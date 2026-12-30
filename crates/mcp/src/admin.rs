//! What `blinkcode mcp add`, `add-json`, `remove` and `reset` do. `list` and `get` show
//! [`Mcp::servers`](crate::Mcp::servers); `login` and `logout` are [`Mcp::sign_in`](crate::Mcp::sign_in)
//! and [`Mcp::sign_out`](crate::Mcp::sign_out).

use std::path::PathBuf;

use serde_json::{Map, Value, json};

use crate::{Error, Scope, ServerConfig, ServerEntry, Settings};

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

/// Add a server and say which file it went to. Fails when the scope already has that name.
pub fn add(settings: &dyn Settings, scope: Scope, name: &str, server: &NewServer) -> Result<PathBuf, Error> {
    add_json(settings, scope, name, &definition(server)?)
}

/// The same with an entry in the form of `.mcp.json`.
pub fn add_json(settings: &dyn Settings, scope: Scope, name: &str, entry: &Value) -> Result<PathBuf, Error> {
    check_name(name)?;
    check_scope(scope)?;
    ServerConfig::parse(name, entry)?;
    if settings.servers().iter().any(|other| other.scope == scope && other.name == name) {
        return Err(Error::Invalid(format!(
            "there is already an MCP server named {name:?} there. Remove it first with `blinkcode mcp remove {name}`"
        )));
    }
    let file = settings.write_server(scope, name, Some(entry))?;
    // The person has just written it, so they needn't be asked about it.
    let entry =
        ServerEntry { name: name.to_owned(), scope, definition: entry.clone(), file: None, approved: false };
    settings.change_choices(&mut |choices| {
        choices.refused_servers.remove(name);
        choices.approved_servers.insert(name.to_owned(), entry.fingerprint());
    })?;
    Ok(file)
}

/// Remove a server. Without a scope the name must be in one place only.
pub fn remove(settings: &dyn Settings, scope: Option<Scope>, name: &str) -> Result<PathBuf, Error> {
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
            settings.write_server(scope, name, None)
        }
        _ => {
            let places: Vec<&str> = found.iter().map(|scope| scope_name(*scope)).collect();
            Err(Error::Invalid(format!(
                "{name:?} is configured in several places. Say which one with `--scope {}`",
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
            "give a command or an address, such as `blinkcode mcp add files -- npx server`".into(),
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
            return Err(Error::Invalid(format!("{flag} is only for a server with an address")));
        }
        let mut entry = json!({"type": "stdio", "command": first, "args": rest});
        if !server.env.is_empty() {
            entry["env"] = Value::Object(pairs(&server.env, '=', "KEY=value")?);
        }
        return Ok(entry);
    }
    if !is_address {
        return Err(Error::Invalid(format!(
            "{first:?} is not an address. It must begin with https:// or http://"
        )));
    }
    if !rest.is_empty() {
        return Err(Error::Invalid(
            "a server with an address takes no arguments. Use `--header` for a header".into(),
        ));
    }
    if !server.env.is_empty() {
        return Err(Error::Invalid("an environment value is only for a server that is a command".into()));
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
            _ => Err(Error::Invalid(format!("a value is not in the form `{form}`"))),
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
            Err(Error::Invalid("this server is set by your company and can't be changed here".into()))
        }
        Scope::Session => {
            Err(Error::Invalid("this server was given on the command line and is not saved".into()))
        }
        Scope::Plugin => {
            Err(Error::Invalid("this server belongs to a plugin. Switch it off, or remove the plugin".into()))
        }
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
        fn clear_to_start(
            &self,
            _: &ServerEntry,
            _: &std::path::Path,
        ) -> Result<crate::Clearance, crate::Held> {
            Ok(crate::Clearance::new(|| true))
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
    }

    fn words(text: &str) -> Vec<String> {
        text.split(' ').map(str::to_owned).collect()
    }

    /// CC-786, CC-787, CX-029
    #[test]
    fn adds_a_command_and_an_address() {
        let settings = Memory::default();
        let command =
            NewServer { target: words("npx server -v"), env: vec!["A=b=c".into()], ..Default::default() };
        add(&settings, Scope::Local, "one", &command).unwrap();
        let address = NewServer {
            target: words("https://a.example/mcp"),
            headers: vec!["X-Team: blue: 1".into()],
            client_id: Some("me".into()),
            ..Default::default()
        };
        add(&settings, Scope::User, "two", &address).unwrap();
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

    #[test]
    fn a_wrong_add_changes_nothing_and_shows_no_value() {
        let settings = Memory::default();
        let try_add = |name: &str, server: NewServer| {
            add(&settings, Scope::User, name, &server).unwrap_err().to_string()
        };
        let target = words("npx");
        assert!(
            try_add("a b", NewServer { target: target.clone(), ..Default::default() })
                .contains("can't be the name")
        );
        assert!(
            try_add("a__b", NewServer { target: target.clone(), ..Default::default() })
                .contains("single `_`")
        );
        assert!(try_add("a", NewServer::default()).contains("give a command or an address"));
        let secret = NewServer { target: target.clone(), env: vec!["hunter2".into()], ..Default::default() };
        assert_eq!(try_add("a", secret), "a value is not in the form `KEY=value`");
        let http = NewServer { transport: Some("http".into()), target, ..Default::default() };
        assert!(try_add("a", http).contains("is not an address"));
        assert!(settings.servers().is_empty());
    }

    /// CC-789
    #[test]
    fn a_name_in_two_places_needs_a_scope_to_be_removed() {
        let settings = Memory::default();
        let entry = json!({"command": "a"});
        add_json(&settings, Scope::User, "a", &entry).unwrap();
        add_json(&settings, Scope::Project, "a", &entry).unwrap();
        assert!(add_json(&settings, Scope::User, "a", &entry).unwrap_err().to_string().contains("already"));
        assert!(
            remove(&settings, None, "a")
                .unwrap_err()
                .to_string()
                .contains("--scope user` or `--scope project")
        );
        remove(&settings, Some(Scope::User), "a").unwrap();
        remove(&settings, None, "a").unwrap();
        assert_eq!(
            remove(&settings, None, "a").unwrap_err().to_string(),
            "there is no MCP server named \"a\""
        );
    }

    #[test]
    fn a_company_server_stays() {
        let settings = Memory::default();
        settings.write_server(Scope::Managed, "a", Some(&json!({"command": "a"}))).unwrap();
        assert!(remove(&settings, None, "a").unwrap_err().to_string().contains("your company"));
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
}
