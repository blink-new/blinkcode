//! Real programs replaced on a real disk, with a scripted place for the releases.
#![allow(clippy::unwrap_used)]

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use blinkcode_net::{Net, Settings};
use blinkcode_testkit::{FakeModel, Reply};
use blinkcode_update::{Channel, Releases, Rules, TARGET, UpdateError, Updater, Version};
use flate2::{Compression, write::GzEncoder};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use url::Url;

const EXE: &str = std::env::consts::EXE_SUFFIX;

fn version(text: &str) -> Version {
    Version::parse(text).unwrap()
}

/// A program that says a version.
#[cfg(unix)]
fn program(says: &str) -> Vec<u8> {
    format!("#!/bin/sh\n[ \"$1\" = wait ] && read line\necho blinkcode {says}\n").into_bytes()
}

/// Windows runs no scripts under the name of a program, so this one is compiled.
#[cfg(windows)]
fn program(says: &str) -> Vec<u8> {
    let folder = tempfile::tempdir().unwrap();
    let source = folder.path().join("p.rs");
    let text = "fn main() { if std::env::args().nth(1).as_deref() == Some(\"wait\") { let _ = std::io::stdin().read_line(&mut String::new()); } println!(\"blinkcode SAYS\"); }";
    fs::write(&source, text.replace("SAYS", says)).unwrap();
    let done = folder.path().join("p.exe");
    assert!(Command::new("rustc").arg(&source).arg("-o").arg(&done).status().unwrap().success());
    fs::read(done).unwrap()
}

fn package(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut archive = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    for (name, bytes) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(0o644);
        archive.append_data(&mut header, name, *bytes).unwrap();
    }
    archive.into_inner().unwrap().finish().unwrap()
}

struct Place {
    server: FakeModel,
    folder: TempDir,
}

impl Place {
    /// A computer with version 1.0.0 installed.
    async fn new() -> Self {
        let place =
            Self { server: FakeModel::start([]).await.unwrap(), folder: tempfile::tempdir().unwrap() };
        fs::create_dir(place.folder.path().join("bin")).unwrap();
        fs::write(place.program(), program("1.0.0")).unwrap();
        #[cfg(unix)]
        fs::set_permissions(place.program(), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        place
    }

    fn program(&self) -> PathBuf {
        self.folder.path().join(format!("bin/blinkcode{EXE}"))
    }

    fn latest(&self, tag: &str) {
        let to = format!("https://github.com/blink-new/blinkcode/releases/tag/{tag}");
        self.server.route("/releases/latest", Reply::error(302, Value::Null).with_header("location", &to));
    }

    fn release(&self, number: &str, says: &str) {
        let name = format!("blinkcode{EXE}");
        self.publish(number, &package(&[("README.md", b"hello"), (&name, &program(says))]), None);
    }

    fn publish(&self, number: &str, package: &[u8], sum: Option<&str>) {
        let found: String = Sha256::digest(package).iter().map(|byte| format!("{byte:02x}")).collect();
        let sums = format!(
            "{}  other.tar.gz\n{}  blinkcode-{TARGET}.tar.gz\n",
            "0".repeat(64),
            sum.unwrap_or(&found)
        );
        let at = format!("/releases/download/v{number}");
        self.server.route(&format!("{at}/SHA256SUMS"), Reply::recorded(sums));
        self.server.route(&format!("{at}/blinkcode-{TARGET}.tar.gz"), Reply::recorded(package));
    }

    fn updater(&self, current: &str, rules: Rules) -> Updater {
        let base = Url::parse(&format!("{}/releases", self.server.url())).unwrap();
        let releases = Releases::at(Net::new(Settings::default()), &base).unwrap();
        Updater::new(releases, rules, self.folder.path().join("data"), self.program())
            .with_current(version(current))
    }

    fn says(&self) -> String {
        said_by(&self.program())
    }

    /// The names in the program's folder: nothing may be left behind there.
    fn beside(&self) -> Vec<String> {
        let entries = fs::read_dir(self.folder.path().join("bin")).unwrap();
        entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect()
    }
}

fn said_by(program: &Path) -> String {
    let output = Command::new(program).arg("--version").output().unwrap();
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// STATE-129, AGENT-106
#[tokio::test]
async fn an_update_is_installed_when_asked_and_undone_in_one_step() {
    let place = Place::new().await;
    place.latest("v1.1.0");
    place.release("1.1.0", "1.1.0");
    let updater = place.updater("1.0.0", Rules::default());
    let offer = updater.check().await.unwrap().unwrap();
    assert_eq!(offer.version, version("1.1.0"));
    assert_eq!(place.says(), "blinkcode 1.0.0", "looking changes nothing");
    assert_eq!(updater.before(), None);
    assert!(matches!(updater.go_back().await, Err(UpdateError::NothingBefore)));

    let mut running = Command::new(place.program())
        .arg("wait")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let seen = std::cell::Cell::new(0);
    let changed = updater.install(&offer.version, |bytes, _| seen.set(bytes)).await.unwrap();
    assert_eq!((changed.from, changed.to), (version("1.0.0"), version("1.1.0")));
    assert!(seen.get() > 0);
    assert_eq!(place.says(), "blinkcode 1.1.0");
    drop(running.stdin.take());
    let output = running.wait_with_output().unwrap();
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), "blinkcode 1.0.0", "it runs on as it was");

    let new = place.updater("1.1.0", Rules::default());
    assert_eq!(new.before(), Some(version("1.0.0")));
    assert_eq!(new.go_back().await.unwrap().to, version("1.0.0"));
    assert_eq!(place.says(), "blinkcode 1.0.0");
    let old = place.updater("1.0.0", Rules::default());
    assert_eq!(old.notice().await, None, "we don't offer again what somebody just left");
    assert_eq!(old.go_back().await.unwrap().to, version("1.1.0"), "and back again");
    assert_eq!(place.says(), "blinkcode 1.1.0");
}

/// STATE-131, STATE-135, STATE-136
#[tokio::test]
async fn nothing_changes_when_anything_is_wrong() {
    let place = Place::new().await;
    let name = format!("blinkcode{EXE}");
    let good = package(&[(&name, &program("2.0.0"))]);
    place.publish("2.0.0", &good, Some(&"0".repeat(64)));
    place.release("2.0.1", "2.0.0");
    place.publish("2.0.2", &package(&[(&name, b"\x7fELF for another machine")]), None);
    place.publish("2.0.3", &good[..good.len() / 2], None);
    place.publish("2.0.4", &package(&[("something-else", b"x")]), None);
    let sums = Reply::recorded(format!("{}  blinkcode-another-system.tar.gz\n", "0".repeat(64)));
    place.server.route("/releases/download/v2.0.5/SHA256SUMS", sums);
    let elsewhere = FakeModel::start([]).await.unwrap();
    let away = Reply::error(302, Value::Null).with_header("location", &format!("{}/x", elsewhere.url()));
    place.server.route("/releases/download/v2.0.6/SHA256SUMS", away);
    place.server.route("/releases/download/v2.0.7/SHA256SUMS", Reply::error(404, Value::Null));

    let updater = place.updater("1.0.0", Rules::default());
    let before = fs::read(place.program()).unwrap();
    for (number, expected) in [
        ("2.0.0", "its checksum is wrong"),
        ("2.0.1", "it should be 2.0.1 and says \"blinkcode 2.0.0\""),
        ("2.0.2", "does not run on this computer"),
        ("2.0.3", "the package is damaged"),
        ("2.0.4", "there is no program in the package"),
        ("2.0.5", "There is no version 2.0.5 for this system"),
        ("2.0.6", "which is not where releases are kept"),
        ("2.0.7", "There is no version 2.0.7"),
    ] {
        let error = updater.install(&version(number), |_, _| {}).await.unwrap_err().to_string();
        assert!(error.contains(expected), "{number}: {error}");
        assert_eq!(fs::read(place.program()).unwrap(), before, "{number}");
        assert_eq!(place.beside(), std::slice::from_ref(&name), "{number}");
    }
    assert!(elsewhere.requests().is_empty());
    assert_eq!(updater.before(), None);
}

/// STATE-132
#[cfg(unix)]
#[tokio::test]
async fn a_folder_that_cannot_be_written_is_found_before_the_download() {
    use std::os::unix::fs::PermissionsExt;
    let place = Place::new().await;
    place.release("1.1.0", "1.1.0");
    let bin = place.folder.path().join("bin");
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o555)).unwrap();
    if fs::write(bin.join("probe"), "").is_ok() {
        return; // The administrator may write everywhere.
    }
    let error =
        place.updater("1.0.0", Rules::default()).install(&version("1.1.0"), |_, _| {}).await.unwrap_err();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(matches!(error, UpdateError::ReadOnly { .. }), "{error}");
    assert!(error.to_string().contains("install script"));
    assert!(place.server.requests().is_empty());
    assert_eq!(place.says(), "blinkcode 1.0.0");
}

#[tokio::test]
async fn settings_and_the_company_decide() {
    let place = Place::new().await;
    place.latest("v1.1.0");
    place.release("1.1.0", "1.1.0");
    place.release("0.9.0", "0.9.0");
    let forbidden = place.updater("1.0.0", Rules { forbidden: true, ..Rules::default() });
    assert!(matches!(forbidden.check().await, Err(UpdateError::Forbidden)));
    assert!(matches!(forbidden.install(&version("1.1.0"), |_, _| {}).await, Err(UpdateError::Forbidden)));
    assert_eq!(forbidden.notice().await, None);
    assert!(place.server.requests().is_empty(), "nobody is asked");

    let capped = place.updater("1.0.0", Rules { maximum: Some(version("1.0.5")), ..Rules::default() });
    assert_eq!(capped.check().await.unwrap(), None);
    let error = capped.install(&version("1.1.0"), |_, _| {}).await.unwrap_err().to_string();
    assert!(error.contains("your company allows at most 1.0.5"), "{error}");

    let pinned = place.updater("1.0.0", Rules { pin: Some(version("0.9.0")), ..Rules::default() });
    let offer = pinned.notice().await.unwrap();
    assert!(offer.pinned && offer.version == version("0.9.0"), "a pin can also mean an older one");
    let error = pinned.install(&version("1.1.0"), |_, _| {}).await.unwrap_err().to_string();
    assert!(error.contains("pin version 0.9.0"), "{error}");
    pinned.install(&offer.version, |_, _| {}).await.unwrap();
    assert_eq!(place.says(), "blinkcode 0.9.0");
    let there = place.updater("0.9.0", Rules { pin: Some(version("0.9.0")), ..Rules::default() });
    assert_eq!(there.notice().await, None);

    let strict = place.updater("0.9.0", Rules { minimum: Some(version("1.0.1")), ..Rules::default() });
    assert!(matches!(strict.go_back().await, Err(UpdateError::NotAllowed { .. })), "1.0.0 is too old now");
}

#[tokio::test]
async fn previews_are_only_for_those_who_follow_them() {
    let place = Place::new().await;
    place.latest("v1.1.0");
    let list = json!([
        {"tag_name": "v3.0.0", "draft": true}, {"tag_name": "nightly", "draft": false},
        {"tag_name": "v1.1.0", "draft": false}, {"tag_name": "v1.2.0-beta.2", "draft": false, "prerelease": true},
    ]);
    place.server.route("/releases/list", Reply::error(200, list));
    let newest = async |channel| {
        let rules = Rules { channel, ..Rules::default() };
        place.updater("1.0.0", rules).check().await.unwrap().unwrap().version.to_string()
    };
    assert_eq!(newest(Channel::Stable).await, "1.1.0");
    assert_eq!(newest(Channel::Latest).await, "1.2.0-beta.2");
    let newer = place.updater("1.2.0-beta.2", Rules::default());
    assert_eq!(newer.check().await.unwrap(), None, "never offered something older");
}

/// STATE-134
#[tokio::test]
async fn without_a_network_it_is_silent_and_asks_once_a_day() {
    let place = Place::new().await;
    place.server.route("/releases/latest", Reply::text("x").cut_after(0));
    let updater = place.updater("1.0.0", Rules::default());
    for _ in 0..5 {
        assert_eq!(updater.notice().await, None);
    }
    assert!(place.server.requests().len() <= 2, "one question and one more try");
    assert!(updater.check().await.is_err(), "asked for by hand, the reason is told");

    let place = Place::new().await;
    place.latest("v1.1.0");
    for _ in 0..5 {
        let offer = place.updater("1.0.0", Rules::default()).notice().await.unwrap();
        assert_eq!(offer.version, version("1.1.0"));
    }
    assert_eq!(place.server.requests().len(), 1);
}

#[tokio::test]
async fn a_copy_of_a_package_manager_is_left_to_it() {
    let place = Place::new().await;
    let folder = place.folder.path().join("lib/node_modules/x/bin");
    fs::create_dir_all(&folder).unwrap();
    let program = folder.join(format!("blinkcode{EXE}"));
    fs::copy(place.program(), &program).unwrap();
    let releases = Releases::on_github(Net::new(Settings::default()));
    let updater = Updater::new(releases, Rules::default(), place.folder.path().join("data"), &program);
    let error = updater.install(&version("1.1.0"), |_, _| {}).await.unwrap_err().to_string();
    assert!(error.contains("npm install -g") && error.contains("@1.1.0"), "{error}");
}

#[tokio::test]
async fn two_updates_at_once_do_not_mix() {
    let place = Place::new().await;
    for number in ["1.1.0", "1.2.0"] {
        place.release(number, number);
    }
    let updater = place.updater("1.0.0", Rules::default());
    let (one, two) = (version("1.1.0"), version("1.2.0"));
    let (a, b) = tokio::join!(updater.install(&one, |_, _| {}), updater.install(&two, |_, _| {}));
    let done = [&a, &b].iter().filter(|result| result.is_ok()).count();
    assert!(done == 1 && [a, b].iter().any(|r| matches!(r, Err(UpdateError::Busy))));
    assert!(["blinkcode 1.1.0", "blinkcode 1.2.0"].contains(&place.says().as_str()));
}
