//! The end of the program when something of ours breaks (a panic): one line for the person in place of the raw text, and
//! a report of the place in our code.

use std::{
    fs,
    io::Write as _,
    panic::{self, PanicHookInfo},
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use blinkcode_config::Paths;

use crate::{debug_log, out};

/// What the exit code of a program that broke usually is in Rust.
const BROKE: i32 = 101;
/// Then a new file is begun.
const LARGEST: u64 = 1 << 20;
/// So much of the message is written down. The place says more, and a message can quote what it broke on.
const MESSAGE: usize = 200;
/// Writing a report may take this long, such as on a folder of the network that is gone.
const PATIENCE: Duration = Duration::from_secs(5);

/// The command that goes on with the session.
static COME_BACK: Mutex<Option<String>> = Mutex::new(None);

/// Something was said in the session, its file is there, and this command opens it again. `None`: there is nothing to
/// come back to.
pub fn goes_on_with(command: Option<String>) {
    if let Ok(mut known) = COME_BACK.lock() {
        *known = command;
    }
}

/// Set before anything else runs. Whoever has the terminal gives it back first, and calls this then.
pub fn end_cleanly() {
    let raw = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        static ENDS: AtomicBool = AtomicBool::new(false);
        // It ends in any case, also when a second thing breaks here, or a disk doesn't answer.
        let clock = thread::Builder::new().spawn(|| {
            thread::sleep(PATIENCE);
            std::process::abort();
        });
        if ENDS.swap(true, Ordering::SeqCst) {
            // Another thread broke before this one, and says so.
            clock.into_iter().for_each(|clock| drop(clock.join()));
            return;
        }
        // For whoever works on this program.
        if std::env::var_os("RUST_BACKTRACE").is_some() {
            raw(info);
        }
        let report = Paths::from_env().ok().map(|paths| paths.data.join("logs").join("mistakes.log"));
        let report = report.filter(|file| write(file, info).is_ok());
        // Somebody else may be changing it right now. Then the list of sessions has to do.
        let command = COME_BACK.try_lock().ok().and_then(|command| command.clone());
        out::note(&words(report.as_deref(), command.as_deref()));
        std::process::exit(BROKE);
    }));
}

fn words(report: Option<&Path>, command: Option<&str>) -> String {
    let report = report.map(|file| format!(" The report is in {}.", out::short(&file.display().to_string())));
    let command = command.map(|command| format!("\nTo go on: {command}"));
    format!(
        "Blink Code broke off. That is a mistake in Blink Code, not one of yours.{}{}",
        report.unwrap_or_default(),
        command.unwrap_or_default()
    )
}

/// The place in our code, the version, the system and the size of the window. Nothing of the conversation or a file.
fn write(file: &Path, info: &PanicHookInfo<'_>) -> std::io::Result<()> {
    let payload = info.payload();
    let said = payload.downcast_ref::<&str>().copied().or_else(|| payload.downcast_ref().map(String::as_str));
    let window = blinkcode_tui::window().map(|(cols, rows)| format!(", window {cols}x{rows}"));
    let text = format!(
        "{} Blink Code {} on {} {}{}\n{}: {}\n\n",
        jiff::Timestamp::now(),
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        window.unwrap_or_default(),
        info.location().map(ToString::to_string).unwrap_or_default(),
        message(said.unwrap_or_default())
    );
    if fs::metadata(file).is_ok_and(|about| about.len() > LARGEST) {
        fs::remove_file(file)?;
    }
    debug_log::open(file)?.write_all(text.as_bytes())
}

/// What broke, without what it broke on. Rust quotes a text behind some words, as for a cut in the middle of a letter,
/// and the values of an error or a comparison behind a colon or in lines of their own. Of an index it says only numbers.
/// Keys are taken out before the end is cut, or half of one would be none any more.
fn message(said: &str) -> String {
    let said = said.lines().next().unwrap_or_default();
    let value = (!said.starts_with("index out of bounds")).then_some(": ");
    let quotes = [" of `", " slicing `", " in string `"].into_iter().chain(value);
    let end = quotes.filter_map(|quote| said.find(quote)).min();
    let masked = debug_log::hide(&said[..end.unwrap_or(said.len())]);
    masked.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MESSAGE).collect()
}

/// Breaks here on purpose when a test asks for it: a cut in the middle of a letter, in a text the test gives. Released
/// programs don't know how.
pub fn break_for_a_test(place: &str) {
    if cfg!(debug_assertions)
        && std::env::var("BLINKCODE_TEST_BREAKS")
            .is_ok_and(|asked| asked.split(',').any(|asked| asked == place))
    {
        let text = std::env::var("BLINKCODE_TEST_BREAKS_ON").unwrap_or_else(|_| "é".to_owned());
        assert!(text[1..].is_empty(), "{text}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_quotes_nothing() {
        let cut =
            "start byte index 1 is not a char boundary; it is inside 'é' (bytes 0..2) of `é, my secret plan`";
        assert_eq!(message(cut), "start byte index 1 is not a char boundary; it is inside 'é' (bytes 0..2)");
        assert_eq!(message("begin <= end (4 <= 2) when slicing `my plan`"), "begin <= end (4 <= 2) when");
        let error = "called `Result::unwrap()` on an `Err` value: Error(\"my plan\", line: 1)";
        assert_eq!(message(error), "called `Result::unwrap()` on an `Err` value");
        let compared = "assertion `left == right` failed\n  left: \"my plan\"\n right: \"yours\"";
        assert_eq!(message(compared), "assertion `left == right` failed");
        let index = "index out of bounds: the len is 3 but the index is 5";
        assert_eq!(message(index), index);
        let key = format!("blnk_ak_{}", "a1B2c3D4".repeat(6));
        let long = message(&format!("no such key {key} {}", "x".repeat(900)));
        assert!(!long.contains(&key[..20]) && long.chars().count() == MESSAGE, "{long}");
    }

    /// `--secret-env` takes a secret out of the environment, so only the session knows it.
    #[test]
    fn the_report_has_no_secret_of_the_session() {
        let of_session = blinkcode_protocol::Masker::default();
        debug_log::hide_too(&of_session);
        of_session.learn(&blinkcode_protocol::Secret::new("sk_live_51HxQw7zPq"));
        assert_eq!(message("no such key sk_live_51HxQw7zPq here"), "no such key [hidden] here");
    }

    #[test]
    fn the_line_names_only_what_is_there() {
        let report = Path::new("/var/log/mistakes.log");
        let all = words(Some(report), Some("blinkcode --resume 4f2a"));
        assert!(
            all.ends_with("The report is in /var/log/mistakes.log.\nTo go on: blinkcode --resume 4f2a"),
            "{all}"
        );
        assert!(words(None, None).ends_with("not one of yours."));
    }
}
