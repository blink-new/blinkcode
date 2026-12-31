//! Hooks and agents from the settings, their folders and plugins, in the form the engine takes.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use blinkcode_account::SECRET_VARIABLES;
use blinkcode_config::{Config, Extensions, HookHandler, HookKind, Level, Program, Refusal, Severity, Start};
use blinkcode_engine::{
    AgentDefinition, Agents, CommandLine, CrewLimits, Hook, HookAction, HookCommand, Hooks, StartHook,
    Started,
};
use blinkcode_models::{Endpoint, Key};
use blinkcode_net::Net;
use blinkcode_protocol::{Effort, PermissionMode};
use blinkcode_tools::Variables as CommandVariables;
use serde::Deserialize;

use super::{Draft, Failure, Ground, Notes, draft::measures, facts::Beginning, other_provider, usage};

/// More agents at once than this need a yes, when the settings say nothing.
const MANY_AGENTS: usize = 8;

/// The hooks and the kinds of agents.
pub fn add(ground: &Ground<'_>, draft: &mut Draft) -> Result<(), Failure> {
    let (config, found, notes) = (&ground.config, &*ground.found, &ground.notes);
    for problem in found.problems().iter().filter(|problem| problem.severity != Severity::Hint) {
        notes.add(format!("{}: {}", problem.origin, problem.message));
    }
    let net = Net::new(blinkcode_net::Settings::from_env());
    let with = With {
        folder: &ground.cwd,
        bare: ground.cli.bare,
        provider: &ground.provider.name,
        own: &draft.tools.variables.own,
    };
    let mut hooks = hooks(config, found, net, &with, notes);
    hooks.transcript = Some(ground.saved.writer.path());
    hooks.scratch.clone_from(&ground.outputs);
    draft.options.hooks = hooks;
    draft.options.setup = ground.cli.setup();

    let mut agents = agents(config, found, ground.cli.agents.as_deref()).map_err(usage)?;
    agents.facts = Some(Beginning::of(ground).opening.text());
    agents.instructions = Some(ground.instructions.prompt()).filter(|text| !text.trim().is_empty());
    if ground.attended {
        // A run without a person would lose its agents to a question nobody answers.
        agents.limits.ask_above.get_or_insert(MANY_AGENTS);
    }
    agents.own_addresses = measures("own-addresses");
    draft.options.agents = agents;
    Ok(())
}

type Variables = Vec<(String, String)>;

/// The moments hooks can run at in this version.
const EVENTS: [&str; 27] = [
    "SessionStart",
    "SessionEnd",
    "UserPromptSubmit",
    "PreToolUse",
    "PostToolUse",
    "PostToolUseFailure",
    "PostToolBatch",
    "PermissionRequest",
    "PermissionDenied",
    "Notification",
    "Stop",
    "StopFailure",
    "SubagentStart",
    "SubagentStop",
    "PreCompact",
    "PostCompact",
    "Interrupt",
    "UserPromptExpansion",
    "PreModelSwitch",
    "PostModelSwitch",
    "TaskCreated",
    "TaskCompleted",
    "InstructionsLoaded",
    "ConfigChange",
    "CwdChanged",
    "FileChanged",
    "Setup",
];

/// The moments at which the answer of a model changes something. At any other it would only cost.
const JUDGED: [&str; 13] = [
    "UserPromptSubmit",
    "UserPromptExpansion",
    "PreToolUse",
    "PermissionRequest",
    "PermissionDenied",
    "PostToolUse",
    "PostToolUseFailure",
    "PostToolBatch",
    "Stop",
    "SubagentStop",
    "TaskCreated",
    "TaskCompleted",
    "TeammateIdle",
];

/// What the hooks of a session have in common.
pub struct With<'a> {
    pub folder: &'a Path,
    /// Only those of the company run.
    pub bare: bool,
    /// The provider that answers this session.
    pub provider: &'a str,
    /// The variables of the person and the company. A hook runs outside the sandbox, so what a file
    /// of the project sets reaches none, not even the project's own.
    pub own: &'a Variables,
}

/// The hooks that count. The settings hand out none of a folder the person doesn't trust.
pub fn hooks(config: &Config, extensions: &Extensions, net: Net, with: &With<'_>, notes: &Notes) -> Hooks {
    let With { folder, bare, provider, own } = *with;
    let everything = environment();
    let mut env = without_keys(config, &everything);
    env.retain(|(name, _)| value_of(own, name).is_none());
    env.extend_from_slice(own);
    let project = config.project().root.display().to_string();
    for name in ["CLAUDE_PROJECT_DIR", "BLINKCODE_PROJECT_DIR"] {
        env.retain(|(known, _)| !is_same_variable(known, name));
        env.push((name.into(), project.clone()));
    }
    let mut list = Vec::new();
    let (current, folder) = (Arc::new(config.clone()), folder.to_owned());
    let small = config.settings().small_model.as_deref();
    let of_session = |name: String| match name.split_once(':') {
        Some((own, model)) if own == provider => Some(model.to_owned()),
        Some((other, _)) if other_provider(config, other).is_some() => {
            notes.add(format!(
                "Hooks that ask {name} ask the model of the session, which is at another provider."
            ));
            None
        }
        _ => Some(name),
    };
    for found in config.hooks(extensions) {
        if bare && found.origin.level != Level::Company {
            continue;
        }
        if !EVENTS.contains(&found.event.as_str()) {
            notes.add(format!("Hooks for {} never run in this version.", found.event));
            continue;
        }
        let mut own = Variables::new();
        let named = |name: &str, folder: &Path| {
            ["CLAUDE", "BLINKCODE"].map(|prefix| (format!("{prefix}_{name}"), folder.display().to_string()))
        };
        if let Some((id, folder)) = &found.plugin {
            own.extend(named("PLUGIN_ROOT", folder));
            let plugin = extensions.plugins().iter().find(|plugin| plugin.id == *id);
            own.extend(plugin.into_iter().flat_map(|plugin| named("PLUGIN_DATA", &plugin.data)));
        }
        let mut places = own.clone();
        places.extend(named("PROJECT_DIR", &config.project().root));
        let handler = found.handler();
        let action = match handler.kind {
            HookKind::Command => Ok(HookAction::Command(Arc::new(Checked {
                config: Arc::clone(&current),
                hook: found.clone(),
                shell: handler.shell.clone(),
                places,
                folder: folder.clone(),
            }))),
            _ => action(&found.event, &handler, &everything, small)
                .map(|action| at_provider(action, &of_session)),
        };
        match action {
            Ok(action) => {
                let level = found.origin.level;
                let may_allow = level == Level::Company || !config.policy().company_rules_only();
                let made = hook(found.event, found.matcher, handler, action, own);
                list.push(Hook { is_own: is_own(level), may_allow, ..made });
            }
            Err(problem) => notes.add(format!("A hook for {} is left out: {problem}", found.event)),
        }
    }
    Hooks { list, env, net: Some(net), ..Hooks::default() }
}

fn hook(
    event: String,
    matcher: Option<String>,
    from: HookHandler,
    action: HookAction,
    env: Variables,
) -> Hook {
    Hook {
        event,
        matcher,
        condition: from.condition,
        action,
        timeout: from.timeout.map(Duration::from_secs),
        in_background: from.run_async,
        wakes: from.async_rewake,
        must_work: from.on_failure.as_deref() == Some("block"),
        once: from.once,
        status: from.status_message,
        env,
        is_own: false,
        may_allow: false,
    }
}

/// A command from a file. What it runs is looked at again before every start.
struct Checked {
    config: Arc<Config>,
    hook: blinkcode_config::Hook,
    shell: Option<String>,
    /// Folders its arguments may name.
    places: Variables,
    folder: PathBuf,
}

#[async_trait::async_trait]
impl HookCommand for Checked {
    fn shown(&self) -> String {
        self.hook.shown()
    }

    async fn start(&self, start: StartHook<'_>) -> Result<Started, String> {
        let cleared = self.config.clear_to_start(Start::Hook(&self.hook), &self.folder).map_err(
            |refusal| match refusal {
                Refusal::Other(reason) => reason,
                Refusal::Held(held) => {
                    let files: Vec<String> =
                        held.files.iter().map(|file| file.path.display().to_string()).collect();
                    let what = if files.is_empty() { held.what } else { files.join(", ") };
                    format!("it is new or changed, and waits for your yes: {what}")
                }
            },
        )?;
        let run = |program: Program| async move {
            // No shell reads arguments, so the places are filled in here.
            let command = if program.args.is_some() {
                fill(&program.command, &self.places)
            } else {
                program.command.clone()
            };
            let args = program.args.as_ref();
            let args = args.map(|args| args.iter().map(|arg| fill(arg, &self.places)).collect());
            start(CommandLine { command, args, shell: self.shell.clone() })
        };
        cleared.start(run).await.map_err(|error| error.to_string())
    }
}

fn action(
    event: &str,
    from: &HookHandler,
    environment: &Variables,
    small: Option<&str>,
) -> Result<HookAction, String> {
    let asks = || {
        let prompt = from.prompt.clone().filter(|prompt| !prompt.trim().is_empty());
        Ok::<_, String>((prompt.ok_or("it has no prompt.")?, judge_model(from.model.as_deref(), small)))
    };
    match from.kind {
        // An agent can't answer in time for a person who waits at a question.
        HookKind::Prompt | HookKind::Agent
            if !JUDGED.contains(&event) || from.kind == HookKind::Agent && event == "PermissionRequest" =>
        {
            Err("the answer of a model changes nothing at this moment. Use a command.".into())
        }
        HookKind::Prompt => {
            let (prompt, model) = asks()?;
            Ok(HookAction::Question { prompt, model, goes_on: from.continue_on_block })
        }
        HookKind::Agent => {
            let (prompt, model) = asks()?;
            Ok(HookAction::Judge { prompt, model })
        }
        HookKind::McpTool => {
            let named = |name: &Option<String>| name.clone().filter(|name| !name.trim().is_empty());
            Ok(HookAction::Tool {
                server: named(&from.server).ok_or("it names no server.")?,
                tool: named(&from.tool).ok_or("it names no tool.")?,
                input: from.input.clone().unwrap_or_default(),
            })
        }
        HookKind::Http => {
            let url = from.url.clone().ok_or("it has no url.")?;
            let named = |name: &String| Some((name.clone(), value_of(environment, name)?.to_owned()));
            let allowed: Variables = from.allowed_env_vars.iter().filter_map(named).collect();
            let headers = from.headers.iter().map(|(name, value)| (name.clone(), fill_all(value, &allowed)));
            Ok(HookAction::Http { url, headers: headers.collect() })
        }
        HookKind::Command => Err("it has no command.".into()),
    }
}

/// The model by the name it has at the provider of the session.
fn at_provider(action: HookAction, name: &dyn Fn(String) -> Option<String>) -> HookAction {
    match action {
        HookAction::Question { prompt, model, goes_on } => {
            HookAction::Question { prompt, model: model.and_then(name), goes_on }
        }
        HookAction::Judge { prompt, model } => HookAction::Judge { prompt, model: model.and_then(name) },
        other => other,
    }
}

/// The model of a hook that asks one. Without a name it is the person's small model, and so it is
/// for `haiku`, the small one of Claude Code. The other short names of Claude Code mean a model
/// that does the work, as they do for agents.
fn judge_model(named: Option<&str>, small: Option<&str>) -> Option<String> {
    match named.map(str::trim).filter(|name| !name.is_empty()) {
        Some(name) if !name.eq_ignore_ascii_case("haiku") => own_model(name.to_owned()),
        _ => small.map(str::to_owned),
    }
}

/// Puts values in for `$NAME` and `${NAME}`. Names that aren't there stay as they are written.
fn fill(text: &str, values: &Variables) -> String {
    replace(text, |name| value_of(values, name).map(str::to_owned))
}

/// The same for headers: a name nobody allowed becomes nothing, so that it never leaves.
fn fill_all(text: &str, values: &Variables) -> String {
    replace(text, |name| Some(value_of(values, name).unwrap_or_default().to_owned()))
}

fn replace(text: &str, value: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let in_braces = after.strip_prefix('{').and_then(|inner| inner.split_once('}'));
        let (name, left) = match in_braces {
            Some((name, left)) => (name, left),
            None => after.split_at(
                after.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(after.len()),
            ),
        };
        let is_name = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        match value(name).filter(|_| is_name) {
            Some(value) => out.push_str(&value),
            None => out.push_str(&rest[at..rest.len() - left.len()]),
        }
        rest = left;
    }
    out + rest
}

fn environment() -> Variables {
    let text = |text: std::ffi::OsString| text.into_string().ok();
    std::env::vars_os().filter_map(|(name, value)| Some((text(name)?, text(value)?))).collect()
}

/// Whether the person or the company wrote it. The agent can't have changed what it leads to
/// without a question.
pub fn is_own(level: Level) -> bool {
    matches!(level, Level::User | Level::Environment | Level::CommandLine | Level::Company)
}

/// The variables of the settings. `${NAME}` takes the value from the person's environment, also
/// of a variable that commands don't get otherwise. So only the person and the company can write
/// that, and no file of the project, trusted or not.
pub fn variables(config: &Config, notes: &Notes) -> CommandVariables {
    let values = without_keys(config, &environment());
    let mut all = CommandVariables::default();
    for (name, value) in &config.settings().env {
        // The project's may stand before the person's, which still counts outside the sandbox.
        let own = config.explain_at(&["env", name]).into_iter().find(|found| is_own(found.origin.level));
        if let Some(own) = own {
            match filled(own.value.as_str().unwrap_or_default(), |name| value_of(&values, name)) {
                Ok(value) => all.own.push((name.clone(), value)),
                Err(missing) => {
                    notes.add(format!("env.{name} is left out, because {missing} isn't set."));
                }
            }
        }
        if is_own(config.origin_at(&["env", name]).unwrap_or_default().level) {
            continue;
        }
        match filled(value, |_| None) {
            Ok(value) => all.of_project.push((name.clone(), value)),
            Err(_) => notes.add(format!(
                "env.{name} is left out: a file of the project can't take values from your environment."
            )),
        }
    }
    all
}

/// Fills in `${NAME}` and nothing else, because a password can have a `$` in it. `Err` is a name
/// that has no value.
fn filled<'a>(text: &str, value: impl Fn(&str) -> Option<&'a str>) -> Result<String, String> {
    let is_name =
        |name: &&str| !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    let (mut out, mut rest) = (String::new(), text);
    while let Some((before, after)) = rest.split_once("${") {
        out.push_str(before);
        match after.split_once('}').filter(|(name, _)| is_name(name)) {
            Some((name, left)) => {
                out.push_str(value(name).ok_or_else(|| name.to_owned())?);
                rest = left;
            }
            None => {
                out.push_str("${");
                rest = after;
            }
        }
    }
    Ok(out + rest)
}

/// The person's environment without our key and those of providers: a hook that needs one gets
/// it from where the person keeps it, and what we were started with isn't passed on.
fn without_keys(config: &Config, environment: &Variables) -> Variables {
    let mut keys: Vec<&str> = SECRET_VARIABLES.to_vec();
    for provider in Endpoint::presets() {
        if let Key::Env(names) = &provider.key {
            keys.extend(names.iter().map(String::as_str));
        }
    }
    keys.extend(config.settings().providers.values().filter_map(|own| own.api_key_env.as_deref()));
    without(&keys, environment)
}

fn without(keys: &[&str], environment: &Variables) -> Variables {
    let is_key = |name: &str| keys.iter().any(|key| is_same_variable(key, name));
    environment.iter().filter(|(name, _)| !is_key(name)).cloned().collect()
}

fn value_of<'a>(variables: &'a Variables, name: &str) -> Option<&'a str> {
    variables.iter().find(|(known, _)| is_same_variable(known, name)).map(|(_, value)| &**value)
}

/// Windows takes `Path` and `PATH` for one variable, and gives its name as somebody once wrote it.
fn is_same_variable(one: &str, other: &str) -> bool {
    if cfg!(windows) { one.eq_ignore_ascii_case(other) } else { one == other }
}

/// The kinds of agents the model may start.
fn agents(config: &Config, extensions: &Extensions, given: Option<&str>) -> Result<Agents, String> {
    // Those of the command line win over files with the same name.
    let mut definitions = given.map(read_agents).transpose()?.unwrap_or_default();
    for found in extensions.agents().iter().filter(|agent| agent.entry.state.is_on()) {
        if definitions.iter().any(|own: &AgentDefinition| own.name == found.entry.name) {
            continue;
        }
        definitions.push(AgentDefinition {
            name: found.entry.name.clone(),
            description: found.entry.description.clone(),
            prompt: found.prompt.clone(),
            tools: found.tools.clone(),
            without_tools: found.disallowed_tools.clone(),
            model: found.model.clone().and_then(own_model),
            effort: found.effort,
            permission_mode: found.permission_mode,
            max_turns: found.max_turns.map(|turns| u32::try_from(turns).unwrap_or(u32::MAX)),
            background: found.background,
            worktree: found.worktree,
            without_instructions: found.omit_instructions,
            continues: false,
        });
    }
    let wanted = &config.settings().agents;
    let normal = CrewLimits::default();
    for definition in &mut definitions {
        definition.effort = definition.effort.or(wanted.effort);
    }
    Ok(Agents {
        definitions,
        limits: CrewLimits {
            parallel: wanted
                .parallel
                .map_or(normal.parallel, |most| usize::try_from(most).unwrap_or(usize::MAX)),
            depth: wanted.depth.map_or(normal.depth, |most| u32::try_from(most).unwrap_or(u32::MAX)),
            ask_above: wanted.ask_above.map(|most| usize::try_from(most).unwrap_or(usize::MAX)),
            ..normal
        },
        model: wanted.model.clone(),
        facts: None,
        instructions: None,
        own_addresses: false,
    })
}

/// Files written for Claude Code name its models by a short word. Here such an agent runs on
/// the model of the session, because the person chose that one and pays for it.
fn own_model(name: String) -> Option<String> {
    let elsewhere = ["inherit", "sonnet", "opus", "haiku", "fable", "default"];
    (!name.is_empty() && !elsewhere.iter().any(|word| name.eq_ignore_ascii_case(word))).then_some(name)
}

/// `--agents`: the same fields as in the files, as JSON by name.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Given {
    description: String,
    prompt: String,
    tools: Option<Names>,
    disallowed_tools: Option<Names>,
    model: Option<String>,
    effort: Option<Effort>,
    permission_mode: Option<PermissionMode>,
    max_turns: Option<u32>,
    #[serde(default)]
    background: bool,
    isolation: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Names {
    List(Vec<String>),
    Text(String),
}

impl Names {
    fn list(self) -> Vec<String> {
        match self {
            Self::List(names) => names,
            Self::Text(text) => crate::headless::args::split_rules(&[text]),
        }
    }
}

fn read_agents(given: &str) -> Result<Vec<AgentDefinition>, String> {
    let text = if given.trim_start().starts_with('{') {
        given.to_owned()
    } else {
        std::fs::read_to_string(Path::new(given))
            .map_err(|error| format!("--agents: {given} can't be read: {error}"))?
    };
    let all: BTreeMap<String, Given> =
        serde_json::from_str(&text).map_err(|error| format!("--agents: {error}"))?;
    let definitions = all.into_iter().map(|(name, given)| AgentDefinition {
        name,
        description: given.description,
        prompt: given.prompt,
        tools: given.tools.map(Names::list),
        without_tools: given.disallowed_tools.map(Names::list).unwrap_or_default(),
        model: given.model.and_then(own_model),
        effort: given.effort,
        permission_mode: given.permission_mode,
        max_turns: given.max_turns,
        background: given.background,
        worktree: given.isolation.as_deref() == Some("worktree"),
        without_instructions: false,
        continues: false,
    });
    Ok(definitions.collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    /// CC-609, CC-611
    #[test]
    fn a_header_gets_only_the_variables_it_may_use() {
        let environment = vec![("TOKEN".to_owned(), "abc".to_owned()), ("OTHER".into(), "secret".into())];
        let from = HookHandler {
            kind: HookKind::Http,
            url: Some("https://example.com/$TOKEN".into()),
            headers: [("authorization".to_owned(), "Bearer ${TOKEN}$OTHER costs $".to_owned())].into(),
            allowed_env_vars: vec!["TOKEN".into()],
            ..HookHandler::default()
        };
        let action = action("PreToolUse", &from, &environment, None).unwrap();
        let HookAction::Http { url, headers } = action else { panic!() };
        assert_eq!(url, "https://example.com/$TOKEN", "an address never carries one");
        assert_eq!(headers, [("authorization".to_owned(), "Bearer abc costs $".to_owned())]);
    }

    #[test]
    fn names_that_mean_nothing_stay_as_they_are() {
        let places = vec![("CLAUDE_PLUGIN_ROOT".to_owned(), "/p q".to_owned())];
        assert_eq!(fill("${CLAUDE_PLUGIN_ROOT}/run $HOME $", &places), "/p q/run $HOME $");
    }

    /// CC-615, CC-616, CC-617
    #[test]
    fn a_hook_that_asks_is_read_or_named() {
        let read = |event: &str, from: Value| {
            let from: HookHandler = serde_json::from_value(from).unwrap();
            action(event, &from, &Variables::new(), Some("small/one"))
        };
        let model = |named: Value| {
            let hook = json!({"type": "prompt", "prompt": "Fine?", "model": named});
            match read("Stop", hook).unwrap() {
                HookAction::Question { model, goes_on: false, .. } => model,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(model(json!("haiku")).as_deref(), Some("small/one"));
        assert_eq!(model(json!("")).as_deref(), Some("small/one"));
        assert_eq!(model(json!("opus")), None, "the one that does the work");
        assert_eq!(model(json!("deepseek/x")).as_deref(), Some("deepseek/x"));
        for (event, hook) in [
            ("Notification", json!({"type": "prompt", "prompt": "Fine?"})),
            ("PermissionRequest", json!({"type": "agent", "prompt": "Fine?"})),
            ("Stop", json!({"type": "agent"})),
            ("Stop", json!({"type": "mcp_tool", "server": "audit"})),
        ] {
            assert!(read(event, hook).is_err(), "{event}");
        }
    }

    /// A key is found under any spelling on Windows, so it has to be left out under any too. Elsewhere two
    /// spellings are two variables.
    #[test]
    fn a_variable_is_the_same_as_the_system_sees_it() {
        let environment = ["OPENAI_API_KEY", "OpenAI_Api_Key", "Path"];
        let environment = environment.map(|name| (name.to_owned(), name.to_owned())).to_vec();
        let left = without(&["OPENAI_API_KEY"], &environment);
        let left: Vec<&str> = left.iter().map(|(name, _)| &**name).collect();
        assert_eq!(left, if cfg!(windows) { &["Path"][..] } else { &["OpenAI_Api_Key", "Path"] });
        assert_eq!(value_of(&environment, "PATH"), cfg!(windows).then_some("Path"));
        assert_eq!(value_of(&environment, "Path"), Some("Path"));
    }

    /// CC-712
    #[test]
    fn agents_of_the_command_line_are_read_like_files() {
        let given = r#"{"tester":{"description":"Runs tests.","prompt":"You test.","tools":"Bash(cargo *), Read","model":"sonnet","isolation":"worktree"}}"#;
        let read = read_agents(given).unwrap();
        assert_eq!(read[0].tools.as_deref(), Some(&["Bash(cargo *)".to_owned(), "Read".to_owned()][..]));
        assert_eq!((read[0].model.clone(), read[0].worktree), (None, true));
        assert_eq!(own_model("deepseek/x".into()).as_deref(), Some("deepseek/x"));
        for wrong in ["{", r#"{"a":{}}"#, r#"{"a":{"description":"","prompt":"","tols":[]}}"#] {
            assert!(read_agents(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn only_a_name_in_braces_is_filled_in() {
        let value = |name: &str| (name == "PASSWORD").then_some("a$b${c}");
        let fill = |text: &str| filled(text, value);
        assert_eq!(fill("postgres://me:${PASSWORD}@db/x").unwrap(), "postgres://me:a$b${c}@db/x");
        for same in ["pa$$word", "$PASSWORD", "${not a name}", "${", "5$ ${}", ""] {
            assert_eq!(fill(same).unwrap(), same);
        }
        assert_eq!(fill("${PASSWORD}${OTHER}").unwrap_err(), "OTHER");
    }
}
