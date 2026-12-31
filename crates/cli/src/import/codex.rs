//! What stands in the `config.toml` of Codex, and in its profiles.
//! See https://learn.chatgpt.com/docs/config-file/config-reference

use std::path::Path;

use blinkcode_config::{Config, Edit, has_secret};
use blinkcode_models::{Endpoint, Key};
use blinkcode_protocol::PermissionMode;
use blinkcode_tui::mode_name;
use serde_json::{Map, Value, json};

use super::{Around, Does, Step, opencode, owned};

/// Keys that say nothing about how it works, or that others bring over.
const SILENT: [&str; 7] = [
    "mcp_servers",
    "notice",
    "suppress_unstable_features_warning",
    "projects",
    "analytics",
    "feedback",
    "profile",
];

pub fn steps(root: &Map<String, Value>, around: &Around<'_>) -> Vec<Step> {
    let mut steps = Vec::new();
    let mut none = Vec::new();
    let text = |key: &str| root.get(key).and_then(Value::as_str);
    let provider = text("model_provider").unwrap_or("openai");
    let is_own =
        |name: &str| around.is_own() && root.get("model_providers").and_then(|all| all.get(name)).is_some();
    if root.contains_key("approval_policy") || root.contains_key("sandbox_mode") {
        steps.push(mode(root, around.config));
    }
    for (key, value) in root {
        match (key.as_str(), value) {
            (key, _) if SILENT.contains(&key) => {}
            ("approval_policy" | "sandbox_mode" | "model_provider", _) => {}
            ("model", Value::String(name)) => {
                steps.push(model_step("model", provider, name, is_own(provider), around))
            }
            ("model_reasoning_effort", Value::String(effort)) => steps.push(self::effort(effort)),
            ("model_context_window" | "model_auto_compact_token_limit", Value::Number(tokens)) => {
                let ours = if key == "model_context_window" { "contextWindow" } else { "compactAt" };
                steps.push(match text("model") {
                    Some(model) => {
                        let there = at_blink(provider, model, is_own(provider), around);
                        Step::set(key, &["models", there.as_deref().unwrap_or(model), ours], tokens.clone())
                    }
                    None => Step::no_equal(key, "it is for one model here, and the file names none"),
                });
            }
            ("model_providers", Value::Object(all)) => {
                steps.extend(all.iter().flat_map(|(name, own)| self::provider(name, own, around)));
            }
            ("sandbox_workspace_write", Value::Object(own)) => steps.extend(sandbox(own)),
            ("shell_environment_policy", Value::Object(own)) => steps.extend(environment(own)),
            ("project_doc_max_bytes", Value::Number(most)) if around.is_own() => {
                steps.push(Step::set(key, &["instructions", "maxFileBytes"], most.clone()));
            }
            ("project_doc_fallback_filenames", Value::Array(files)) => {
                steps.extend(files.iter().filter_map(Value::as_str).map(|file| {
                    let edit = Edit::Add(owned(&["instructions", "extra"]), file.into());
                    Step::becomes(
                        key,
                        format!("instructions.extra {file}, read beside AGENTS.md too"),
                        vec![edit],
                    )
                }));
            }
            ("web_search", Value::String(kind)) => {
                if kind == "disabled" {
                    let edit = Edit::Add(owned(&["permissions", "deny"]), "WebSearch".into());
                    steps.push(Step::becomes(key, "permissions.deny WebSearch", vec![edit]));
                }
            }
            ("check_for_update_on_startup", Value::Bool(false)) if around.is_own() => {
                steps.push(Step::set(key, &["updates", "check"], false));
            }
            ("tui", Value::Object(own)) if around.is_own() => steps.extend(screen(own)),
            ("profiles", Value::Object(all)) if around.is_own() => {
                // The older place. Newer versions of Codex have a file for each.
                for (name, own) in all {
                    if let Some(own) = own.as_object() {
                        steps.extend(profile_of(name, own, around));
                    }
                }
            }
            ("permissions" | "default_permissions", _) => {
                steps.push(Step::lost(
                    key,
                    "its own sets of limits can't be brought over. Compare them with `sandbox` here",
                ));
            }
            ("hooks" | "plugins" | "agents" | "skills", _) => {
                steps.push(Step::no_equal(key, "not brought over yet"))
            }
            ("notify", _) => steps.push(Step::no_equal(key, "a hook for `Stop` does that here")),
            ("developer_instructions" | "instructions" | "model_instructions_file", _) => {
                steps.push(Step::no_equal(key, "write it into an AGENTS.md, which both programs read"));
            }
            _ => none.push(key.as_str()),
        }
    }
    if !none.is_empty() {
        steps.push(Step::no_equal(none.join(", "), "there is no such setting here"));
    }
    steps
}

/// Whether somebody can use this provider here: it is in the settings, or has its key.
fn is_connected(provider: &str, is_own: bool, around: &Around<'_>) -> bool {
    let has_key = |preset: Endpoint| match &preset.key {
        Key::Env(names) => names.iter().any(|name| std::env::var_os(name).is_some_and(|key| !key.is_empty())),
        _ => true,
    };
    is_own
        || around.config.settings().providers.contains_key(provider)
        || Endpoint::preset(provider).is_some_and(has_key)
}

/// The name that Blink has for a model, when nobody is connected to its provider here.
fn at_blink(provider: &str, model: &str, is_own: bool, around: &Around<'_>) -> Option<String> {
    if is_connected(provider, is_own, around) {
        return None;
    }
    let (whole, ending) = (format!("{provider}/{model}"), format!("/{model}"));
    let named = |name: &str| around.at_blink.iter().find(|known| *known == name);
    let mut alike = around.at_blink.iter().filter(|known| known.ends_with(&ending));
    let only = alike.next().filter(|_| alike.next().is_none());
    named(&whole).or_else(|| named(model)).or(only).cloned()
}

/// A model of a provider, unless nobody could use it here: a start that fails is no help.
pub fn model_step(key: &str, provider: &str, model: &str, is_own: bool, around: &Around<'_>) -> Step {
    let from = if key == "smallModel" { "small_model" } else { "model" };
    if is_connected(provider, is_own, around) {
        return Step::set(from, &[key], format!("{provider}:{model}"));
    }
    if let Some(name) = at_blink(provider, model, is_own, around) {
        return Step::set(from, &[key], name);
    }
    if Endpoint::preset(provider).is_none() {
        return Step::no_equal(from, format!("{model}: there is no provider {provider} here"));
    }
    Step::no_equal(
        from,
        format!(
            "{model} needs a key for {provider}, and there is none here. After `blinkcode login {provider}` use `--model {provider}:{model}`"
        ),
    )
}

/// One provider for the person's settings, with what was left out of it.
pub fn provider_step(from: String, name: &str, out: Map<String, Value>, notes: Vec<String>) -> Vec<Step> {
    if has_secret(&Value::Object(out.clone()).to_string()) {
        return vec![Step::no_equal(
            from,
            "its entry holds a key, which isn't copied. Put the key in a variable there and write its name",
        )];
    }
    let mut steps = Vec::new();
    if out.keys().any(|key| key != "protocol" && key != "name") {
        let address = out.get("baseUrl").and_then(Value::as_str).unwrap_or("its usual address").to_owned();
        let more: Vec<&str> = out.keys().map(String::as_str).filter(|key| *key != "baseUrl").collect();
        let more = if more.is_empty() { String::new() } else { format!(", with {}", more.join(", ")) };
        let says = format!("providers.{name} at {address}{more}");
        steps.push(Step::becomes(
            from.clone(),
            says,
            vec![Edit::Set(owned(&["providers", name]), out.into())],
        ));
    }
    steps.extend(notes.into_iter().map(|note| Step::no_equal(from.clone(), note)));
    steps
}

fn provider(name: &str, own: &Value, around: &Around<'_>) -> Vec<Step> {
    let from = format!("model_providers.{name}");
    if !around.is_own() {
        return vec![Step::no_equal(from, "Codex takes no provider from a project, and neither do we")];
    }
    let mut notes = Vec::new();
    let mut out = Map::new();
    let text = |key: &str| own.get(key).and_then(Value::as_str);
    for (there, here) in [("name", "name"), ("base_url", "baseUrl"), ("env_key", "apiKeyEnv")] {
        out.extend(text(there).map(|value| (here.to_owned(), value.into())));
    }
    let wire = if text("wire_api") == Some("chat") { "chat" } else { "responses" };
    out.insert("protocol".into(), wire.into());
    let mut headers = own.get("http_headers").and_then(Value::as_object).cloned().unwrap_or_default();
    for (header, variable) in own.get("env_http_headers").and_then(Value::as_object).into_iter().flatten() {
        headers.extend(variable.as_str().map(|variable| (header.clone(), format!("${{{variable}}}").into())));
    }
    out.extend(opencode::headers(Some(&headers), &mut notes).map(|headers| ("headers".to_owned(), headers)));
    if let Some(query) = own.get("query_params").filter(|query| query.is_object()) {
        if has_secret(&query.to_string()) {
            notes.push("`query_params` holds a key, which isn't copied".into());
        } else {
            out.insert("query".into(), query.clone());
        }
    }
    if let Some(silence) = own.get("stream_idle_timeout_ms").and_then(Value::as_u64) {
        out.insert("idleTimeoutMs".into(), silence.into());
    }
    if own.get("experimental_bearer_token").is_some() {
        notes.push(format!("the key in the file isn't copied: save it with `blinkcode login {name}`"));
    }
    if own.get("auth").is_some() || own.get("aws").is_some() || own.get("gateway_oauth").is_some() {
        notes.push("its own way to sign in isn't brought over".into());
    }
    provider_step(from, name, out, notes)
}

fn effort(word: &str) -> Step {
    let key = "model_reasoning_effort";
    match word {
        "none" => Step::set(key, &["effort"], "off"),
        "minimal" | "low" | "medium" | "high" | "xhigh" | "max" => Step::set(key, &["effort"], word),
        word => Step::no_equal(key, format!("there is no effort {word} here")),
    }
}

/// When it asks and what commands may touch are two settings there and one mode here.
fn mode(root: &Map<String, Value>, config: &Config) -> Step {
    let sandbox = root.get("sandbox_mode").and_then(Value::as_str).unwrap_or("workspace-write");
    let approval = root.get("approval_policy").and_then(Value::as_str).unwrap_or("on-request");
    let from = format!("approval_policy {approval}, sandbox_mode {sandbox}");
    let mode = |mode: &str, says: &str, more: Vec<Edit>| {
        let first = Edit::Set(owned(&["permissions", "defaultMode"]), mode.into());
        Step::becomes(
            from.clone(),
            format!("permissions.defaultMode {mode}: {says}"),
            std::iter::once(first).chain(more).collect(),
        )
    };
    let stays_in = || vec![Edit::Set(owned(&["sandbox", "allowUnconfined"]), false.into())];
    match (sandbox, approval) {
        ("danger-full-access", _) => full_access(from, config),
        ("read-only", "never") => mode(
            "dont-ask",
            "nothing is changed and nobody is asked. Commands can still write in the project, in the sandbox",
            stays_in(),
        )
        .wider(),
        ("read-only", _) => mode(
            "default",
            "changes are asked about. Commands can still write in the project, in the sandbox",
            Vec::new(),
        )
        .wider(),
        ("workspace-write", "never") => mode(
            "accept-edits",
            "files in the project are changed without a question, and commands can't ask to leave the sandbox",
            stays_in(),
        ),
        // Everything but known commands is asked about there.
        ("workspace-write", "untrusted") => mode(
            "default",
            "changes are asked about, and commands too",
            vec![Edit::Set(owned(&["sandbox", "autoAllow"]), false.into())],
        ),
        ("workspace-write", _) => mode(
            "accept-edits",
            "files in the project are changed without a question, commands run in the sandbox, and leaving it is asked about",
            Vec::new(),
        ),
        _ => Step::lost(from, "this version doesn't know these words"),
    }
}

/// Never brought over by a list that somebody says yes to. What holds here instead is said.
fn full_access(from: String, config: &Config) -> Step {
    let bypass = PermissionMode::Bypass;
    let may = config.may_use_mode(bypass).is_ok();
    let start = config.settings().permissions.default_mode;
    if start == Some(bypass) && may {
        let says = "new sessions start with full access here, too".into();
        return Step { from, says, does: Does::IsSo, is_wider: false };
    }
    let now = match start.filter(|_| may || start != Some(bypass)) {
        Some(mode) => format!("sessions start in {} here", mode_name(mode)),
        None => "here commands run in the sandbox, and leaving it is asked about".into(),
    };
    let more = if may { ". For full access: `/config permissions.defaultMode=bypass`" } else { "" };
    Step::no_equal(from, format!("not brought over: {now}{more}"))
}

impl Step {
    fn wider(self) -> Self {
        Self { is_wider: true, ..self }
    }
}

fn sandbox(own: &Map<String, Value>) -> Vec<Step> {
    let mut steps = Vec::new();
    let add = |key: &str, path: &[&str], value: &str| {
        let from = format!("sandbox_workspace_write.{key}");
        Step::becomes(from, format!("{} {value}", path.join(".")), vec![Edit::Add(owned(path), value.into())])
    };
    for folder in
        own.get("writable_roots").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str)
    {
        steps.push(add("writable_roots", &["sandbox", "writable"], folder));
    }
    if own.get("network_access") == Some(&Value::Bool(true)) {
        steps.push(add("network_access", &["sandbox", "network", "allowedDomains"], "*"));
    }
    steps
}

fn environment(own: &Map<String, Value>) -> Vec<Step> {
    let mut steps = Vec::new();
    for (name, value) in own.get("set").and_then(Value::as_object).into_iter().flatten() {
        let from = format!("shell_environment_policy.set.{name}");
        let Some(text) = value.as_str() else { continue };
        steps.push(if has_secret(&format!("{name}={text}")) {
            Step::no_equal(from, "it holds a key, which isn't copied")
        } else {
            Step::set(from, &["env", name], text)
        });
    }
    let limits: Vec<&str> =
        own.keys().map(String::as_str).filter(|key| !matches!(*key, "set" | "inherit")).collect();
    if !limits.is_empty() {
        let from = format!("shell_environment_policy.{}", limits.join(", "));
        steps.push(Step::lost(from, "which variables commands see can't be limited here by name. Keys of providers are always taken away"));
    }
    steps
}

fn screen(own: &Map<String, Value>) -> Vec<Step> {
    let mut steps = Vec::new();
    let is = |key: &str, value: bool| own.get(key) == Some(&Value::Bool(value));
    if is("vim_mode_default", true) {
        steps.push(Step::set("tui.vim_mode_default", &["screen", "editorMode"], "vim"));
    }
    if is("animations", false) {
        steps.push(Step::set("tui.animations", &["screen", "reducedMotion"], true));
    }
    if is("notifications", false) {
        steps.push(Step::set("tui.notifications", &["screen", "notify"], "off"));
    }
    if is("show_tooltips", false) {
        steps.push(Step::no_equal("tui.show_tooltips", "there are no tips here"));
    }
    if let Some(copy) = own.get("copy_on_select").filter(|copy| copy.is_boolean()) {
        steps.push(Step::set("tui.copy_on_select", &["screen", "copyOnSelect"], copy.clone()));
    }
    if own.contains_key("keymap") {
        steps.push(Step::no_equal("tui.keymap", "keys aren't brought over yet"));
    }
    if let Some(theme) = own.get("theme").and_then(Value::as_str) {
        steps.push(Step::no_equal(
            "tui.theme",
            format!("there are no colors {theme} here. `/theme` has ours"),
        ));
    }
    steps
}

/// `~/.codex/NAME.config.toml`
pub fn profile(file: &Path, root: &Map<String, Value>, around: &Around<'_>) -> Vec<Step> {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    profile_of(name.trim_end_matches(".config.toml"), root, around)
}

/// A profile is a layer of settings. Here that is a file for `--settings`. What it would allow more
/// has a line of its own for each case.
fn profile_of(name: &str, root: &Map<String, Value>, around: &Around<'_>) -> Vec<Step> {
    let from = format!("profile {name}");
    let mut content = json!({});
    let mut left_out = Vec::new();
    let mut wider = Vec::new();
    for step in steps(root, around) {
        match &step.does {
            Does::Edits(edits) => edits.iter().for_each(|edit| put(&mut content, edit)),
            _ => left_out.push(step.from.clone()),
        }
        if step.is_wider {
            wider.push(Step::lost(format!("{from}, {}", step.from), step.says));
        }
    }
    let is_plain = !name.is_empty()
        && name.chars().all(|letter| letter.is_ascii_alphanumeric() || "-_".contains(letter));
    let first = if content == json!({}) {
        Step::no_equal(from, "nothing in it has an equal here")
    } else if !is_plain {
        Step::no_equal(from, "its name can't be the name of a file here")
    } else {
        let path = around.config.paths().config.join("profiles").join(format!("{name}.json"));
        let mut says = format!("a file for `blinkcode --settings {}`", path.display());
        if !left_out.is_empty() {
            says.push_str(&format!(", without {}", left_out.join(", ")));
        }
        Step { from, says, does: Does::File { path, content }, is_wider: false }
    };
    std::iter::once(first).chain(wider).collect()
}

fn put(root: &mut Value, edit: &Edit) {
    let (Edit::Set(path, value) | Edit::Add(path, value)) = edit else { return };
    let mut at = root;
    for key in path {
        if !at.is_object() {
            *at = json!({});
        }
        at = &mut at[key.as_str()];
    }
    if matches!(edit, Edit::Add(..)) {
        if !at.is_array() {
            *at = json!([]);
        }
        if let Some(all) = at.as_array_mut().filter(|all| !all.contains(value)) {
            all.push(value.clone());
        }
    } else {
        *at = value.clone();
    }
}

#[cfg(test)]
mod tests {
    use blinkcode_config::{Options, Paths};

    use super::*;

    fn config_in(folder: &Path, settings: &str) -> Config {
        let paths = Paths {
            config: folder.join("config"),
            data: folder.join("data"),
            home: None,
            company: Vec::new(),
            managed: Vec::new(),
        };
        std::fs::create_dir_all(&paths.config).unwrap();
        std::fs::write(paths.config.join("settings.json"), settings).unwrap();
        Config::load(Options::new(paths, folder)).unwrap()
    }

    /// What holds here is said as it is, and nothing is taken over.
    #[test]
    fn full_access_there_is_compared_with_the_mode_here() {
        for (settings, does, words) in [
            (
                "{}",
                Does::Nothing,
                "not brought over: here commands run in the sandbox, and leaving it is asked",
            ),
            (
                r#"{"permissions": {"defaultMode": "plan"}}"#,
                Does::Nothing,
                "not brought over: sessions start in Plan mode here. For full access: `/config",
            ),
            (
                r#"{"permissions": {"defaultMode": "bypass"}}"#,
                Does::IsSo,
                "new sessions start with full access here, too",
            ),
        ] {
            let folder = tempfile::tempdir().unwrap();
            let step = full_access(String::new(), &config_in(folder.path(), settings));
            assert_eq!(step.does, does, "{}", step.says);
            assert!(step.says.starts_with(words), "{}", step.says);
        }
    }

    fn mode_of(approval: &str, sandbox: &str) -> (Vec<Edit>, bool) {
        let root = json!({"approval_policy": approval, "sandbox_mode": sandbox});
        let folder = tempfile::tempdir().unwrap();
        let config = config_in(folder.path(), "{}");
        let step = mode(root.as_object().unwrap(), &config);
        (if let Does::Edits(edits) = step.does { edits } else { Vec::new() }, step.is_wider)
    }

    /// Nothing becomes more than it was without being said, and the mode that never asks is never set.
    #[test]
    fn two_settings_become_one_mode() {
        let set = |path: &[&str], value: Value| Edit::Set(owned(path), value);
        let start = |mode: &str| set(&["permissions", "defaultMode"], mode.into());
        let stays_in = set(&["sandbox", "allowUnconfined"], false.into());
        assert_eq!(mode_of("on-request", "workspace-write"), (vec![start("accept-edits")], false));
        assert_eq!(
            mode_of("never", "workspace-write"),
            (vec![start("accept-edits"), stays_in.clone()], false)
        );
        assert_eq!(mode_of("on-request", "read-only"), (vec![start("default")], true));
        assert_eq!(mode_of("never", "read-only"), (vec![start("dont-ask"), stays_in], true));
        for approval in ["never", "on-request"] {
            assert_eq!(mode_of(approval, "danger-full-access"), (Vec::new(), false));
        }
        assert_eq!(mode_of("on-request", "something-new"), (Vec::new(), true));
    }
}
