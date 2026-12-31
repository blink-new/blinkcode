//! `blinkcode mcp import`

use std::io::{self, BufRead, IsTerminal, Write};

use blinkcode_mcp::{Elsewhere, Imported, Kept, Keys};

use super::ServerFiles;
use crate::{account::Failure, exit::Exit, out};

pub async fn run(files: &ServerFiles, keys: &Keys, names: &[String], yes: bool) -> Result<Exit, Failure> {
    let mut found = files.elsewhere();
    if let Some(name) = names.iter().find(|name| !found.iter().any(|found| found.server.name == **name)) {
        let is_here = !files.places(name).is_empty();
        let words = if is_here {
            format!("{name} is already configured")
        } else {
            format!("No other program has a server named {name:?}.")
        };
        return Err(Failure::new(words, Exit::Usage));
    }
    found.retain(|found| names.is_empty() || names.contains(&found.server.name));
    if found.is_empty() {
        out::line("Nothing to add: other programs have no MCP servers that aren't here already.");
        return Ok(Exit::Done);
    }
    let (good, bad): (Vec<_>, Vec<_>) = found.into_iter().partition(|found| found.server.problem.is_none());
    if !yes {
        good.iter().for_each(show);
    }
    for Elsewhere { server, .. } in &bad {
        let why = server.problem.as_deref().unwrap_or_default();
        out::line(&format!("{} ({}) can't be added: {why}", server.name, server.tool));
    }
    if good.is_empty() || !(yes || agreed(good.len())?) {
        out::line("Nothing was changed.");
        return Ok(Exit::Done);
    }
    let picked: Vec<_> = good.iter().map(|found| found.server.clone()).collect();
    let results = blinkcode_mcp::import(files, keys, &picked).await;
    let mut kept = None;
    // One line for each program, in the order in which they were found.
    let mut added: Vec<(&str, Vec<&str>)> = Vec::new();
    for (server, result) in picked.iter().zip(results) {
        match result {
            Imported::Added { kept: place, .. } => {
                kept = kept.or(place);
                match added.iter_mut().find(|(tool, _)| *tool == server.tool) {
                    Some((_, names)) => names.push(&server.name),
                    None => added.push((server.tool, vec![&server.name])),
                }
            }
            Imported::AlreadyThere => out::line(&format!("{} is already configured", server.name)),
            Imported::Skipped { reason } => out::line(&format!("Skipped {}: {reason}", server.name)),
        }
    }
    for (tool, names) in added {
        out::line(&format!("Added {} from {tool}: {}.", names.len(), names.join(", ")));
    }
    match kept {
        Some(Kept::Keychain) => out::line("Their keys are in the system keychain."),
        Some(Kept::File(file)) => {
            let folder = file.parent().unwrap_or(&file).display();
            out::line(&format!(
                "This computer has no keychain, so their keys are in {folder}, which only you can read."
            ));
        }
        None => {}
    }
    Ok(Exit::Done)
}

fn show(found: &Elsewhere) {
    out::line(&format!("{} ({}): {}", found.server.name, found.tools.join(", "), found.server.target));
    found.about.iter().for_each(|about| out::line(&format!("  {about}")));
}

fn agreed(count: usize) -> Result<bool, Failure> {
    if !io::stdin().is_terminal() {
        return Err(Failure::new(
            "Import requires confirmation. Use --yes to import without asking.",
            Exit::Usage,
        ));
    }
    let what = if count == 1 { "it".to_owned() } else { format!("these {count}") };
    write!(io::stderr(), "Add {what}? MCP servers run programs on this computer. [y/N] ")?;
    let mut answer = String::new();
    io::stdin().lock().read_line(&mut answer)?;
    Ok(matches!(answer.trim().to_lowercase().as_str(), "y" | "yes"))
}
