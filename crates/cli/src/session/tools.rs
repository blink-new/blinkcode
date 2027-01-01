//! What the model can do: our tools with their options, and which of them it is offered.

use std::{path::Path, sync::Arc, time::Duration};

use blinkcode_api::{CommandError, CommandRequest, CommandRunner, Confinement, RunningCommand, Tool};
use blinkcode_config::Config;
use blinkcode_engine::PersonShell;
use blinkcode_tools::{EditForm, searches_of_this_person};

use super::{Draft, Ground, Notes, company, extensions, notes, outputs};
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

/// The two ways of changing files. GPT models are made for the first.
const PATCH: &str = "apply_patch";
const REPLACING: [&str; 2] = ["Write", "Edit"];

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
    let denied = &config.settings().permissions.deny;
    tools.retain(|tool| {
        let name = tool.spec().name.as_str();
        (attended || name != "AskUserQuestion")
            && (has_skills || name != "Skill")
            && (has_servers || !FOR_SERVERS.contains(&name))
            && !denied.iter().any(|rule| blinkcode_config::with_our_name(rule) == name)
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
    // Each model edits with the tools it was made for. Whoever allows one of them means that way of working, whatever it
    // is called, and the others are never shown to the model.
    let has = |name: &str| wanted.iter().any(|wanted| name.eq_ignore_ascii_case(wanted));
    // One that was refused brings nothing along.
    let is_there = |name: &str| has(name) && tools.iter().any(|tool| tool.spec().name == name);
    let (may_patch, may_replace) = (REPLACING.into_iter().any(is_there), is_there(PATCH));
    // `Edit` alone makes no new files, and then a patch doesn't either.
    let may_only_edit = is_there("Edit") && !is_there("Write") && !may_replace;
    let is_other_form = |name: &str| match name {
        PATCH => may_patch,
        _ => may_replace && REPLACING.contains(&name),
    };
    // Servers are named elsewhere, and need their two.
    tools.retain(|tool| {
        let name = tool.spec().name.as_str();
        FOR_SERVERS.contains(&name) || has(name) || is_other_form(name)
    });
    if may_only_edit {
        for tool in tools.iter_mut().filter(|tool| tool.spec().name == PATCH) {
            if let Some(narrower) = tool.only_for_edits() {
                *tool = narrower;
            }
        }
    }
    tools
}
