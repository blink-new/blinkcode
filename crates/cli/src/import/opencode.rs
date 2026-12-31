//! What stands in `opencode.json`, today's form and the one before, and in `cli.json`.
//! See https://opencode.ai/docs/config and https://opencode.ai/config.json

use blinkcode_config::{Edit, has_secret};
use blinkcode_models::Endpoint;
use serde_json::{Map, Value, json};

use super::{Around, Step, owned, rules, with_variables};

/// Keys that say nothing about how it works, or that belong to the program itself.
const SILENT: [&str; 4] = ["$schema", "username", "logLevel", "layout"];
/// Brought over by others: servers with `mcp import`, hooks and tools with their own part.
const ELSEWHERE: [&str; 1] = ["mcp"];

pub fn steps(root: &Map<String, Value>, around: &Around<'_>) -> Vec<Step> {
    let mut steps = Vec::new();
    let mut none = Vec::new();
    for (key, value) in root {
        match (key.as_str(), value) {
            (key, _) if SILENT.contains(&key) || ELSEWHERE.contains(&key) => {}
            ("model", Value::String(name)) => steps.push(model("model", name, root, around)),
            ("small_model", Value::String(name)) => steps.push(model("smallModel", name, root, around)),
            ("providers" | "provider", Value::Object(all)) => {
                steps.extend(all.iter().flat_map(|(name, own)| provider(key, name, own, around)));
            }
            ("permissions", list) => steps.extend(rules::from_list(list, around)),
            ("permission", object) => steps.extend(rules::from_object(object, around)),
            ("tools", Value::Object(all)) => {
                let off: Map<String, Value> = all
                    .iter()
                    .filter(|(_, on)| **on == Value::Bool(false))
                    .map(|(name, _)| (name.clone(), json!("deny")))
                    .collect();
                if !off.is_empty() {
                    steps.extend(rules::from_object(&Value::Object(off), around));
                }
            }
            ("formatter", value) => steps.extend(formatters(value, around)),
            ("instructions", Value::Array(files)) => {
                steps.extend(files.iter().filter_map(Value::as_str).map(instructions));
            }
            ("compaction", Value::Object(own)) => {
                if let Some(auto) = own.get("auto").filter(|auto| auto.is_boolean()) {
                    steps.push(Step::set("compaction.auto", &["compaction", "auto"], auto.clone()));
                }
            }
            ("update" | "autoupdate", value) => {
                let is_off = matches!(value.as_str(), Some("disable")) || *value == Value::Bool(false);
                if is_off && around.is_own() {
                    steps.push(Step::set(key, &["updates", "check"], false));
                }
            }
            ("policies", _) => steps.push(Step::lost(
                key,
                "what it refuses isn't brought over. Write it under `permissions.deny`",
            )),
            ("plugin" | "plugins" | "command" | "commands" | "agent" | "agents" | "mode", _) => {
                steps.push(Step::no_equal(key, "not brought over yet"));
            }
            ("lsp", _) => {
                steps.push(Step::no_equal(key, "language servers of your own can't be set here yet"))
            }
            _ => none.push(key.as_str()),
        }
    }
    if !none.is_empty() {
        steps.push(Step::no_equal(none.join(", "), "there is no such setting here"));
    }
    steps
}

/// The file of its screen.
pub fn screen(root: &Map<String, Value>) -> Vec<Step> {
    let mut steps = Vec::new();
    if let Some(theme) = root.get("theme") {
        let mode = theme.get("mode").and_then(Value::as_str).unwrap_or("system");
        let name = theme.get("name").and_then(Value::as_str);
        if matches!(mode, "dark" | "light") {
            steps.push(Step::set("theme.mode", &["screen", "theme"], mode));
        }
        if let Some(name) = name.filter(|name| !matches!(*name, "system" | "opencode")) {
            steps.push(Step::no_equal(
                "theme.name",
                format!("there are no colors {name} here. `/theme` has ours"),
            ));
        }
    }
    if root.contains_key("keybinds") {
        steps.push(Step::no_equal("keybinds", "keys aren't brought over yet"));
    }
    steps
}

fn instructions(file: &str) -> Step {
    let from = "instructions";
    if file.contains("://") {
        return Step::no_equal(from, format!("{file} is an address, and only files can be named here"));
    }
    Step::becomes(
        from,
        format!("instructions.extra {file}"),
        vec![Edit::Add(owned(&["instructions", "extra"]), file.into())],
    )
}

/// `anthropic/claude-x` there is `anthropic:claude-x` here, when there is such a provider and a key.
fn model(key: &str, name: &str, root: &Map<String, Value>, around: &Around<'_>) -> Step {
    let name = name.split('#').next().unwrap_or(name);
    let Some((provider, model)) = name.split_once('/') else {
        return Step::no_equal(key, format!("{name} names no provider"));
    };
    let named = |key: &str| root.get(key).and_then(|all| all.get(provider)).is_some();
    let is_own = around.is_own() && (named("providers") || named("provider"));
    super::codex::model_step(key, provider, model, is_own, around)
}

/// The form its package speaks.
fn protocol(package: &str) -> Option<&'static str> {
    if package.contains("compatible") {
        Some("chat")
    } else if package.contains("anthropic") {
        Some("messages")
    } else if package.contains("openai") {
        Some("responses")
    } else {
        None
    }
}

fn provider(list: &str, name: &str, own: &Value, around: &Around<'_>) -> Vec<Step> {
    let from = format!("{list}.{name}");
    if !around.is_own() {
        // Whoever wrote the project would choose where a key goes.
        return vec![Step::no_equal(
            from,
            "an address for your keys has to be in your own settings, and a project can't bring one. Add it with `blinkcode connect` if you trust it",
        )];
    }
    let mut notes = Vec::new();
    let mut out = Map::new();
    // Today `settings` holds what `options` held before.
    let settings = own.get("settings").or_else(|| own.get("options"));
    let setting = |key: &str| settings.and_then(|settings| settings.get(key));
    if let Some(shown) = own.get("name").and_then(Value::as_str) {
        out.insert("name".into(), shown.into());
    }
    if let Some(url) = setting("baseURL").or_else(|| own.get("api")).and_then(Value::as_str) {
        match with_variables(url) {
            Ok(url) => drop(out.insert("baseUrl".into(), url.into())),
            Err(why) => return vec![Step::no_equal(from, why)],
        }
    }
    let package = own.get("package").or_else(|| own.get("npm")).and_then(Value::as_str);
    let is_known = Endpoint::preset(name).is_some();
    match package.map(|package| (package, protocol(package))) {
        Some((_, Some(protocol))) => drop(out.insert("protocol".into(), protocol.into())),
        Some((package, None)) if !is_known => {
            return vec![Step::no_equal(
                from,
                format!("it needs the package {package}, and we don't know what that speaks"),
            )];
        }
        None if !is_known => drop(out.insert("protocol".into(), "chat".into())),
        _ => {}
    }
    let key = setting("apiKey").and_then(Value::as_str);
    let variable = key.and_then(|key| key.strip_prefix("{env:")?.strip_suffix('}'));
    let named = own.get("env").and_then(|env| env.get(0)).and_then(Value::as_str);
    if let Some(variable) = variable.or(named) {
        out.insert("apiKeyEnv".into(), variable.into());
    }
    if key.is_some() && variable.is_none() {
        notes.push(format!("the key in the file isn't copied: save it with `blinkcode login {name}`"));
    }
    let headers = own.get("headers").or_else(|| setting("headers")).and_then(Value::as_object);
    out.extend(self::headers(headers, &mut notes).map(|headers| ("headers".to_owned(), headers)));
    if let Some(body) = own.get("body").filter(|body| body.is_object()) {
        out.insert("extraFields".into(), body.clone());
    }
    if let Some(quirks) = own.get("compatibility").filter(|quirks| quirks.is_object()) {
        out.insert("compatibility".into(), quirks.clone());
    }
    for (there, here) in [("headerTimeout", "startTimeoutMs"), ("chunkTimeout", "idleTimeoutMs")] {
        if let Some(limit) = setting(there).and_then(Value::as_u64) {
            out.insert(here.into(), limit.into());
        }
    }
    let models: Map<String, Value> = own
        .get("models")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter(|(_, model)| model.get("disabled") != Some(&Value::Bool(true)))
        .map(|(id, model)| (id.clone(), about_model(id, model)))
        .collect();
    if !models.is_empty() {
        let is_plain = models.values().all(|model| model.as_object().is_some_and(Map::is_empty));
        let names: Vec<Value> = models.keys().map(|name| name.as_str().into()).collect();
        out.insert("models".into(), if is_plain { names.into() } else { models.into() });
    }
    super::codex::provider_step(from, name, out, notes)
}

/// Without those that hold a key.
pub fn headers(all: Option<&Map<String, Value>>, notes: &mut Vec<String>) -> Option<Value> {
    let mut out = Map::new();
    for (name, value) in all.into_iter().flatten() {
        let Some(value) = value.as_str() else { continue };
        match with_variables(value) {
            Ok(value) if !value.contains("${") && has_secret(&format!("{name}: {value}")) => {
                notes.push(format!("the header {name} holds a key, which isn't copied"));
            }
            Ok(value) => drop(out.insert(name.clone(), value.into())),
            Err(why) => notes.push(format!("the header {name} is left out: {why}")),
        }
    }
    (!out.is_empty()).then_some(Value::Object(out))
}

fn about_model(id: &str, model: &Value) -> Value {
    let mut out = Map::new();
    let mut take = |key: &str, value: Option<&Value>| {
        if let Some(value) = value.filter(|value| !value.is_null()) {
            out.insert(key.to_owned(), value.clone());
        }
    };
    let there = |keys: &[&str]| keys.iter().try_fold(model, |value, key| value.get(key));
    take("name", there(&["name"]).filter(|name| name.as_str() != Some(id)));
    let real = there(&["modelID"]).or_else(|| there(&["id"]));
    take("id", real.filter(|real| real.as_str() != Some(id)));
    let whole =
        |value: Option<&Value>| value.filter(|value| value.as_u64().is_some_and(|value| value > 0)).cloned();
    take("contextWindow", whole(there(&["limit", "context"])).as_ref());
    take("maxOutputTokens", whole(there(&["limit", "output"])).as_ref());
    let inputs = there(&["capabilities", "input"])
        .or_else(|| there(&["modalities", "input"]))
        .and_then(Value::as_array);
    if let Some(inputs) = inputs {
        take("images", Some(&json!(inputs.iter().any(|kind| kind == "image"))));
        take("pdfs", Some(&json!(inputs.iter().any(|kind| kind == "pdf"))));
    }
    take("tools", there(&["capabilities", "tools"]).or_else(|| there(&["tool_call"])));
    take("extraFields", there(&["body"]).filter(|body| body.is_object()));
    // A list has prices that change with the length. The first is the usual one.
    let cost = there(&["cost"]).map(|cost| cost.get(0).unwrap_or(cost));
    let price = |keys: &[&str]| {
        cost.and_then(|cost| keys.iter().try_fold(cost, |value, key| value.get(key))).cloned()
    };
    if let (Some(input), Some(output)) = (price(&["input"]), price(&["output"])) {
        let mut all = Map::from_iter([("input".to_owned(), input), ("output".to_owned(), output)]);
        let cached = price(&["cache", "read"]).or_else(|| price(&["cache_read"]));
        all.extend(cached.map(|cached| ("cachedInput".to_owned(), cached)));
        let written = price(&["cache", "write"]).or_else(|| price(&["cache_write"]));
        all.extend(written.map(|written| ("cacheWrite".to_owned(), written)));
        take("price", Some(&Value::Object(all)));
    }
    Value::Object(out)
}

/// Theirs change the file. Ours get the text and print it laid out, so only programs whose way to
/// do that we know can come over.
fn formatters(value: &Value, around: &Around<'_>) -> Vec<Step> {
    let Value::Object(all) = value else {
        return match value {
            Value::Bool(true) => vec![Step::no_equal(
                "formatter",
                "nothing to do: formatters a project uses are found here too",
            )],
            _ => Vec::new(),
        };
    };
    let mut steps = Vec::new();
    for (name, own) in all {
        let from = format!("formatter.{name}");
        let words: Vec<&str> = own
            .get("command")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let endings: Vec<&str> = own
            .get("extensions")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if own.get("disabled") == Some(&Value::Bool(true)) {
            steps.push(Step::no_equal(from, "a formatter is switched off by the ending of its files here: `\"formatters\": {\"py\": \"\"}`"));
            continue;
        }
        let Some(command) = as_filter(&words) else {
            let why = if words.is_empty() {
                "nothing to do: formatters a project uses are found here too".to_owned()
            } else {
                format!(
                    "`{}` changes the file. Here a formatter gets the text and prints it laid out",
                    words.join(" ")
                )
            };
            steps.push(Step::no_equal(from, why));
            continue;
        };
        if !around.is_own() {
            steps.push(Step::no_equal(
                from,
                format!("a program has to be named in your own settings, and a project can't bring one. If you trust it: `{command}`"),
            ));
            continue;
        }
        for ending in endings {
            steps.push(Step::set(
                from.clone(),
                &["formatters", ending.trim_start_matches('.')],
                command.as_str(),
            ));
        }
    }
    steps
}

/// The same program reading its input, for those that are used most.
fn as_filter(words: &[&str]) -> Option<String> {
    let start = usize::from(matches!(words.first(), Some(&("npx" | "bunx"))));
    let rest = words.get(start..)?;
    let program = rest.first()?.rsplit('/').next()?;
    let has = |word: &str| rest.contains(&word);
    let filter = match program {
        "deno" if has("fmt") => "deno fmt --ext \"${FILE##*.}\" -",
        "prettier" => "prettier --stdin-filepath \"$FILE\"",
        "biome" if has("format") => "biome format --stdin-file-path=\"$FILE\"",
        "ruff" if has("format") => "ruff format --stdin-filename \"$FILE\" -",
        "black" => "black -q -",
        "gofmt" => "gofmt",
        "goimports" => "goimports",
        "rustfmt" => "rustfmt",
        "shfmt" => "shfmt",
        "clang-format" => "clang-format --assume-filename=\"$FILE\"",
        "nixfmt" => "nixfmt",
        "terraform" if has("fmt") => "terraform fmt -",
        _ => return None,
    };
    let before = words[..start].iter().map(|word| format!("{word} ")).collect::<String>();
    Some(format!("{before}{filter}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_keeps_what_is_known_about_it() {
        let today = json!({"modelID": "org/x-v2", "name": "X", "limit": {"context": 200_000, "output": 8_000},
            "capabilities": {"tools": true, "input": ["text", "image"]},
            "cost": [{"input": 1, "output": 5, "cache": {"read": 0.1}}, {"tier": {}, "input": 2, "output": 10}]});
        let ours = json!({"name": "X", "id": "org/x-v2", "contextWindow": 200_000, "maxOutputTokens": 8_000,
            "images": true, "pdfs": false, "tools": true, "price": {"input": 1, "output": 5, "cachedInput": 0.1}});
        assert_eq!(about_model("x", &today), ours);
        let before = json!({"id": "org/x-v2", "name": "X", "limit": {"context": 200_000, "output": 8_000}, "tool_call": true,
            "modalities": {"input": ["text", "image"], "output": ["text"]}, "cost": {"input": 1, "output": 5, "cache_read": 0.1}});
        assert_eq!(about_model("x", &before), ours);
        assert_eq!(about_model("x", &json!({"name": "x"})), json!({}));
    }

    #[test]
    fn only_a_formatter_we_know_becomes_one_of_ours() {
        assert_eq!(
            as_filter(&["npx", "prettier", "--write", "$FILE"]).unwrap(),
            "npx prettier --stdin-filepath \"$FILE\""
        );
        assert_eq!(as_filter(&["/usr/bin/gofmt", "-w", "$FILE"]).unwrap(), "gofmt");
        assert_eq!(as_filter(&["custom-fmt", "--write", "$FILE"]), None);
        assert_eq!(as_filter(&["deno", "lint"]), None);
        assert_eq!(as_filter(&[]), None);
    }
}
