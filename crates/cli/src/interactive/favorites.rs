//! The models somebody wants to have at hand, for all folders. The screen changes them, so they stand in a file of their
//! own and not in the settings, which people write.

use std::path::PathBuf;

use blinkcode_config::Paths;
use blinkcode_models::full_name;

use super::look;

fn file() -> Option<PathBuf> {
    Paths::from_env().ok().map(|paths| paths.data.join("favorites.json"))
}

fn read(text: &str) -> Vec<String> {
    serde_json::from_str(text).unwrap_or_default()
}

/// The one marked last is the last. Without the file, and with one that nobody can read, there are none.
pub fn all() -> Vec<String> {
    file().and_then(|file| std::fs::read_to_string(file).ok()).map(|text| read(&text)).unwrap_or_default()
}

fn with(mut models: Vec<String>, model: &str, is_on: bool) -> Vec<String> {
    models.retain(|known| known != model);
    models.extend(is_on.then(|| model.to_owned()));
    models
}

/// `model` is what is typed for it. A short name means another model one day, so its whole name is kept.
pub fn mark(model: &str, is_on: bool) -> Result<(), String> {
    let file = file().ok_or("There is no folder for your data")?;
    let model = full_name(model).unwrap_or(model);
    // Another window may have marked one as well.
    let models = with(all(), model, is_on);
    let text = serde_json::to_string_pretty(&models).map_err(|error| error.to_string())?;
    look::replace(&file, &text)
        .map_err(|error| format!("The favorite can't be saved in {}: {error}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_is_marked_once_and_a_broken_file_holds_up_nobody() {
        let marked = |models: &[&str], model, is_on| {
            with(models.iter().map(|model| (*model).to_owned()).collect(), model, is_on)
        };
        assert_eq!(marked(&["a", "b"], "a", true), ["b", "a"]);
        assert_eq!(marked(&["a", "b"], "a", false), ["b"]);
        assert!(read("{\"half").is_empty());
    }
}
