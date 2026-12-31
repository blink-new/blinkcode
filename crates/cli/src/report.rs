//! `blinkcode report`: what a bug report needs. The person reads all of it, and nothing leaves
//! this computer before they say yes.

use std::{
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
};

use blinkcode_account::{Environment, open_browser};
use blinkcode_config::Paths;
use blinkcode_protocol::{EventBody, Masker};
use blinkcode_store::{EventKind, Store};
use url::Url;

use crate::{account::Failure, doctor, exit::Exit, out};

const PAGE: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/issues/new");
/// Longer addresses are refused by some browsers.
const LONGEST: usize = 6_000;
const ERRORS: usize = 5;

#[derive(clap::Args)]
pub struct Arguments {
    /// Write it to this file instead, and ask nothing
    #[arg(long, value_name = "FILE")]
    save: Option<PathBuf>,
}

pub fn run(arguments: &Arguments) -> Exit {
    report(arguments).unwrap_or_else(|failure| {
        out::error(&failure.words);
        failure.exit
    })
}

fn report(arguments: &Arguments) -> Result<Exit, Failure> {
    let text = without_private(&write());
    if let Some(file) = &arguments.save {
        std::fs::File::options().write(true).create_new(true).open(file)?.write_all(text.as_bytes())?;
        out::line(&format!("Saved to {}. Nothing was sent.", file.display()));
        return Ok(Exit::Done);
    }
    out::line(&text);
    if !io::stdin().is_terminal() {
        out::note("Nothing was sent. `--save <file>` writes it to a file.");
        return Ok(Exit::Done);
    }
    out::note("This is all of it. You can still change it on the page, and it is public once you send it.");
    if !out::ask("Open the page with this filled in? [y/N] ")? {
        out::note("Nothing was sent.");
        return Ok(Exit::Done);
    }
    let page = page(&text)?;
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let is_open = runtime.block_on(async { open_browser(&page, &Environment::of_this_process()) });
    out::line(&if is_open {
        "The page should open now.".into()
    } else {
        format!("Open this address: {page}")
    });
    Ok(Exit::Done)
}

fn write() -> String {
    let variable = |name: &str| std::env::var(name).ok().filter(|value| !value.trim().is_empty());
    let terminal = variable("TERM_PROGRAM").or_else(|| variable("TERM")).unwrap_or_else(|| "none".into());
    let mut text = format!(
        "Version: {}\nSystem: {} {}\nTerminal: {terminal}\n\nChecks:\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
    );
    doctor::here().iter().for_each(|line| text.push_str(&format!("- {}\n", line.replace('\n', " "))));
    let errors = last_errors().unwrap_or_default();
    if !errors.is_empty() {
        text.push_str("\nThe last errors in this folder:\n");
        errors.iter().for_each(|error| text.push_str(&format!("- {}\n", error.replace('\n', " "))));
    }
    text
}

/// Of the session that was used last here. Its prompts and answers are left out.
fn last_errors() -> Option<Vec<String>> {
    let store = Store::open(Paths::from_env().ok()?.data).ok()?;
    let project = store.project(&std::env::current_dir().ok()?).ok()?;
    let reader = store.read(&store.latest(&project.id).ok()??.id).ok()?;
    let mut errors = Vec::new();
    for at in (0..reader.len()).rev().filter(|at| reader.kind(*at) == Some(EventKind::Other)) {
        for record in reader.records(at..at + 1).ok()? {
            if let Some(EventBody::Error { kind, message, .. }) = record.known() {
                errors.push(format!("{kind:?}: {message}"));
            }
        }
        if errors.len() == ERRORS {
            break;
        }
    }
    errors.reverse();
    Some(errors)
}

/// No key, and `~` in place of the home folder, whose name is often that of the person.
fn without_private(text: &str) -> String {
    let mut text = Masker::default().mask(text).into_owned();
    if let Some(home) = std::env::home_dir().filter(|home| home.parent().is_some()) {
        let real = home.canonicalize().unwrap_or_else(|_| home.clone());
        for name in [real, home].iter().map(|home: &PathBuf| shown(home)) {
            text = text.replace(&name, "~");
        }
    }
    text
}

fn shown(path: &Path) -> String {
    path.display().to_string()
}

fn page(text: &str) -> Result<Url, Failure> {
    let mut page = Url::parse(PAGE)
        .map_err(|error| Failure::new(format!("The address of the page is wrong: {error}"), Exit::Failed))?;
    let end = text.char_indices().map(|(at, _)| at).find(|at| *at >= LONGEST).unwrap_or(text.len());
    page.query_pairs_mut()
        .append_pair("template", "bug.yml")
        .append_pair("version", env!("CARGO_PKG_VERSION"))
        .append_pair(
            "what",
            &format!("(What happened, and what did you expect?)\n\n```\n{}\n```", &text[..end]),
        );
    Ok(page)
}
