//! `blinkcode app-server`: sessions as JSON messages. [`blinkcode_protocol::host`] has the messages.

use std::time::Duration;

use blinkcode_protocol::{HOST_VERSION, HostCommand, HostEvent};
use tokio::sync::mpsc;

use crate::{
    exit::Exit,
    host::{Host, refused},
    out,
    session::Failure,
    streams::{Printer, Signals, read_lines},
};

/// Events of all sessions that wait to be written.
const WAITING: usize = 64;
/// How long the last events may take to be written.
const LAST_WORDS: Duration = Duration::from_secs(2);

pub fn run() -> Exit {
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            out::error(&format!("Blink Code couldn't start its worker threads: {error}"));
            return Exit::Failed;
        }
    };
    let exit = runtime.block_on(serve());
    // Reading standard input can't be stopped, and must not hold up the end.
    runtime.shutdown_background();
    exit
}

async fn serve() -> Exit {
    let mut signals = Signals::listen();
    let mut lines = read_lines();
    let (events, mut said) = mpsc::channel(WAITING);
    let mut printer = Printer::start();
    // It writes until the last session is over, or until nobody reads.
    let writing = tokio::spawn(async move {
        loop {
            tokio::select! {
                biased;
                () = printer.reader_gone() => return false,
                event = said.recv() => match event {
                    Some(event) => printer.line(line(&event)).await,
                    None => return printer.close().await,
                },
            }
        }
    });
    let mut host = Host::new(events.clone());
    let exit = tokio::select! {
        biased;
        exit = signals.after(0) => exit,
        // The client reads no more, so it is gone.
        () = events.closed() => Exit::ReaderGone,
        exit = listen(&mut host, &mut lines, &events) => exit,
    };
    drop(events);
    host.end().await;
    // A client that went away without closing its end of the pipe reads nothing more.
    let written = tokio::time::timeout(LAST_WORDS, writing).await;
    let written = matches!(written, Ok(Ok(true)));
    if exit == Exit::Done && !written { Exit::ReaderGone } else { exit }
}

/// Follows the client until it has nothing more to say.
async fn listen(
    host: &mut Host,
    lines: &mut mpsc::Receiver<String>,
    events: &mpsc::Sender<HostEvent>,
) -> Exit {
    let say = async |event| drop(events.send(event).await);
    let Some(first) = lines.recv().await else { return Exit::Done };
    match greet(&first) {
        Ok(hello) => say(hello).await,
        Err(failure) => {
            say(refused(None, &failure)).await;
            return failure.exit;
        }
    }
    while let Some(line) = lines.recv().await {
        let (session, done) = follow(host, &line);
        if let Err(failure) = done {
            say(refused(session, &failure)).await;
        }
    }
    Exit::Done
}

fn greet(line: &str) -> Result<HostEvent, Failure> {
    let Ok(HostCommand::Hello { version, .. }) = serde_json::from_str(line) else {
        let hello = format!(r#"{{"type":"hello","version":{HOST_VERSION}}}"#);
        return Err(Failure::usage(format!("The first message must be {hello}")));
    };
    if version != HOST_VERSION {
        return Err(Failure::usage(format!(
            "This version of Blink Code speaks version {HOST_VERSION} of these messages, not {version}."
        )));
    }
    Ok(HostEvent::Hello { version: HOST_VERSION, program: env!("CARGO_PKG_VERSION").into() })
}

/// Which session a line is about, and whether it could be followed.
fn follow(host: &mut Host, line: &str) -> (Option<String>, Result<(), Failure>) {
    match serde_json::from_str(line) {
        Err(error) => (None, Err(Failure::usage(format!("This message can't be read: {error}")))),
        Ok(HostCommand::Hello { .. }) => (None, Err(Failure::usage("`hello` comes once, at the start."))),
        Ok(HostCommand::Open(open)) => (Some(open.session.clone()), host.open(open)),
        Ok(HostCommand::Send { session, command }) => {
            let done = host.send(&session, command);
            (Some(session), done)
        }
        Ok(HostCommand::Close { session }) => {
            let done = host.close(&session);
            (Some(session), done)
        }
    }
}

fn line(event: &HostEvent) -> String {
    // These types have no map with keys that aren't words, which is all that could fail.
    serde_json::to_string(event).unwrap_or_default()
}
