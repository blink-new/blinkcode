//! Whether commands can be confined here: tried out at every start, and remembered, so that the
//! next start doesn't wait for it.
//!
//! What is remembered only chooses the mode a session starts in. Whether a command is confined
//! is always answered by the trial of this start.

use std::{
    fs,
    path::{Path, PathBuf},
    pin::Pin,
    time::UNIX_EPOCH,
};

use blinkcode_sandbox::SandboxRunner;

/// What the answer depends on besides our own version. When one of them changes, or is there
/// where none was, the answer is not used.
const PARTS: &[&str] = &[
    "/usr/bin/bwrap",
    "/bin/bwrap",
    "/usr/local/bin/bwrap",
    "/run/current-system/sw/bin/bwrap",
    "/System/Library/CoreServices/SystemVersion.plist",
];

pub type SecondLook = Pin<Box<dyn Future<Output = Option<String>> + Send>>;

#[derive(Debug, Clone)]
pub struct Trial {
    runner: SandboxRunner,
    /// It worked the last time, with the same parts.
    worked: bool,
}

impl Trial {
    /// Starts it beside whatever comes next. `data` is our own folder, hidden from commands. A
    /// run that is to leave nothing behind doesn't `keep` the answer.
    pub fn start(data: &Path, keep: bool) -> Self {
        let file = data.join("cache").join("sandbox-works");
        let parts = parts();
        let worked = fs::read_to_string(&file).is_ok_and(|last| last == parts);
        let trial = Self { runner: SandboxRunner::new(), worked };
        let runner = trial.runner.clone();
        std::thread::spawn(move || {
            // Without the file the next start waits for the trial. Nothing else changes.
            let _ = match runner.why_unconfined() {
                None if worked || !keep => Ok(()),
                None => remember(&file, &parts),
                Some(_) => fs::remove_file(&file),
            };
        });
        trial
    }

    pub fn runner(&self) -> SandboxRunner {
        self.runner.clone()
    }

    /// Waits for the trial.
    pub fn why_unconfined(&self) -> Option<&'static str> {
        self.runner.why_unconfined()
    }

    /// Waits for the trial only when nothing is remembered. A "no" never is.
    pub fn is_likely(&self) -> bool {
        self.worked || self.why_unconfined().is_none()
    }

    /// Says what to tell the person when the remembered answer was wrong.
    pub fn second_look(&self) -> Option<SecondLook> {
        let runner = self.runner();
        let look = async move {
            let why = tokio::task::spawn_blocking(move || runner.why_unconfined()).await.ok()??;
            Some(format!("{why} You are asked about edits too from now on."))
        };
        self.worked.then(|| Box::pin(look) as SecondLook)
    }
}

fn remember(file: &Path, parts: &str) -> std::io::Result<()> {
    file.parent().map_or(Ok(()), fs::create_dir_all)?;
    fs::write(file, parts)
}

fn parts() -> String {
    let system = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    let own = std::env::current_exe().ok();
    let files = own.into_iter().chain(PARTS.iter().map(PathBuf::from)).filter_map(|path| {
        let about = path.metadata().ok()?;
        let changed = about.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos();
        Some(format!("{} {} {changed}\n", path.display(), about.len()))
    });
    format!("{} {}\n{}", env!("CARGO_PKG_VERSION"), system.trim(), files.collect::<String>())
}
