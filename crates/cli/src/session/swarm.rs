//! What a swarm needs of a session: a place for its copies of the project, and a model for its
//! workers.

use std::path::{Path, PathBuf};

use blinkcode_engine::SwarmSetup;
use tempfile::TempDir;

use super::{
    draft::Draft,
    ground::{DEFAULT_MODEL, Ground},
};

pub fn add(ground: &Ground<'_>, draft: &mut Draft) {
    let homes = homes(&ground.config.paths().data, ground.saved.scratch.as_ref());
    let of_agents = draft.options.agents.model.clone();
    let worker = of_agents.or_else(|| (ground.provider.name == "blink").then(|| DEFAULT_MODEL.to_owned()));
    draft.options.swarm = Some(SwarmSetup { homes, worker });
}

/// Beside our data and not in it: the sandbox hides our data from every command, and the checks of
/// a swarm run in its copies.
pub fn homes(data: &Path, scratch: Option<&TempDir>) -> PathBuf {
    let name = data.file_name().unwrap_or_default().to_string_lossy();
    scratch.map_or_else(
        || data.with_file_name(format!("{name}-swarms")),
        |scratch| scratch.path().join("swarms"),
    )
}
