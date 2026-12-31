//! `blinkcode update` with the real program replacing itself.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use blinkcode_testkit::{FakeModel, Key, Reply, Terminal, TerminalOptions};
use flate2::{Compression, write::GzEncoder};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tempfile::TempDir;

const NOW: &str = env!("CARGO_PKG_VERSION");

struct Computer {
    home: TempDir,
    releases: FakeModel,
}

impl Computer {
    /// This program is installed, and 9.0.0 is out.
    async fn new() -> Self {
        let computer =
            Self { home: tempfile::tempdir().unwrap(), releases: FakeModel::start([]).await.unwrap() };
        fs::create_dir(computer.home.path().join("bin")).unwrap();
        fs::copy(env!("CARGO_BIN_EXE_blinkcode"), computer.program()).unwrap();
        let to = "https://github.com/blink-new/blinkcode/releases/tag/v9.0.0";
        let latest = Reply::error(302, Value::Null).with_header("location", to);
        computer.releases.route("/releases/latest", latest);
        let script = b"#!/bin/sh\necho blinkcode 9.0.0\n";
        let mut header = tar::Header::new_gnu();
        header.set_size(script.len() as u64);
        header.set_mode(0o755);
        let mut package = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
        package.append_data(&mut header, "blinkcode", &script[..]).unwrap();
        let package = package.into_inner().unwrap().finish().unwrap();
        let sum: String = Sha256::digest(&package).iter().map(|byte| format!("{byte:02x}")).collect();
        let name = format!("blinkcode-{}.tar.gz", blinkcode_update::TARGET);
        let at = "/releases/download/v9.0.0";
        computer.releases.route(&format!("{at}/SHA256SUMS"), Reply::recorded(format!("{sum}  {name}\n")));
        computer.releases.route(&format!("{at}/{name}"), Reply::recorded(package));
        computer
    }

    fn program(&self) -> PathBuf {
        self.home.path().join("bin/blinkcode")
    }

    fn environment(&self) -> Vec<(String, String)> {
        let home = self.home.path().to_str().unwrap().to_owned();
        let releases = format!("{}/releases", self.releases.url());
        [
            ("HOME", home.clone()),
            ("BLINKCODE_HOME", home),
            ("BLINKCODE_RELEASES_URL", releases),
            ("BLINKCODE_TEST_KEYCHAIN", "none".into()),
        ]
        .map(|(name, value)| (name.to_owned(), value))
        .into()
    }

    fn run(&self, program: PathBuf, arguments: &[&str]) -> Output {
        let mut command = Command::new(program);
        command.args(arguments).current_dir(self.home.path()).env_clear().envs(self.environment());
        command.stdin(Stdio::null()).output().unwrap()
    }

    fn settings(&self, text: &str) {
        fs::write(self.home.path().join("settings.json"), text).unwrap();
    }

    fn says(&self) -> String {
        out(&self.run(self.program(), &["--version"]))
    }
}

fn out(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap().trim().to_owned()
}

/// CC-008, CX-036, OC-160
#[tokio::test(flavor = "multi_thread")]
async fn it_tells_installs_after_a_yes_and_goes_back() {
    let computer = Computer::new().await;
    let check = computer.run(computer.program(), &["update", "--check"]);
    assert!(
        out(&check).contains(&format!("Blink Code 9.0.0 is available. You have {NOW}.")),
        "{}",
        out(&check)
    );
    let script = computer.run(computer.program(), &["update"]);
    assert!(script.status.success());
    assert_eq!(
        computer.says(),
        format!("blinkcode {NOW} (early preview)"),
        "without a person nothing is installed"
    );

    let start = || {
        Terminal::start(TerminalOptions {
            program: computer.program(),
            args: vec!["update".into()],
            cwd: computer.home.path().into(),
            env: computer.environment(),
            rows: 24,
            cols: 100,
        })
        .unwrap()
    };
    let mut terminal = start();
    terminal.wait_for("Install 9.0.0 now? [y/N]").unwrap();
    terminal.press(Key::Enter).unwrap();
    assert_eq!(terminal.wait_for_exit().unwrap(), 0);
    assert_eq!(computer.says(), format!("blinkcode {NOW} (early preview)"), "Enter alone is no yes");

    let mut terminal = start();
    terminal.wait_for("Install 9.0.0 now? [y/N]").unwrap();
    terminal.type_text("y\r").unwrap();
    assert_eq!(terminal.wait_for_exit().unwrap(), 0, "{}", terminal.screen());
    terminal.wait_for(&format!("Installed 9.0.0 in place of {NOW}")).unwrap();
    assert_eq!(computer.says(), "blinkcode 9.0.0");

    // The new one is a stand-in that can't go back. So this program is put in its place again, and
    // finds a version before it.
    let folder = computer.home.path().join("data/update");
    let kept = folder.join(format!("before-{NOW}"));
    assert!(fs::metadata(&kept).unwrap().permissions().mode() & 0o100 != 0);
    fs::rename(&kept, computer.program()).unwrap();
    fs::write(folder.join("before-0.0.1"), "#!/bin/sh\necho blinkcode 0.0.1\n").unwrap();
    let back = computer.run(computer.program(), &["update", "--back"]);
    let words = String::from_utf8_lossy(&back.stderr);
    assert_eq!(
        out(&back),
        format!("Installed 0.0.1 in place of {NOW}. Restart Blink Code to use it."),
        "{words}"
    );
    assert_eq!(computer.says(), "blinkcode 0.0.1");
    assert!(kept.exists(), "and there is a way back to this one");
}

/// CC-429, CC-944
#[tokio::test(flavor = "multi_thread")]
async fn settings_and_the_company_decide() {
    let computer = Computer::new().await;
    computer.settings(&format!(r#"{{"updates": {{"version": "{NOW}"}}}}"#));
    let pinned = computer.run(computer.program(), &["update", "--yes"]);
    assert!(out(&pinned).contains("is up to date for your settings"), "{}", out(&pinned));
    let other = computer.run(computer.program(), &["update", "--yes", "--to", "9.0.0"]);
    assert_eq!(other.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&other.stderr).contains(&format!("pin version {NOW}")));
    computer.settings(r#"{"updates": {"version": "newest"}}"#);
    let wrong = computer.run(computer.program(), &["update"]);
    assert!(
        String::from_utf8_lossy(&wrong.stderr).contains("`updates.version` in your settings: \"newest\"")
    );

    computer.settings("{}");
    let company = computer.home.path().join("company");
    fs::create_dir(&company).unwrap();
    fs::write(company.join("managed.json"), r#"{"policy": {"versions": {"noUpdates": true}}}"#).unwrap();
    let mut command = Command::new(computer.program());
    command
        .args(["update", "--yes"])
        .current_dir(computer.home.path())
        .env_clear()
        .envs(computer.environment());
    let refused = command.env("BLINKCODE_POLICY", &company).output().unwrap();
    assert_eq!(refused.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("Your company's policy doesn't allow updates"));
    assert_eq!(computer.says(), format!("blinkcode {NOW} (early preview)"));
}

/// A copy from npm asks npm which version there is, and leaves the work to who installed it.
#[tokio::test(flavor = "multi_thread")]
async fn a_copy_from_npm_names_the_line_of_who_installed_it() {
    let computer = Computer::new().await;
    let tags = Reply::json(serde_json::json!({"latest": "9.1.0", "next": "9.2.0-rc.1"}));
    computer.releases.route("/-/package/blinkcode/dist-tags", tags);
    let tags = Reply::json(serde_json::json!({"latest": "9.1.1"}));
    computer.releases.route("/-/package/@blinkdotnew%2fblinkcode/dist-tags", tags);
    let registry = computer.releases.url().to_owned();
    for (folder, line) in [
        ("lib/node_modules", "npm install -g"),
        ("pnpm/global/5/node_modules", "pnpm add -g"),
        (".config/yarn/global/node_modules", "yarn global add"),
        (".bun/install/global/node_modules", "bun add -g"),
        (".npm/_npx/0f3a/node_modules", "npx"),
    ] {
        let program = computer.home.path().join(folder).join("blinkcode/bin/blinkcode");
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        fs::copy(env!("CARGO_BIN_EXE_blinkcode"), &program).unwrap();
        let run = |arguments: &[&str]| {
            let environment =
                computer.environment().into_iter().filter(|(name, _)| !name.contains("RELEASES"));
            let mut command = Command::new(&program);
            command.args(arguments).current_dir(computer.home.path()).env_clear().envs(environment);
            command.env("npm_config_registry", &registry).stdin(Stdio::null()).output().unwrap()
        };
        let said = out(&run(&["update", "--yes"]));
        assert!(said.contains(&format!("Blink Code 9.1.0 is available. You have {NOW}.")), "{said}");
        assert!(said.contains(&format!("{line} blinkcode@9.1.0")), "{said}");
        assert_eq!(out(&run(&["--version"])), format!("blinkcode {NOW} (early preview)"));
        // What stands in PATH is the starter beside it, and that is no other copy.
        let commands = computer.home.path().join(folder).join("commands");
        fs::create_dir_all(&commands).unwrap();
        fs::write(commands.join("blinkcode"), "exec node ../blinkcode/bin/blinkcode").unwrap();
        fs::set_permissions(commands.join("blinkcode"), fs::Permissions::from_mode(0o755)).unwrap();
        let doctor = |commands: &Path| {
            let mut command = Command::new(&program);
            command.arg("doctor").env_clear().envs(computer.environment()).env("PATH", commands);
            out(&command.output().unwrap())
        };
        assert!(!doctor(&commands).contains("another copy"), "{}", doctor(&commands));
        // On Windows the one of Bun is a program that names nobody. Only its place says whose it is.
        for (place, is_other) in [(".bun/bin", line != "bun add -g"), ("elsewhere/bin", true)] {
            let commands = computer.home.path().join(place);
            fs::create_dir_all(&commands).unwrap();
            fs::write(commands.join("blinkcode"), [0, 159, 146, 150]).unwrap();
            assert_eq!(doctor(&commands).contains("another copy"), is_other, "{line}: {}", doctor(&commands));
        }
        // The other package, and then both.
        let longer = computer.home.path().join(folder).join("@blinkdotnew/blinkcode");
        fs::create_dir_all(&longer).unwrap();
        for folder in [&longer, &program.ancestors().nth(2).unwrap().to_owned()] {
            assert!(!doctor(&commands).contains("Two packages"), "{}", doctor(&commands));
            fs::write(folder.join("package.json"), "{}").unwrap();
        }
        let both = doctor(&commands);
        assert_eq!(both.contains("Two packages"), line != "npx", "{both}");
        let removal = out(&run(&["uninstall", "--yes"]));
        assert!(removal.contains("Remove it with: ") && program.exists(), "{removal}");
    }
}
