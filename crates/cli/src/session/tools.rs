//! What the model can do: our tools with their options, and which of them it is offered.

use std::sync::Arc;

use blinkcode_api::{CommandRunner, Tool};
use blinkcode_config::Config;
use blinkcode_engine::PersonShell;
use blinkcode_tools::{EditForm, Wording, searches_of_this_person};

use super::{Draft, Ground, Notes, draft::measures, notes};
use crate::headless::args::RunArgs;

/// Seldom wanted, so their descriptions are sent only once the model asks for them.
const LATER: [&str; 7] =
    [notes::NAME, "NotebookEdit", "BashOutput", "KillShell", "WebFetch", "WebSearch", "ExitPlanMode"];
/// Finds the tools that are only named.
const SEARCH: &str = "ToolSearch";

/// Makes them of `draft.tools`, which the parts before this one have filled in.
pub fn add(ground: &Ground<'_>, draft: &mut Draft) {
    let (config, provider) = (&ground.config, &ground.provider);
    let mut search = provider.search.clone();
    // Another service answers when the first one is at its limit, or without a Blink account.
    if config.policy().provider("tavily").is_ok() && config.policy().provider("brave").is_ok() {
        search.extend(searches_of_this_person(&provider.net, |name| std::env::var(name).ok()));
    }
    let mut options = draft.tools.clone();
    options.edit_form = match ground.profile().edit {
        blinkcode_models::EditForm::Replace => EditForm::Replace,
        blinkcode_models::EditForm::Patch => EditForm::Patch,
    };
    options.wording = Wording {
        edit_list: measures("edit-list"),
        only_lists: measures("only-lists"),
        larger_reads: measures("larger-reads"),
    };
    options.net = provider.net.clone();
    options.search = search;
    let mut tools = blinkcode_tools::builtin(options);
    draft.parts.person = person_shell(&tools, ground.trial.runner());
    if config.settings().memory.enabled != Some(false) {
        tools.push(Arc::new(notes::Notes::new(Arc::clone(&ground.live))));
    }
    let has_skills = !ground.found.skill_list(0).0.is_empty();
    let has_servers = draft.parts.servers.is_some();
    (draft.parts.tools, draft.parts.later_tools) =
        choose_tools(ground.cli, config, tools, ground.attended, has_skills, has_servers, &ground.notes);
}

type Tools = Vec<Arc<dyn Tool>>;

/// What the person's own commands run with, whatever the model is offered.
fn person_shell(tools: &Tools, runner: impl CommandRunner + 'static) -> Option<PersonShell> {
    let find = |name: &str| tools.iter().find(|tool| tool.spec().name == name).cloned();
    Some(PersonShell { run: find("Bash")?, kill: find("KillShell")?, commands: Arc::new(runner) })
}

/// What a session offers its model: tools sent with every request, and tools that are only
/// named. A bare name in a deny rule takes a tool away; `--tools` names the only ones to offer,
/// and those are all sent.
fn choose_tools(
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
            // The screen can't show a plan yet, and the session would wait for an answer that never
            // comes. This line goes when the screen has that view.
            && (!attended || name != "ExitPlanMode")
            && (has_skills || name != "Skill")
            && !denied.iter().any(|rule| rule == name)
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
            notes.add(format!("--tools: there is no tool {name}."));
        }
    }
    tools.retain(|tool| wanted.iter().any(|name| tool.spec().name.eq_ignore_ascii_case(name)));
    (tools, Vec::new())
}
