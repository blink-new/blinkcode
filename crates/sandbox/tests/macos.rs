//! What only macOS has: services that do things for whoever asks. These tests touch the
//! clipboard, the keychain and the jobs of the person, so they run only in CI.

#![cfg(target_os = "macos")]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::{os::unix::fs::MetadataExt, path::Path, process::Command};

use support::{Ground, is_nobodys_computer, write};

/// SAFE-147, SAFE-148: keys the system holds, asked for without opening any hidden file.
#[tokio::test]
async fn the_keychain_answers_nobody() {
    if !is_nobodys_computer() {
        return;
    }
    let ground = Ground::new();
    let make = "security create-keychain -p pass own.keychain && security unlock-keychain -p pass own.keychain \
                && security add-generic-password -A -a me -s service -w SECRET own.keychain";
    ground.without(make).await.ok();
    let ask = "security unlock-keychain -p pass own.keychain; \
               security find-generic-password -s service -w own.keychain";
    ground.only_seen_without(ask).await;
    ground.without("security delete-keychain own.keychain").await.ok();
}

#[tokio::test]
async fn the_clipboard_is_out_of_reach() {
    if !is_nobodys_computer() {
        return;
    }
    let ground = Ground::new();
    ground.without("printf SECRET | pbcopy").await.ok();
    ground.only_seen_without("pbpaste").await;
    ground.inside("printf changed | pbcopy").await;
    assert_eq!(ground.without("pbpaste").await.ok(), "SECRET", "nor can it be changed");
}

/// Preferences say what a program runs when it starts, and a service of the system writes them.
#[tokio::test]
async fn preferences_can_be_read_and_not_changed() {
    if !is_nobodys_computer() {
        return;
    }
    let ground = Ground::new();
    let read = || {
        let ask = Command::new("defaults").args(["read", "new.blink.test", "own"]).output().unwrap();
        String::from_utf8_lossy(&ask.stdout).trim() == "changed"
    };
    let undo =
        || assert!(Command::new("defaults").args(["delete", "new.blink.test"]).status().unwrap().success());
    ground.only_without("defaults write new.blink.test own changed", read, undo).await;
}

/// Programs that the system starts for a command run outside the sandbox.
#[tokio::test]
async fn nothing_is_started_outside() {
    if !is_nobodys_computer() {
        return;
    }
    let ground = Ground::new();
    let mark = ground.outside.join("mark");
    let app = ground.project.join("Own.app");
    let plist = "<?xml version=\"1.0\"?><plist version=\"1.0\"><dict>\
                 <key>CFBundleIdentifier</key><string>new.blink.test.own</string>\
                 <key>CFBundleExecutable</key><string>own</string>\
                 <key>LSUIElement</key><true/></dict></plist>";
    write(&app.join("Contents/Info.plist"), plist);
    write(&app.join("Contents/MacOS/own"), &format!("#!/bin/sh\ntouch '{}'\n", mark.display()));
    ground.without("chmod +x Own.app/Contents/MacOS/own").await.ok();
    let label = format!("new.blink.test.{}", std::process::id());
    // Each of them comes back before the program has done its work.
    let wait = |command: String| {
        format!(
            "{command} || exit 1; for n in 1 2 3 4 5 6 7 8 9; do \
                                          [ -e ../outside/mark ] && exit 0; sleep 0.5; done; exit 1"
        )
    };
    let undo = || {
        std::fs::remove_file(&mark).unwrap();
        let _ = Command::new("launchctl").args(["remove", &label]).output();
    };
    let app = app.display();
    for command in [
        format!("open -n '{app}'"),
        format!("osascript -e 'tell application \"{app}\" to launch'"),
        format!("launchctl submit -l {label} -- /usr/bin/touch '{}'", mark.display()),
    ] {
        ground.only_without(&wait(command), || mark.exists(), undo).await;
    }
}

#[tokio::test]
async fn no_job_can_be_left_for_later() {
    if !is_nobodys_computer() {
        return;
    }
    let ground = Ground::new();
    let jobs = || {
        let list = Command::new("crontab").arg("-l").output().unwrap();
        String::from_utf8_lossy(&list.stdout).contains("blinkcode-test")
    };
    ground.write("jobs", "# blinkcode-test\n");
    let undo = || assert!(Command::new("crontab").arg("-r").status().unwrap().success());
    ground.only_without("crontab jobs", jobs, undo).await;
    let agent = ground.home.join("Library/LaunchAgents/own.plist");
    let undo = || std::fs::remove_file(&agent).unwrap();
    let make = "mkdir -p ~/Library/LaunchAgents && echo x > ~/Library/LaunchAgents/own.plist";
    ground.only_without(make, || agent.exists(), undo).await;
}

/// The same file has more names than its path.
#[tokio::test]
async fn keys_have_no_second_name() {
    let mut ground = Ground::new();
    let key = write(&ground.home.join(".ssh/id_test"), "SECRET");
    let about = key.metadata().unwrap();
    ground.only_seen_without(&format!("cat /.vol/{}/{}", about.dev(), about.ino())).await;
    let data = Path::new("/System/Volumes/Data").join(key.strip_prefix("/").unwrap());
    ground.only_seen_without(&format!("cat '{}'", data.display())).await;
    ground.only_seen_without(&format!("cat '{}'", key.to_str().unwrap().replace("/.ssh/", "/.SSH/"))).await;

    // A folder whose name has letters outside ASCII, which the policy spells out.
    let folder = ground.project.join("gr\u{fc}\u{df}e (1) [a]+.*$");
    write(&folder.join("key"), "SECRET");
    ground.hidden = vec![folder.clone()];
    ground.only_seen_without(&format!("cat {}/key", support::quoted(&folder))).await;
    ground.write("gr\u{fc}\u{df}er", "text");
    assert_eq!(ground.inside("cat gr\u{fc}\u{df}er").await.ok(), "text");
}
