//! Standard input and output line by line, and the signals that end a run.

use std::{
    io::{BufRead, Write},
    thread,
};

use tokio::sync::{mpsc, watch};

use crate::exit::Exit;

/// The lines of standard input, without empty ones, until it ends.
pub fn read_lines() -> mpsc::Receiver<String> {
    let (lines, received) = mpsc::channel(16);
    thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { return };
            if !line.trim().is_empty() && lines.blocking_send(line).is_err() {
                return;
            }
        }
    });
    received
}

/// Writes lines on a thread of its own, so that a slow reader never blocks a signal.
pub struct Printer {
    lines: Option<mpsc::Sender<String>>,
    gone: mpsc::Receiver<()>,
    thread: Option<thread::JoinHandle<bool>>,
}

impl Printer {
    pub fn start() -> Self {
        let (lines, mut received) = mpsc::channel::<String>(64);
        let (tell, gone) = mpsc::channel(1);
        let thread = thread::spawn(move || {
            let mut out = std::io::stdout().lock();
            while let Some(mut line) = received.blocking_recv() {
                line.push('\n');
                if out.write_all(line.as_bytes()).and_then(|()| out.flush()).is_err() {
                    tell.try_send(()).ok();
                    return false;
                }
            }
            // Kept until here, so that a normal end is not taken for a reader that left.
            drop(tell);
            true
        });
        Self { lines: Some(lines), gone, thread: Some(thread) }
    }

    pub async fn line(&mut self, line: String) {
        if let Some(lines) = &self.lines {
            // It fails only when the reader is gone, which `reader_gone` reports.
            lines.send(line).await.ok();
        }
    }

    pub async fn reader_gone(&mut self) {
        if self.gone.recv().await.is_none() {
            std::future::pending::<()>().await;
        }
    }

    /// Waits until everything is written. False when the reader went away before that.
    pub async fn close(mut self) -> bool {
        self.lines = None;
        let Some(thread) = self.thread.take() else { return false };
        tokio::task::spawn_blocking(move || thread.join().unwrap_or(false)).await.unwrap_or(false)
    }
}

/// The signals that ended the run so far. Listening from the start means none is missed.
#[derive(Clone)]
pub struct Signals(watch::Receiver<Vec<Exit>>);

impl Signals {
    pub fn listen() -> Self {
        let (tell, told) = watch::channel(Vec::new());
        tokio::spawn(async move {
            #[cfg(unix)]
            let mut terminate =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();
            #[cfg(not(unix))]
            let mut terminate = None::<Never>;
            while let Some(exit) = next_signal(&mut terminate).await {
                tell.send_modify(|seen| seen.push(exit));
            }
        });
        Self(told)
    }

    /// The signal that came after `count` others.
    pub async fn after(&mut self, count: usize) -> Exit {
        match self.0.wait_for(|seen| seen.len() > count).await {
            Ok(seen) => seen[count],
            Err(_) => std::future::pending().await,
        }
    }
}

#[cfg(unix)]
async fn next_signal(terminate: &mut Option<tokio::signal::unix::Signal>) -> Option<Exit> {
    let terminated = async {
        match terminate {
            Some(signal) => signal.recv().await,
            None => std::future::pending().await,
        }
    };
    tokio::select! {
        interrupted = tokio::signal::ctrl_c() => interrupted.ok().map(|()| Exit::Interrupted),
        _ = terminated => Some(Exit::Terminated),
    }
}

#[cfg(not(unix))]
enum Never {}

#[cfg(not(unix))]
async fn next_signal(_: &mut Option<Never>) -> Option<Exit> {
    tokio::signal::ctrl_c().await.ok().map(|()| Exit::Interrupted)
}

/// Writes each thing that comes as a line, until nothing comes any more or nobody reads. False when
/// the reader went away; then the sender sees that nobody takes anything.
pub fn write_lines<T: Send + 'static>(
    mut things: mpsc::Receiver<T>,
    line: impl Fn(&T) -> String + Send + 'static,
) -> tokio::task::JoinHandle<bool> {
    let mut printer = Printer::start();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                biased;
                () = printer.reader_gone() => return false,
                thing = things.recv() => match thing {
                    Some(thing) => printer.line(line(&thing)).await,
                    None => return printer.close().await,
                },
            }
        }
    })
}
