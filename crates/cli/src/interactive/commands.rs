//! Skills and the person's own commands, for the list after `/`.

use blinkcode_config::Skill;
use blinkcode_tui::{CustomCommand, INIT, REVIEW};

/// Those a person may start, by name.
pub fn of(skills: Vec<Skill>) -> Vec<CustomCommand> {
    let mut commands: Vec<_> = skills
        .into_iter()
        .filter(|skill| skill.for_person && skill.entry.state.is_on())
        .map(|skill| CustomCommand {
            name: skill.entry.name,
            argument: skill.argument_hint.unwrap_or_default(),
            description: skill.entry.description.lines().next().unwrap_or_default().to_owned(),
            finds: false,
        })
        .collect();
    let ours = [
        (REVIEW, true, "branch, commit or #12", "Ask a new agent to review your changes"),
        (INIT, false, "", "Write down for agents how this project works, in AGENTS.md"),
    ];
    for (name, finds, argument, description) in ours {
        if !commands.iter().any(|command| command.name == name) {
            let (name, argument, description) = (name.into(), argument.into(), description.into());
            commands.push(CustomCommand { name, argument, description, finds });
        }
    }
    // Capitals would all come before the first small letter, and nobody looks for a name there.
    commands.sort_by_cached_key(|command| (command.name.to_lowercase(), command.name.clone()));
    commands
}
