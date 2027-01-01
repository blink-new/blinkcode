//! A change to our own settings that an agent makes for the person. The agent never sees the file: it says what it
//! wants, and here that becomes the lines that go and come, what they open, and what of them has no effect. So a
//! key that stands in the file goes to no model, whatever the person answers.

use blinkcode_protocol::{PermissionMode, SettingsRow};
use serde_json::{Map, Value};

use crate::{
    Config, Customization, Edit, Level, McpServer, Origin,
    check::{fields_of, nearest},
    config::WriteError,
    effect,
    jsonc::{self, read_json},
    secrets::{has_secret, hide_secrets},
    settings::Settings,
    shape::{Field, Merge, Shape, Shaped, Who},
};

/// What was asked for, as it would be written now.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub level: Level,
    edits: Vec<Edit>,
    /// What brings everything back as it was.
    back: Vec<Edit>,
    /// Groups that weren't there before, such as `screen`.
    made: Vec<Vec<String>>,
    /// What goes and what comes, without the keys.
    pub rows: Vec<SettingsRow>,
    /// What can happen afterwards that can't now, one sentence each.
    pub opens: Vec<String>,
    /// What would be written and wouldn't count, and why.
    pub idle: Vec<String>,
}

impl Change {
    /// The settings it is about, such as `providers.mine`.
    pub fn names(&self) -> String {
        let mut names: Vec<String> = Vec::new();
        for edit in &self.edits {
            let name = path_of(edit).join(".");
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names.join(", ")
    }

    /// What takes it back from this text. A group that came with it goes when nothing else is in it.
    fn back_from(&self, text: &str) -> Vec<Edit> {
        let mut edits = self.back.clone();
        let text = edits.iter().try_fold(text.to_owned(), |text, edit| jsonc::edit(&text, edit));
        let Some(there) = text.ok().and_then(|text| read_json(&text).ok()) else { return edits };
        for group in &self.made {
            if group.iter().try_fold(&there, |at, name| at.get(name)).is_some_and(holds_nothing) {
                edits.push(Edit::Remove(group.clone()));
            }
        }
        edits
    }

    /// Whether a person who said yes to one of them said it to the other.
    pub fn is_the_same(&self, other: &Self) -> bool {
        (self.level, &self.edits, &self.rows, &self.opens, &self.idle)
            == (other.level, &other.edits, &other.rows, &other.opens, &other.idle)
    }

    /// Every key that gets another value.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.rows.iter().map(|row| row.key.as_str())
    }
}

/// Is this behind the name of the guide the wish for a change, and not a question?
pub fn is_change(words: &str) -> bool {
    matches!(words.split_whitespace().next(), Some("set" | "remove"))
}

impl Config {
    /// Reads `set {…}` or `remove {…}`, with `project` or `local` before the braces for the files of the project.
    /// Says in words for a model what is wrong with it. Writes nothing.
    pub fn plan_change(&self, words: &str) -> Result<Change, String> {
        let (head, json) = words.split_at(words.find('{').unwrap_or(words.len()));
        let head: Vec<&str> = head.split_whitespace().collect();
        let (removes, level) = match head[..] {
            ["set"] => (false, Level::User),
            ["remove"] => (true, Level::User),
            ["set", "project"] => (false, Level::Project),
            ["remove", "project"] => (true, Level::Project),
            ["set", "local"] => (false, Level::ProjectLocal),
            ["remove", "local"] => (true, Level::ProjectLocal),
            _ => {
                return Err("Write `set {…}` or `remove {…}`, with the settings as they stand in the file. \
                            `set project {…}` is for everybody in this project, and `set local {…}` for the person \
                            in this project."
                    .into());
            }
        };
        let wish = match read_json(json) {
            Ok(Value::Object(wish)) if !wish.is_empty() => wish,
            Ok(_) => return Err("There is nothing in the braces.".into()),
            Err(why) => return Err(format!("What stands behind `{}` can't be read: {why}", head.join(" "))),
        };
        let mut plan = Plan { config: self, level, removes, edits: Vec::new() };
        plan.walk(&wish, fields_of(&Settings::SHAPE), &mut Vec::new())?;
        self.as_change(level, plan.edits)
    }

    fn as_change(&self, level: Level, edits: Vec<Edit>) -> Result<Change, String> {
        let mut change = Change {
            level,
            edits: Vec::new(),
            back: Vec::new(),
            made: Vec::new(),
            rows: Vec::new(),
            opens: Vec::new(),
            idle: Vec::new(),
        };
        for edit in edits {
            let (rows, back) = self.rows_of(level, &edit);
            if rows.is_empty() {
                continue;
            }
            let opens = opens(self, &edit, &rows);
            change
                .opens
                .extend(opens.into_iter().filter(|text| !change.opens.contains(text)).collect::<Vec<_>>());
            change.idle.extend(self.why_idle(level, &edit));
            change.rows.extend(rows);
            change.back.insert(0, back);
            let path = path_of(&edit);
            let made = (1..path.len()).map(|depth| &path[..depth]);
            let made = made.chain([path]).find(|group| self.there(level, group).is_none());
            if let Some(made) = made.filter(|group| !change.made.iter().any(|known| known == group)) {
                change.made.push(made.to_vec());
            }
            change.edits.push(edit);
        }
        if change.edits.is_empty() {
            return Err("All of it is so already. Nothing has to be changed.".into());
        }
        // Whatever the file wouldn't take is said now, and not after the question.
        self.would_write(level, &change.edits).map_err(|error| error.to_string())?;
        Ok(change)
    }

    /// Writes it. What was shown has to be what happens, so a file that changed meanwhile is looked at again.
    pub fn make_change(&self, change: &Change) -> Result<Self, WriteError> {
        self.write(change.level, &change.edits)
    }

    /// Everything back as it was before. What somebody wrote there since then stays.
    pub fn take_back(&self, change: &Change) -> Result<Self, WriteError> {
        if change.edits.iter().any(|edit| !self.rows_of(change.level, edit).0.is_empty()) {
            return Err(WriteError::Refused {
                file: self.file_of(change.level).unwrap_or_default(),
                message: format!("{} was changed again since then, so it stays", change.names()),
            });
        }
        self.change(change.level, |text| change.back_from(text), false)
    }

    /// What this level's own file has there now.
    fn there(&self, level: Level, path: &[String]) -> Option<Value> {
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        let file = self.file_of(level);
        let is_ours = |origin: &Origin| origin.level == level && Some(&origin.file) == file.as_ref();
        self.explain_at(&path).into_iter().find(|found| is_ours(&found.origin)).map(|found| found.value)
    }

    fn rows_of(&self, level: Level, edit: &Edit) -> (Vec<SettingsRow>, Edit) {
        let row = |key: &str, before: Option<&Value>, after: Option<&Value>| SettingsRow {
            key: key.to_owned(),
            before: before.map(|value| shown(key, value)),
            after: after.map(|value| shown(key, value)),
        };
        match edit {
            Edit::Add(path, value) | Edit::Drop(path, value) => {
                let there = self.there(level, path);
                let has = there.as_ref().and_then(Value::as_array).is_some_and(|all| all.contains(value));
                let (key, adds) = (path.join("."), matches!(edit, Edit::Add(..)));
                let rows = match adds {
                    true if !has => vec![row(&key, None, Some(value))],
                    false if has => vec![row(&key, Some(value), None)],
                    _ => Vec::new(),
                };
                let (path, value) = (path.clone(), value.clone());
                (rows, if adds { Edit::Drop(path, value) } else { Edit::Add(path, value) })
            }
            Edit::Set(path, _) | Edit::Remove(path) => {
                let before = self.there(level, path);
                let after = if let Edit::Set(_, value) = edit { Some(value) } else { None };
                let (mut old, mut new) = (Vec::new(), Vec::new());
                before.iter().for_each(|value| leaves(value, &path.join("."), &mut old));
                after.iter().for_each(|value| leaves(value, &path.join("."), &mut new));
                let find = |all: &[(String, Value)], key: &str| {
                    all.iter().find(|(name, _)| name == key).map(|(_, value)| value.clone())
                };
                let mut rows = Vec::new();
                for (key, value) in &old {
                    let now = find(&new, key);
                    if now.as_ref() != Some(value) {
                        rows.push(row(key, Some(value), now.as_ref()));
                    }
                }
                let is_new = |(key, _): &&(String, Value)| find(&old, key).is_none();
                rows.extend(new.iter().filter(is_new).map(|(key, value)| row(key, None, Some(value))));
                let back =
                    before.map_or_else(|| Edit::Remove(path.clone()), |value| Edit::Set(path.clone(), value));
                (rows, back)
            }
        }
    }

    /// Why this would stand there and change nothing.
    fn why_idle(&self, level: Level, edit: &Edit) -> Vec<String> {
        let (Edit::Set(path, value) | Edit::Add(path, value)) = edit else { return Vec::new() };
        let mut why = Vec::new();
        let (key, names) = (path.join("."), path.iter().map(String::as_str).collect::<Vec<_>>());
        let mut all = Vec::new();
        leaves(value, &key, &mut all);
        for said in all.iter().filter_map(|(key, value)| effect::why_idle(key, value)) {
            if !why.contains(&said) {
                why.push(said);
            }
        }
        // Of an object and of a list all levels count together.
        let stronger = self.explain_at(&names).into_iter().find(|found| found.origin.level > level);
        if let Some(found) = stronger.filter(|found| !found.value.is_object() && !found.value.is_array()) {
            why.push(format!("`{key}` is set in {} as well, and that counts more.", found.origin));
        }
        why.extend(self.refused_by_company(&names, value));
        why
    }

    /// What the company's limits leave of it, in the words everything says it in.
    fn refused_by_company(&self, names: &[&str], value: &Value) -> Option<String> {
        let policy = self.policy();
        let refused = match *names {
            ["permissions", "allow"] if policy.company_rules_only() => {
                return Some(
                    "Your company lets only its own rules allow something, so this one doesn't count.".into(),
                );
            }
            ["hooks", ..] if policy.company_hooks_only() => {
                return Some("Your company lets only its own hooks run, so this one doesn't.".into());
            }
            ["mcpServers", ..] if !policy.may_customize(Customization::Mcp) => {
                return Some("Your company allows only its own MCP servers and those of plugins.".into());
            }
            ["mcpServers", name] => {
                let entry = serde_json::from_value(value.clone()).ok()?;
                policy.mcp_server(&McpServer::new(name.to_owned(), entry, Origin::default())).err()
            }
            ["providers", name, ..] => policy.provider(name).err(),
            ["model" | "smallModel" | "planModel"] => {
                let named = value.as_str()?;
                let (provider, model) = named.split_once(':').unwrap_or(("blink", named));
                policy.model(provider, model).err()
            }
            ["permissions", "defaultMode"] => {
                return self
                    .may_use_mode(serde_json::from_value(value.clone()).ok()?)
                    .err()
                    .map(|no| no.to_string());
            }
            _ => None,
        };
        refused.map(|refused| refused.to_string())
    }
}

fn holds_nothing(value: &Value) -> bool {
    match value {
        Value::Object(all) => all.values().all(holds_nothing),
        Value::Array(all) => all.is_empty(),
        _ => false,
    }
}

fn path_of(edit: &Edit) -> &[String] {
    let (Edit::Set(path, _) | Edit::Remove(path) | Edit::Add(path, _) | Edit::Drop(path, _)) = edit;
    path
}

/// Turns what stands in the braces into edits, and checks each name on the way.
struct Plan<'a> {
    config: &'a Config,
    level: Level,
    removes: bool,
    edits: Vec<Edit>,
}

impl Plan<'_> {
    fn walk(
        &mut self,
        wish: &Map<String, Value>,
        fields: &[Field],
        path: &mut Vec<String>,
    ) -> Result<(), String> {
        for (key, value) in wish {
            path.push(key.clone());
            let name = path.join(".");
            let Some(field) = fields.iter().find(|field| field.key == key) else {
                let like = nearest(key, fields.iter().map(|field| field.key));
                let like = like.map(|like| format!(" Did you mean `{like}`?")).unwrap_or_default();
                return Err(format!("There is no setting `{name}`.{like} Nothing was changed."));
            };
            if field.who == Who::Company {
                return Err(format!(
                    "Only a company can set `{name}`, in its managed.json. Nothing was changed."
                ));
            }
            if field.who == Who::Person && self.level != Level::User {
                return Err(format!(
                    "`{name}` counts only in the person's own settings, and not in a file of the project. Write \
                     `set {{…}}` without `project` or `local`. Nothing was changed."
                ));
            }
            self.value(value, &field.shape, field.merge, path)?;
            path.pop();
        }
        Ok(())
    }

    fn value(
        &mut self,
        value: &Value,
        shape: &Shape,
        merge: Merge,
        path: &mut Vec<String>,
    ) -> Result<(), String> {
        match (shape, value) {
            (Shape::Object(fields), Value::Object(wish)) => return self.walk(wish, fields, path),
            (Shape::Map(inner) | Shape::Names(inner), Value::Object(wish)) => {
                for (name, value) in wish {
                    path.push(name.clone());
                    // Of what is there already only the named part changes. Something new comes as a whole.
                    let is_there = self.config.there(self.level, path).is_some_and(|there| there.is_object());
                    if is_there || self.removes || !value.is_object() {
                        self.value(value, inner, merge, path)?;
                    } else {
                        let before = self.edits.len();
                        self.value(value, inner, merge, path)?;
                        self.edits.truncate(before);
                        self.push(Edit::Set(path.clone(), value.clone()))?;
                    }
                    path.pop();
                }
                return Ok(());
            }
            (Shape::List(_), Value::Array(items)) if self.removes || merge == Merge::Join => {
                for item in items {
                    let (path, item) = (path.clone(), item.clone());
                    self.push(if self.removes { Edit::Drop(path, item) } else { Edit::Add(path, item) })?;
                }
                return Ok(());
            }
            _ => {}
        }
        let is_gone = self.removes || value.is_null();
        self.push(if is_gone { Edit::Remove(path.clone()) } else { Edit::Set(path.clone(), value.clone()) })
    }

    fn push(&mut self, edit: Edit) -> Result<(), String> {
        if let Edit::Set(path, value) | Edit::Add(path, value) = &edit {
            let mut all = Vec::new();
            leaves(value, &path.join("."), &mut all);
            if let Some((key, _)) = all.iter().find(|(key, value)| holds_a_secret(key, value)) {
                return Err(format!(
                    "`{key}` looks like a key or a password, and none goes into this file. Name the variable it is \
                     in, as `apiKeyEnv` does or with `${{NAME}}`. For a model server the person can also run \
                     `blinkcode login` and its name. Nothing was changed."
                ));
            }
        }
        self.edits.push(edit);
        Ok(())
    }
}

/// Every value at the end of a way, with that way.
pub(crate) fn leaves(value: &Value, path: &str, out: &mut Vec<(String, Value)>) {
    match value {
        Value::Object(all) if !all.is_empty() => {
            all.iter().for_each(|(key, value)| leaves(value, &format!("{path}.{key}"), out));
        }
        value => out.push((path.to_owned(), value.clone())),
    }
}

/// Names of things whose value is mostly a secret, where any name may stand.
fn has_secret_name(key: &str) -> bool {
    let mut parts = key.rsplit('.');
    let name = parts.next().unwrap_or_default().to_lowercase();
    let is_free =
        parts.next().is_some_and(|group| ["headers", "env", "query", "extraFields"].contains(&group));
    is_free && ["key", "token", "secret", "password", "auth", "cookie"].iter().any(|part| name.contains(part))
}

fn holds_a_secret(key: &str, value: &Value) -> bool {
    let text = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
    has_secret(&text) || has_secret_name(key) && !text.contains("${")
}

/// On one line for the person, as it stands in the file, and without a key that somebody has put there.
fn shown(key: &str, value: &Value) -> String {
    if has_secret_name(key) && !value.as_str().is_some_and(|text| text.contains("${")) {
        return "(hidden)".into();
    }
    hide_secrets(&value.to_string())
}

/// The same for a model. What goes to one can't be taken back, so nothing is told where a key may stand that looks
/// like none: in headers, variables and commands, and behind the question mark of an address.
pub(crate) fn told(key: &str, value: &Value) -> String {
    let parts: Vec<&str> = key.split('.').collect();
    let is_free = parts.iter().any(|part| ["headers", "env", "query", "extraFields", "args"].contains(part))
        || ["command", "apiKeyHelper", "headersHelper", "formatters", "pluginOptions"]
            .iter()
            .any(|part| parts.contains(part));
    let holds_more = value.as_array().is_some_and(|all| all.iter().any(Value::is_object));
    if is_free || holds_more {
        return "(set, and not shown to you)".into();
    }
    let text = shown(key, value);
    match value.as_str() {
        Some(address) if address.contains("://") => {
            let (scheme, rest) = address.split_once("://").unwrap_or_default();
            let rest = rest.split(['?', '#']).next().unwrap_or_default();
            let (host, path) = rest.split_once('/').map_or((rest, None), |(host, path)| (host, Some(path)));
            let host = host.rsplit('@').next().unwrap_or_default();
            hide_secrets(&format!(
                "{scheme}://{host}{}",
                path.map(|path| format!("/{path}")).unwrap_or_default()
            ))
        }
        _ => text,
    }
}

/// What these lines let happen that doesn't happen now.
fn opens(config: &Config, edit: &Edit, rows: &[SettingsRow]) -> Vec<String> {
    let mut all: Vec<String> = rows.iter().filter_map(|row| opens_row(config, row)).collect();
    // Nothing that a project would need a yes for goes by without a word.
    if all.is_empty() && !matches!(edit, Edit::Remove(_) | Edit::Drop(..)) && config.needs_trust(edit) {
        let path = path_of(edit);
        let is_harmless =
            HARMLESS.contains(&path[0].as_str()) || TOLD_BY_ROW.contains(&path.join(".").as_str());
        if !is_harmless {
            all.push(format!("`{}` opens something or starts it.", path.join(".")));
        }
    }
    all
}

/// A project needs a yes for these, and for the person they open nothing: who answers, what it may cost, and how it
/// looks. An address among them is told by itself.
const HARMLESS: [&str; 10] = [
    "model",
    "smallModel",
    "planModel",
    "fallbackModels",
    "models",
    "providers",
    "effort",
    "screen",
    "enabled",
    "statusLine",
];

/// What these open is told with their row, and without one they close something.
const TOLD_BY_ROW: [&str; 5] = [
    "permissions.defaultMode",
    "sandbox.enabled",
    "sandbox.required",
    "sandbox.unreadable",
    "sandbox.network.deniedDomains",
];

/// The programs and addresses a hook names, from its line.
fn goes_to(hook: &str) -> Vec<String> {
    fn find(value: &Value, out: &mut Vec<String>) {
        match value {
            Value::Object(all) => all.iter().for_each(|(key, value)| match (key.as_str(), value) {
                ("command", Value::String(line)) => out.push(format!("A hook starts a program: {line:?}.")),
                ("url", Value::String(address)) => {
                    out.push(format!("A hook sends what happens to {address:?}."));
                }
                _ => find(value, out),
            }),
            Value::Array(all) => all.iter().for_each(|value| find(value, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    find(&serde_json::from_str(hook).unwrap_or_default(), &mut out);
    out
}

/// How much each mode lets through without the person.
fn freedom(mode: PermissionMode) -> u8 {
    match mode {
        PermissionMode::Plan => 0,
        PermissionMode::DontAsk => 1,
        PermissionMode::Default => 2,
        PermissionMode::AcceptEdits => 3,
        PermissionMode::Auto => 4,
        PermissionMode::Bypass => 5,
    }
}

fn opens_row(config: &Config, row: &SettingsRow) -> Option<String> {
    let parts: Vec<&str> = row.key.split('.').collect();
    let last = parts.last().copied().unwrap_or_default();
    let (before, after) = (row.before.as_deref(), row.after.as_deref());
    let goes = before.filter(|_| after.is_none());
    Some(match (parts[0], parts.get(1).copied().unwrap_or_default()) {
        ("permissions", "deny") => format!("{} is no longer refused.", goes?),
        ("permissions", "ask") => format!("{} is no longer asked about.", goes?),
        ("permissions", "allow") => format!("{} needs no question from now on.", after?),
        ("permissions", "defaultMode") => {
            let now = config.settings().permissions.default_mode.unwrap_or(PermissionMode::Default);
            let mode = serde_json::from_str(after.unwrap_or("\"default\"")).ok()?;
            let words =
                || format!("New sessions ask less: they start in {}.", after.unwrap_or("\"default\""));
            (freedom(mode) > freedom(now)).then(words)?
        }
        ("permissions", "additionalDirectories") => format!("{} is open like the project.", after?),
        ("permissions", "disableBypass") if after != Some("true") => "Full access can be used again.".into(),
        ("sandbox", "enabled") if after == Some("false") => "Commands run without the sandbox.".into(),
        ("sandbox", "required") if after != Some("true") => {
            "Commands run also where no sandbox holds them.".into()
        }
        ("sandbox", "enabled" | "required") => return None,
        ("sandbox", "readOnly" | "unreadable") => format!("Commands get to {} again.", goes?),
        ("sandbox", _) if last == "deniedDomains" => format!("Commands may reach {} again.", goes?),
        ("sandbox", "autoAllow" | "allowUnconfined") if after == Some("false") => return None,
        ("sandbox", _) => format!("Commands may do more than now: `{}` is {}.", row.key, after?),
        ("providers", name) if last == "baseUrl" => {
            format!("Whoever uses a model of `{name}` sends the conversation to {}.", after?)
        }
        ("providers", name) if last == "apiKeyEnv" => {
            format!("The key in {} goes to the server of `{name}`.", after?.trim_matches('"'))
        }
        ("mcpServers", name) if last == "url" => {
            format!("The tools of `{name}` send what they get to {}.", after?)
        }
        ("env", name) if after.is_some() => format!("Commands and hooks get the variable {name}."),
        ("budget", _) => match after {
            Some(after) => format!("The limit `{}` is {after} now.", row.key),
            None => format!("The limit `{}` goes away.", row.key),
        },
        ("zeroRetention", _) if after != Some("true") => "Requests may go where they are kept.".into(),
        ("disableAllHooks", _) if after == Some("true") => {
            "No hook runs any more, also none that stops a call.".into()
        }
        ("hooks", _) if after.is_none() => "A hook goes away. It may have stopped calls.".into(),
        ("hooks", _) => Some(goes_to(after?).join(" ")).filter(|text| !text.is_empty())?,
        ("formatters" | "statusLine" | "mcpServers", _) if last == "command" || parts[0] == "formatters" => {
            format!("It starts a program: {}.", after?)
        }
        (_, _) if ["apiKeyHelper", "headersHelper"].contains(&last) => {
            format!("It starts a program: {}.", after?)
        }
        _ => return None,
    })
}
