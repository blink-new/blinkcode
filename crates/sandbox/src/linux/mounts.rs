//! What the command sees of the disk, as mounts laid over each other. A later one covers an
//! earlier one.

use std::{
    collections::BTreeSet,
    ffi::OsStr,
    path::{Path, PathBuf},
};

use super::{Options, sockets};
use crate::{
    plan::{Filler, Lookup, Plan, Rule},
    runner::Confined,
};

/// Parts of `/run` that hold programs or people's disks. The rest are sockets of services.
const KEPT_OF_RUN: &[&str] = &[
    "/run/current-system",
    "/run/booted-system",
    "/run/opengl-driver",
    "/run/opengl-driver-32",
    "/run/media",
];

pub fn add(
    options: &mut Options,
    plan: &Plan,
    made: &[(PathBuf, Filler)],
    confined: &Confined<'_>,
    lookup: &Lookup,
) -> Result<(), String> {
    let base = if plan.rules.iter().any(|(path, rule)| path == Path::new("/") && *rule <= Rule::Pinned) {
        "--bind"
    } else {
        "--ro-bind"
    };
    // Order matters: `/` brings the computer's own `/dev`, `/proc` and `/run` along.
    options.add([base, "/", "/", "--dev", "/dev", "--proc", "/proc"]);
    let runs: BTreeSet<PathBuf> = ["/run", "/var/run"]
        .iter()
        .map(|run| lookup.real(Path::new(run)))
        .filter(|run| run.is_dir())
        .collect();
    for run in &runs {
        cover(options, run, "0555");
    }
    for kept in KEPT_OF_RUN {
        options.add(["--ro-bind-try", kept, kept]);
    }
    for (path, rule) in &plan.rules {
        match rule {
            Rule::Writable | Rule::Pinned if path == Path::new("/") => {}
            Rule::Writable | Rule::Pinned => bind(options, "--bind", path),
            Rule::ReadOnly => bind(options, "--ro-bind", path),
            Rule::Hidden => hide(options, plan, path),
        }
    }
    let is_made = |path: &Path| made.iter().any(|(made, _)| made == path);
    for (path, _) in plan.missing.iter().filter(|(path, _)| is_made(path)) {
        // Another command can have put the other kind there.
        let is_folder = path.symlink_metadata().is_ok_and(|about| about.is_dir());
        let filler = if is_folder { Filler::Folder } else { Filler::File("") };
        let leads_on = plan.opened.iter().any(|(opened, _)| opened.starts_with(path));
        match filler {
            Filler::Folder if !leads_on => cover(options, path, "0555"),
            _ => bind(options, "--ro-bind", path),
        }
    }
    for (path, _) in plan.opened.iter().filter(|(path, _)| is_made(path)) {
        bind(options, "--bind", path);
    }
    let is_open = |place: &Path| {
        !runs.iter().any(|run| place.starts_with(run))
            && !["/dev", "/proc"].iter().any(|own| place.starts_with(own))
            && plan.rule(place) != Some(Rule::Hidden)
            && !confined.sockets.iter().any(|opened| opened == place)
    };
    let outside = sockets::outside(Path::new("/proc"), lookup)?;
    let sockets: Vec<_> = outside.into_iter().filter(|socket| is_open(socket)).collect();
    // One cover for all of a folder like `/tmp/.X11-unix` is quicker, and it also hides those that
    // are made there later.
    let is_named = |folder: &Path| plan.rules.iter().any(|(path, _)| path == folder);
    let folders: BTreeSet<_> = sockets.iter().filter_map(|socket| socket.parent()).collect();
    let covered: BTreeSet<_> =
        folders.into_iter().filter(|folder| !is_named(folder) && has_only(folder, &sockets)).collect();
    for folder in &covered {
        cover(options, folder, "0555");
    }
    for socket in &sockets {
        if !socket.parent().is_some_and(|folder| covered.contains(folder)) {
            options.add([OsStr::new("--ro-bind"), OsStr::new("/dev/null"), socket.as_os_str()]);
        }
    }
    Ok(())
}

fn has_only(folder: &Path, sockets: &[PathBuf]) -> bool {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|entry| entry.path()).all(|path| sockets.binary_search(&path).is_ok())
}

/// Lays an empty folder over this one. What is written there goes nowhere, but its rights say
/// so before.
fn cover(options: &mut Options, folder: &Path, rights: &str) {
    options.add(["--perms", rights]);
    options.add([OsStr::new("--tmpfs"), folder.as_os_str()]);
}

fn bind(options: &mut Options, how: &str, path: &Path) {
    options.add([OsStr::new(how), path.as_os_str(), path.as_os_str()]);
}

fn hide(options: &mut Options, plan: &Plan, path: &Path) {
    let Ok(about) = path.symlink_metadata() else { return };
    if !about.is_dir() {
        // The device can't be opened there, so reading says "Permission denied".
        options.add([OsStr::new("--ro-bind"), OsStr::new("/dev/null"), path.as_os_str()]);
        return;
    }
    let leads_on = plan.rules.iter().any(|(inner, _)| inner != path && inner.starts_with(path));
    cover(options, path, if leads_on { "0111" } else { "0000" });
}
