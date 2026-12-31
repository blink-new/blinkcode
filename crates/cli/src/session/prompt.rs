//! The system prompt: ours, that of the model's profile, or the person's own.

use std::path::PathBuf;

use blinkcode_engine::SystemPrompt;

use super::{Draft, Failure, Ground, draft::measures, usage};
use crate::headless::args::RunArgs;

/// A line of our prompt, and what is measured in its place.
const TOGETHER: &str = "- Put independent reads and searches in one answer. They run side by side.";
const EDITS_TOO: &str = "- Put independent calls in one answer, because every answer costs the person seconds: \
                         reads and searches, and also edits, in one file or in several. Reads run side by side, \
                         edits in order.";

/// Stands behind that line. A sixth of the answers in recorded work only check the edit before.
const CHECK_ALONG: &str = "- Put an edit and the call that checks it in one answer. They run in order, so the \
                           check sees the edit. Don't ask for a diff afterwards: the result of an edit shows it.";

/// Ten of 27 calls of a recorded run are small experiments with a case or two each.
const TRY_TOGETHER: &str = "- When you try something out, put every case that could matter into one script and \
                            print them all: one run of many cases tells more than many runs of one.";

pub fn add(ground: &Ground<'_>, draft: &mut Draft) -> Result<(), Failure> {
    let mut text = system_prompt(ground.cli, ground.profile().prompt)?.text();
    if measures("try-together") {
        text = text.replace(TOGETHER, &format!("{TOGETHER}\n{TRY_TOGETHER}"));
    }
    if measures("check-along") {
        text = text.replace(TOGETHER, &format!("{TOGETHER}\n{CHECK_ALONG}"));
    }
    if measures("many-edits") {
        text = text.replace(TOGETHER, EDITS_TOO);
    }
    draft.options.system_prompt = text;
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
