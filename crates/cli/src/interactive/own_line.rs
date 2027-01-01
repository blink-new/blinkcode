//! The line of the person's own under the prompt: their command gets what is known about the
//! session as JSON on standard input, and what it prints is shown with its colors and links.

use std::{path::Path, process::Stdio, sync::Arc, time::Duration};

use blinkcode_account::SECRET_VARIABLES;
use blinkcode_api::shell_line;
use blinkcode_config::{Config, Program, Start};
use blinkcode_protocol::{Event, EventBody, PermissionMode};
use blinkcode_tui::{self as tui, Inbox};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    sync::{Notify, watch},
    time::{Instant, sleep, sleep_until, timeout},
};

use super::folder;
use crate::session::{ForStatusLine, Live, for_status_line};

/// Changes that come close together are one.
const SETTLED: Duration = Duration::from_millis(300);
/// A command that takes longer is ended, and the line stays as it was.
const LONGEST: Duration = Duration::from_secs(5);
/// Nobody can read more at the foot of a window.
const MOST: u64 = 16 * 1024;

/// What the command is told. The names are those that status line scripts already know.
#[derive(Debug, Clone, PartialEq)]
pub struct Facts {
    session_id: String,
    folder: String,
    project: String,
    model: String,
    effort: Option<String>,
    mode: PermissionMode,
    dollars: f64,
    /// Nobody knows what some call cost.
    has_unknown: bool,
    input: u64,
    output: u64,
    /// Tokens of the last call of the main agent, which is what the next one starts from.
    context: u64,
    window: u64,
    turns: u64,
    worked_ms: u64,
}

impl Facts {
    pub fn new(start: &Value, config: &Config) -> Self {
        let text = |name: &str| start[name].as_str().unwrap_or_default().to_owned();
        Self {
            session_id: text("session_id"),
            folder: text("cwd"),
            project: config.project().root.display().to_string(),
            model: text("model"),
            effort: start["effort"].as_str().map(str::to_owned),
            mode: serde_json::from_value(start["permission_mode"].clone()).unwrap_or_default(),
            dollars: 0.0,
            has_unknown: false,
            input: 0,
            output: 0,
            context: 0,
            window: 0,
            turns: 0,
            worked_ms: 0,
        }
    }

    pub fn turns(&self) -> u64 {
        self.turns
    }

    pub fn folder(&self) -> &str {
        &self.folder
    }

    /// Take in what happened. True when the command should hear of it.
    pub fn event(&mut self, event: &Event) -> bool {
        match &event.body {
            EventBody::ModelChanged { model } => {
                self.model.clone_from(model);
                // That of the new one comes right behind, if it has such a setting.
                self.effort = None;
            }
            EventBody::EffortChanged { effort } => {
                self.effort =
                    serde_json::to_value(effort).ok().and_then(|name| Some(name.as_str()?.to_owned()));
            }
            EventBody::PermissionModeChanged { mode } => self.mode = *mode,
            EventBody::UsageUpdated { usage, cost, context_window, purpose, .. } => {
                self.dollars += cost.as_ref().map_or(0.0, |cost| cost.usd);
                self.has_unknown |= cost.is_none();
                self.input += usage.input;
                self.output += usage.output;
                if event.agent_id.is_none() && purpose.is_none() {
                    (self.context, self.window) = (usage.input + usage.output, *context_window);
                }
            }
            EventBody::TurnFinished { duration_ms, .. } if event.agent_id.is_none() => {
                self.turns += 1;
                self.worked_ms += duration_ms;
            }
            _ => return false,
        }
        true
    }

    /// The ready parts, in the order of the settings. A name nobody knows is left out.
    fn parts(&self, names: &[String]) -> String {
        let part = |name: &String| {
            let used = (self.context * 100).checked_div(self.window).unwrap_or(0).min(100);
            Some(match name.as_str() {
                "folder" => self.folder.rsplit(['/', '\\']).next()?.to_owned(),
                "branch" => folder::branch(Path::new(&self.folder))?,
                "model" => self.model.rsplit('/').next()?.to_owned(),
                "effort" => format!("effort {}", self.effort.as_ref()?),
                "mode" => tui::mode_name(self.mode).to_owned(),
                "context" => format!("{used}% full"),
                "left" => format!("{}% left", 100 - used),
                "cost" => tui::dollars(self.dollars),
                "tokens" => format!("{} read, {} written", tui::count(self.input), tui::count(self.output)),
                "time" => tui::elapsed(self.worked_ms),
                "turns" => format!("{} {}", self.turns, if self.turns == 1 { "turn" } else { "turns" }),
                "session" => self.session_id.clone(),
                _ => return None,
            })
        };
        names.iter().filter_map(part).collect::<Vec<_>>().join("   ")
    }

    fn to_json(&self) -> Value {
        // Zero would say that it was free.
        let dollars = Some(self.dollars).filter(|usd| *usd > 0.0 || !self.has_unknown);
        let used = if self.window == 0 { 0.0 } else { self.context as f64 / self.window as f64 * 100.0 };
        json!({
            "hook_event_name": "Status",
            "session_id": self.session_id,
            "cwd": self.folder,
            "version": env!("CARGO_PKG_VERSION"),
            "model": {
                "id": self.model,
                "display_name": self.model.rsplit('/').next().unwrap_or(&self.model),
            },
            "effort": {"level": self.effort},
            "permission_mode": self.mode,
            "workspace": {
                "current_dir": self.folder,
                "project_dir": self.project,
                "branch": folder::branch(Path::new(&self.folder)),
            },
            "cost": {"total_cost_usd": dollars, "total_duration_ms": self.worked_ms},
            "context_window": {
                "total_input_tokens": self.input,
                "total_output_tokens": self.output,
                "context_window_size": self.window,
                "used_tokens": self.context,
                "used_percentage": (used * 10.0).round() / 10.0,
                "remaining_percentage": ((100.0 - used) * 10.0).round() / 10.0,
            },
            "turns": self.turns,
        })
    }
}

/// Shows what the settings want whenever the facts change, when `saved` rings, and as often as the
/// settings say, until the session is over.
pub async fn keep(live: Arc<Live>, saved: Arc<Notify>, mut facts: watch::Receiver<Facts>, inbox: Inbox) {
    let mut has_failed = false;
    let mut was_shown = false;
    loop {
        let config = live.now();
        let line = config.settings().status_line.clone().unwrap_or_default();
        let every = line.refresh_seconds.filter(|seconds| *seconds > 0).map(Duration::from_secs);
        let now = facts.borrow_and_update().clone();
        let text = if !line.command.trim().is_empty() {
            Some(run(&config, &line.command, &now).await)
        } else if line.parts.is_empty() {
            was_shown.then(|| Ok(String::new()))
        } else {
            Some(Ok(now.parts(&line.parts)))
        };
        was_shown = !line.command.trim().is_empty() || !line.parts.is_empty();
        match text {
            None => {}
            Some(Ok(text)) => {
                let margin = " ".repeat(line.padding.unwrap_or(0).min(40) as usize);
                let text: Vec<_> = text.trim_end().lines().map(|row| format!("{margin}{row}")).collect();
                inbox.status_line(text.join("\n"));
                has_failed = false;
            }
            // Once is enough: it would come again after every answer.
            Some(Err(why)) if !has_failed => {
                has_failed = true;
                inbox.say(format!("Your status line didn't run: {why}"));
            }
            Some(Err(_)) => {}
        }
        let next = every.map(|every| Instant::now() + every);
        tokio::select! {
            changed = facts.changed() => {
                if changed.is_err() {
                    return;
                }
                sleep(SETTLED).await;
            }
            () = saved.notified() => {}
            () = async { sleep_until(next.unwrap_or_else(Instant::now)).await }, if next.is_some() => {}
        }
    }
}

async fn run(config: &Config, line: &str, facts: &Facts) -> Result<String, String> {
    let folder = Path::new(&facts.folder);
    let start = Start::Line { name: "statusLine", line };
    let cleared = config.clear_to_start(start, folder).map_err(|refusal| refusal.to_string())?;
    let input = facts.to_json().to_string();
    let variables = for_status_line(config, line);
    let hint = variables.hint.clone();
    let work = cleared.start(|program| talk(program, input, variables));
    let failed = match timeout(LONGEST, work).await {
        Ok(Ok(text)) => return Ok(text),
        Ok(Err(error)) => error.to_string(),
        Err(_) => format!("it took longer than {} seconds", LONGEST.as_secs()),
    };
    Err(match hint {
        Some(hint) => format!("{}. {hint}", failed.trim_end_matches(['.', ' '])),
        None => failed,
    })
}

async fn talk(program: Program, input: String, variables: ForStatusLine) -> Result<String, String> {
    let mut command = if program.powershell {
        let mut command = Command::new("powershell");
        command.args(["-Command", &program.command]);
        command
    } else {
        Command::from(shell_line(&program.command))
    };
    command.current_dir(&program.folder);
    variables.without.iter().for_each(|name| _ = command.env_remove(name));
    command.envs(variables.with).envs(&program.env);
    // The keys are for the model, not for a line under the prompt.
    for name in SECRET_VARIABLES {
        command.env_remove(name);
    }
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        // One that doesn't read what it is told is fine.
        stdin.write_all(input.as_bytes()).await.ok();
    }
    let (mut text, mut trouble) = (Vec::new(), Vec::new());
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let read = async {
        if let Some(out) = out {
            out.take(MOST).read_to_end(&mut text).await.ok();
        }
    };
    let read_trouble = async {
        if let Some(err) = err {
            err.take(MOST).read_to_end(&mut trouble).await.ok();
        }
    };
    let (_, _, status) = tokio::join!(read, read_trouble, child.wait());
    let status = status.map_err(|error| error.to_string())?;
    if status.success() {
        return Ok(String::from_utf8_lossy(&text).into_owned());
    }
    let trouble = String::from_utf8_lossy(&trouble);
    let last = trouble.trim_end().lines().last().unwrap_or_default();
    Err(if last.is_empty() { status.to_string() } else { last.to_owned() })
}
