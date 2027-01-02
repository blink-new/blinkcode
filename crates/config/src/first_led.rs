//! Where the folders led that the person named, when they were first used. Nobody else can tell later whether a
//! command has put a link in the place of one: the file lies where no command writes.

use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
};

use crate::{Paths, files};

/// For each folder as it is written, where it led.
pub type FirstLed = BTreeMap<PathBuf, PathBuf>;

/// By project, so that one can be forgotten.
type All = BTreeMap<PathBuf, FirstLed>;

/// What is known in this project, and of other folders what another one knows. Where a project begins is said by files in
/// it, and a command can make one.
pub fn first_led(paths: &Paths, project: &Path) -> io::Result<FirstLed> {
    let mut all = read(&paths.first_led())?;
    let own = all.remove(project).unwrap_or_default();
    let mut known: FirstLed = all.into_values().flatten().collect();
    known.extend(own);
    Ok(known)
}

/// Whether something about this project is written down.
pub fn has_first_led(paths: &Paths, project: &Path) -> bool {
    read(&paths.first_led()).is_ok_and(|all| all.contains_key(project))
}

/// What was first stays.
pub fn keep_first_led(paths: &Paths, project: &Path, new: FirstLed) -> io::Result<()> {
    change(paths, |all| {
        let known = all.entry(project.to_owned()).or_default();
        for (folder, led) in new {
            known.entry(folder).or_insert(led);
        }
    })
}

pub fn forget_first_led(paths: &Paths, project: &Path) -> io::Result<()> {
    if !paths.first_led().exists() {
        return Ok(());
    }
    change(paths, |all| {
        all.remove(project);
    })
}

fn read(path: &Path) -> io::Result<All> {
    match files::read(path, 64 << 20) {
        Ok(content) => Ok(serde_json::from_slice(&content.bytes)?),
        Err(files::Unread::Missing) => Ok(All::new()),
        Err(files::Unread::Unusable(why)) => Err(io::Error::other(why)),
    }
}

/// Safe with other programs doing the same.
fn change(paths: &Paths, work: impl FnOnce(&mut All)) -> io::Result<()> {
    let path = paths.first_led();
    files::locked(&paths.data, &path, || {
        let mut all = read(&path)?;
        work(&mut all);
        files::write(&path, &serde_json::to_vec_pretty(&all)?)
    })
}
