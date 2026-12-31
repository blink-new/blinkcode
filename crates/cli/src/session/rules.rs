//! What a session may do without asking, and the walls around its commands.

use std::{path::PathBuf, sync::Arc};

use super::{
    Draft, Ground,
    careful::CarefulPermissions,
    live::{self, Live, LivePermissions},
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
    let (mode, second_look) = ground.cli.mode().map_or_else(|| walls.start_mode(config), |mode| (mode, None));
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
    draft.parts.permissions = Arc::new(permissions(&ground.live, &roots, commands_run_unasked, build));
}

/// A rule can come while the session runs, so both kinds are ready, each with walls of its own.
pub fn permissions(
    live: &Arc<Live>,
    roots: &[PathBuf],
    commands_run_unasked: bool,
    build: impl Fn(bool) -> Walls,
) -> LivePermissions {
    let rules = |cautious| {
        let (live, roots, walls) = (Arc::clone(live), roots.to_vec(), build(cautious));
        Arc::new(CarefulPermissions { live, roots, cautious, walls, commands_run_unasked })
    };
    LivePermissions { live: Arc::clone(live), usual: rules(false), careful: rules(true) }
}
