//! The screen for a session that runs in the background. Leaving ends only the window.

use std::sync::Arc;

use blinkcode_background::{Connection, Heard};
use blinkcode_config::Paths;
use blinkcode_models::{Client, ClientOptions, Endpoint, Providers};
use blinkcode_net::Net;
use blinkcode_protocol::{Command, Event, EventBody, Masker};
use blinkcode_tui::{HeldBack, Inbox};
use serde_json::json;
use tokio::sync::mpsc;

use super::{Over, earlier, going_on::GoingOn, notice, preview, shortened, status::About, trust::Waiting};
use crate::{
    background,
    exit::Exit,
    headless::args::RunArgs,
    mistakes,
    session::{BLINK, Failure, Live, settings_at, wanted_session},
};

pub struct Connected {
    connection: Connection,
    before: Vec<Event>,
    held: HeldBack,
}

impl Connected {
    /// `None` when the person wants a new session, or one that doesn't run now.
    pub async fn to(args: &RunArgs, waiting: &Waiting) -> Result<Option<Self>, Failure> {
        let paths = Paths::from_env().map_err(Failure::usage)?;
        let folder = std::env::current_dir()
            .map_err(|error| Failure::usage(format!("This folder can't be read: {error}")))?;
        let Some(id) = wanted_session(args, &paths.data, &folder)? else { return Ok(None) };
        if !background::may_run(&paths.data, &id) {
            return Ok(None);
        }
        let upto = earlier::last_seq(&id);
        let mut before = earlier::so_far(&id, upto).0;
        let Some(connection) = background::join(&paths.data, &id, upto).await? else { return Ok(None) };
        let opened = &connection.opened;
        // What it runs on now, whatever the last of these events in its file says.
        let now = [
            Some(EventBody::ModelChanged { model: opened.model.clone() }),
            Some(EventBody::PermissionModeChanged { mode: opened.permission_mode }),
            opened.effort.map(|effort| EventBody::EffortChanged { effort }),
        ];
        before.extend(now.into_iter().flatten().map(|body| Event { seq: 0, at: 0, agent_id: None, body }));
        before.extend(opened.notes.iter().cloned().map(notice));
        let start = json!({"session_id": id, "cwd": folder, "model": opened.model, "effort": opened.effort,
            "permission_mode": opened.permission_mode, "tools": opened.tools});
        // Its servers and settings belong to the other process. Nothing is asked of a model from here.
        let config = settings_at(args, &folder)?;
        let net = Net::new(blinkcode_net::Settings::from_env());
        let about = About {
            start,
            live: Live::new(config.clone(), true),
            kinds: Default::default(),
            is_bare: args.bare,
            masker: Masker::default(),
            rules: None,
            providers: Providers::new(BLINK, Client::new(Endpoint::blink(), net, ClientOptions::default())),
        };
        let held = waiting.hold(config, Vec::new(), about, None, Arc::default());
        Ok(Some(Self { connection, before, held }))
    }

    /// Until the person leaves.
    pub async fn follow(self, inbox: Inbox, mut commands: mpsc::Receiver<Command>) -> Over {
        let Self { mut connection, before, held } = self;
        let id = connection.opened.id.clone();
        mistakes::goes_on_with(Some(format!("blinkcode --resume {id}")));
        let mut coming = GoingOn::default();
        let mut back = None;
        for event in before {
            coming.follow(&event);
            inbox.send(shortened(event));
        }
        inbox.hold(held);
        inbox.send(notice("This session runs in the background. When you leave, it goes on. /foreground brings it back into this window.".into()));
        let mut is_there = true;
        loop {
            tokio::select! {
                heard = connection.next(), if is_there => match heard {
                    Some(Heard::HandedOver(what)) => back = serde_json::from_value(what).ok().map(Box::new),
                    // It is free as soon as its process has ended.
                    Some(Heard::Over) | None if back.is_some() => break,
                    Some(Heard::Event(event)) => {
                        coming.follow(&event);
                        if let Some((request_id, path, change)) = preview::of(&event.body).await {
                            inbox.preview(request_id, path, change.text, change.is_new);
                        }
                        inbox.send(shortened(*event));
                    }
                    Some(Heard::Refused(why)) => inbox.send(notice(why)),
                    Some(Heard::Over) | None => {
                        is_there = false;
                        inbox.send(notice(gone(&id)));
                    }
                },
                command = commands.recv() => match command {
                    None | Some(Command::Shutdown) => break,
                    Some(Command::ComeBack) if is_there => match coming.stands_in_its_way() {
                        Some(why) => inbox.send(notice(why)),
                        None => {
                            connection.take_back();
                            let when = if coming.is_in_turn() { " after this step" } else { "" };
                            inbox.send(notice(format!("It comes back into this window{when}.")));
                        }
                    },
                    Some(command) if is_there => connection.send(command),
                    Some(_) => inbox.send(notice(gone(&id))),
                },
            }
        }
        inbox.close();
        if back.is_some() && !background::is_free(&id).await {
            return Over { exit: Exit::Failed, again: Some(id), ..Over::default() };
        }
        Over { again: Some(id), in_background: is_there && back.is_none(), back, ..Over::default() }
    }
}

fn gone(id: &str) -> String {
    format!("Its process has ended. Leave, and go on with: blinkcode --resume {id}")
}
