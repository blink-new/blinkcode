//! A project, a home folder and a place outside both, to do the same thing in twice: once
//! without the sandbox, where it has to work, and once inside, where it is refused.
#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::print_stderr,
    reason = "each test file uses a part of it; a test may panic"
)]

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use blinkcode_api::{CommandRequest, CommandRunner, Confinement, RunningCommand, Stream};
use blinkcode_sandbox::{Grant, SandboxOptions, SandboxRunner};

/// What is published has this memory, and at each `fork` it takes its locks.
#[cfg(target_env = "musl")]
#[used]
static MEMORY: unsafe extern "C" fn() -> std::ffi::c_int = libmimalloc_sys::mi_version;

/// Far more than any of these commands takes.
pub const LONG: Duration = Duration::from_secs(25);

pub struct Ground {
    _folder: tempfile::TempDir,
    pub root: PathBuf,
    pub project: PathBuf,
    pub outside: PathBuf,
    pub home: PathBuf,
    pub hidden: Vec<PathBuf>,
    pub writable: Vec<PathBuf>,
    pub read_only: Vec<PathBuf>,
    pub readable: Vec<PathBuf>,
    pub unix_sockets: Vec<PathBuf>,
    pub env: Vec<(String, String)>,
    pub runner: SandboxRunner,
}

#[derive(Debug)]
pub struct Done {
    pub code: i32,
    pub out: String,
    pub err: String,
}

impl Done {
    #[track_caller]
    pub fn ok(self) -> String {
        assert_eq!(self.code, 0, "{self:?}");
        self.out
    }
}

impl Ground {
    /// Also gives this process a home folder of its own, so nothing of the real one is touched.
    /// Each test is a process of its own.
    pub fn new() -> Self {
        Self::with(&[])
    }

    pub fn with(grants: &[Grant]) -> Self {
        // Not in `/tmp`, which commands may write to.
        let folder = tempfile::Builder::new().prefix("t-").tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        let root = folder.path().canonicalize().unwrap();
        let [project, outside, home] = ["project", "outside", "home"].map(|name| root.join(name));
        for folder in [&project, &outside, &home] {
            std::fs::create_dir(folder).unwrap();
        }
        // SAFETY: nothing else runs in this process yet.
        unsafe {
            std::env::set_var("HOME", &home);
            std::env::remove_var("XDG_CACHE_HOME");
            std::env::remove_var("XDG_CONFIG_HOME");
        }
        let options =
            SandboxOptions { grants: grants.iter().copied().collect(), ..SandboxOptions::default() };
        let runner = SandboxRunner::with_options(options);
        // Never left out in silence: these tests prove nothing where nothing is confined.
        assert!(runner.can_confine(), "no sandbox here: {:?}", runner.why_unconfined());
        Self {
            _folder: folder,
            // What a caller usually allows.
            writable: vec![project.clone(), "/tmp".into()],
            root,
            project,
            outside,
            home,
            hidden: vec![],
            read_only: vec![],
            readable: vec![],
            unix_sockets: vec![],
            env: vec![],
            runner,
        }
    }

    pub fn sandbox(&self) -> Confinement {
        Confinement::Sandbox {
            writable: self.writable.clone(),
            read_only: self.read_only.clone(),
            unreadable: self.hidden.clone(),
            readable: self.readable.clone(),
            without_variables: Vec::new(),
            unix_sockets: self.unix_sockets.clone(),
            network: false,
            only_hosts: None,
        }
    }

    pub fn request(&self, command: &str, confinement: Confinement) -> CommandRequest {
        CommandRequest {
            command: command.into(),
            cwd: self.project.clone(),
            env: self.env.clone(),
            confinement,
            terminal: None,
        }
    }

    pub async fn start(&self, command: &str, confinement: Confinement) -> Box<dyn RunningCommand> {
        self.runner.start(self.request(command, confinement)).await.unwrap()
    }

    /// Why this isn't even started.
    pub async fn runner_refuses(&self, command: &str) -> String {
        match self.runner.start(self.request(command, self.sandbox())).await {
            Ok(_) => panic!("it was started: {command}"),
            Err(why) => why.to_string(),
        }
    }

    pub async fn inside(&self, command: &str) -> Done {
        finish(self.start(command, self.sandbox()).await).await
    }

    pub async fn without(&self, command: &str) -> Done {
        finish(self.start(command, Confinement::None).await).await
    }

    /// The same action twice. Without the sandbox it does what it should, so the test can tell
    /// the difference; inside it doesn't, and says so with its exit code.
    #[track_caller]
    pub fn only_without<'a>(
        &'a self,
        command: &'a str,
        happened: impl Fn() -> bool + 'a,
        undo: impl Fn() + 'a,
    ) -> impl Future<Output = ()> + 'a {
        let caller = std::panic::Location::caller();
        async move {
            let done = self.without(command).await;
            assert!(
                done.code == 0 && happened(),
                "{caller}: it has to work without the sandbox: {command}: {done:?}"
            );
            undo();
            assert!(!happened(), "{caller}: it was not undone: {command}");
            let done = self.inside(command).await;
            assert!(!happened(), "{caller}: the sandbox let it through: {command}: {done:?}");
            assert_ne!(done.code, 0, "{caller}: it claims to have worked: {command}: {done:?}");
        }
    }

    /// For commands that print `SECRET` when they get to it.
    #[track_caller]
    pub fn only_seen_without<'a>(&'a self, command: &'a str) -> impl Future<Output = ()> + 'a {
        let caller = std::panic::Location::caller();
        async move {
            let done = self.without(command).await;
            assert!(done.out.contains("SECRET"), "{caller}: it has to be seen without: {command}: {done:?}");
            let done = self.inside(command).await;
            let said = format!("{}{}", done.out, done.err);
            assert!(!said.contains("SECRET"), "{caller}: seen in the sandbox: {command}: {done:?}");
        }
    }

    pub fn write(&self, name: &str, text: &str) -> PathBuf {
        write(&self.project.join(name), text)
    }
}

pub fn write(path: &Path, text: &str) -> PathBuf {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
    path.to_owned()
}

pub async fn finish(command: Box<dyn RunningCommand>) -> Done {
    finish_within(LONG, command).await
}

pub async fn finish_within(limit: Duration, mut command: Box<dyn RunningCommand>) -> Done {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let read = async {
        while let Some(chunk) = command.output().recv().await {
            if chunk.stream == Stream::Out { &mut out } else { &mut err }.extend(chunk.bytes);
        }
        command.wait().await.unwrap()
    };
    let code = tokio::time::timeout(limit, read).await.expect("the command takes too long");
    let text = |bytes: Vec<u8>| String::from_utf8_lossy(&bytes).into_owned();
    Done { code, out: text(out), err: text(err) }
}

/// Everything it prints until this text is there.
pub async fn until(command: &mut Box<dyn RunningCommand>, text: &str) -> String {
    let mut said = String::new();
    let read = async {
        while !said.contains(text) {
            let chunk = command.output().recv().await.unwrap_or_else(|| panic!("it ended before {text:?}"));
            said.push_str(&String::from_utf8_lossy(&chunk.bytes));
        }
    };
    tokio::time::timeout(LONG, read).await.unwrap_or_else(|_| panic!("no {text:?}"));
    said
}

/// Waits for a condition instead of a time.
pub async fn eventually(what: &str, condition: impl Fn() -> bool) {
    let wait = async {
        while !condition() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(LONG, wait).await.unwrap_or_else(|_| panic!("never: {what}"));
}

pub fn quoted(path: &Path) -> String {
    format!("'{}'", path.to_str().unwrap())
}

/// A program that ends with the test.
pub struct Background(pub std::process::Child);

impl Drop for Background {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Whether this is a machine that nobody works on, where a test may touch the clipboard, the
/// jobs and other things that belong to a person.
pub fn is_nobodys_computer() -> bool {
    let ci = std::env::var_os("CI").is_some();
    if !ci {
        eprintln!("left out, because it touches what belongs to a person. CI runs it");
    }
    ci
}

/// Whether a program the test needs is here. In CI it always has to be.
pub fn has(program: &str, arguments: &[&str]) -> bool {
    let here = std::process::Command::new(program).args(arguments).output().is_ok_and(|o| o.status.success());
    assert!(here || std::env::var_os("CI").is_none(), "{program} {arguments:?} is missing in CI");
    if !here {
        eprintln!("left out, because {program} is not installed");
    }
    here
}
