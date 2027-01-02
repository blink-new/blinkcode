//! `blinkcode agents`: the sessions that are open right now, in every window and in every script,
//! and what they wait for.

use std::path::Path;

use blinkcode_store::{ExportFormat, ExportOptions, LiveSession, SessionState, Store};
use serde_json::{Value, json};

use crate::{
    exit::Exit,
    interactive::branch,
    out,
    sessions::{Failure, at_least_one, failed, find, finish, in_json, open, say_there_are_more},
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
    /// With --all, so many at most. Those that are open are always there
    #[arg(long, default_value_t = 50, value_parser = at_least_one())]
    limit: usize,
    #[command(subcommand)]
    what: Option<What>,
}

#[derive(Debug, clap::Subcommand)]
enum What {
    /// Print what was said in a session
    Show { session: String },
}

pub fn run(arguments: Arguments) -> Exit {
    finish(open().and_then(|(store, here)| act(arguments, &store, &here)))
}

fn act(arguments: Arguments, store: &Store, here: &Path) -> Result<Exit, Failure> {
    let Some(what) = arguments.what else {
        if arguments.all {
            let _ = store.refresh_index();
        }
        let mut list = store.live(None);
        let mut live = list.look(0).map_err(failed)?;
        let mut has_more = false;
        if arguments.all {
            let most = arguments.limit.max(live.len());
            // One more shows whether there are more.
            live = list.look(most.saturating_add(1)).map_err(failed)?;
            has_more = live.len() > most;
            live.truncate(most);
        } else {
            live.retain(|one| one.is_open);
        }
        if arguments.json {
            let list: Vec<Value> = live.iter().map(|one| about(store, one)).collect();
            out::line(&json!({ "agents": list, "more": has_more }).to_string());
        } else {
            live.iter().for_each(row);
            if has_more {
                say_there_are_more(live.len());
            }
            if live.is_empty() {
                out::note("No session is open.");
            }
        }
        return Ok(Exit::Done);
    };
    match what {
        What::Show { session } => {
            let id = find(store, &session, here)?;
            let format = if arguments.json { ExportFormat::Json } else { ExportFormat::Markdown };
            let options = ExportOptions { format, ..ExportOptions::default() };
            store.export(&id, &options, &mut std::io::stdout().lock()).map_err(failed)?;
        }
    }
    Ok(Exit::Done)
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
