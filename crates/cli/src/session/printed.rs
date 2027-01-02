//! Programs of the settings that print a key or headers. Like every program of the settings, one
//! starts only after a look at the files it runs.

use std::{
    process::Stdio,
    sync::{Arc, OnceLock, Weak},
};

use blinkcode_account::SECRET_VARIABLES;
use blinkcode_api::{Start as _, output_of, shell_line};
use blinkcode_config::{Config, Program, Refusal, Start};
use blinkcode_models::Prints;
use tokio::process::Command;

use super::Live;

/// The settings of a session that only begins: a key may be needed before there is one.
#[derive(Clone, Default)]
pub struct Later(Arc<OnceLock<Weak<Live>>>);

impl Later {
    pub fn is(&self, live: &Arc<Live>) {
        // The first one stays, and there is no second.
        self.0.set(Arc::downgrade(live)).ok();
    }

    /// With every yes that was given meanwhile.
    pub fn now(&self) -> Option<Arc<Config>> {
        Some(self.0.get()?.upgrade()?.now())
    }
}

/// Runs those of this provider. Until the session has settings of its own these count.
pub fn by(config: &Config, provider: &str, later: &Later) -> Prints {
    let (config, provider, later) = (Arc::new(config.clone()), provider.to_owned(), later.clone());
    Arc::new(move |what, line| {
        let setting = if what == "key" { "apiKeyHelper" } else { "headersHelper" };
        let config = later.now().unwrap_or_else(|| Arc::clone(&config));
        let name = format!("providers.{provider}.{setting}");
        Box::pin(async move { print(&config, &name, &line).await })
    })
}

pub async fn print(config: &Config, name: &str, line: &str) -> Result<String, String> {
    let start = Start::Line { name, line };
    let cleared = config.clear_to_start(start, &config.project().root).map_err(told)?;
    cleared.start(run).await.map_err(|error| error.to_string())
}

/// The refusal names the command, which can hold a secret, and these words end up in logs.
fn told(refusal: Refusal) -> String {
    let Refusal::Held(held) = refusal else { return refusal.to_string() };
    let files: Vec<_> = held.files.iter().map(|file| file.path.display().to_string()).collect();
    format!(
        "these files are new or changed and need your approval: {}. Approve them with `blinkcode trust`, or name a \
         script outside the project by its full path",
        files.join(", ")
    )
}

async fn run(program: Program) -> Result<String, String> {
    let mut command = Command::from(shell_line(&program.command));
    command.current_dir(&program.folder);
    // It is there to give a key, not to get one.
    for name in SECRET_VARIABLES {
        command.env_remove(name);
    }
    printed(command).await
}

async fn printed(mut command: Command) -> Result<String, String> {
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    #[cfg(unix)]
    command.process_group(0);
    let child = command.start().map_err(|error| error.to_string())?;
    let mut all = Group(child.id());
    let output = output_of(child, usize::MAX).await.map_err(|error| error.to_string())?;
    // What it leaves running on purpose, such as an agent that holds the sign-in, stays.
    all.0 = None;
    if !output.status.success() {
        return Err(format!("the command exited with {}", output.status));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The command and all that it started. They end when nobody waits for the key any more.
struct Group(Option<u32>);

impl Drop for Group {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(group) =
            self.0.and_then(|id| i32::try_from(id).ok()).and_then(rustix::process::Pid::from_raw)
        {
            // It fails when nothing is left, which is what we want.
            rustix::process::kill_process_group(group, rustix::process::Signal::KILL).ok();
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::time::Duration;

    use super::*;

    /// A sign-in that nobody waits for any more doesn't go on behind the back of the person.
    #[tokio::test]
    async fn whatever_the_command_started_ends_with_it() {
        let folder = tempfile::tempdir().unwrap();
        let mut command = Command::from(shell_line("sleep 600 & echo $! > child; wait"));
        command.current_dir(folder.path());
        let child = folder.path().join("child");
        let has_begun = async {
            while !std::fs::read_to_string(&child).is_ok_and(|text| text.ends_with('\n')) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::select! {
            printed = printed(command) => panic!("{printed:?}"),
            () = has_begun => {}
        }
        let id = std::fs::read_to_string(&child).unwrap();
        let lives =
            || std::process::Command::new("kill").args(["-0", id.trim()]).output().unwrap().status.success();
        let gone = async {
            while lives() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(60), gone).await.expect("it ends with the command");
    }
}
