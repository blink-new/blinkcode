//! `cargo run -p xtask -- ledger`: is every feature and edge case in the list, and which ones
//! does a test prove?

mod found;
mod ids;
mod report;
mod rules;
mod tables;

use std::{
    env,
    io::{self, Write},
    path::Path,
    process::ExitCode,
};

const USAGE: &str = "usage: cargo run -p xtask -- ledger [--all]\n\n  \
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
    let all = match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["ledger"] => false,
        ["ledger", "--all"] => true,
        _ => anyhow::bail!(USAGE),
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap_or(Path::new("."));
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
