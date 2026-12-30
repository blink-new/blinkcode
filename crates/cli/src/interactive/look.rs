//! How the person wants the screen to be, from their settings and back into them.

use std::path::Path;

use blinkcode_config::{Config, Edit, Level, Options, Paths};
use blinkcode_tui::Look;

/// Read before the session is put together, because the first frame needs the colors. A mistake
/// in the settings is reported with the session.
pub fn read(folder: &Path) -> Option<Look> {
    let config = load(folder).ok()?;
    let screen = &config.settings().screen;
    Some(Look {
        theme: screen.theme.clone().unwrap_or_default(),
        still: screen.reduced_motion == Some(true),
        text_width: screen.prose_width.and_then(|width| usize::try_from(width).ok()),
    })
}

/// Keep a setting such as `screen.theme` for every session from now on.
pub fn save(folder: &Path, key: &str, value: &str) -> Result<(), String> {
    let path = key.split('.').map(str::to_owned).collect();
    load(folder)?
        .write(Level::User, &[Edit::Set(path, value.into())])
        .map(|_| ())
        .map_err(|error| error.to_string())
}

fn load(folder: &Path) -> Result<Config, String> {
    let paths = Paths::from_env().map_err(|error| error.to_string())?;
    Config::load(Options::new(paths, folder)).map_err(|error| error.to_string())
}
