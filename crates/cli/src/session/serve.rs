//! `blinkcode mcp serve`: our tools for another program. Behind them is a session without a model,
//! so every call goes the way of every other: hooks, permission, confinement.

use std::sync::Arc;

use blinkcode_api::{
    CommandError, CommandRequest, CommandRunner, ModelClient, ModelError, ModelStream, RunningCommand,
};
use blinkcode_config::Paths;
use blinkcode_engine::{
    Compaction, HookAction, ModelCatalog, ModelInfo, Parts, Session, SessionOptions, Unrecorded,
};
use blinkcode_mcp::{Offered, Toolbox};
use blinkcode_net::Net;
use blinkcode_protocol::{EventBody, ModelRequest, PermissionMode, ToolCall, ToolResult};
use blinkcode_store::ChangeLimits;
use blinkcode_tools::ToolOptions;
use serde_json::json;
use tempfile::TempDir;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use super::{
    Failure, Notes, extensions, failed,
    files::{ProjectFiles, Work},
    ground::roots,
    live::Live,
    rules,
    saved::open_session,
    settings::{Loaded, load, load_config},
    tools::choose_tools,
    trial::Trial,
    usage,
    walls::Walls,
};
use crate::{headless::args::RunArgs, out};

/// What another program gets. The rest needs a conversation, or runs commands: whether somebody
/// else may do that through us is not decided yet.
const OFFERED: [&str; 8] = ["Read", "Edit", "Write", "NotebookEdit", "Grep", "Glob", "WebFetch", "WebSearch"];
/// Moments that belong to a call. A hook for the start of a session waits for a session.
const OF_A_CALL: [&str; 5] =
    ["PreToolUse", "PostToolUse", "PostToolUseFailure", "PermissionRequest", "PermissionDenied"];

pub struct ForOthers {
    tools: Vec<Offered>,
    session: Arc<Session>,
    reading: JoinHandle<()>,
    /// Holds the journal and long outputs. Deleted at the end.
    _scratch: Option<TempDir>,
}

impl Drop for ForOthers {
    fn drop(&mut self) {
        self.reading.abort();
    }
}

/// Needs a running Tokio runtime.
pub fn for_others(args: &RunArgs) -> Result<ForOthers, Failure> {
    // Standard output belongs to the protocol, so notes go to standard error.
    let notes = Notes::new(false);
    let cwd =
        std::env::current_dir().map_err(|error| usage(format!("This folder can't be read: {error}")))?;
    let paths = Paths::from_env().map_err(usage)?;
    let trial = Trial::start(&paths.data, false);
    let Loaded { config, found, .. } = load(load_config(args, paths, cwd.clone(), &notes)?, args, &notes)?;
    // The mode of the settings is for sessions a person watches and can take back.
    let mode = args.mode().unwrap_or(PermissionMode::Default);
    config.may_use_mode(mode).map_err(usage)?;
    // `--continue` must not find an empty session later, so nothing is written to the sessions.
    let unsaved = RunArgs { no_session_persistence: true, ..args.clone() };
    let saved = open_session(&unsaved, &config.paths().data, cwd.clone())?;
    let roots = roots(&config, &cwd);
    let work = Work::new(&roots);
    let journal = saved.store.journal(&saved.writer, roots, ChangeLimits::default()).map_err(failed)?;
    let outputs = saved.writer.output_folder();
    let build = |cautious| Walls::new(&config, &trial, &cwd, &outputs, cautious);
    if let Some(why) = build(false).needs_questions().filter(|_| mode == PermissionMode::Bypass) {
        return Err(usage(why));
    }
    let live = Live::new(config.clone());
    let net = Net::new(blinkcode_net::Settings::from_env());
    let own = extensions::variables(&config, &notes).own;
    let with = extensions::With { folder: &cwd, bare: false, provider: "", own: &own };
    let mut hooks = extensions::hooks(&config, &found, net, &with, &notes);
    let (permissions, passes_over) = rules::for_others(&live, found, &outputs, build);
    let mut options = ToolOptions::new(&outputs);
    options.passes_over = passes_over;
    let all = blinkcode_tools::builtin(options);
    let (now, later) = choose_tools(args, &config, all, false, false, false, &notes);
    let mut tools: Vec<_> = now.into_iter().chain(later).collect();
    tools.retain(|tool| OFFERED.contains(&tool.spec().name.as_str()));
    let offered = tools
        .iter()
        .map(|tool| Offered { spec: tool.spec().clone(), read_only: tool.runs_in_parallel(&json!({})) });
    let offered = offered.collect();
    hooks.list.retain(|hook| OF_A_CALL.contains(&hook.event.as_str()));
    for hook in &mut hooks.list {
        // There is no model to wake.
        hook.in_background |= std::mem::take(&mut hook.wakes);
        // Nor is there one to ask, or a server. A guard that can't be asked lets nothing through.
        let can_answer = matches!(hook.action, HookAction::Command(_) | HookAction::Http { .. });
        hook.must_work |= hook.event == "PreToolUse" && !can_answer;
    }
    hooks.scratch.clone_from(&outputs);
    let root = config.project().root.clone();
    let mut parts = Parts::new(
        Arc::new(NoModel),
        Arc::new(NoModel),
        Arc::new(NoCommands),
        Arc::new(ProjectFiles { journal, session: saved.writer.clone(), root, work }),
        permissions,
        Arc::new(Unrecorded::default()),
    );
    parts.tools = tools;
    let mut options = SessionOptions::new(saved.writer.id().to_string(), cwd, String::new());
    options.permission_mode = mode;
    options.compaction = Compaction { auto: false, at_percent: None, instructions: None };
    options.attended = false;
    options.version = env!("CARGO_PKG_VERSION").into();
    options.hooks = hooks;
    let session = Arc::new(Session::start(parts, options));
    let reading = tokio::spawn(read(Arc::clone(&session), live));
    Ok(ForOthers { tools: offered, session, reading, _scratch: saved.scratch })
}

/// Nobody watches this session. What it has to say goes to standard error.
async fn read(session: Arc<Session>, live: Arc<Live>) {
    while let Some(event) = session.next_event().await {
        live.news().iter().for_each(|text| out::note(text));
        if let EventBody::Notice { text } = event.body {
            out::note(&text);
        }
    }
}

#[async_trait::async_trait]
impl Toolbox for ForOthers {
    fn tools(&self) -> Vec<Offered> {
        self.tools.clone()
    }

    async fn call(&self, call: ToolCall, cancel: CancellationToken) -> ToolResult {
        self.session.call(call, &cancel).await
    }
}

/// Whatever a tool tries, no command runs for another program.
struct NoCommands;

#[async_trait::async_trait]
impl CommandRunner for NoCommands {
    async fn start(&self, _: CommandRequest) -> Result<Box<dyn RunningCommand>, CommandError> {
        Err(CommandError::Sandbox("no commands run for another program".into()))
    }

    fn can_confine(&self) -> bool {
        false
    }
}

/// Nothing here asks a model, and this makes sure of it.
struct NoModel;

#[async_trait::async_trait]
impl ModelClient for NoModel {
    async fn stream(&self, _: ModelRequest) -> Result<ModelStream, ModelError> {
        Err(ModelError::BadRequest { message: "There is no model here.".into() })
    }
}

impl ModelCatalog for NoModel {
    fn find(&self, _: &str) -> Result<String, String> {
        Err("There is no model here.".into())
    }

    fn info(&self, _: &str) -> ModelInfo {
        ModelInfo::default()
    }
}
