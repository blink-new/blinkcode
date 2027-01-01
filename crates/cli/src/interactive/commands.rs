//! Skills and the person's own commands, for the list after `/`.

use std::collections::HashMap;

use blinkcode_config::Skill;
use blinkcode_tui::{CustomCommand, INIT, REVIEW};

/// Those a person may start, by name.
pub fn of(skills: &[Skill]) -> Vec<CustomCommand> {
    let own = |name: &str| name.rsplit_once(':').map(|(_, own)| own.to_owned());
    let mut times: HashMap<String, usize> = HashMap::new();
    skills
        .iter()
        .filter_map(|skill| own(&skill.entry.name))
        .for_each(|own| *times.entry(own).or_default() += 1);
    // As the session finds them: by the name in the head, and without the plugin where only one has that name.
    let also = |skill: &Skill| {
        let plugin = skill.entry.name.rsplit_once(':').map(|(plugin, _)| plugin);
        let short = own(&skill.entry.name).filter(|own| times.get(own) == Some(&1));
        let called = skill.called.iter().flat_map(|called| {
            plugin.map(|plugin| format!("{plugin}:{called}")).into_iter().chain([called.clone()])
        });
        called.chain(short).collect()
    };
    let mut commands: Vec<_> = skills
        .iter()
        .filter(|skill| skill.for_person && skill.entry.state.is_on())
        .map(|skill| CustomCommand {
            also: also(skill),
            name: skill.entry.name.clone(),
            argument: skill.argument_hint.clone().unwrap_or_default(),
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
            commands.push(CustomCommand { name, also: Vec::new(), argument, description, finds });
        }
    }
    // Capitals would all come before the first small letter, and nobody looks for a name there.
    commands.sort_by_cached_key(|command| (command.name.to_lowercase(), command.name.clone()));
    commands
}
