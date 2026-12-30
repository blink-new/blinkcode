//! An update is killed at every moment it has, while the old program runs. Whatever is left must
//! start by its name, take the next update, and go back.
#![allow(clippy::unwrap_used)]

use std::process::{Child, Command, Stdio};

use blinkcode_net::{Net, Settings};
use url::Url;

use crate::{Releases, Rules, Updater, Version};

#[path = "../tests/common/mod.rs"]
mod common;
use common::{Place, version};

/// In the order in which they come.
const MOMENTS: [&str; 4] = ["unpacked", "kept", "ready", "placed"];
#[cfg(windows)]
const TWO_STEPS: [&str; 3] = ["way back written", "old one moved", "new one moved"];

/// Not a test of its own: the process that gets killed.
#[tokio::test]
async fn victim() {
    let Ok(url) = std::env::var("BLINKCODE_VICTIM") else { return };
    let from = |name: &str| std::env::var(name).unwrap();
    let releases = Releases::at(Net::new(Settings::default()), &Url::parse(&url).unwrap()).unwrap();
    let updater = Updater::new(releases, Rules::default(), from("FOLDER"), from("PROGRAM"))
        .with_current(version(&from("CURRENT")));
    match std::env::var("TO") {
        Ok(to) => updater.install(&version(&to), |_, _| {}).await.unwrap(),
        Err(_) => updater.go_back().await.unwrap(),
    };
}

/// Runs the victim. With a moment it must die there; without one it must succeed.
fn change(place: &Place, current: &str, to: Option<&str>, moment: Option<&str>, two_steps: bool) {
    let mut victim = Command::new(std::env::current_exe().unwrap());
    victim.args(["--exact", "crash::victim", "--nocapture"]).stdout(Stdio::null()).stderr(Stdio::piped());
    victim.env("BLINKCODE_VICTIM", format!("{}/releases", place.server.url()));
    victim.env("FOLDER", place.folder.path().join("data")).env("PROGRAM", place.program());
    victim.env("CURRENT", current);
    to.map(|to| victim.env("TO", to));
    moment.map(|moment| victim.env("BLINKCODE_DIE_AT", moment));
    if two_steps {
        victim.env("BLINKCODE_TWO_STEPS", "1");
    }
    let output = victim.output().unwrap();
    let words = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.success(), moment.is_none(), "{current} to {to:?} at {moment:?}: {words}");
    assert!(moment.is_none() || !words.contains("panicked"), "it must die, not fail: {words}");
}

fn start_waiting(place: &Place) -> Child {
    let mut command = Command::new(place.program());
    command.arg("wait").stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap()
}

/// Types the name into each shell of this system and gives the version that answers.
fn typed(place: &Place) -> Version {
    let folder = place.folder.path().join("bin");
    #[cfg(unix)]
    let shells: [&[&str]; 1] = [&["/bin/sh", "-c", "blinkcode --version"]];
    #[cfg(windows)]
    let shells: [&[&str]; 2] = [
        &["cmd", "/D", "/C", "blinkcode --version"],
        &["powershell", "-NoProfile", "-Command", "blinkcode --version"],
    ];
    let mut said = Vec::new();
    for shell in shells {
        let mut path = vec![folder.clone()];
        path.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
        let mut command = Command::new(shell[0]);
        command
            .args(&shell[1..])
            .env("PATH", std::env::join_paths(path).unwrap())
            .current_dir(std::env::temp_dir());
        let output = command.output().unwrap();
        let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        assert!(output.status.success(), "{shell:?}: {text} {}", String::from_utf8_lossy(&output.stderr));
        said.push(version(
            text.strip_prefix("blinkcode ").unwrap_or_else(|| panic!("{shell:?} says {text:?}")),
        ));
    }
    assert!(said.windows(2).all(|pair| pair[0] == pair[1]), "{said:?}");
    said.remove(0)
}

async fn killed_at(moment: &str, two_steps: bool) {
    let place = Place::new().await;
    for number in ["1.1.0", "1.2.0"] {
        place.release(number, number);
    }
    let mut running = start_waiting(&place);
    change(&place, "1.0.0", Some("1.1.0"), Some(moment), two_steps);
    let now = typed(&place);
    let came_through = ["placed", "new one moved"].contains(&moment);
    assert_eq!(now, version(if came_through { "1.1.0" } else { "1.0.0" }), "killed at {moment:?}");

    // The next update works, clears what was left, and can be killed on its way back too.
    change(&place, &now.to_string(), Some("1.2.0"), None, two_steps);
    assert_eq!(typed(&place), version("1.2.0"), "after {moment:?}");
    change(&place, "1.2.0", None, Some(moment), two_steps);
    let back = typed(&place);
    assert_eq!(back, if came_through { now.clone() } else { version("1.2.0") }, "back, killed at {moment:?}");
    let other = if back == now { version("1.2.0") } else { now };
    change(&place, &back.to_string(), None, None, two_steps);
    assert_eq!(typed(&place), other, "the way back is still there after {moment:?}");

    drop(running.stdin.take());
    running.wait().unwrap();
    change(&place, &other.to_string(), None, None, two_steps);
    let name = place.program().file_name().unwrap().to_str().unwrap().to_owned();
    assert_eq!(place.beside(), [name], "nothing is left beside it after {moment:?}");
}

/// STATE-131, STATE-129
#[tokio::test(flavor = "multi_thread")]
async fn killed_at_any_moment_it_leaves_a_program_that_starts() {
    for moment in MOMENTS {
        killed_at(moment, false).await;
    }
}

/// STATE-131
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
async fn killed_between_two_renames_the_name_still_starts_it() {
    for moment in MOMENTS.into_iter().chain(TWO_STEPS) {
        killed_at(moment, true).await;
    }
}

/// TEMPORARY: reports what this Windows does, then goes away.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
async fn report_one_step() {
    let place = Place::new().await;
    let mut running = start_waiting(&place);
    let new = place.program().with_file_name("new.exe");
    std::fs::write(&new, common::program("1.1.0")).unwrap();
    let replaced = std::fs::rename(&new, place.program());
    let says = place.says();
    let other = place.program().with_file_name("other.exe");
    std::fs::write(&other, common::program("5.0.0")).unwrap();
    let mut second =
        Command::new(&other).arg("wait").stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
    let deleted = std::fs::remove_file(&other);
    let there = other.exists();
    let os = Command::new("cmd").args(["/C", "ver"]).output().unwrap();
    drop((running.stdin.take(), second.stdin.take()));
    let _ = (running.wait(), second.wait());
    panic!(
        "replaced: {replaced:?}, now {says}; deleted: {deleted:?}, still there: {there}; {}",
        String::from_utf8_lossy(&os.stdout)
    );
}
