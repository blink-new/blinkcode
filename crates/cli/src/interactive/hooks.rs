//! What `/hooks` shows: which hooks there are, by moment, whose they are, and why one doesn't run.

use blinkcode_config::{Config, HeldBack, Hook, HookKind, Level, Origin};
use blinkcode_tui::HookRow;

use crate::{out, session};

/// As they are now, in the order in which their moments come. With `is_bare` only those of the company.
pub fn rows(config: &Config, is_bare: bool) -> Vec<HookRow> {
    let hooks = config.hooks(&config.find_extensions(&[]));
    let hooks = hooks.into_iter().filter(|hook| !is_bare || hook.origin.level == Level::Company);
    let mut rows: Vec<_> =
        hooks.filter_map(|hook| Some((session::moment(&hook.event)?, row(config, &hook)))).collect();
    let waits = config.held_back().iter().filter(|held| !is_bare && held.kind == "hooks");
    rows.extend(waits.filter_map(|held| Some((session::moment(&held.name)?, that_waits(config, held)))));
    rows.sort_by_key(|(moment, _)| *moment);
    rows.into_iter().map(|(_, row)| row).collect()
}

fn row(config: &Config, hook: &Hook) -> HookRow {
    let handler = hook.handler();
    let not_yet = |kind: &str| (kind.to_owned(), Some("not in this version yet"));
    let (what, off) = match handler.kind {
        HookKind::Command => (hook.shown(), config.missing_script(hook).map(|_| "not there")),
        HookKind::Http => (handler.url.unwrap_or_default(), None),
        HookKind::Prompt => not_yet("asks a model"),
        HookKind::Agent => not_yet("sends an agent"),
        HookKind::McpTool => not_yet("calls a tool of a server"),
    };
    let only = hook.matcher.as_deref().filter(|only| !only.is_empty() && *only != "*");
    let plugin = hook.plugin.as_ref().map(|(id, _)| format!("The plugin {id}"));
    HookRow {
        from: plugin.unwrap_or_else(|| whose(config, &hook.origin)),
        when: only.map_or_else(|| hook.event.clone(), |only| format!("{} {only}", hook.event)),
        what: out::short(&what),
        off: off.map(str::to_owned),
    }
}

fn that_waits(config: &Config, held: &HeldBack) -> HookRow {
    HookRow {
        from: whose(config, &held.origin),
        when: held.name.clone(),
        what: out::short(&held.what),
        off: Some("off until trusted · /trust".to_owned()),
    }
}

pub(super) fn whose(config: &Config, origin: &Origin) -> String {
    let whose = match origin.level {
        Level::User => "Yours",
        Level::Project => "This project's",
        Level::ProjectLocal => "Yours in this project",
        Level::Company => "Your company's",
        level => level.name(),
    };
    let inside = origin.file.strip_prefix(&config.project().root).ok().filter(|_| origin.level.is_project());
    let file = inside.unwrap_or(&origin.file).display().to_string();
    format!("{whose}, {}", out::short(&file))
}
