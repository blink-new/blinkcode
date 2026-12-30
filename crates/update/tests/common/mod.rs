//! A computer with the program installed, and a scripted place for the releases.
#![allow(clippy::unwrap_used, dead_code, reason = "each test file uses its part")]

use std::{
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
};

use blinkcode_net::{Net, Settings};
use blinkcode_testkit::{FakeModel, Reply};
use blinkcode_update::{Releases, Rules, TARGET, Updater, Version};
use flate2::{Compression, write::GzEncoder};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use url::Url;

pub const EXE: &str = std::env::consts::EXE_SUFFIX;

pub fn version(text: &str) -> Version {
    Version::parse(text).unwrap()
}

/// A program that says a version. With `wait` it first says `ready`, and goes on after a line.
#[cfg(unix)]
pub fn program(says: &str) -> Vec<u8> {
    format!("#!/bin/sh\n[ \"$1\" = wait ] && echo ready && read line\necho blinkcode {says}\n").into_bytes()
}

/// Windows runs no scripts under the name of a program, so this one is compiled.
#[cfg(windows)]
pub fn program(says: &str) -> Vec<u8> {
    let folder = tempfile::tempdir().unwrap();
    let source = folder.path().join("p.rs");
    let text = "fn main() { if std::env::args().nth(1).as_deref() == Some(\"wait\") { println!(\"ready\"); let _ = std::io::stdin().read_line(&mut String::new()); } println!(\"blinkcode SAYS\"); }";
    fs::write(&source, text.replace("SAYS", says)).unwrap();
    let done = folder.path().join("p.exe");
    assert!(Command::new("rustc").arg(&source).arg("-o").arg(&done).status().unwrap().success());
    fs::read(done).unwrap()
}

pub fn package(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut archive = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    for (name, bytes) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(0o644);
        archive.append_data(&mut header, name, *bytes).unwrap();
    }
    archive.into_inner().unwrap().finish().unwrap()
}

pub struct Place {
    pub server: FakeModel,
    pub folder: TempDir,
}

impl Place {
    /// A computer with version 1.0.0 installed.
    pub async fn new() -> Self {
        let place =
            Self { server: FakeModel::start([]).await.unwrap(), folder: tempfile::tempdir().unwrap() };
        fs::create_dir(place.folder.path().join("bin")).unwrap();
        fs::write(place.program(), program("1.0.0")).unwrap();
        #[cfg(unix)]
        fs::set_permissions(place.program(), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        place
    }

    pub fn program(&self) -> PathBuf {
        self.folder.path().join(format!("bin/blinkcode{EXE}"))
    }

    pub fn latest(&self, tag: &str) {
        let to = format!("https://github.com/blink-new/blinkcode/releases/tag/{tag}");
        self.server.route("/releases/latest", Reply::error(302, Value::Null).with_header("location", &to));
    }

    pub fn release(&self, number: &str, says: &str) {
        let name = format!("blinkcode{EXE}");
        self.publish(number, &package(&[("README.md", b"hello"), (&name, &program(says))]), None);
    }

    pub fn publish(&self, number: &str, package: &[u8], sum: Option<&str>) {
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

    pub fn updater(&self, current: &str, rules: Rules) -> Updater {
        let base = Url::parse(&format!("{}/releases", self.server.url())).unwrap();
        let releases = Releases::at(Net::new(Settings::default()), &base).unwrap();
        Updater::new(releases, rules, self.folder.path().join("data"), self.program())
            .with_current(version(current))
    }

    pub fn says(&self) -> String {
        said_by(&self.program())
    }

    /// The names in the program's folder: nothing may be left behind there.
    pub fn beside(&self) -> Vec<String> {
        let entries = fs::read_dir(self.folder.path().join("bin")).unwrap();
        entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect()
    }
}

pub fn said_by(program: &Path) -> String {
    let output = Command::new(program).arg("--version").output().unwrap();
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// The program, running: it has said `ready`, so the system has read all it needs of the file.
pub struct Running {
    child: Child,
    output: BufReader<ChildStdout>,
}

impl Running {
    pub fn start(program: &Path) -> Self {
        let mut command = Command::new(program);
        let mut child = command.arg("wait").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut running = Self { output: BufReader::new(child.stdout.take().unwrap()), child };
        assert_eq!(running.line(), "ready");
        running
    }

    fn line(&mut self) -> String {
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        line.trim().to_owned()
    }

    /// Lets it go on, and gives the version it says.
    pub fn end(mut self) -> String {
        drop(self.child.stdin.take());
        let said = self.line();
        self.child.wait().unwrap();
        said
    }
}
