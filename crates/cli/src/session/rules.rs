//! What a session may do without asking, and the walls around its commands.

use std::sync::Arc;

use blinkcode_config::{Behavior, Config};

use super::{
    Before, Draft, Ground, Notes,
    careful::CarefulPermissions,
    walls::{self, Walls},
};

pub fn add(ground: &Ground<'_>, draft: &mut Draft) {
    let (config, settings) = (&ground.config, ground.config.settings());
    let cautious = config.cautious() || rules_are_ignored(config, &ground.notes);
    let idle = walls::without_effect(config);
    if !idle.is_empty() {
        ground.notes.add(format!("These settings have no effect in this version: {}", idle.join(", ")));
    }
    let walls = Walls::new(config, &ground.trial, &ground.cwd, &ground.outputs, cautious)
        .trusting(config, ground.waits.is_empty());
    let before = ground.saved.before.as_ref().filter(|_| ground.cli.mode().is_none());
    if let Some(text) = before.and_then(Before::lost_mode) {
        ground.notes.add(text);
    }
    let chosen = ground.cli.mode().or_else(|| before?.mode(config, &ground.cwd));
    draft.options.mode_was_chosen =
        ground.cli.mode().is_some() || chosen.is_some() && before.is_some_and(Before::mode_was_chosen);
    let (mode, second_look) = chosen.map_or_else(|| walls.start_mode(config), |mode| (mode, None));
    (draft.options.permission_mode, draft.options.second_look) = (mode, second_look);

    draft.tools.output_folder = walls.outputs().to_owned();
    draft.tools.language_servers = walls.language_servers();
    draft.tools.helpers = walls.helpers();
    draft.tools.formatters = walls.formatters(config);

    let mut roots = ground.roots.clone();
    // The model reads there what was too long for the conversation.
    roots.push(ground.outputs.clone());
    let commands_run_unasked = settings.sandbox.auto_allow != Some(false);
    draft.parts.permissions = Arc::new(CarefulPermissions { roots, cautious, walls, commands_run_unasked });
}

/// Rules that forbid or ask need the permission engine, which is not part of this version yet.
/// Until it is, one such rule makes every call a question, and none is passed over in silence.
fn rules_are_ignored(config: &Config, notes: &Notes) -> bool {
    let tool_only = |rule: &str| !rule.contains('(');
    let mut ignored: Vec<String> = config
        .permission_rules()
        .into_iter()
        .filter(|rule| match rule.behavior {
            Behavior::Allow => false,
            Behavior::Deny => !tool_only(&rule.rule),
            Behavior::Ask => true,
        })
        .map(|rule| rule.rule)
        .collect();
    ignored
        .extend(config.settings().sandbox.read_only.iter().map(|place| format!("sandbox.readOnly {place}")));
    if !ignored.is_empty() {
        notes.add(format!(
            "This version can't apply these rules yet, so it asks about every call: {}",
            ignored.join(", ")
        ));
    }
    !ignored.is_empty()
}
