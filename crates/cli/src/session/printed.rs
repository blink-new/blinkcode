//! Programs of the settings that print a key or headers. Like every program of the settings, one
//! starts only after a look at the files it runs.

use std::{process::Stdio, sync::Arc};

use blinkcode_account::SECRET_VARIABLES;
use blinkcode_api::shell_line;
use blinkcode_config::{Config, Program, Refusal, Start};
use blinkcode_models::Prints;
use tokio::process::Command;

/// Runs those of this provider.
pub fn by(config: &Config, provider: &str) -> Prints {
    let (config, provider) = (Arc::new(config.clone()), provider.to_owned());
    Arc::new(move |what, line| {
        let setting = if what == "key" { "apiKeyHelper" } else { "headersHelper" };
        let (config, name) = (Arc::clone(&config), format!("providers.{provider}.{setting}"));
        Box::pin(async move { print(&config, &name, &line).await })
    })
}

async fn print(config: &Config, name: &str, line: &str) -> Result<String, String> {
    let start = Start::Line { name, line };
    let cleared = config.clear_to_start(start, &config.project().root).map_err(told)?;
    cleared.start(run).await.map_err(|error| error.to_string())
}

/// The refusal names the command, which can hold a secret, and these words end up in logs.
fn told(refusal: Refusal) -> String {
    let Refusal::Held(held) = refusal else { return refusal.to_string() };
    let files: Vec<_> = held.files.iter().map(|file| file.path.display().to_string()).collect();
    format!("these files are new or changed and need your approval: {}", files.join(", "))
}

async fn run(program: Program) -> Result<String, String> {
    let mut command = Command::from(shell_line(&program.command));
    command.current_dir(&program.folder).stdin(Stdio::null()).kill_on_drop(true);
    // It is there to give a key, not to get one.
    for name in SECRET_VARIABLES {
        command.env_remove(name);
    }
    let output = command.output().await.map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(format!("the command exited with {}", output.status));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}
