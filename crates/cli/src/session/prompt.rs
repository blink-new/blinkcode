//! The system prompt: ours, that of the model's profile, or the person's own.

use std::path::PathBuf;

use blinkcode_engine::SystemPrompt;

use super::{Draft, Failure, Ground, usage, voice::Voice};
use crate::headless::args::RunArgs;

pub fn add(ground: &Ground<'_>, draft: &mut Draft) -> Result<(), Failure> {
    let voice = Voice::of(&ground.config, &ground.found);
    draft.options.system_prompt = system_prompt(ground.cli, ground.profile().prompt, &voice)?.text();
    let (file, text) = (&ground.cli.append_agent_prompt_file, &ground.cli.append_agent_prompt);
    let more = appended(file.as_ref(), text.as_ref())?;
    draft.options.agents.append = (!more.is_empty()).then(|| more.join("\n\n"));
    Ok(())
}

fn read(path: &PathBuf) -> Result<String, Failure> {
    std::fs::read_to_string(path)
        .map_err(|error| usage(format!("The file {} can't be read: {error}", path.display())))
}

/// The text of the file comes first.
fn appended(file: Option<&PathBuf>, text: Option<&String>) -> Result<Vec<String>, Failure> {
    let file = file.map(read).transpose()?;
    Ok(file.into_iter().chain(text.cloned()).collect())
}

fn system_prompt(cli: &RunArgs, for_model: Option<String>, voice: &Voice) -> Result<SystemPrompt, Failure> {
    let replace = match &cli.system_prompt_file {
        Some(path) => Some(read(path)?),
        None => cli.system_prompt.clone(),
    };
    // The words of such a style are in `append`, and an empty text here leaves ours out.
    let replace = replace.or_else(|| voice.replaces.then(String::new));
    let mut append = vec![voice.text()];
    append.extend(appended(cli.append_system_prompt_file.as_ref(), cli.append_system_prompt.as_ref())?);
    Ok(SystemPrompt { replace, for_model, append })
}
