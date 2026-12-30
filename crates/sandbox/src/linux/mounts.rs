//! What the command sees of the disk, as mounts laid over each other. A later one covers an
//! earlier one.

use std::{
    collections::BTreeSet,
    ffi::OsStr,
    path::{Path, PathBuf},
};

use super::{Options, sockets};
use crate::{
    Grant,
    plan::{Plan, Rule, real},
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

const GRAPHICS: &[&str] = &["dri", "dxg", "kfd", "nvhost", "nvidia"];
const DOCKER: &str = "/run/docker.sock";

pub fn add(options: &mut Options, plan: &Plan, placeholders: &[PathBuf], confined: &Confined<'_>) {
    let base = if plan.rules.iter().any(|(path, rule)| path == Path::new("/") && *rule <= Rule::Pinned) {
        "--bind"
    } else {
        "--ro-bind"
    };
    // Order matters: `/` brings the computer's own `/dev`, `/proc` and `/run` along.
    options.add([base, "/", "/", "--dev", "/dev", "--proc", "/proc"]);
    if confined.grants.contains(&Grant::Gpu) {
        for device in graphics() {
            options.add([OsStr::new("--dev-bind-try"), device.as_os_str(), device.as_os_str()]);
        }
    }

    let runs: BTreeSet<PathBuf> =
        ["/run", "/var/run"].iter().map(|run| real(Path::new(run))).filter(|run| run.is_dir()).collect();
    for run in &runs {
        cover(options, run, "0555");
    }
    for kept in KEPT_OF_RUN {
        options.add(["--ro-bind-try", kept, kept]);
    }
    let has_docker = confined.grants.contains(&Grant::Docker);
    if has_docker {
        options.add(["--bind-try", DOCKER, DOCKER]);
    }

    for (path, rule) in &plan.rules {
        match rule {
            Rule::Writable | Rule::Pinned if path == Path::new("/") => {}
            Rule::Writable | Rule::Pinned => bind(options, "--bind", path),
            Rule::ReadOnly => bind(options, "--ro-bind", path),
            Rule::Hidden => hide(options, plan, path),
        }
    }
    for path in placeholders {
        cover(options, path, "0555");
    }
    let is_open = |place: &Path| {
        !runs.iter().any(|run| place.starts_with(run))
            && !["/dev", "/proc"].iter().any(|own| place.starts_with(own))
            && plan.rule(place) != Some(Rule::Hidden)
            && !(has_docker && place == Path::new(DOCKER))
    };
    let sockets: Vec<_> = sockets::outside().into_iter().filter(|socket| is_open(socket)).collect();
    let mut covered = BTreeSet::new();
    for socket in &sockets {
        // One cover for all of a folder like `/tmp/.X11-unix` is quicker, and it also hides those
        // that are made there later.
        let folder =
            socket.parent().filter(|folder| plan.rule(folder).is_none() && has_only(folder, &sockets));
        match folder {
            Some(folder) if !covered.insert(folder) => {}
            Some(folder) => cover(options, folder, "0555"),
            None => options.add([OsStr::new("--ro-bind"), OsStr::new("/dev/null"), socket.as_os_str()]),
        }
    }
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

fn graphics() -> Vec<PathBuf> {
    let devices = std::fs::read_dir("/dev").into_iter().flatten().flatten();
    devices
        .filter(|device| {
            let name = device.file_name();
            GRAPHICS.iter().any(|start| name.to_string_lossy().starts_with(start))
        })
        .map(|device| device.path())
        .collect()
}
