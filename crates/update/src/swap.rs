//! Windows does not always let a running program be replaced in one step. Then the old one is moved
//! out of the way first, and for a moment there is no `blinkcode.exe`.
//!
//! So that this moment can't last, a small `blinkcode.cmd` is written before it. While the program
//! is there Windows prefers it to the script; when it is missing, typing `blinkcode` runs the
//! script, which puts the old program back and starts it.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use crate::at;

const MARK: &str = "rem Written by blinkcode update";

pub(crate) fn in_two_steps(new: &Path, program: &Path) -> io::Result<()> {
    let old = program.with_file_name(format!(".blinkcode-old-{}.exe", std::process::id()));
    write_way_back(program, &old)?;
    at("way back written");
    let result = fs::rename(program, &old).and_then(|()| {
        at("old one moved");
        fs::rename(new, program).or_else(|error| {
            fs::rename(&old, program)?;
            Err(error)
        })
    });
    at("new one moved");
    if program.exists() {
        remove_way_back(program);
        // It fails while the old program runs, and the next update does it.
        let _ = fs::remove_file(&old);
    }
    result
}

fn write_way_back(program: &Path, old: &Path) -> io::Result<()> {
    let place = way_back(program);
    if place.exists() && !is_ours(&place) {
        let words = format!("{} is not from us and would be started instead", place.display());
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, words));
    }
    let name = old.file_name().unwrap_or_default().to_string_lossy();
    // One line starts the program and ends the script, so it may be deleted while the program runs.
    let script = format!(
        "@echo off\r\n{MARK}, which was interrupted. It brings the program back.\r\n\
         if not exist \"%~dp0%~n0.exe\" move /y \"%~dp0{name}\" \"%~dp0%~n0.exe\" >nul\r\n\
         \"%~dp0%~n0.exe\" %* & exit /b\r\n"
    );
    // Written elsewhere first, so that half a script never has the name.
    let waiting = program.with_file_name(format!(".blinkcode-new-{}.cmd", std::process::id()));
    fs::write(&waiting, script)?;
    fs::File::options().write(true).open(&waiting)?.sync_all()?;
    fs::rename(&waiting, &place)
}

pub(crate) fn remove_way_back(program: &Path) {
    let place = way_back(program);
    if is_ours(&place) {
        // It does nothing while the program is there.
        let _ = fs::remove_file(place);
    }
}

fn way_back(program: &Path) -> PathBuf {
    program.with_extension("cmd")
}

fn is_ours(place: &Path) -> bool {
    fs::read(place).is_ok_and(|bytes| String::from_utf8_lossy(&bytes).contains(MARK))
}

/// Tests take this way also where Windows would replace the program in one step.
pub(crate) fn is_forced() -> bool {
    cfg!(test) && std::env::var_os("BLINKCODE_TWO_STEPS").is_some()
}
