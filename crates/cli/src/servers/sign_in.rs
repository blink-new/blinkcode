//! `blinkcode mcp login`

use std::{
    io::{self, IsTerminal},
    sync::Arc,
    time::Duration,
};

use blinkcode_account::{Environment, Place, open_browser};
use blinkcode_mcp::{Error, Kept, SignIn};
use tokio::io::{AsyncBufReadExt, BufReader};

use super::{ServerFiles, start};
use crate::{
    exit::Exit,
    out,
    secret_field::{Input, SecretField},
};

/// Longer than any server may take to start.
const PATIENCE: Duration = Duration::from_secs(60);

pub async fn run(files: &Arc<ServerFiles>, name: &str, no_browser: bool) -> Result<Exit, Error> {
    let servers = start(&files.only(name)?);
    // The server says best itself where to sign in, so it is asked first.
    servers.mcp.settled(PATIENCE).await;
    let sign_in = servers.sign_in(name).await?;
    out::note(&format!("Open this address to sign in to {name}:\n\n{}\n", sign_in.url()));
    let environment = Environment::of_this_process();
    let opened = !no_browser
        && Place::detect(&environment) == Place::Here
        && sign_in.url().parse().is_ok_and(|address| open_browser(&address, &environment));
    let words = if opened {
        "Your browser should open now."
    } else {
        "If the browser is on another computer, its last page will not load. That is fine: copy the address \
         of that page and paste it here."
    };
    let kept = if io::stdin().is_terminal() && io::stderr().is_terminal() {
        in_terminal(&sign_in, words).await?
    } else {
        out::note(words);
        Some(from_pipe(&sign_in).await?)
    };
    servers.mcp.shutdown().await;
    let Some(kept) = kept else {
        out::error("Cancelled. Nothing was changed.");
        return Ok(Exit::Interrupted);
    };
    out::line(&format!("Signed in to {name}."));
    if let Kept::File(file) = kept {
        out::note(&format!(
            "This computer has no keychain, so the sign-in is kept in {}, which only you can read.",
            file.display()
        ));
    }
    Ok(Exit::Done)
}

/// `None` when the person cancelled.
async fn in_terminal(sign_in: &SignIn, words: &str) -> Result<Option<Kept>, Error> {
    let mut field = SecretField::open(words).map_err(|error| Error::Invalid(error.to_string()))?;
    let finish = sign_in.finish();
    tokio::pin!(finish);
    loop {
        tokio::select! {
            done = &mut finish => return done.map(Some),
            input = field.next() => match input {
                Input::Text(text) => {
                    if let Err(problem) = sign_in.paste(&text) {
                        field.say(&problem.to_string());
                    }
                }
                Input::Cancel => return Ok(None),
            },
        }
    }
}

/// A script, or an editor that runs us, writes the address as a line.
async fn from_pipe(sign_in: &SignIn) -> Result<Kept, Error> {
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let finish = sign_in.finish();
    tokio::pin!(finish);
    let mut open = true;
    loop {
        tokio::select! {
            done = &mut finish => return done,
            line = lines.next_line(), if open => match line {
                Ok(Some(line)) if line.trim().is_empty() => {}
                Ok(Some(line)) => {
                    if let Err(problem) = sign_in.paste(&line) {
                        out::error(&problem.to_string());
                    }
                }
                // Nothing more will come, and the browser can still come back.
                _ => open = false,
            },
        }
    }
}
