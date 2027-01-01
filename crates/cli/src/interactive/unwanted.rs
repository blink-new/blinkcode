//! How many guesses of the next prompt nobody took, one after the other. It holds for all folders, and the program writes
//! it, so it stands beside the favorites and not in the settings.

use std::path::PathBuf;

use blinkcode_config::Paths;

use super::look;

fn file() -> Option<PathBuf> {
    Paths::from_env().ok().map(|paths| paths.data.join("unwanted-suggestions"))
}

/// Without the file, and with one that nobody can read, there were none.
pub fn count() -> u32 {
    let text = file().and_then(|file| std::fs::read_to_string(file).ok());
    text.and_then(|text| text.trim().parse().ok()).unwrap_or_default()
}

/// When it can't be written, a few more suggestions come than somebody wants. That is not worth a word.
pub fn keep(count: u32) {
    if let Some(file) = file() {
        look::replace(&file, &count.to_string()).ok();
    }
}
