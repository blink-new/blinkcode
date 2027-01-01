//! How the person wants the screen to be, from their settings and back into them.

use std::{
    io::{self, Write},
    path::{Path, PathBuf},
};

use blinkcode_config::{Config, Edit, EnterDoes, Level, Notify, Options, Paths};
use blinkcode_protocol::PermissionMode;
use blinkcode_tui::{Attention, Look, ThemeFile, View};

/// The modes that the company or the settings don't allow, so that nobody is offered one.
pub fn forbidden_modes(config: &Config) -> Vec<PermissionMode> {
    use PermissionMode::{AcceptEdits, Auto, Bypass, Default, DontAsk, Plan};
    let all = [Default, AcceptEdits, Plan, Auto, DontAsk, Bypass];
    all.into_iter().filter(|mode| config.may_use_mode(*mode).is_err()).collect()
}

/// What the settings say about the screen.
pub fn of(config: &Config) -> Look {
    let screen = &config.settings().screen;
    Look {
        line_parts: config.settings().status_line.as_ref().map(|line| line.parts.clone()).unwrap_or_default(),
        theme: screen.theme.clone().unwrap_or_default(),
        theme_file: screen.theme.as_ref().and_then(|name| theme_file(config, name)),
        still: screen.reduced_motion == Some(true),
        // A wheel that moves nothing is broken, and one that jumps over the window is of no use.
        wheel_rows: screen.wheel_rows.map(|rows| rows.clamp(1, 100) as usize),
        copies_by_key: screen.copy_on_select == Some(false),
        leaves_title: screen.terminal_title == Some(false),
        attention: match screen.notify.unwrap_or_default() {
            Notify::Auto => Attention::Auto,
            Notify::Bell => Attention::Bell,
            Notify::Desktop => Attention::Desktop,
            Notify::Off => Attention::Off,
        },
        cost: screen.cost == Some(true),
        text_width: screen.prose_width.and_then(|width| usize::try_from(width).ok()),
        view: match screen.view {
            Some(blinkcode_config::View::Verbose) => View::Verbose,
            Some(blinkcode_config::View::Focus) => View::Focus,
            Some(blinkcode_config::View::Normal) | None => View::Normal,
        },
        steps: false,
        tips: config.settings().tips.enabled != Some(false),
        suggests: config.settings().prompt_suggestions != Some(false),
        enter_waits: config.settings().while_working.enter == Some(EnterDoes::Queue),
    }
}

/// Where themes lie, the first one counts: the person's before the project's, and ours before those
/// for OpenCode, which work here as they are. The last word says whose it is.
fn theme_folders(config: &Config) -> Vec<(PathBuf, &'static str)> {
    let paths = config.paths();
    let root = &config.project().root;
    let mut folders = vec![(paths.config.join("themes"), "yours")];
    folders
        .extend(paths.home.iter().map(|home| (home.join(".config/opencode/themes"), "yours, from OpenCode")));
    folders.push((root.join(".blinkcode/themes"), "of the project"));
    folders.push((root.join(".opencode/themes"), "of the project, from OpenCode"));
    folders
}

/// Longer ones are no themes.
const LONGEST_THEME: u64 = 1 << 20;

fn read_theme(folder: &Path, name: &str, place: &str) -> Option<ThemeFile> {
    let path = folder.join(format!("{name}.json"));
    let is_file = std::fs::metadata(&path).is_ok_and(|file| file.is_file() && file.len() <= LONGEST_THEME);
    let text = is_file.then(|| std::fs::read_to_string(path).ok())??;
    Some(ThemeFile { name: name.to_owned(), place: place.to_owned(), text })
}

/// The file of the theme with this name. A name is no path.
fn theme_file(config: &Config, name: &str) -> Option<ThemeFile> {
    let is_name = !name.contains(['/', '\\', ':']) && !name.starts_with('.');
    theme_folders(config)
        .iter()
        .filter(|_| is_name)
        .find_map(|(folder, place)| read_theme(folder, name, place))
}

/// Every theme in a file, each name once.
pub fn themes(config: &Config) -> Vec<ThemeFile> {
    let mut found: Vec<ThemeFile> = Vec::new();
    for (folder, place) in theme_folders(config) {
        let files = std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|entry| entry.path());
        let names = files.filter(|path| path.extension().is_some_and(|ending| ending == "json"));
        let mut names: Vec<_> =
            names.filter_map(|path| Some(path.file_stem()?.to_str()?.to_owned())).collect();
        names.sort();
        for name in names {
            if !found.iter().any(|known| known.name == name) {
                found.extend(read_theme(&folder, &name, place));
            }
        }
    }
    found
}

/// The person leaves the mouse to the terminal.
pub fn is_without_mouse(config: &Config) -> bool {
    config.settings().screen.mouse == Some(false)
}

/// The person hears the screen.
pub fn is_plain(config: &Config) -> bool {
    config.settings().screen.screen_reader == Some(true)
}

/// The person wants the terminal's own scrollback.
pub fn is_inline(config: &Config) -> bool {
    config.settings().screen.full_screen == Some(false)
}

/// Keep a setting such as `screen.theme` for every session from now on.
pub fn save(folder: &Path, key: &str, value: &str) -> Result<(), String> {
    let path = key.split('.').map(str::to_owned).collect();
    load(folder)?
        .write(Level::User, &[Edit::Set(path, value.into())])
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// The parts of the line under the prompt. A command would come before them, so it goes.
pub fn save_line(folder: &Path, parts: &[String]) -> Result<(), String> {
    let edit = if parts.is_empty() {
        Edit::Remove(vec!["statusLine".into()])
    } else {
        Edit::Set(vec!["statusLine".into()], serde_json::json!({"parts": parts}))
    };
    load(folder)?.write(Level::User, &[edit]).map(|_| ()).map_err(|error| error.to_string())
}

/// What the model is told, so that it writes the script the person wants.
pub fn line_prompt(folder: &Path, wish: &str) -> Result<String, String> {
    let settings = load(folder)?.paths().config.clone();
    let ending = if cfg!(windows) { "ps1" } else { "sh" };
    let script = settings.join(format!("status-line.{ending}"));
    Ok(format!(
        "Write me a status line for Blink Code: {wish}\n\nIt is a script that reads one JSON object from its \
         standard input and prints up to three lines, which stand under the prompt. ANSI colors and links are \
         shown. It runs after every change and has to end within a second, without the network. This is the \
         schema of the JSON:\n\n{}\n\nSave it as {}, make it executable, and try it once with made-up JSON. \
         Then set `statusLine` in {} to {{\"command\": \"<the script>\"}} and leave everything else in that \
         file as it is. It counts at once.",
        include_str!("../../../../docs/status-line.schema.json").trim(),
        script.display(),
        settings.join("settings.json").display(),
    ))
}

pub fn load(folder: &Path) -> Result<Config, String> {
    let paths = Paths::from_env().map_err(|error| error.to_string())?;
    Config::load(Options::new(paths, folder)).map_err(|error| error.to_string())
}

/// The file with the person's own keys.
pub fn shortcuts() -> Option<PathBuf> {
    Paths::from_env().ok().map(|paths| paths.config.join("keys.json"))
}

/// The old file stays whole until the new one is.
pub fn replace(file: &Path, text: &str) -> io::Result<()> {
    let folder = file.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(folder)?;
    let mut new = tempfile::NamedTempFile::new_in(folder)?;
    new.write_all(text.as_bytes())?;
    new.persist(file).map(|_| ()).map_err(|error| error.error)
}
