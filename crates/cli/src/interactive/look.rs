//! How the person wants the screen to be, from their settings and back into them.

use std::path::Path;

use blinkcode_config::{Config, Edit, Level, Options, Paths};
use blinkcode_tui::Look;

/// What the settings say about the screen.
pub fn of(config: &Config) -> Look {
    let screen = &config.settings().screen;
    Look {
        theme: screen.theme.clone().unwrap_or_default(),
        still: screen.reduced_motion == Some(true),
        text_width: screen.prose_width.and_then(|width| usize::try_from(width).ok()),
    }
}

/// Keep a setting such as `screen.theme` for every session from now on.
pub fn save(folder: &Path, key: &str, value: &str) -> Result<(), String> {
    let path = key.split('.').map(str::to_owned).collect();
    load(folder)?
        .write(Level::User, &[Edit::Set(path, value.into())])
        .map(|_| ())
        .map_err(|error| error.to_string())
}

pub fn load(folder: &Path) -> Result<Config, String> {
    let paths = Paths::from_env().map_err(|error| error.to_string())?;
    Config::load(Options::new(paths, folder)).map_err(|error| error.to_string())
}
