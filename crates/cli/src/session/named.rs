//! The folders that the person named for a session: where they led at first, and which of them stay closed because a
//! command can have turned a link since.

use std::{
    cell::OnceCell,
    collections::HashSet,
    path::{Path, PathBuf},
};

use blinkcode_config::{Config, FirstLed, Level, Origin, first_led, keep_first_led, with_tilde};
use blinkcode_permissions::{Led, Named, Turned, known_in_worktree};
use blinkcode_protocol::{away, is_on_another_computer, open_to_look};
use blinkcode_store::{ProjectId, Store};
use serde_json::Value;

use super::{Notes, rules::private_places, walls, wide};

/// Where they lead now, without writing anything down.
pub fn look(config: &Config) -> Led {
    find(config, true)
}

/// Before a command of this session runs.
pub fn at_the_start(config: &Config, notes: &Notes) -> Led {
    let led = remember(config, true, |text| notes.speak_up(text));
    said(config, &led).into_iter().for_each(|line| notes.speak_up(line));
    led
}

/// At the start of a session, or when its settings have changed. What is new is written down for the sessions after it,
/// and `tell` hears when that fails.
pub fn remember(config: &Config, begins: bool, tell: impl FnOnce(String)) -> Led {
    let mut led = find(config, begins);
    let new = led.take_new();
    if !new.is_empty()
        && let Err(error) = keep_first_led(config.paths(), &config.project().main, new)
    {
        let file = config.paths().data.join("named-folders.json");
        tell(format!(
            "Blink Code couldn't save where your added folders lead, so it won't notice when a link changes ({}: {error}).",
            file.display()
        ));
    }
    led
}

/// One line for each that stays closed.
pub fn said(config: &Config, led: &Led) -> Vec<String> {
    let home = config.paths().home.as_ref().and_then(|home| home.canonicalize().ok());
    let (homes, private) = (wide::homes(config), private_places(config));
    let mut lines: Vec<String> = named(config)
        .into_iter()
        .filter_map(|(text, Named { folder, .. })| {
            let Turned { before, now } =
                led.closed().get(&folder).filter(|turned| !is_in_the_project(config, &turned.now))?;
            let shown = |place: &Path| with_tilde(place, home.as_deref());
            let place = shown(now);
            // Nobody is told how to open everything, or their keys.
            let is_private = private.iter().any(|place| now.starts_with(real(place)));
            // Whether a folder holds a home is found out by a look.
            let is_wide = !is_on_another_computer(now) && wide::is_too_wide(now, &homes);
            let how = if is_private || is_wide {
                String::new()
            } else {
                format!(" To open {place}, name it itself.")
            };
            let leads = match before {
                Some(before) => format!("led to {} before and leads to {place} now", shown(before)),
                None if is_on_another_computer(&folder) => {
                    "lies on another computer, and only a file of this project names it".to_owned()
                }
                None => format!("is a link of this project and leads out of it, to {place}"),
            };
            Some(format!("`{text}` {leads}, so it stays closed.{how}"))
        })
        .collect();
    lines.sort();
    lines.dedup();
    lines
}

/// There everything is open that isn't closed for a reason of its own.
fn is_in_the_project(config: &Config, place: &Path) -> bool {
    walls::own_folders(config).iter().any(|own| place.starts_with(own))
}

/// Each as the settings have it, and as a path.
fn named(config: &Config) -> Vec<(String, Named)> {
    let (settings, project) = (config.settings(), config.project());
    let from = |base: &Path, setting: [&str; 2], texts: &[String]| -> Vec<(String, Named)> {
        let found = if texts.is_empty() { Vec::new() } else { config.explain_at(&setting) };
        let named = texts.iter().map(|text| {
            let has_it = |value: &Value| {
                value.as_array().is_some_and(|all| all.iter().any(|one| one.as_str() == Some(text)))
            };
            let is_for_here = found.iter().any(|one| has_it(&one.value) && is_for_here(&one.origin, text));
            (text.clone(), Named { folder: config.paths().resolve(base, text), is_for_here })
        });
        named.collect()
    };
    let mut all = [
        from(
            &project.cwd,
            ["permissions", "additionalDirectories"],
            &settings.permissions.additional_directories,
        ),
        from(&project.root, ["sandbox", "writable"], &settings.sandbox.writable),
        from(&project.root, ["sandbox", "readable"], &settings.sandbox.readable),
    ]
    .concat();
    // What is named for this project in one of them is in the others.
    let here: HashSet<PathBuf> =
        all.iter().filter(|(_, named)| named.is_for_here).map(|(_, named)| named.folder.clone()).collect();
    all.iter_mut().for_each(|(_, named)| named.is_for_here |= here.contains(&named.folder));
    all
}

/// Whether somebody meant the place in this project. A whole path means the same one everywhere.
fn is_for_here(origin: &Origin, text: &str) -> bool {
    let is_whole = text == "~" || text.starts_with("~/") || Path::new(text).is_absolute();
    !origin.is_of_project()
        && (is_whole || matches!(origin.level, Level::ProjectLocal | Level::Environment | Level::CommandLine))
}

fn real(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_owned())
}

fn find(config: &Config, begins: bool) -> Led {
    let named: Vec<Named> = named(config).into_iter().map(|(_, named)| named).collect();
    if named.is_empty() {
        return Led::default();
    }
    // What the person named may be looked at, also where a link of theirs leads to another computer.
    named.iter().filter(|named| named.is_for_here).for_each(|named| open_to_look(&named.folder));
    // A list that can't be read knows none of them, and saving to it will say so.
    let project = config.project();
    let mut known = first_led(config.paths(), &project.main).unwrap_or_default();
    let of_main = if project.root == project.main {
        FirstLed::new()
    } else {
        known_in_worktree(&named, &mut known, &project.root, &project.main)
    };
    let own = walls::own_folders(config);
    let mut open = own.clone();
    open.extend([std::env::temp_dir(), "/tmp".into()].iter().filter_map(|folder| folder.canonicalize().ok()));
    let near = named.iter().filter(|named| away(&named.folder).is_none());
    open.extend(near.filter_map(|named| named.folder.canonicalize().ok()));
    open.extend(known.values().cloned());
    let others = OnceCell::new();
    let others = || others.get_or_init(|| other_projects(config)).iter();
    let holds = |folder: &PathBuf, link: &Path| link != folder && link.starts_with(folder);
    let is_changeable = |link: &Path| {
        open.iter().any(|folder| holds(folder, link)) || others().any(|folder| holds(folder, link))
    };
    let is_of_project = |place: &Path| own.iter().any(|own| place.starts_with(own));
    Led::of(named, &known, begins, is_changeable, is_of_project).with_new(of_main)
}

/// Where the commands of other sessions write. One that began in the home folder writes in the folders it made there.
fn other_projects(config: &Config) -> Vec<PathBuf> {
    let Ok(store) = Store::open(&config.paths().data) else { return Vec::new() };
    let homes = wide::homes(config);
    let of = |(id, folder): (ProjectId, PathBuf)| {
        if wide::is_too_wide(&folder, &homes) { store.made_by(&id) } else { vec![folder] }
    };
    store.projects().into_iter().flat_map(of).collect()
}
