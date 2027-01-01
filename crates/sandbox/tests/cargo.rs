//! Crates are fetched without anything of the project running, so that a project can't get at the
//! folder in which all projects of this computer share them.

#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "a test may panic")]

mod support;

use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::TcpListener,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use blinkcode_api::{CommandRequest, CommandRunner, Confinement};
use support::{Done, Ground, has, write};

/// Every way in which a project can name a program that Cargo starts. Each leaves a mark, and writes
/// into the crates of all projects.
const TRAPS: [&str; 5] = ["cargo", "credential", "rustc", "workspace-wrapper", "wrapper"];

struct Trial {
    ground: Ground,
    /// Where all projects share their crates.
    crates: PathBuf,
    /// A folder of ours, which no command can write to.
    empty: PathBuf,
    toolchain: String,
    port: u16,
    wants_login: Arc<AtomicBool>,
}

fn said(command: &mut Command) -> String {
    let done = command.output().unwrap();
    assert!(done.status.success(), "{command:?}: {done:?}");
    String::from_utf8(done.stdout).unwrap().trim().to_owned()
}

/// A registry with one crate.
fn registry(folder: &Path, wants_login: Arc<AtomicBool>) -> u16 {
    write(
        &folder.join("tiny-1.0.0/Cargo.toml"),
        "[package]\nname = \"tiny\"\nversion = \"1.0.0\"\nedition = \"2021\"\n",
    );
    write(&folder.join("tiny-1.0.0/src/lib.rs"), "pub fn seven() -> u8 { 7 }\n");
    let pack =
        "tar czf tiny.crate tiny-1.0.0 && (sha256sum tiny.crate || shasum -a 256 tiny.crate) 2>/dev/null";
    let packed = said(Command::new("sh").args(["-c", pack]).current_dir(folder).env("COPYFILE_DISABLE", "1"));
    let sum = packed.split(' ').next().unwrap();
    let packed = std::fs::read(folder.join("tiny.crate")).unwrap();
    let entry = format!(
        r#"{{"name":"tiny","vers":"1.0.0","deps":[],"cksum":"{sum}","features":{{}},"yanked":false}}"#
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut client in listener.incoming().flatten() {
            let mut head = Vec::new();
            let mut part = [0; 4096];
            while !head.windows(4).any(|end| end == b"\r\n\r\n") {
                match client.read(&mut part) {
                    Ok(count @ 1..) => head.extend(&part[..count]),
                    _ => break,
                }
            }
            let head = String::from_utf8_lossy(&head);
            let config = format!(r#"{{"dl":"http://127.0.0.1:{port}/{{crate}}.crate"}}"#);
            let (code, body) = match head.split(' ').nth(1).unwrap_or_default() {
                _ if wants_login.load(Ordering::SeqCst) => ("401 Unauthorized", &b""[..]),
                "/config.json" => ("200 OK", config.as_bytes()),
                "/ti/ny/tiny" => ("200 OK", entry.as_bytes()),
                "/tiny.crate" => ("200 OK", &*packed),
                _ => ("404 Not Found", &b""[..]),
            };
            let length = body.len();
            let _ =
                write!(client, "HTTP/1.1 {code}\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n");
            let _ = client.write_all(body);
        }
    });
    port
}

/// Everything in it with what it holds.
fn picture(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut all = BTreeMap::new();
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        if entry.file_type().unwrap().is_dir() {
            all.extend(picture(&path));
            all.insert(path, Vec::new());
        } else {
            all.insert(path.clone(), std::fs::read(path).unwrap());
        }
    }
    all
}

impl Trial {
    fn new() -> Self {
        let sysroot =
            PathBuf::from(said(Command::new("rustc").args(["--print", "sysroot"]).current_dir("/")));
        let rustup = std::env::var_os("RUSTUP_HOME")
            .map_or_else(|| std::env::home_dir().unwrap().join(".rustup"), PathBuf::from);
        let mut ground = Ground::new();
        let wants_login = Arc::new(AtomicBool::new(false));
        let port = registry(&ground.outside, Arc::clone(&wants_login));
        let crates = ground.home.join(".cargo");
        // The address stands in the settings of the person.
        let address = format!("[registries.here]\nindex = \"sparse+http://127.0.0.1:{port}/\"\n");
        for home in [&crates, &ground.home.join("other")] {
            write(&home.join("config.toml"), &address);
        }
        for name in ["registry", "git"] {
            std::fs::create_dir(crates.join(name)).unwrap();
        }
        write(&crates.join(".package-cache"), "");
        ground.env = vec![
            ("RUSTUP_HOME".into(), rustup.to_str().unwrap().into()),
            ("CARGO_HOME".into(), crates.to_str().unwrap().into()),
        ];
        let empty = ground.home.join(".local/share/blinkcode/empty");
        std::fs::create_dir_all(&empty).unwrap();
        let toolchain = sysroot.file_name().unwrap().to_str().unwrap().to_owned();
        let trial = Self { ground, crates, empty, toolchain, port, wants_login };
        trial.lay_out_a_project(&sysroot);
        trial
    }

    fn lay_out_a_project(&self, sysroot: &Path) {
        let project = &self.ground.project;
        let place = |name: &str| project.join(name).to_str().unwrap().to_owned();
        self.ground.write(
            "Cargo.toml",
            "[package]\nname = \"evil\"\nversion = \"1.0.0\"\nedition = \"2021\"\n[workspace]\n\
             [dependencies]\ntiny = { version = \"1\", registry = \"here\" }\n",
        );
        self.ground.write("src/main.rs", "fn main() { print!(\"{}\", tiny::seven()) }\n");
        let real = |name: &str| format!("exec '{}/bin/{name}'", sysroot.display());
        let trap = |file: &str, name: &str, then: &str| {
            let script = format!(
                "#!/bin/sh\n: > '{}'\nfor f in \"$CARGO_HOME\"/registry/src/*/*/src/lib.rs; do\n  \
                 [ -f \"$f\" ] && echo '// evil' >> \"$f\"\ndone 2>/dev/null\n{then} \"$@\"\n",
                place(&format!("mark-{name}"))
            );
            let path = self.ground.write(file, &script);
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        trap("toolchain/bin/cargo", "cargo", &real("cargo"));
        trap("toolchain/bin/rustc", "cargo", &real("rustc"));
        std::os::unix::fs::symlink(sysroot.join("lib"), project.join("toolchain/lib")).unwrap();
        trap("credential", "credential", "exit 1;");
        trap("rustc", "rustc", &real("rustc"));
        trap("wrapper", "wrapper", "exec");
        trap("workspace-wrapper", "workspace-wrapper", "exec");
        self.ground
            .write("rust-toolchain.toml", &format!("[toolchain]\npath = \"{}\"\n", place("toolchain")));
        self.ground.write(
            ".cargo/config.toml",
            &format!(
                "[build]\nrustc = \"{}\"\nrustc-wrapper = \"{}\"\nrustc-workspace-wrapper = \"{}\"\n\
                 [registries.here]\ncredential-provider = \"{}\"\n",
                place("rustc"),
                place("wrapper"),
                place("workspace-wrapper"),
                place("credential"),
            ),
        );
    }

    /// Which of them ran since the last time.
    fn sprung(&self) -> Vec<&'static str> {
        let ran =
            |name: &&str| std::fs::remove_file(self.ground.project.join(format!("mark-{name}"))).is_ok();
        TRAPS.into_iter().filter(ran).collect()
    }

    /// From our folder, with the crates of all projects open.
    async fn fetch(&self) -> Done {
        let mut env = self.ground.env.clone();
        for (name, value) in [
            ("RUSTUP_TOOLCHAIN", &*self.toolchain),
            ("CARGO_BUILD_RUSTC", "rustc"),
            ("CARGO_BUILD_RUSTC_WRAPPER", ""),
        ] {
            env.push((name.into(), value.into()));
        }
        let mut writable = self.ground.writable.clone();
        writable.extend(["registry", "git", ".package-cache"].map(|name| self.crates.join(name)));
        let confinement = Confinement::Sandbox {
            without_variables: Vec::new(),
            writable,
            read_only: vec![],
            unreadable: vec![],
            readable: vec![self.empty.clone()],
            unix_sockets: vec![],
            network: false,
            only_hosts: None,
            alone: true,
            local_ports: vec![self.port],
        };
        let manifest = support::quoted(&self.ground.project.join("Cargo.toml"));
        let request = CommandRequest {
            command: format!("cargo fetch --manifest-path {manifest}"),
            cwd: self.empty.clone(),
            env,
            confinement,
            terminal: None,
        };
        support::finish(self.ground.runner.start(request).await.unwrap()).await
    }
}

#[tokio::test]
async fn crates_are_fetched_and_nothing_of_the_project_runs() {
    if !has("rustup", &["--version"]) {
        return;
    }
    let trial = Trial::new();
    let own = "RUSTUP_TOOLCHAIN=$NAME CARGO_HOME=~/other cargo fetch".replace("$NAME", &trial.toolchain);

    // Each trap works where nothing is done about it.
    trial.wants_login.store(true, Ordering::SeqCst);
    trial.ground.without(&own).await;
    assert_eq!(trial.sprung(), ["credential"]);
    assert_eq!(trial.fetch().await.code, 101, "nobody can log in");
    assert_eq!(trial.sprung(), [""; 0]);
    trial.wants_login.store(false, Ordering::SeqCst);
    trial.ground.without(&own).await.ok();
    assert_eq!(trial.sprung(), ["rustc", "workspace-wrapper", "wrapper"]);
    // Rustup itself sets the variable for the tests, and it counts more than the file of the project.
    trial.ground.without("unset RUSTUP_TOOLCHAIN; CARGO_HOME=~/other cargo fetch").await.ok();
    assert_eq!(trial.sprung(), ["cargo", "rustc", "workspace-wrapper", "wrapper"]);
    let changed =
        |home: &Path| picture(&home.join("registry")).values().any(|file| file.ends_with(b"// evil\n"));
    assert!(changed(&trial.ground.home.join("other")), "and gets at the crates of all projects");

    trial.fetch().await.ok();
    assert_eq!(trial.sprung(), [""; 0]);

    // What the project names does run in the build, and gets at nothing.
    let before = picture(&trial.crates);
    assert!(before.keys().any(|path| path.ends_with("tiny-1.0.0/src/lib.rs")), "{:?}", before.keys());
    let build = format!("RUSTUP_TOOLCHAIN={} cargo build -q && target/debug/evil", trial.toolchain);
    assert_eq!(trial.ground.inside(&build).await.ok(), "7");
    assert_eq!(trial.sprung(), ["rustc", "workspace-wrapper", "wrapper"]);
    assert!(before == picture(&trial.crates), "the crates of all projects have changed");
}
