//! What the guide to our own settings says about them as they are right now. A command of the agent can't find this
//! out: it gets no keys, and a server that wants one doesn't answer without it.

use std::{path::Path, time::Duration};

use blinkcode_config::{Config, Options, Paths, clean};

use super::{offered, own_providers};
use crate::{headless::args::RunArgs, models::window};

/// A server that says nothing for so long doesn't help anybody now.
const PATIENCE: Duration = Duration::from_secs(15);

/// Reads the files anew, and asks the person's own servers which models they have. That costs nothing. No command
/// from the settings runs for it, or changing a file would be enough to run one.
pub async fn look(cli: &RunArgs, cwd: &Path) -> String {
    let config = Paths::from_env().map_err(|error| error.to_string());
    let config =
        config.and_then(|paths| Config::load(Options::new(paths, cwd)).map_err(|error| error.to_string()));
    let config = match config {
        Ok(config) => config,
        Err(why) => return format!("The settings can't be read: {}", clean(&why)),
    };
    let wrong = config.problems().iter().map(|problem| format!("{}: {}", problem.origin, problem.message));
    let mut lines: Vec<String> =
        wrong.chain(own_providers::problems(&config)).map(|line| clean(&line)).collect();
    if lines.is_empty() {
        lines.push("The settings can be read, and every key in them is known.".into());
    }
    for name in config.settings().providers.keys() {
        lines.push(clean(&format!("`{name}` {}", answer(cli, &config, name).await)));
    }
    lines.iter().map(|line| format!("- {line}\n")).collect()
}

async fn answer(cli: &RunArgs, config: &Config, name: &str) -> String {
    let own = &config.settings().providers[name];
    if own.api_key_helper.is_some() || own.headers_helper.is_some() {
        return "gets its key from a command, which isn't run for this. /model shows whether it answers."
            .into();
    }
    let Ok(offered) = tokio::time::timeout(PATIENCE, offered::of(cli, config, name.to_owned())).await else {
        return format!("says nothing within {} seconds.", PATIENCE.as_secs());
    };
    let Some(offered) = offered else { return "answers, and has no model that can be used.".into() };
    if let Some(problem) = offered.problem {
        let problem = problem.strip_prefix(&format!("{name}: ")).unwrap_or(&problem);
        return format!("can't be used yet: {problem}");
    }
    let models = offered.models.iter().take(MOST).map(|(id, model)| match window(model) {
        Some(window) => format!("`{id}` (reads {window} at once)"),
        None => format!("`{id}`"),
    });
    let models = models.collect::<Vec<_>>().join(", ");
    let more = match offered.models.len().saturating_sub(MOST) {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    let unlisted = match &offered.unlisted[..] {
        [] => String::new(),
        names => format!(" The server doesn't list {}, so check the names.", names.join(", ")),
    };
    format!("answers. Its models: {models}{more}.{unlisted}")
}

/// More names help nobody to choose one.
const MOST: usize = 30;
