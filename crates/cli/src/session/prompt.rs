//! The system prompt: ours, that of the model's profile, or the person's own.

use std::path::PathBuf;

use blinkcode_engine::SystemPrompt;

use super::{Draft, Failure, Ground, usage};
use crate::headless::args::RunArgs;

pub fn add(ground: &Ground<'_>, draft: &mut Draft) -> Result<(), Failure> {
    draft.options.system_prompt = system_prompt(ground.cli, ground.profile().prompt)?.text();
    Ok(())
}

fn system_prompt(cli: &RunArgs, for_model: Option<String>) -> Result<SystemPrompt, Failure> {
    let read = |path: &PathBuf| {
        std::fs::read_to_string(path)
            .map_err(|error| usage(format!("The file {} can't be read: {error}", path.display())))
    };
    let replace = match &cli.system_prompt_file {
        Some(path) => Some(read(path)?),
        None => cli.system_prompt.clone(),
    };
    let mut append = Vec::new();
    if let Some(path) = &cli.append_system_prompt_file {
        append.push(read(path)?);
    }
    append.extend(cli.append_system_prompt.clone());
    Ok(SystemPrompt { replace, for_model, append })
}
