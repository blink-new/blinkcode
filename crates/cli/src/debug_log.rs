//! `--debug`: what the program does, line by line, in a file.
//!
//! Every part writes with `tracing::debug!(target: "<part>", …)`, and nothing listens until the
//! person asks. A line holds names, addresses, sizes and times: never a prompt, an argument of a
//! tool or the content of a file. Keys are taken out of it all the same.

use std::{
    fmt::{self, Write as _},
    fs::{self, File, OpenOptions},
    io::Write as _,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock, PoisonError},
    time::Instant,
};

use blinkcode_config::Paths;
use blinkcode_protocol::{Event, EventBody, Masker, Secret};
use tracing::{
    Metadata, Subscriber,
    field::{Field, Visit},
    span,
};

use crate::{headless::args::RunArgs, out};

/// What `--debug` can name. A line with any other target, such as one of a library, is not
/// written: nobody here has looked at what is in it. The one of [`REACHED`] is looked at.
const PARTS: [&str; 5] = ["start", "engine", "hooks", "model", "net"];
/// Where the library says that it reached a server, which it alone knows. Encryption comes after that.
const REACHED: (&str, &str) = ("hyper_util::client::legacy::connect::http", "connected to ");

/// `model,hooks` names the only parts to write down, `!hooks` leaves one out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted(Vec<&'static str>);

pub fn wanted(text: &str) -> Result<Wanted, String> {
    let (mut only, mut without) = (Vec::new(), Vec::new());
    for word in text.split(',').map(str::trim).filter(|word| !word.is_empty() && *word != "all") {
        let name = word.strip_prefix('!').unwrap_or(word);
        let known = PARTS.into_iter().find(|part| part.eq_ignore_ascii_case(name));
        let part = known.ok_or_else(|| format!("there is no part {name}. There is: {}", PARTS.join(", ")))?;
        if word.starts_with('!') { &mut without } else { &mut only }.push(part);
    }
    let chosen = PARTS.into_iter().filter(|part| only.is_empty() || only.contains(part));
    Ok(Wanted(chosen.filter(|part| !without.contains(part)).collect()))
}

impl Default for Wanted {
    fn default() -> Self {
        Self(PARTS.to_vec())
    }
}

/// Does nothing without one of the two options.
pub fn start_if_asked(args: &RunArgs) -> Result<(), String> {
    if args.debug.is_some() || args.debug_file.is_some() {
        let file = start(args.debug.clone().unwrap_or_default(), args.debug_file.as_deref())?;
        out::literal_note(&format!("What happens is written to {}", file.display()));
    }
    Ok(())
}

/// Begins to write, into `file` or a new one among the program's own, and says which.
fn start(wanted: Wanted, file: Option<&Path>) -> Result<PathBuf, String> {
    let path = match file {
        Some(path) => path.to_owned(),
        None => {
            let name = format!(
                "debug-{}-{}.log",
                jiff::ZonedDateTime::now().strftime("%Y-%m-%d-%H%M%S"),
                std::process::id()
            );
            Paths::from_env().map_err(|error| error.to_string())?.data.join("logs").join(name)
        }
    };
    let file = open(&path).map_err(|error| format!("{} can't be written: {error}", path.display()))?;
    let log = DebugLog { wanted: wanted.0, file: Mutex::new(file), begin: Instant::now(), masker: masker() };
    tracing::subscriber::set_global_default(log).map_err(|_| "It is being written already.".to_owned())?;
    tracing::debug!(
        target: "start",
        version = env!("CARGO_PKG_VERSION"),
        system = std::env::consts::OS,
        processor = std::env::consts::ARCH,
        "started"
    );
    Ok(path)
}

/// Opens it to write at its end. Nobody else may read it.
pub fn open(path: &Path) -> std::io::Result<File> {
    if let Some(folder) = path.parent().filter(|folder| !folder.as_os_str().is_empty()) {
        fs::create_dir_all(folder)?;
    }
    let mut options = OpenOptions::new();
    options.append(true).create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// Knows every Blink key by its form, and other keys because a variable says that it holds one.
fn masker() -> Masker {
    let secret = |name: &str| {
        let name = name.to_uppercase();
        ["KEY", "TOKEN", "SECRET", "PASSWORD", "CREDENTIAL"].iter().any(|word| name.contains(word))
    };
    let values = std::env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)));
    Masker::new(values.filter(|(name, _)| secret(name)).map(|(_, value)| Secret::new(value)))
}

static OF_THE_SESSION: OnceLock<Masker> = OnceLock::new();

/// A text for a file of ours without the keys of the environment and the secrets of the session, which aren't in the
/// environment any more.
pub fn hide(text: &str) -> String {
    hide_with(&masker(), text)
}

fn hide_with(masker: &Masker, text: &str) -> String {
    let text = masker.mask(text);
    OF_THE_SESSION.get().map_or_else(|| text.to_string(), |more| more.mask(&text).into_owned())
}

/// From now on the log and a report leave out what this one knows too, also what it learns later.
pub fn hide_too(masker: &Masker) {
    // A program has one session, and a second one would share what is hidden.
    OF_THE_SESSION.set(masker.clone()).ok();
}

struct DebugLog {
    wanted: Vec<&'static str>,
    file: Mutex<File>,
    begin: Instant,
    masker: Masker,
}

impl Subscriber for DebugLog {
    fn enabled(&self, about: &Metadata<'_>) -> bool {
        let part = if about.target() == REACHED.0 { "net" } else { about.target() };
        about.is_event() && self.wanted.contains(&part)
    }

    fn event(&self, event: &tracing::Event<'_>) {
        let seconds = self.begin.elapsed().as_secs_f64();
        let target = event.metadata().target();
        let mut said = Line(String::new());
        event.record(&mut said);
        let is_of_library = target == REACHED.0;
        if is_of_library && !said.0.trim_start().starts_with(REACHED.1) {
            return;
        }
        let line = format!("{seconds:9.3} {:<7}{}", if is_of_library { "net" } else { target }, said.0);
        // One line for each event, whatever is in it.
        let text = hide_with(&self.masker, &line).replace(['\n', '\r'], " ") + "\n";
        // A full disk must not end the work, and there is no better place to say it.
        self.file.lock().unwrap_or_else(PoisonError::into_inner).write_all(text.as_bytes()).ok();
    }

    // `enabled` lets no span through.
    fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
        span::Id::from_u64(1)
    }
    fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
    fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
    fn enter(&self, _: &span::Id) {}
    fn exit(&self, _: &span::Id) {}
}

/// `started version="0.1.0" system="linux"`
struct Line(String);

impl Visit for Line {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        // Writing into a string can't fail.
        if field.name() == "message" {
            write!(self.0, " {value:?}").ok();
        } else {
            write!(self.0, " {}={value:?}", field.name()).ok();
        }
    }
}

/// The engine tells what it does in events. Their content belongs to the session file.
pub fn event(event: &Event) {
    let agent = event.agent_id.as_deref().unwrap_or("main");
    match &event.body {
        EventBody::TurnStarted { turn } => tracing::debug!(target: "engine", agent, turn, "turn started"),
        EventBody::TurnFinished { turn, outcome, duration_ms } => {
            tracing::debug!(target: "engine", agent, turn, ?outcome, ms = duration_ms, "turn finished");
        }
        EventBody::ToolStarted { call, .. } => {
            tracing::debug!(target: "engine", agent, call = call.id, tool = call.name, "tool started");
        }
        EventBody::ToolFinished { call_id, result, duration_ms, .. } => {
            tracing::debug!(target: "engine", agent, call = call_id, error = result.is_error, ms = duration_ms, "tool finished");
        }
        EventBody::PermissionDenied { call, .. } => {
            tracing::debug!(target: "engine", agent, call = call.id, tool = call.name, "tool refused");
        }
        EventBody::UsageUpdated { model, usage, .. } => {
            tracing::debug!(target: "engine", agent, model, input = usage.input, cached = usage.cache_read, output = usage.output, "usage");
        }
        EventBody::CallTimed {
            model, id, first_byte_ms, first_token_ms, duration_ms, connections, ..
        } => {
            tracing::debug!(target: "engine", agent, model, id, first_byte_ms, first_token_ms, ms = duration_ms, connections, "call timed");
        }
        EventBody::Retrying { attempt, delay_ms, reason, .. } => {
            tracing::debug!(target: "engine", agent, attempt, wait_ms = delay_ms, reason, "trying again");
        }
        EventBody::Compacted { before_tokens, after_tokens, .. } => {
            tracing::debug!(target: "engine", agent, before_tokens, after_tokens, "compacted");
        }
        EventBody::AgentStarted { id, model, .. } => {
            tracing::debug!(target: "engine", agent, id, model, "agent started");
        }
        EventBody::AgentFinished { id, ok, .. } => {
            tracing::debug!(target: "engine", agent, id, ok, "agent finished");
        }
        // Its name is a command line, and that can hold anything.
        EventBody::HookFinished { event, outcome, exit_code, duration_ms, .. } => {
            tracing::debug!(target: "hooks", agent, event, ?outcome, ?exit_code, ms = duration_ms, "hook finished");
        }
        EventBody::Error { kind, message, .. } => {
            tracing::debug!(target: "engine", agent, ?kind, message, "error");
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_are_chosen_by_name() {
        let chosen = |text: &str| wanted(text).map(|wanted| wanted.0);
        assert_eq!(chosen("all"), Ok(PARTS.to_vec()));
        assert_eq!(chosen("model, Hooks"), Ok(vec!["hooks", "model"]));
        assert_eq!(chosen("!hooks"), Ok(vec!["start", "engine", "model", "net"]));
        assert_eq!(chosen("hooks,!hooks"), Ok(vec![]));
        assert!(chosen("modle").is_err_and(|why| why.contains("model")));
    }
}
