//! Skills and the person's own commands, for the list after `/`.

use blinkcode_config::Skill;
use blinkcode_tui::{CustomCommand, REVIEW};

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
    if !commands.iter().any(|command| command.name == REVIEW) {
        commands.push(CustomCommand {
            name: REVIEW.into(),
            finds: true,
            argument: "branch, commit or #12".into(),
            description: "Ask a new agent to review your changes".into(),
        });
    }
    // Capitals would all come before the first small letter, and nobody looks for a name there.
    commands.sort_by_cached_key(|command| (command.name.to_lowercase(), command.name.clone()));
    commands
}
