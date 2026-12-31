//! What is written down when something of ours breaks.
//!
//! In work that is contained (see `blinkcode_api::contained`) only one agent ends, and the person
//! reads where the report is. Anything else ends the program, as the hook before this one does.

use std::{
    backtrace::Backtrace,
    fs,
    io::Write as _,
    panic::{self, PanicHookInfo},
    path::Path,
};

use blinkcode_api::contained;
use blinkcode_config::Paths;
use blinkcode_protocol::Masker;

use crate::debug_log;

/// Set before anything else runs.
pub fn write_them_down() {
    let Ok(paths) = Paths::from_env() else { return };
    let file = paths.data.join("logs").join("mistakes.log");
    contained::reports_go_to(file.clone());
    let before = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        write(&file, info);
        if !contained::is_contained() {
            before(info);
            // Nobody knows what is still right, and a task that is gone would leave others waiting.
            std::process::exit(101);
        }
    }));
}

/// Then a new file is begun. The one before stays beside it, and no more than that.
const LARGEST: u64 = 4 << 20;

/// A disk that takes nothing is no reason to break again.
fn write(file: &Path, info: &PanicHookInfo<'_>) {
    // A message can hold what somebody was working on.
    let said = Masker::new([]).mask(&info.to_string()).into_owned();
    let text = format!(
        "{} Blink Code {} on {} {}\n{said}\n{}\n\n",
        jiff::Timestamp::now(),
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        Backtrace::force_capture()
    );
    if fs::metadata(file).is_ok_and(|about| about.len() > LARGEST) {
        fs::rename(file, file.with_extension("old.log")).ok();
    }
    if let Ok(mut opened) = debug_log::open(file) {
        opened.write_all(text.as_bytes()).ok();
    }
}
