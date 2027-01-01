//! `blinkcode agents`: the sessions that are open right now, in every window and in every script,
//! and what they wait for.

use std::path::Path;

#[cfg(unix)]
use blinkcode_config::Paths;
use blinkcode_store::{ExportOptions, LiveSession, SessionId, SessionState, Store};
use serde_json::{Value, json};

#[cfg(unix)]
use crate::background;
use crate::{
    exit::Exit,
    interactive::branch,
    out,
    sessions::{Failure, failed, find, finish, in_json, open},
};

#[derive(Debug, clap::Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct Arguments {
    /// For scripts: one JSON object
    #[arg(long, global = true)]
    json: bool,
    /// Those that ended, too
    #[arg(long, short)]
    all: bool,
    #[command(subcommand)]
    what: Option<What>,
}

#[derive(Debug, clap::Subcommand)]
enum What {
    /// Print what was said in a session
    Show { session: String },
    /// Stop a session in the background. It can be resumed
    Stop { session: String },
}

pub fn run(arguments: Arguments) -> Exit {
    finish(open().and_then(|(store, here)| act(arguments, &store, &here)))
}

fn act(arguments: Arguments, store: &Store, here: &Path) -> Result<Exit, Failure> {
    let Some(what) = arguments.what else {
        if arguments.all {
            let _ = store.refresh_index();
        }
        let live = store.live(None).look(if arguments.all { 50 } else { 0 }).map_err(failed)?;
        let live: Vec<&LiveSession> = live.iter().filter(|one| arguments.all || one.is_open).collect();
        if arguments.json {
            let list: Vec<Value> = live.iter().map(|one| about(store, one)).collect();
            out::line(&json!({ "agents": list }).to_string());
        } else {
            live.iter().for_each(|one| row(one));
            if live.is_empty() {
                out::note("No session is open.");
            }
        }
        return Ok(Exit::Done);
    };
    match what {
        What::Show { session } => {
            let id = find(store, &session, here)?;
            store.export(&id, &ExportOptions::default(), &mut std::io::stdout().lock()).map_err(failed)?;
        }
        What::Stop { session } => stop(store, &find(store, &session, here)?)?,
    }
    Ok(Exit::Done)
}

#[cfg(unix)]
fn stop(store: &Store, id: &SessionId) -> Result<(), Failure> {
    let data = Paths::from_env().map_err(failed)?.data;
    let title = store.summary(id).map(|one| one.title).unwrap_or_default();
    if !store.is_open(id) {
        return Err((Exit::Failed, format!("“{title}” isn't running.")));
    }
    if !background::runs(store, &data, id) {
        return Err((Exit::Failed, format!("“{title}” is open in a window. Stop it there with esc.")));
    }
    background::stop(store, &data, id).map_err(|failure| (failure.exit, failure.message))?;
    out::note(&format!("Stopped. To go on: blinkcode --resume {id}"));
    Ok(())
}

#[cfg(not(unix))]
fn stop(_: &Store, _: &SessionId) -> Result<(), Failure> {
    Err((Exit::Usage, "Sessions in the background don't work on Windows yet.".into()))
}

fn state_name(state: SessionState) -> &'static str {
    match state {
        SessionState::NeedsYou => "needs you",
        SessionState::Works => "works",
        SessionState::Done => "done",
        SessionState::Stopped => "stopped",
    }
}

fn row(one: &LiveSession) {
    let folder = one.folder.file_name().unwrap_or_default().to_string_lossy();
    out::line(&format!(
        "{}  {:<9}  {}  ({folder})",
        one.summary.id,
        state_name(one.state),
        one.summary.title
    ));
    for waits_for in &one.waits_for {
        out::line(&format!("    asks: {}", waits_for.in_short()));
    }
    if one.waits_for.is_empty() && !one.line.is_empty() {
        out::line(&format!("    {}", one.line));
    }
}

fn about(store: &Store, one: &LiveSession) -> Value {
    let mut about = in_json(store, &one.summary);
    about["state"] = json!(one.state);
    about["line"] = json!(one.line);
    about["waits_for"] = json!(one.waits_for);
    about["open"] = json!(one.is_open);
    about["branch"] = json!(branch(&one.folder));
    about
}
