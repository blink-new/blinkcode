//! What a test has in place of this computer's keychain. Only builds for tests know it.
//!
//! No test may reach the real one: on a person's own computer that opens a window that asks for their
//! password, and leaves entries of tests behind. So a build for tests goes there only when it is told to,
//! and one that is told nothing stops with a sentence that says what to do.

use std::{
    ffi::OsStr,
    fs,
    io::{self, Write as _},
    path::PathBuf,
};

use crate::{keychain::NO_KEYCHAIN, long_secret::Entries, profiles::save_private};

/// `none`, `locked`, `silent`, `system`, or a folder that is the keychain.
const VARIABLE: &str = "BLINKCODE_TEST_KEYCHAIN";

pub(crate) enum StandIn {
    /// As on most servers.
    None,
    /// It is there and refuses, as on a Mac somebody came to over SSH.
    Locked,
    /// It never answers, as one that waits for a password on a screen that nobody sees.
    Silent,
    Folder(PathBuf),
}

/// `None` stands for the real one.
pub(crate) fn here() -> Option<StandIn> {
    if !cfg!(debug_assertions) {
        return None;
    }
    match std::env::var_os(VARIABLE) {
        Some(kind) if kind == OsStr::new("system") => None,
        Some(kind) if kind == OsStr::new("none") => Some(StandIn::None),
        Some(kind) if kind == OsStr::new("locked") => Some(StandIn::Locked),
        Some(kind) if kind == OsStr::new("silent") => Some(StandIn::Silent),
        Some(folder) => Some(StandIn::Folder(folder.into())),
        None => stop(),
    }
}

/// A test with the real one that is red once in a hundred runs has to say why. Only words of ours come here.
#[cfg(not(target_os = "macos"))]
pub(crate) fn tell(kind: &'static str, behind: &'static str) {
    if cfg!(debug_assertions) && std::env::var_os(VARIABLE).is_some_and(|what| what == OsStr::new("system")) {
        let _ = writeln!(io::stderr(), "The real keychain in a test: {kind} {behind}");
    }
}

/// An error could be swallowed on its way, and the test would pass.
fn stop() -> ! {
    let _ = writeln!(
        io::stderr(),
        "This build is for tests and may not reach the real keychain of this computer. In a test, set {VARIABLE} \
         to `none` or to a folder, as `Stage::command` does. By hand, set it to `system`."
    );
    std::process::exit(70)
}

impl StandIn {
    pub fn is_there(&self) -> bool {
        !matches!(self, Self::None)
    }

    fn file(&self, name: &str) -> Result<PathBuf, String> {
        match self {
            Self::None => Err(NO_KEYCHAIN.into()),
            Self::Locked => Err("it is locked".into()),
            Self::Silent => loop {
                std::thread::park();
            },
            Self::Folder(folder) => {
                // Names have signs that no file may have.
                let file: String = name.bytes().map(|byte| format!("{byte:02x}")).collect();
                Ok(folder.join(file))
            }
        }
    }
}

/// A test that counts the questions puts an empty file of this name into the folder. Each one is a line in it.
const ASKED: &str = ".asked";

impl StandIn {
    fn count(&self, question: &str) {
        let Self::Folder(folder) = self else { return };
        if let Ok(mut asked) = fs::OpenOptions::new().append(true).open(folder.join(ASKED)) {
            let _ = asked.write_all(format!("{question}\n").as_bytes());
        }
    }

    pub fn names(&self) -> Result<Vec<String>, String> {
        let Self::Folder(folder) = self else { return self.file("").map(|_| Vec::new()) };
        self.count("names");
        let entries = fs::read_dir(folder).map_err(|error| error.to_string())?;
        let name = |file: String| {
            let byte = |at: usize| u8::from_str_radix(file.get(at..at + 2)?, 16).ok();
            String::from_utf8((0..file.len()).step_by(2).map(byte).collect::<Option<_>>()?).ok()
        };
        Ok(entries.flatten().filter_map(|entry| name(entry.file_name().into_string().ok()?)).collect())
    }
}

impl Entries for StandIn {
    fn get(&self, name: &str) -> Result<Option<String>, String> {
        self.count(name);
        match fs::read_to_string(self.file(name)?) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            read => read.map(Some).map_err(|error| error.to_string()),
        }
    }

    fn set(&self, name: &str, value: &str) -> Result<(), String> {
        save_private(&self.file(name)?, value.as_bytes()).map_err(|error| error.to_string())
    }

    fn remove(&self, name: &str) -> Result<(), String> {
        match fs::remove_file(self.file(name)?) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.to_string()),
            _ => Ok(()),
        }
    }
}
