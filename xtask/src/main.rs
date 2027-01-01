//! `cargo run -p xtask -- ledger`: is every feature and edge case in the list, and which ones
//! does a test prove? `cargo run -p xtask -- shaky <junit.xml>`: what passed only the second time?
//! `cargo run -p xtask -- changes`: can the lines for the changelog be released? `release` does it.
//! `cargo run -p xtask -- pull-request <base> <messages>`: does it bring something it may not?

mod changes;
mod found;
mod ids;
#[cfg(test)]
mod layers;
mod pull_request;
mod report;
mod rules;
mod shaky;
mod tables;

use anyhow::Context;
use std::{
    env,
    io::{self, Write},
    path::Path,
    process::ExitCode,
};

const USAGE: &str = "usage: cargo run -p xtask -- ledger [--all]\n       \
                     cargo run -p xtask -- shaky <junit.xml>\n       \
                     cargo run -p xtask -- changes\n       \
                     cargo run -p xtask -- release <version> <day>\n       \
                     cargo run -p xtask -- pull-request <base> <file with the messages>\n\n  \
                     --all  also print every row with its state and its tests";

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            // Nothing is left to tell when standard error is closed.
            let _ = writeln!(io::stderr(), "{error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> anyhow::Result<bool> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap_or(Path::new("."));
    let all = match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["ledger"] => false,
        ["ledger", "--all"] => true,
        ["shaky", file] => {
            let report = std::fs::read_to_string(file).with_context(|| format!("{file} can't be read"))?;
            io::stdout().write_all(shaky::shaky(&report).as_bytes())?;
            return Ok(true);
        }
        ["changes"] => return changes::read(root).map(|_| true),
        ["pull-request", base, messages] => {
            let messages =
                std::fs::read_to_string(messages).with_context(|| format!("{messages} can't be read"))?;
            let mistakes = pull_request::check(root, base, &messages)?;
            let mark = if env::var_os("GITHUB_ACTIONS").is_some() { "::error::" } else { "" };
            mistakes.iter().try_for_each(|mistake| writeln!(io::stderr(), "{mark}{mistake}"))?;
            return Ok(mistakes.is_empty());
        }
        ["release", version, day] => {
            changes::release(root, version, day)?;
            writeln!(io::stdout(), "Now read CHANGELOG.md, and run `cargo metadata` for Cargo.lock.")?;
            return Ok(true);
        }
        _ => anyhow::bail!(USAGE),
    };
    let ledger = tables::Ledger::read(root)?;
    let tests = found::tests(root)?;
    let mistakes = rules::check(&ledger, &tests);
    let proofs = rules::Proofs::new(&tests);
    let mut out = io::BufWriter::new(io::stdout().lock());
    out.write_all(report::report(&ledger, &tests, &proofs, all).as_bytes())?;
    out.flush()?;
    let annotate = env::var_os("GITHUB_ACTIONS").is_some();
    io::stderr().write_all(report::mistakes(&mistakes, annotate).as_bytes())?;
    Ok(mistakes.is_empty())
}
