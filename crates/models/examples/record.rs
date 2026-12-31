//! Records how real models answer in each of the three forms, for the tests.
//!
//! It costs money: six short calls and never more. The key is read from standard input. Ids, the
//! state of the account and everything else that isn't the answer are taken out before a file is
//! written; what can't be judged is not written at all.
//!
//! ```sh
//! cargo run -p blinkcode-models --example record < key-file
//! ```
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
    let mut key = String::new();
    if io::stdin().read_to_string(&mut key).is_err() || key.trim().is_empty() {
        say("Give the key on standard input.");
        return ExitCode::FAILURE;
    }
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/recorded/forms");
    match support::recorder::record(&Endpoint::blink().base_url, key.trim(), &folder, &say).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            say(&format!("It stopped: {why}."));
            ExitCode::FAILURE
        }
    }
}
