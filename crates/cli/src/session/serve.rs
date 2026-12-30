//! `blinkcode mcp serve`: our tools for another program, inside the same rules as in a session.

use std::{path::PathBuf, sync::Arc};

use blinkcode_api::{
    AgentRequest, CommandRunner, Confinement, FileJournal, SessionHost, Tool, ToolContext, ToolError,
    ToolOutput,
};
use blinkcode_config::Paths;
use blinkcode_engine::{Files, PermissionCheck, Permissions, Verdict};
use blinkcode_mcp::Toolbox;
use blinkcode_protocol::{Access, PermissionMode, Question, Todo, ToolSpec};
use blinkcode_store::ChangeLimits;
use blinkcode_tools::ToolOptions;
use serde_json::Value;
use tempfile::TempDir;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::{
    CarefulPermissions, Failure, Loaded, NoCommands, Notes, ProjectFiles, choose_tools, failed, load,
    load_config, open_session, permission_mode, rules_are_ignored, usage,
};
use crate::headless::args::RunArgs;

/// Tools that need a conversation around them. The program that connects has its own.
const OF_A_SESSION: [&str; 5] = ["AskUserQuestion", "Task", "TodoWrite", "ToolSearch", "Skill"];
/// Offered as soon as commands can run confined.
const COMMANDS: [&str; 3] = ["Bash", "BashOutput", "KillShell"];

/// The tools and the gate in front of them.
pub struct ForOthers {
    tools: Vec<Arc<dyn Tool>>,
    permissions: CarefulPermissions,
    mode: PermissionMode,
    cwd: PathBuf,
    files: Arc<dyn FileJournal>,
    commands: Arc<dyn CommandRunner>,
    /// Holds the journal and long outputs. Deleted at the end.
    _scratch: Option<TempDir>,
}

pub fn for_others(args: &RunArgs) -> Result<ForOthers, Failure> {
    // Standard output belongs to the protocol. Without a person, notes go to standard error.
    let notes = Notes { attended: false, kept: std::sync::Mutex::default() };
    let cwd =
        std::env::current_dir().map_err(|error| usage(format!("This folder can't be read: {error}")))?;
    let paths = Paths::from_env().map_err(usage)?;
    let Loaded { config, .. } = load(load_config(args, paths, cwd.clone(), &notes)?, false, false, &notes)?;
    let mode = permission_mode(args, &config)?;
    // `--continue` must not find an empty session later, so nothing is written to the sessions.
    let saved = open_session(
        &RunArgs { no_session_persistence: true, ..args.clone() },
        &config.paths().data,
        cwd.clone(),
    )?;
    let mut roots = vec![config.project().root.clone(), cwd.clone()];
    for folder in &config.settings().permissions.additional_directories {
        roots.push(config.paths().resolve(&cwd, folder));
    }
    let journal =
        saved.store.journal(&saved.writer, roots.clone(), ChangeLimits::default()).map_err(failed)?;
    let outputs = saved.writer.output_folder();
    let commands = Arc::new(NoCommands);
    let all = blinkcode_tools::builtin(ToolOptions::new(&outputs));
    let (now, later) = choose_tools(args, &config, all, false, &notes);
    let mut tools: Vec<Arc<dyn Tool>> = now.into_iter().chain(later).collect();
    tools.retain(|tool| {
        let name = tool.spec().name.as_str();
        !OF_A_SESSION.contains(&name) && (commands.can_confine() || !COMMANDS.contains(&name))
    });
    roots.push(outputs);
    let cautious = config.cautious() || rules_are_ignored(&config, &notes);
    Ok(ForOthers {
        tools,
        permissions: CarefulPermissions { roots, cautious },
        mode,
        cwd,
        files: ProjectFiles(journal).for_agent(None),
        commands,
        _scratch: saved.scratch,
    })
}

#[async_trait::async_trait]
impl Toolbox for ForOthers {
    fn tools(&self) -> Vec<Arc<dyn Tool>> {
        self.tools.clone()
    }

    fn context(&self, call_id: &str, cancel: CancellationToken) -> ToolContext {
        ToolContext {
            call_id: call_id.into(),
            agent_id: None,
            cwd: self.cwd.clone(),
            cancel,
            // There is no screen.
            live: mpsc::unbounded_channel().0,
            commands: Arc::clone(&self.commands),
            confinement: Confinement::None,
            files: Arc::clone(&self.files),
            session: Arc::new(Alone),
        }
    }

    async fn admit(
        &self,
        tool: &str,
        input: &Value,
        access: &Access,
        context: &mut ToolContext,
    ) -> Result<(), String> {
        let check = PermissionCheck { tool, input, access, mode: self.mode, cwd: &self.cwd };
        match self.permissions.check(&check) {
            Verdict::Allow { confinement, .. } => {
                context.confinement = confinement;
                Ok(())
            }
            Verdict::Ask { reason, .. } => {
                Err(format!("{reason} It needs a yes, and nobody is here to give it."))
            }
            Verdict::Deny { reason } => Err(reason),
        }
    }
}

/// There is no session around a call.
struct Alone;

fn nobody<T>() -> Result<T, ToolError> {
    Err(ToolError::Failed("this works only in a session of Blink Code".into()))
}

#[async_trait::async_trait]
impl SessionHost for Alone {
    async fn ask(&self, _: Vec<Question>) -> Result<Vec<String>, ToolError> {
        nobody()
    }

    fn set_todos(&self, _: Vec<Todo>) {}

    async fn propose_plan(&self, _: String) -> Result<ToolOutput, ToolError> {
        nobody()
    }

    async fn run_agent(&self, _: AgentRequest) -> Result<ToolOutput, ToolError> {
        nobody()
    }

    async fn load_skill(&self, _: &str, _: &str) -> Result<ToolOutput, ToolError> {
        nobody()
    }

    fn find_tools(&self, _: &str) -> Vec<ToolSpec> {
        Vec::new()
    }

    fn background_started(&self, _: &str, _: &str) {}

    fn background_event(&self, _: &str, _: String, _: bool) {}
}
