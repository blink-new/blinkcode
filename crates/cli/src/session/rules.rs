//! What a session may do without asking, and the walls around its commands.

use std::sync::Arc;

use super::{
    Before, Draft, Ground,
    careful::CarefulPermissions,
    live::{self, LivePermissions},
    walls::{self, Walls},
};

pub fn add(ground: &Ground<'_>, draft: &mut Draft) {
    let (config, settings) = (&ground.config, ground.config.settings());
    let ignored = live::not_applied(config);
    if !ignored.is_empty() {
        ground.notes.add(format!(
            "This version can't apply these rules yet, so it asks about every call: {}",
            ignored.join(", ")
        ));
    }
    let cautious = config.cautious() || !ignored.is_empty();
    let idle = walls::without_effect(config);
    if !idle.is_empty() {
        ground.notes.add(format!("These settings have no effect in this version: {}", idle.join(", ")));
    }
    let build = |cautious| {
        Walls::new(config, &ground.trial, &ground.cwd, &ground.outputs, cautious)
            .trusting(config, ground.waits.is_empty())
    };
    let walls = build(cautious);
    let before = ground.saved.before.as_ref().filter(|_| ground.cli.mode().is_none());
    if let Some(text) = before.and_then(Before::lost_mode) {
        ground.notes.add(text);
    }
    let chosen = ground.cli.mode().or_else(|| before?.mode(config, &ground.cwd, walls.is_trusted()));
    draft.options.mode_was_chosen =
        ground.cli.mode().is_some() || chosen.is_some() && before.is_some_and(Before::mode_was_chosen);
    let (mode, second_look) = chosen.map_or_else(|| walls.start_mode(config), |mode| (mode, None));
    (draft.options.permission_mode, draft.options.second_look) = (mode, second_look);

    draft.tools.output_folder = walls.outputs().to_owned();
    draft.tools.language_servers = walls.language_servers();
    // Helpers run without a question, so they too hear of a rule that comes later.
    let (live, usual, careful) = (Arc::clone(&ground.live), build(false).helpers(), build(true).helpers());
    draft.tools.helpers =
        Arc::new(
            move |mode, helper| if live.is_careful() { careful(mode, helper) } else { usual(mode, helper) },
        );
    draft.tools.formatters = walls.formatters(config);

    let mut roots = ground.roots.clone();
    // The model reads there what was too long for the conversation.
    roots.push(ground.outputs.clone());
    let commands_run_unasked = settings.sandbox.auto_allow != Some(false);
    // What holds the commands is told by the walls that count at that moment.
    let (live, usual, careful) = (Arc::clone(&ground.live), build(false), build(true));
    let attended = ground.attended;
    draft.handles.held_by = Some(Box::new(move || {
        let walls = if live.is_careful() { careful } else { usual };
        walls.held(mode, attended)
    }));
    // A rule can come while the session runs, so both are ready, each with walls of its own.
    let rules = |cautious| {
        let (roots, walls) = (roots.clone(), build(cautious));
        Arc::new(CarefulPermissions { roots, cautious, walls, commands_run_unasked })
    };
    draft.parts.permissions = Arc::new(LivePermissions {
        live: Arc::clone(&ground.live),
        usual: rules(false),
        careful: rules(true),
    });
}
