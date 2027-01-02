//! MCP servers other tools on this machine are set up with. Their files are only read.
//!
//! `.mcp.json` is not here: `config` reads it as it is, every time.

use std::{
    fs,
    path::{Path, PathBuf},
};

use blinkcode_protocol::within_reach;
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::{
    Added, Error, Kept, Keys, Scope, ServerConfig, Settings, add_json, find_keys::replace_keys,
    text::one_line,
};

/// Where to look.
#[derive(Debug, Clone)]
pub struct Places {
    pub home: PathBuf,
    /// Where programs keep their settings: `~/Library/Application Support`, `%APPDATA%` or
    /// `~/.config`.
    pub app_settings: PathBuf,
    pub project: Option<PathBuf>,
    /// Where the person is, in the project or below it.
    pub folder: Option<PathBuf>,
    /// Tools whose files nobody may open, by their names in [`Found`].
    pub without: Vec<&'static str>,
}

/// A server found in the settings of another tool.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Found {
    /// The tool, such as `Cursor`.
    pub tool: &'static str,
    pub file: PathBuf,
    pub name: String,
    /// Where it goes: servers of a project stay in this project.
    pub scope: Scope,
    /// The command line or the address, without secrets, to show before importing.
    pub target: String,
    /// In the form of `.mcp.json`. May hold a key the person wrote there.
    #[serde(skip)]
    pub definition: Value,
    /// Why it can't be imported.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Imported {
    Added {
        file: PathBuf,
        /// Where its key is, when the other tool had one in its settings.
        kept: Option<Kept>,
    },
    /// The same server is there already.
    AlreadyThere,
    Skipped {
        reason: String,
    },
}

impl Found {
    /// One we propose ourselves, by its address.
    pub fn suggested(name: &str, address: &str) -> Self {
        Self {
            tool: "",
            file: PathBuf::new(),
            name: name.into(),
            scope: Scope::User,
            target: address.into(),
            definition: json!({"type": "http", "url": address}),
            problem: None,
        }
    }
}

/// Every server of every tool we know, in a fixed order. A file that can't be read is reported
/// as an entry with a problem.
pub fn find_foreign(places: &Places) -> Vec<Found> {
    let Places { home, app_settings, project, folder, without } = places;
    let mut found = Vec::new();
    // In the home folder a file of the project can be one of the person's, which was read already.
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut look = |tool, file: PathBuf, scope, form: Form| {
        if without.contains(&tool) {
            return;
        }
        let Some(file) = within_reach(file) else { return };
        if !matches!(form, Form::ClaudeProject(_)) {
            // The home folder can have two names: by a link, or a short one on Windows.
            let real = file.canonicalize().unwrap_or_else(|_| file.clone());
            if seen.contains(&real) {
                return;
            }
            seen.push(real);
        }
        found.extend(read(tool, file, scope, form));
    };
    look("Claude Code", home.join(".claude.json"), Scope::User, Form::Keyed("mcpServers"));
    // Claude Code knows a project by the folder in which it was started.
    let mut folders: Vec<&PathBuf> = project.iter().chain(folder).collect();
    folders.dedup();
    for folder in folders {
        look("Claude Code", home.join(".claude.json"), Scope::Local, Form::ClaudeProject(folder.clone()));
    }
    look(
        "Claude Desktop",
        app_settings.join("Claude/claude_desktop_config.json"),
        Scope::User,
        Form::Keyed("mcpServers"),
    );
    look("Codex", home.join(".codex/config.toml"), Scope::User, Form::Codex);
    look("Cursor", home.join(".cursor/mcp.json"), Scope::User, Form::Keyed("mcpServers"));
    look("Gemini CLI", home.join(".gemini/settings.json"), Scope::User, Form::Keyed("mcpServers"));
    look("Antigravity", home.join(".gemini/config/mcp_config.json"), Scope::User, Form::Keyed("mcpServers"));
    look("Windsurf", home.join(".codeium/windsurf/mcp_config.json"), Scope::User, Form::Keyed("mcpServers"));
    for name in ["opencode.json", "opencode.jsonc"] {
        look("OpenCode", home.join(".config/opencode").join(name), Scope::User, Form::OpenCode);
    }
    look("VS Code", app_settings.join("Code/User/mcp.json"), Scope::User, Form::Keyed("servers"));
    if let Some(project) = project {
        look("Codex", project.join(".codex/config.toml"), Scope::Local, Form::Codex);
        look("Cursor", project.join(".cursor/mcp.json"), Scope::Local, Form::Keyed("mcpServers"));
        look("Gemini CLI", project.join(".gemini/settings.json"), Scope::Local, Form::Keyed("mcpServers"));
        for folder in [project.clone(), project.join(".opencode")] {
            for name in ["opencode.json", "opencode.jsonc"] {
                look("OpenCode", folder.join(name), Scope::Local, Form::OpenCode);
            }
        }
        look("VS Code", project.join(".vscode/mcp.json"), Scope::Local, Form::Keyed("servers"));
    }
    found
}

/// Add what was found and picked. Running it twice adds nothing twice, and a server that is
/// there under the same name is never replaced. A key goes where [`Keys`] keeps it.
pub async fn import(settings: &dyn Settings, keys: &Keys, picked: &[Found]) -> Vec<Imported> {
    let mut results = Vec::with_capacity(picked.len());
    for found in picked {
        results.push(import_one(settings, keys, found).await);
    }
    results
}

async fn import_one(settings: &dyn Settings, keys: &Keys, found: &Found) -> Imported {
    if let Some(problem) = &found.problem {
        return Imported::Skipped { reason: problem.clone() };
    }
    if let Some(entry) = settings.servers().into_iter().find(|entry| entry.name == found.name) {
        let there = keys.put_back(&entry).await;
        return if same(&there, &found.definition, &found.name) {
            Imported::AlreadyThere
        } else {
            Imported::Skipped { reason: "Another server already uses this name".into() }
        };
    }
    match add_json(settings, keys, found.scope, &found.name, &found.definition).await {
        Ok(Added { file, kept, .. }) => Imported::Added { file, kept },
        Err(error) => Imported::Skipped { reason: error.to_string() },
    }
}

pub(crate) fn same(one: &Value, other: &Value, name: &str) -> bool {
    let read = |definition: &Value| ServerConfig::parse(name, definition).ok().map(|config| config.transport);
    read(one).is_some() && read(one) == read(other)
}

enum Form {
    /// The form of `.mcp.json` under this key, with the small differences of each tool.
    Keyed(&'static str),
    ClaudeProject(PathBuf),
    Codex,
    OpenCode,
}

fn read(tool: &'static str, file: PathBuf, scope: Scope, form: Form) -> Vec<Found> {
    // Not being there is the usual case.
    let Ok(text) = fs::read_to_string(&file) else { return Vec::new() };
    let servers = match servers_in(&text, &form) {
        Ok(servers) => servers,
        Err(problem) => {
            let name = String::new();
            let (target, definition) = (String::new(), Value::Null);
            return vec![Found { tool, file, name, scope, target, definition, problem: Some(problem) }];
        }
    };
    let entries = servers.into_iter().map(|(original, entry)| {
        let name = fitting_name(&original);
        let read = common_form(&entry, &form).and_then(|definition| {
            let config = ServerConfig::parse(&name, &definition).map_err(|error: Error| error.to_string())?;
            // More is hidden than in a list of our own, because the person hasn't said yes to it yet.
            let shown = replace_keys(&definition, &mut |_, _| "…".into());
            let target =
                ServerConfig::parse(&name, &shown).map_or_else(|_| config.target(), |shown| shown.target());
            Ok((target, definition))
        });
        let (target, definition, problem) = match read {
            Ok((target, definition)) => (target, definition, None),
            Err(problem) => (String::new(), Value::Null, Some(problem)),
        };
        Found { tool, file: file.clone(), name, scope, target, definition, problem }
    });
    entries.collect()
}

fn servers_in(text: &str, form: &Form) -> Result<Map<String, Value>, String> {
    let root: Value = match form {
        Form::Codex => toml::from_str(text).map_err(|error| one_line(error.message(), 200))?,
        _ => serde_json::from_str(&without_comments(text)).map_err(|error| error.to_string())?,
    };
    let servers = match form {
        Form::Keyed(key) => root.get(key),
        Form::Codex => root.get("mcp_servers"),
        Form::OpenCode => root.get("mcp").map(|mcp| mcp.get("servers").unwrap_or(mcp)),
        Form::ClaudeProject(project) => root
            .get("projects")
            .and_then(|projects| projects.get(project.to_string_lossy().as_ref()))
            .and_then(|project| project.get("mcpServers")),
    };
    Ok(servers.and_then(Value::as_object).cloned().unwrap_or_default())
}

/// The entry in the form of `.mcp.json`.
fn common_form(entry: &Value, form: &Form) -> Result<Value, String> {
    let entry = entry.as_object().ok_or("The server entry must be an object")?;
    let off = |key: &str, off: bool| entry.get(key) == Some(&Value::Bool(off));
    if off("disabled", true) || off("enabled", false) {
        return Err("Disabled in the source app".into());
    }
    let mut out = Map::new();
    let mut take = |from: &str, to: &str| {
        if let Some(value) = entry.get(from).filter(|value| !value.is_null()) {
            out.entry(to).or_insert_with(|| value.clone());
        }
    };
    for (from, to) in [
        ("args", "args"),
        ("env", "env"),
        ("environment", "env"),
        ("cwd", "cwd"),
        ("url", "url"),
        // Gemini and Windsurf name the address after the transport.
        ("httpUrl", "url"),
        ("serverUrl", "url"),
        ("headers", "headers"),
        ("http_headers", "headers"),
        ("enabled_tools", "enabledTools"),
        ("includeTools", "enabledTools"),
        ("disabled_tools", "disabledTools"),
        ("excludeTools", "disabledTools"),
    ] {
        take(from, to);
    }
    match entry.get("command") {
        // OpenCode has the command and its arguments in one list.
        Some(Value::Array(words)) => {
            let (command, args) = words.split_first().ok_or("The server command is empty")?;
            out.insert("command".into(), command.clone());
            out.insert("args".into(), json!(args));
        }
        Some(command) => drop(out.insert("command".into(), command.clone())),
        None => {}
    }
    let kind = entry.get("type").and_then(Value::as_str);
    if out.contains_key("url") {
        match kind {
            Some("sse") => drop(out.insert("type".into(), json!("sse"))),
            // Some tools mean the old transport by a plain `url`. Without a type both are tried.
            _ if entry.contains_key("url") && kind.is_none() => {}
            _ => drop(out.insert("type".into(), json!("http"))),
        }
    }
    if matches!(form, Form::Keyed(_) | Form::ClaudeProject(_)) {
        // Another tool can write a yes or no there.
        for name in ["headersHelper", "oauth"] {
            if let Some(value) = entry.get(name).filter(|value| value.is_string() || value.is_object()) {
                out.insert(name.into(), value.clone());
            }
        }
    }
    if matches!(form, Form::Codex) {
        codex_extras(entry, &mut out);
    }
    let mut problem = None;
    let out = with_our_variables(Value::Object(out), &mut problem);
    problem.map_or(Ok(out), Err)
}

/// Codex names variables instead of writing values, and counts in seconds.
fn codex_extras(entry: &Map<String, Value>, out: &mut Map<String, Value>) {
    let mut add = |place: &str, name: &str, value: String| {
        let place = out.entry(place).or_insert_with(|| json!({}));
        if let Some(place) = place.as_object_mut() {
            place.entry(name).or_insert_with(|| json!(value));
        }
    };
    for name in
        entry.get("env_vars").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str)
    {
        add("env", name, format!("${{{name}}}"));
    }
    if let Some(name) = entry.get("bearer_token_env_var").and_then(Value::as_str) {
        add("headers", "Authorization", format!("Bearer ${{{name}}}"));
    }
    for (header, name) in entry.get("env_http_headers").and_then(Value::as_object).into_iter().flatten() {
        add("headers", header, format!("${{{}}}", name.as_str().unwrap_or_default()));
    }
    for (from, to) in [("startup_timeout_sec", "startupTimeout"), ("tool_timeout_sec", "timeout")] {
        if let Some(seconds) = entry.get(from).and_then(Value::as_f64).filter(|seconds| *seconds > 0.0) {
            out.insert(to.into(), json!((seconds * 1000.0) as u64));
        }
    }
}

/// `${env:NAME}` and `{env:NAME}` become `${NAME}`. What only an editor can fill in is a problem.
fn with_our_variables(value: Value, problem: &mut Option<String>) -> Value {
    match value {
        Value::String(text) => {
            let text = text.replace("${workspaceFolder}", "${BLINKCODE_PROJECT_DIR}").replace("${env:", "${");
            let text = text.replace("{env:", "${");
            if let Some(at) = text.find("${input:").or_else(|| text.find("{file:")) {
                let end = text[at..].find('}').map_or(text.len(), |end| at + end + 1);
                let asked = one_line(&text[at..end], 80);
                *problem =
                    Some(format!("This server needs a value for {asked} at startup. Add it manually."));
            }
            Value::String(text)
        }
        Value::Array(items) => {
            Value::Array(items.into_iter().map(|item| with_our_variables(item, problem)).collect())
        }
        Value::Object(map) => Value::Object(
            map.into_iter().map(|(key, value)| (key, with_our_variables(value, problem))).collect(),
        ),
        simple => simple,
    }
}

/// Other tools allow spaces and more in names.
fn fitting_name(name: &str) -> String {
    let mut fitting = String::new();
    for c in name.trim().chars().take(64) {
        let c = if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '-' };
        if !(c == '_' && fitting.ends_with('_')) {
            fitting.push(c);
        }
    }
    fitting
}

/// JSON as editors write it: with comments and a comma after the last entry.
fn without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    let mut in_text = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' if in_text => {
                out.push(c);
                out.extend(chars.next());
            }
            '"' => {
                in_text = !in_text;
                out.push(c);
            }
            '/' if !in_text && chars.peek() == Some(&'/') => while chars.next_if(|c| *c != '\n').is_some() {},
            '/' if !in_text && chars.next_if_eq(&'*').is_some() => {
                let mut last = ' ';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
            }
            '}' | ']' if !in_text => {
                let kept = out.trim_end().len();
                if out[..kept].ends_with(',') {
                    out.truncate(kept - 1);
                }
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out
}

/// The part of [`Places`] that depends on the system.
impl Places {
    pub fn new(home: &Path, project: Option<PathBuf>, environment: impl Fn(&str) -> Option<String>) -> Self {
        let app_settings = if cfg!(target_os = "macos") {
            home.join("Library/Application Support")
        } else if cfg!(windows) {
            environment("APPDATA").map_or_else(|| home.join("AppData/Roaming"), PathBuf::from)
        } else {
            environment("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from)
        };
        let folder = std::env::current_dir().ok();
        Self { home: home.to_owned(), app_settings, project, folder, without: Vec::new() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editors_write_json_with_comments() {
        let text =
            "\u{feff}{ // one\n \"a\": \"http://x/*y*/\", /* two\n */ \"b\": [1, 2,],\n \"c\": \"\\\"//\", }";
        let value: Value = serde_json::from_str(&without_comments(text)).unwrap();
        assert_eq!(value, json!({"a": "http://x/*y*/", "b": [1, 2], "c": "\"//"}));
    }

    #[test]
    fn variables_of_other_tools_become_ours() {
        let mut problem = None;
        let entry = json!({"args": ["${workspaceFolder}/x", "${env:KEY}", "Bearer {env:KEY}"]});
        assert_eq!(
            with_our_variables(entry, &mut problem),
            json!({"args": ["${BLINKCODE_PROJECT_DIR}/x", "${KEY}", "Bearer ${KEY}"]})
        );
        assert_eq!(problem, None);
        with_our_variables(json!("a ${input:token}"), &mut problem);
        assert!(problem.unwrap().contains("${input:token}"));
    }
}
