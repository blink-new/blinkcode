//! What the model can do: our tools with their options, and which of them it is offered.

use std::{path::Path, sync::Arc, time::Duration};

use blinkcode_api::{CommandError, CommandRequest, CommandRunner, RunningCommand, Tool};
use blinkcode_config::Config;
use blinkcode_engine::PersonShell;
use blinkcode_tools::{EditForm, searches_of_this_person};

use super::{Draft, Ground, Notes, company, extensions, notes, outputs, secrets};
use crate::headless::args::RunArgs;

/// Seldom wanted, so their descriptions are sent only once the model asks for them.
const LATER: [&str; 8] = [
    notes::NAME,
    "NotebookEdit",
    "BashOutput",
    "KillShell",
    "WebFetch",
    "WebSearch",
    "ExitPlanMode",
    "RequestSecret",
];
/// Finds the tools that are only named.
const SEARCH: &str = "ToolSearch";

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
    options.edit_form = match ground.profile().edit {
        blinkcode_models::EditForm::Replace => EditForm::Replace,
        blinkcode_models::EditForm::Patch => EditForm::Patch,
    };
    options.net = provider.net.clone();
    options.search = search;
    let mut tools = blinkcode_tools::builtin(options);
    let shell = own_shell(config, &ground.notes);
    draft.parts.person = person_shell(&tools, InShell { runner: ground.trial.runner(), shell });
    if config.settings().memory.enabled != Some(false) {
        tools.push(Arc::new(notes::Notes::new(Arc::clone(&ground.live))));
    }
    let has_skills = !ground.found.skill_list(0, &[]).0.is_empty();
    let has_servers = draft.parts.servers.is_some();
    (draft.parts.tools, draft.parts.later_tools) =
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

    fn can_confine(&self) -> bool {
        self.runner.can_confine()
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

/// What a session offers its model: tools sent with every request, and tools that are only
/// named. A bare name in a deny rule takes a tool away; `--tools` names the only ones to offer,
/// and those are all sent.
pub fn choose_tools(
    cli: &RunArgs,
    config: &Config,
    mut tools: Tools,
    attended: bool,
    has_skills: bool,
    has_servers: bool,
    notes: &Notes,
) -> (Tools, Tools) {
    let denied = &config.settings().permissions.deny;
    tools.retain(|tool| {
        let name = tool.spec().name.as_str();
        (attended || name != "AskUserQuestion")
            && (has_skills || name != "Skill")
            && (secrets::may_ask(&cli.secrets, attended) || name != "RequestSecret")
            && !denied.iter().any(|rule| blinkcode_config::with_our_name(rule) == name)
    });
    let Some(wanted) = cli.tools.as_deref().filter(|wanted| *wanted != "default") else {
        let (later, now): (Vec<_>, Vec<_>) =
            tools.into_iter().partition(|tool| LATER.contains(&tool.spec().name.as_str()));
        // Without anything to find, the tool that finds is only a cost.
        let now =
            now.into_iter().filter(|tool| has_servers || !later.is_empty() || tool.spec().name != SEARCH);
        return (now.collect(), later);
    };
    let wanted: Vec<&str> = wanted.split([',', ' ']).filter(|name| !name.is_empty()).collect();
    for name in &wanted {
        if !tools.iter().any(|tool| tool.spec().name.eq_ignore_ascii_case(name)) {
            notes.speak_up(format!("--tools: there is no tool {name}."));
        }
    }
    tools.retain(|tool| wanted.iter().any(|name| tool.spec().name.eq_ignore_ascii_case(name)));
    (tools, Vec::new())
}
