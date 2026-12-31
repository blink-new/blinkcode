//! `blinkcode mcp import`

use std::io::{self, BufRead, IsTerminal, Write};

use blinkcode_config::hide_secrets;
use blinkcode_mcp::{Found, Imported, Places, find_foreign};

use super::ServerFiles;
use crate::{account::Failure, exit::Exit, out};

pub fn run(files: &ServerFiles, names: &[String], yes: bool) -> Result<Exit, Failure> {
    let project = files.read().config.project().root.clone();
    let home = std::env::home_dir().ok_or_else(|| Failure::new("No home folder was found.", Exit::Failed))?;
    let places = Places::new(&home, Some(project), |name| std::env::var(name).ok());
    let mut found = find_foreign(&places);
    if let Some(name) = names.iter().find(|name| !found.iter().any(|found| found.name == **name)) {
        return Err(Failure::new(format!("No other tool has a server named {name:?}."), Exit::Usage));
    }
    found.retain(|found| names.is_empty() || names.contains(&found.name));
    if found.is_empty() {
        out::line("No other tool on this computer has MCP servers.");
        return Ok(Exit::Done);
    }
    for server in &found {
        let what = server
            .problem
            .clone()
            .map_or_else(|| hide_secrets(&server.target), |problem| format!("can't import: {problem}"));
        out::line(&format!("{} ({}): {what}", server.name, server.tool));
    }
    let good = found.iter().filter(|server| server.problem.is_none()).count();
    if good == 0 || !(yes || agreed(good)?) {
        out::line("Nothing was changed.");
        return Ok(Exit::Done);
    }
    let results = blinkcode_mcp::import(files, &found);
    for (server, result) in found.iter().zip(&results).filter(|(server, _)| server.problem.is_none()) {
        out::line(&said(server, result));
    }
    Ok(Exit::Done)
}

fn said(server: &Found, result: &Imported) -> String {
    match result {
        Imported::Added { file } => format!("Added {} to {}.", server.name, file.display()),
        Imported::AlreadyThere => format!("{} is already configured", server.name),
        Imported::Skipped { reason } => format!("Skipped {}: {reason}", server.name),
    }
}

fn agreed(count: usize) -> Result<bool, Failure> {
    if !io::stdin().is_terminal() {
        return Err(Failure::new(
            "Import requires confirmation. Use --yes to import without asking.",
            Exit::Usage,
        ));
    }
    let what = if count == 1 { "it".to_owned() } else { format!("these {count}") };
    write!(io::stderr(), "Import {what}? MCP servers run programs on this computer. [y/N] ")?;
    let mut answer = String::new();
    io::stdin().lock().read_line(&mut answer)?;
    Ok(matches!(answer.trim().to_lowercase().as_str(), "y" | "yes"))
}
