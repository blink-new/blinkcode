//! What the model can do: our tools with their options, and which of them it is offered.

use std::{path::Path, sync::Arc, time::Duration};

use blinkcode_api::{CommandError, CommandRequest, CommandRunner, Confinement, RunningCommand, Tool};
use blinkcode_config::Config;
use blinkcode_engine::PersonShell;
use blinkcode_permissions::RuleSet;
use blinkcode_protocol::Secret;
use blinkcode_tools::{EditForm, searches_of_this_person};

use super::{Draft, Ground, Notes, company, extensions, notes, outputs, secrets};
use crate::headless::args::RunArgs;

/// The way to tools of servers that are not in the list.
const FOR_SERVERS: [&str; 2] = ["ToolSearch", "CallTool"];

/// Makes them of `draft.tools`, which the parts before this one have filled in.
pub fn add(ground: &Ground<'_>, draft: &mut Draft) {
    let (config, provider) = (&ground.config, &ground.provider);
    let mut search = provider.search.clone();
    // Another service answers when the first one is at its limit, or without a Blink account.
    if company::may_search(config) {
        search.extend(searches_of_this_person(&provider.net, |name| std::env::var(name).ok()));
    }
    draft.tools.room = outputs::room(&config.paths().data);
    draft.tools.variables = extensions::variables(config, &ground.notes);
    if let Some(limit) = config.settings().commands.timeout_ms {
        // The model is told it in whole seconds.
        draft.tools.command_time = Duration::from_secs(limit.div_ceil(1_000).max(1));
    }
    draft.handles.background = draft.tools.background.clone();
    let mut options = draft.tools.clone();
    // The model can change, and each gets the way of editing it was made for.
    options.edit_form = EditForm::Every;
    options.net = provider.net.clone();
    options.search = search;
    let mut tools = blinkcode_tools::builtin(options);
    let shell = own_shell(config, &ground.notes);
    draft.parts.person = person_shell(&tools, InShell { runner: ground.trial.runner(), shell });
    if config.settings().memory.enabled != Some(false) {
        tools.push(Arc::new(notes::Notes::new(Arc::clone(&ground.live))));
    }
    let has_skills = !ground.found.skill_list(0, &[]).0.is_empty();
    // Without a server the engine leaves out the way to them, until the person adds one.
    let has_servers = draft.parts.servers.is_some();
    draft.parts.tools =
        choose_tools(ground.cli, config, tools, ground.attended, has_skills, has_servers, &ground.notes);
}

type Tools = Vec<Arc<dyn Tool>>;

/// The shell the person wants for their own commands.
fn own_shell(config: &Config, notes: &Notes) -> Option<String> {
    let shell = config.settings().commands.shell.clone()?;
    let name = Path::new(&shell).file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    if cfg!(windows) || !POSIX.contains(&name.as_str()) {
        let why = if cfg!(windows) { "on Windows" } else { "with a shell of another language than bash" };
        notes.set_up(format!(
            "`commands.shell` can't be `{shell}` {why}, so commands after `!` run in the usual one."
        ));
        return None;
    }
    Some(shell)
}

/// Shells that understand what is put around a command, such as where it ended.
const POSIX: [&str; 6] = ["bash", "zsh", "sh", "dash", "ksh", "mksh"];

/// Runs commands in the shell the person chose.
struct InShell<R> {
    runner: R,
    shell: Option<String>,
}

#[async_trait::async_trait]
impl<R: CommandRunner> CommandRunner for InShell<R> {
    async fn start(&self, mut request: CommandRequest) -> Result<Box<dyn RunningCommand>, CommandError> {
        if let Some(shell) = &self.shell {
            request.command = format!("exec {} -c {}", quoted(shell), quoted(&request.command));
        }
        self.runner.start(request).await
    }

    /// Only the agent's commands get secrets, and they run in the usual shell.
    async fn start_with_secrets(
        &self,
        request: CommandRequest,
        secrets: Vec<(String, Secret)>,
    ) -> Result<Box<dyn RunningCommand>, CommandError> {
        if secrets.is_empty() {
            return self.start(request).await;
        }
        Err(CommandError::Start("a command of the person gets no secret of the agent".into()))
    }

    fn can_confine(&self) -> bool {
        self.runner.can_confine()
    }

    fn kept_empty(&self, project: &Path, confinement: &Confinement) -> Vec<&'static str> {
        self.runner.kept_empty(project, confinement)
    }
}

/// One word for a shell, whatever is in it.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// What the person's own commands run with, whatever the model is offered.
fn person_shell(tools: &Tools, runner: impl CommandRunner + 'static) -> Option<PersonShell> {
    let find = |name: &str| tools.iter().find(|tool| tool.spec().name == name).cloned();
    Some(PersonShell { run: find("Bash")?, kill: find("KillShell")?, commands: Arc::new(runner) })
}

/// What a session offers its model, all of it with every request: a list that grew later would stand
/// before the conversation and cost all of it again. A bare name in a deny rule takes a tool away;
/// `--tools` names the only ones to offer.
pub fn choose_tools(
    cli: &RunArgs,
    config: &Config,
    mut tools: Tools,
    attended: bool,
    has_skills: bool,
    has_servers: bool,
    notes: &Notes,
) -> Tools {
    let rules = RuleSet::from_config(config);
    // A patch also makes files. Without the right to do that it changes those that are there.
    if rules.refuses_all_of("Write", None) {
        let narrow = |tool: Arc<dyn Tool>| tool.only_for_edits().unwrap_or(tool);
        tools = tools.into_iter().map(narrow).collect();
    }
    // Where nothing may be asked, no model is offered a way to ask. A plan is an answer there.
    let asks_nothing = config.settings().permissions.deny_instead_of_prompting;
    tools.retain(|tool| {
        let name = tool.spec().name.as_str();
        (attended || name != "AskUserQuestion")
            && !(asks_nothing && ["AskUserQuestion", "ExitPlanMode"].contains(&name))
            && (has_skills || name != "Skill")
            && (secrets::may_ask(cli, attended) || name != "RequestSecret")
            && (has_servers || !FOR_SERVERS.contains(&name))
            && !rules.refuses_all_of(name, None)
    });
    let Some(wanted) = cli.tools.as_deref().filter(|wanted| *wanted != "default") else {
        return tools;
    };
    let wanted: Vec<&str> = wanted.split([',', ' ']).filter(|name| !name.is_empty()).collect();
    for name in &wanted {
        if !tools.iter().any(|tool| tool.spec().name.eq_ignore_ascii_case(name)) {
            notes.speak_up(format!("--tools: there is no tool {name}."));
        }
    }
    // Servers are named elsewhere, and need their two.
    tools.retain(|tool| {
        let name = tool.spec().name.as_str();
        FOR_SERVERS.contains(&name) || wanted.iter().any(|wanted| name.eq_ignore_ascii_case(wanted))
    });
    tools
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    /// A rule can name a parameter only when this list has it, so the list is what the tools take.
    #[test]
    fn the_parameters_that_rules_know_are_those_of_the_tools() {
        let mut options = blinkcode_tools::ToolOptions::new("outputs");
        options.edit_form = blinkcode_tools::EditForm::Every;
        let tools = blinkcode_tools::builtin(options);
        for tool in tools.iter().filter(|tool| blinkcode_config::TOOLS.contains(&&*tool.spec().name)) {
            let spec = tool.spec();
            let properties = spec.input_schema["properties"].as_object().cloned().unwrap_or_default();
            let is_plain = |schema: &serde_json::Value| {
                let kind = schema["type"].as_str().unwrap_or("string");
                ["string", "number", "integer", "boolean"].contains(&kind)
            };
            let taken: BTreeSet<&str> = properties
                .iter()
                .filter(|(_, schema)| is_plain(schema))
                .map(|(name, _)| name.as_str())
                .collect();
            let known: BTreeSet<&str> = blinkcode_config::parameters(&spec.name).iter().copied().collect();
            // These are taken, and no model is told of them.
            let quiet = BTreeSet::from(["model", "wake_after"]);
            let others: BTreeSet<&str> = known.difference(&quiet).copied().collect();
            assert_eq!(others, taken, "{}", spec.name);
        }
    }
}
