//! Records how real models answer in each of the three forms, for the tests.
//!
//! It costs money: six short calls and never more. The key is read from standard input. Ids, the
//! state of the account and everything else that isn't the answer are taken out before a file is
//! written; what can't be judged is not written at all.
//!
//! ```sh
//! cargo run -p blinkcode-models --example record < key-file          # through Blink
//! cargo run -p blinkcode-models --example record vercel < key-file   # with a key of the Vercel AI Gateway
//! ```
//!
//! An address after `vercel` stands in for the gateway's own, such as `http://127.0.0.1:8601/v1` of a program
//! that adds the key elsewhere. What is read from standard input is then the word that this program asks for.
//!
//! The files go to `crates/models/tests/recorded/forms/`.

#[path = "../tests/support/mod.rs"]
mod support;

use std::{
    io::{self, Read, Write},
    path::Path,
    process::ExitCode,
};

use blinkcode_models::Endpoint;

fn say(line: &str) {
    // Nobody is left to tell when this fails.
    writeln!(io::stdout(), "{line}").ok();
}

#[tokio::main]
async fn main() -> ExitCode {
    let given: Vec<String> = std::env::args().skip(1).collect();
    let gateway = match given.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] => Some(Endpoint::blink()),
        ["vercel"] => Endpoint::preset("vercel"),
        ["vercel", address] => Endpoint::preset("vercel").map(|preset| preset.moved_to(*address)),
        _ => None,
    };
    let Some(gateway) = gateway else {
        say("Say nothing for Blink, or `vercel` and perhaps another address for it.");
        return ExitCode::FAILURE;
    };
    let mut key = String::new();
    if io::stdin().read_to_string(&mut key).is_err() || key.trim().is_empty() {
        say("Give the key on standard input.");
        return ExitCode::FAILURE;
    }
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/recorded/forms");
    match support::recorder::record(&gateway, key.trim(), &folder, &say).await {
        Ok(()) => match support::recorder::check(&folder) {
            Ok(()) => ExitCode::SUCCESS,
            Err(why) => {
                say(&format!("All six were recorded, and the test would fail: {why}."));
                ExitCode::FAILURE
            }
        },
        Err(why) => {
            say(&format!("It stopped: {why}."));
            ExitCode::FAILURE
        }
    }
}
