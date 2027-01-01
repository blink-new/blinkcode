//! Goes on with what another agent left half done in this folder.
//!
//! Everything up to the person's yes happens on this computer: the other agent's files are read,
//! the card is made from them, and what would be sent can be read. Only then is the first
//! request sent.

use std::{
    fmt::Write,
    sync::{Arc, Weak},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use blinkcode_config::hide_secrets;
use blinkcode_engine::Session;
use blinkcode_models::{Client, estimate_request};
use blinkcode_protocol::{
    Command, Event, EventBody, Message, ModelRequest, Part, Role, TakeoverText, ToolContent, Usage, report,
};
use blinkcode_store::{
    NewSession, SessionId, Store, StoreError,
    foreign::{ForeignSession, ForeignSummary, Homes},
};
use blinkcode_tui::Inbox;
use tokio::task::{JoinHandle, spawn_blocking};

use super::{Started, start};
use crate::{headless::args::RunArgs, session::GoesOn};

/// The card can wait this long for the price, and says that it is unknown after that.
const PRICE: Duration = Duration::from_secs(4);
/// A session that ends has this long to put its last things away.
const END: Duration = Duration::from_secs(5);

/// The offer, from looking for it to the answer.
pub struct Takeover {
    args: RunArgs,
    store: Option<Store>,
    looking: Option<JoinHandle<Option<Offered>>>,
    offered: Option<Offered>,
}

struct Offered {
    from: ForeignSession,
    card: report::Takeover,
    /// Our own session with everything in it, made when the person wanted to read it. Nothing
    /// of it has been sent.
    ready: Option<Ready>,
}

struct Ready {
    started: Started,
    /// It was made only for this question, so with a no it goes away.
    is_new: bool,
}

impl Takeover {
    /// Starts looking, away from the screen. Somebody who came with a task isn't asked.
    pub fn look_for(args: &RunArgs, has_task: bool, started: &Started) -> Self {
        let store = Store::open(&started.config.paths().data).ok();
        let looks = store.clone().filter(|_| !has_task && !args.no_session_persistence);
        let looking = looks.map(|store| {
            let (cwd, client) = (started.config.project().cwd.clone(), started.client.clone());
            let (session, model) = (Arc::downgrade(&started.session), started.model.clone());
            tokio::spawn(async move {
                let look = move || store.unfinished_elsewhere(&Homes::of_this_person(), &cwd);
                let (from, summary) = spawn_blocking(look).await.ok()??;
                let card = card(&from, &summary, &session, &client, model).await;
                Some(Offered { from, card, ready: None })
            })
        });
        Self { args: args.clone(), store, looking, offered: None }
    }

    /// The card, once. Never returns when there is nothing to offer. Can be dropped and called
    /// again without losing it.
    pub async fn found(&mut self) -> Event {
        while let Some(looking) = &mut self.looking {
            let found = looking.await.ok().flatten();
            self.looking = None;
            if let Some(offered) = found {
                let card = offered.card.clone();
                self.offered = Some(offered);
                return event(EventBody::TakeoverFound { takeover: card });
            }
        }
        std::future::pending().await
    }

    /// The person began something else.
    pub fn too_late(&mut self) {
        tokio::spawn(self.withdraw());
    }

    /// Takes the offer back. What was only made for it is gone when this has ended.
    pub fn withdraw(&mut self) -> impl Future<Output = ()> + Send + 'static {
        if let Some(looking) = self.looking.take() {
            looking.abort();
        }
        let ready = self.offered.take().and_then(|offered| offered.ready);
        async move {
            if let Some(ready) = ready {
                end(ready.started, ready.is_new).await;
            }
        }
    }

    /// The person starts fresh, and isn't asked about this session again.
    pub fn decline(&mut self, id: &str, inbox: &Inbox) {
        if let Some(offered) = self.offered.as_ref().filter(|offered| offered.card.id == id)
            && let Some(store) = &self.store
            && let Err(error) = store.decline(&offered.from)
        {
            say(inbox, format!("Couldn't save your answer: {error}. Blink Code will ask again."));
        }
        self.too_late();
    }

    /// Shows the first request, word for word.
    pub async fn show(&mut self, id: &str, inbox: &Inbox) {
        let request = match self.make_ready(id).await {
            Ok(Some(offered)) => match &offered.ready {
                Some(ready) => ready.started.session.would_send(words(&offered.from)).await,
                None => None,
            }
            .map(|request| (request, offered.card.host.clone())),
            Ok(None) => return,
            Err(problem) => return say(inbox, problem),
        };
        let Some((request, host)) = request else {
            return say(inbox, "What would be sent can't be shown now, so nothing is sent.".into());
        };
        let shown = TakeoverText {
            id: id.to_owned(),
            host,
            model: request.model.clone(),
            tokens: estimate_request(&request),
            text: in_words(&request),
        };
        inbox.send(event(EventBody::TakeoverShown { shown }));
    }

    /// Our session with everything the other agent did, and the prompt that goes on.
    pub async fn go_on(&mut self, id: &str, inbox: &Inbox) -> Option<(Started, Command)> {
        match self.make_ready(id).await {
            Ok(Some(_)) => {}
            Ok(None) => return None,
            Err(problem) => {
                say(inbox, problem);
                return None;
            }
        }
        let offered = self.offered.take()?;
        let ready = offered.ready?;
        if let Some(store) = &self.store
            && let Err(error) = store.taken_over(&offered.from)
        {
            say(inbox, format!("Couldn't save the takeover: {error}"));
        }
        Some((ready.started, Command::Prompt { parts: words(&offered.from) }))
    }

    async fn make_ready(&mut self, id: &str) -> Result<Option<&Offered>, String> {
        let Some(offered) = self.offered.as_mut().filter(|offered| offered.card.id == id) else {
            return Ok(None);
        };
        if offered.ready.is_none() {
            let store = self.store.clone().ok_or("The session folder can't be opened.")?;
            let again = store.clone();
            let from = offered.from.clone();
            let failed = |error: &dyn std::fmt::Display| {
                format!("This session of {} can't be taken over: {error}", from.agent)
            };
            let source = from.clone();
            let (session, is_new) = spawn_blocking(move || bring_in(&store, &source))
                .await
                .map_err(|error| failed(&error))?
                .map_err(|error| failed(&error))?;
            let args = RunArgs {
                resume: Some(session.to_string()),
                prompt: None,
                name: None,
                session_id: None,
                continue_last: false,
                fork_session: false,
                ..self.args.clone()
            };
            let goes_on = GoesOn { as_left: true, ..GoesOn::default() };
            // What the start has to say about the model stands on the screen of the session before.
            let started = match start(&args, false, goes_on).await {
                Ok(started) => started,
                Err(failure) => {
                    // Else it would stay, and pass for one of the person's own the next time.
                    if is_new {
                        spawn_blocking(move || again.erase(&session)).await.ok();
                    }
                    return Err(failed(&failure.message));
                }
            };
            offered.ready = Some(Ready { started, is_new });
        }
        Ok(self.offered.as_ref())
    }
}

/// Lets a session that nobody needs any more end. With `leaves_nothing` its files go at once, before
/// anything here can be cut short. Others can hold it for longer than this lasts.
pub async fn end(started: Started, leaves_nothing: bool) {
    let Started { session, background, writer, .. } = started;
    if leaves_nothing {
        // It fails only when the disk refuses, and then the list shows the session and can delete it.
        spawn_blocking(move || writer.discard()).await.ok();
    }
    session.send(Command::Shutdown).await;
    let ended = async { while session.next_event().await.is_some() {} };
    tokio::time::timeout(END, ended).await.ok();
    background.over().await;
}

/// A session of ours from the other agent's file, and whether it is new.
fn bring_in(store: &Store, from: &ForeignSession) -> Result<(SessionId, bool), StoreError> {
    let new = NewSession { cwd: from.cwd.clone().unwrap_or_default(), id: None, title: None };
    let (writer, report) = store.import(from, new, &hide_secrets)?;
    writer.sync()?;
    Ok((writer.id().clone(), !report.known_already))
}

/// What the person says with the yes. It stands in the conversation like any other prompt.
fn words(from: &ForeignSession) -> Vec<Part> {
    let text = format!(
        "Go on with this task where {} stopped. The files may have changed since, so look at them first. \
         Then finish it, and check that it works.",
        from.agent
    );
    vec![Part::Text { text }]
}

async fn card(
    from: &ForeignSession,
    summary: &ForeignSummary,
    session: &Weak<Session>,
    client: &Client,
    model: String,
) -> report::Takeover {
    // Our own instructions and tools are read as well.
    let ours = match session.upgrade() {
        Some(session) => {
            session.would_send(words(from)).await.map_or(0, |request| estimate_request(&request))
        }
        None => 0,
    };
    let tokens = summary.tokens + ours;
    if client.model(&model).prices.is_none() {
        tokio::time::timeout(PRICE, client.refresh_models()).await.ok();
    }
    let usage = Usage { input: tokens, ..Usage::default() };
    let cost = client.model(&model).prices.as_ref().map(|prices| prices.cost(&usage));
    let mut card = summary.takeover(from, model, host_of(client), cost);
    card.tokens = tokens;
    card.task = hide_secrets(&card.task);
    card.last_failure = card.last_failure.map(|text| hide_secrets(&text));
    card.stopped_because = card.stopped_because.map(|text| hide_secrets(&text));
    card
}

fn host_of(client: &Client) -> String {
    let address = &client.endpoint().base_url;
    let rest = address.split_once("://").map_or(address.as_str(), |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    host.rsplit_once('@').map_or(host, |(_, host)| host).to_owned()
}

fn event(body: EventBody) -> Event {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let at = u64::try_from(now.as_millis()).unwrap_or_default();
    Event { seq: 0, at, agent_id: None, body }
}

fn say(inbox: &Inbox, text: String) {
    inbox.send(event(EventBody::Notice { text }));
}

/// A request as a person can read it, with what is theirs first. Nothing is left out and nothing
/// is shortened, except that a picture is named and not printed.
fn in_words(request: &ModelRequest) -> String {
    let mut out = String::from("== The conversation\n");
    for message in &request.messages {
        message_in_words(message, &mut out);
    }
    write!(out, "\n== Our own instructions\n\n{}\n", request.system).ok();
    write!(out, "\n== {} tools the model can ask for\n", request.tools.len()).ok();
    for tool in &request.tools {
        write!(out, "\n{}: {}\n{}\n", tool.name, tool.description, tool.input_schema).ok();
    }
    out
}

fn message_in_words(message: &Message, out: &mut String) {
    let who = match message.role {
        Role::User => "You",
        Role::Assistant => "Model",
        Role::Tool => "Tool",
        Role::System => "Program",
    };
    write!(out, "\n-- {who}\n").ok();
    for part in &message.parts {
        match part {
            Part::Text { text } => writeln!(out, "{text}"),
            Part::Reasoning { text, .. } => writeln!(out, "(thinking) {text}"),
            Part::Image { media_type, data } => {
                writeln!(out, "[picture, {media_type}, {} bytes]", data.len() / 4 * 3)
            }
            Part::ToolCall(call) => writeln!(out, "{} {}", call.name, call.arguments),
            Part::LateTools { tools, .. } => {
                for tool in tools {
                    writeln!(out, "(loaded) {}: {}\n{}", tool.name, tool.description, tool.input_schema).ok();
                }
                Ok(())
            }
            Part::ToolResult(result) => {
                for content in &result.content {
                    match content {
                        ToolContent::Text { text } => writeln!(out, "{text}"),
                        ToolContent::Image { media_type, data } => {
                            writeln!(out, "[picture, {media_type}, {} bytes]", data.len() / 4 * 3)
                        }
                    }
                    .ok();
                }
                Ok(())
            }
        }
        .ok();
    }
}
