//! `blinkcode acp`: the Agent Client Protocol, version 1, for Zed and other editors. The sessions are
//! those of [`crate::host`]; here their events become the protocol's and its requests our commands.
//! <https://agentclientprotocol.com/protocol/v1/overview>

mod words;
mod work;

use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    time::Duration,
};

use agent_client_protocol_schema::{
    MethodDispatchError, ProtocolVersion,
    v1::{
        self, AgentCapabilities, AgentResponse, AuthMethod, AuthMethodAgent, AuthMethodTerminal,
        ClientNotification, ClientRequest, Error, ErrorCode, Implementation, InitializeRequest,
        InitializeResponse, McpServer, PromptCapabilities, RequestId, RequestPermissionResponse,
        SessionCapabilities, SessionId, SessionUpdate, StopReason,
    },
};
use blinkcode_protocol::{Command, HostEvent, OpenFrom, OpenSession, Opened};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::{
    exit::Exit,
    host::Host,
    interactive::earlier,
    login, out,
    streams::{Signals, read_lines, write_lines},
};
use work::Work;

/// Messages that wait for an editor that reads slowly, before sessions have to wait too.
const WAITING: usize = 64;
/// How long the last messages may take to be written.
const LAST_WORDS: Duration = Duration::from_secs(2);

#[derive(clap::Args)]
pub struct Arguments {
    /// Only sign in, in this terminal. Editors start this when nobody is signed in
    #[arg(long)]
    login: bool,
}

pub fn run(arguments: &Arguments) -> Exit {
    if arguments.login {
        return login::run(login::Arguments::default());
    }
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            out::error(&format!("The program could not start its threads: {error}"));
            return Exit::Failed;
        }
    };
    let exit = runtime.block_on(serve());
    // Reading standard input can't be stopped, and must not hold up the end.
    runtime.shutdown_background();
    exit
}

async fn serve() -> Exit {
    let mut signals = Signals::listen();
    let mut lines = read_lines();
    let (events, mut said) = mpsc::channel(WAITING);
    let (write, written) = mpsc::channel::<Value>(1);
    let writing = write_lines(written, Value::to_string);
    let mut editor = Editor::new(Host::new(events));
    let exit = loop {
        tokio::select! {
            biased;
            exit = signals.after(0) => break exit,
            () = write.closed() => break Exit::ReaderGone,
            // Always heard, also while the editor doesn't read.
            line = lines.recv() => match line {
                Some(line) => editor.hear(&line),
                None => break Exit::Done,
            },
            room = write.reserve(), if !editor.out.is_empty() => {
                if let (Ok(room), Some(message)) = (room, editor.out.pop_front()) {
                    room.send(message);
                }
            }
            event = said.recv(), if editor.out.len() < WAITING => {
                if let Some(event) = event {
                    editor.tell(event);
                }
            }
        }
    };
    // The editor is gone: whatever was open is a no, and everything ends.
    let ending = editor.host.end();
    tokio::pin!(ending);
    loop {
        tokio::select! {
            () = &mut ending => break,
            // Read, so that no session waits for a reader.
            Some(_) = said.recv() => {}
        }
    }
    drop(write);
    tokio::time::timeout(LAST_WORDS, writing).await.ok();
    exit
}

/// Everything about the connection. It never waits: what is to be said goes into `out`.
struct Editor {
    host: Host,
    out: VecDeque<Value>,
    /// What the editor can do. Absent until it has introduced itself.
    can: Option<v1::ClientCapabilities>,
    /// By our own name for a session, which is there before its id.
    sessions: HashMap<String, Session>,
    names: HashMap<SessionId, String>,
    /// Requests of ours the editor hasn't answered: the session and what was asked.
    asked: HashMap<i64, (String, work::Asked)>,
    last_name: u64,
    last_request: i64,
}

struct Session {
    id: SessionId,
    cwd: PathBuf,
    state: State,
    modes: Vec<blinkcode_protocol::PermissionMode>,
    work: Work,
    prompts: Vec<Prompt>,
    /// The editor wants the turn to stop.
    is_stopping: bool,
    closing: Vec<RequestId>,
}

enum State {
    /// Being put together, for this request.
    Opening(RequestId, Opening),
    Open,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Opening {
    New,
    /// Everything that was said is shown again.
    Load,
    Resume,
    Fork,
}

struct Prompt {
    request: RequestId,
    waits: Waits,
}

/// What a prompt that has no answer yet waits for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Waits {
    /// To be read. It can still be given back.
    Unread,
    ForTurn,
    /// It asks to make room, which is no turn.
    ForRoom,
}

/// What an answer to a request needs, or why there is none yet.
type Answer = Result<Option<AgentResponse>, Error>;

fn wrong(message: impl Into<String>) -> Error {
    Error::new(ErrorCode::InvalidParams.into(), message)
}

impl Editor {
    fn new(host: Host) -> Self {
        Self {
            host,
            out: VecDeque::new(),
            can: None,
            sessions: HashMap::new(),
            names: HashMap::new(),
            asked: HashMap::new(),
            last_name: 0,
            last_request: 0,
        }
    }

    /// One message of the editor.
    fn hear(&mut self, line: &str) {
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            return self.answer(&RequestId::Null, Err(Error::parse_error()));
        };
        let id = message.get("id").and_then(|id| serde_json::from_value::<RequestId>(id.clone()).ok());
        let nothing = json!({});
        let params = message.get("params").filter(|params| !params.is_null()).unwrap_or(&nothing);
        match (message["method"].as_str(), id) {
            (Some(method), Some(id)) => {
                let answer = match ClientRequest::from_method_and_params(method, params) {
                    Ok(request) => self.request(&id, request),
                    Err(MethodDispatchError::UnknownMethod { .. }) => Err(Error::method_not_found()),
                    Err(error) => Err(wrong(error.to_string())),
                };
                match answer {
                    Ok(Some(response)) => self.answer(&id, Ok(response)),
                    Ok(None) => {}
                    Err(error) => self.answer(&id, Err(error)),
                }
            }
            (Some("$/cancel_request"), None) => self.cancel_request(params),
            (Some(method), None) => {
                if let Ok(ClientNotification::CancelNotification(cancel)) =
                    ClientNotification::from_method_and_params(method, params)
                {
                    self.stop(&cancel.session_id);
                }
            }
            (None, Some(RequestId::Number(id))) => self.answered(id, &message),
            (None, _) => self.answer(&RequestId::Null, Err(Error::invalid_request())),
        }
    }

    fn request(&mut self, id: &RequestId, request: ClientRequest) -> Answer {
        if self.can.is_none() && !matches!(request, ClientRequest::InitializeRequest(_)) {
            return Err(Error::new(ErrorCode::InvalidRequest.into(), "`initialize` comes first."));
        }
        match request {
            ClientRequest::InitializeRequest(request) => Ok(Some(self.introduce(request))),
            // Whether somebody is signed in now shows when the next session opens.
            ClientRequest::AuthenticateRequest(_) => {
                Ok(Some(AgentResponse::AuthenticateResponse(v1::AuthenticateResponse::new())))
            }
            ClientRequest::NewSessionRequest(r) => {
                self.open(id, Opening::New, OpenFrom::New, r.cwd, &r.additional_directories, &r.mcp_servers)
            }
            ClientRequest::LoadSessionRequest(r) => {
                let from = OpenFrom::Session(r.session_id.to_string());
                self.open(id, Opening::Load, from, r.cwd, &r.additional_directories, &r.mcp_servers)
            }
            ClientRequest::ResumeSessionRequest(r) => {
                let from = OpenFrom::Session(r.session_id.to_string());
                self.open(id, Opening::Resume, from, r.cwd, &r.additional_directories, &r.mcp_servers)
            }
            ClientRequest::ForkSessionRequest(r) => {
                let from = OpenFrom::Fork(r.session_id.to_string());
                self.open(id, Opening::Fork, from, r.cwd, &r.additional_directories, &r.mcp_servers)
            }
            ClientRequest::PromptRequest(r) => self.prompt(id, r),
            ClientRequest::SetSessionModeRequest(r) => {
                let name = self.name_of(&r.session_id)?;
                let mode = work::mode_named(&r.mode_id.0);
                let mode = mode.filter(|mode| self.sessions[&name].modes.contains(mode));
                let mode =
                    mode.ok_or_else(|| wrong(format!("The mode {} can't be used here.", r.mode_id.0)))?;
                self.command(&name, Command::SetPermissionMode { mode });
                Ok(Some(AgentResponse::SetSessionModeResponse(v1::SetSessionModeResponse::new())))
            }
            ClientRequest::CloseSessionRequest(r) => {
                // One that isn't open is closed.
                let done = AgentResponse::CloseSessionResponse(v1::CloseSessionResponse::new());
                let Ok(name) = self.name_of(&r.session_id) else { return Ok(Some(done)) };
                if self.host.close(&name).is_err() {
                    return Ok(Some(done));
                }
                if let Some(session) = self.sessions.get_mut(&name) {
                    session.is_stopping = true;
                    session.closing.push(id.clone());
                }
                Ok(None)
            }
            _ => Err(Error::method_not_found()),
        }
    }

    fn introduce(&mut self, request: InitializeRequest) -> AgentResponse {
        let sessions = SessionCapabilities::new()
            .additional_directories(v1::SessionAdditionalDirectoriesCapabilities::new())
            .fork(v1::SessionForkCapabilities::new())
            .resume(v1::SessionResumeCapabilities::new())
            .close(v1::SessionCloseCapabilities::new());
        let capabilities = AgentCapabilities::new()
            .load_session(true)
            .prompt_capabilities(PromptCapabilities::new().image(true).embedded_context(true))
            .session_capabilities(sessions);
        let how = "Opens your browser. You can also run `blinkcode login` in a terminal.";
        let sign_in = if request.client_capabilities.auth.terminal {
            let method = AuthMethodTerminal::new("terminal", "Sign in to Blink");
            AuthMethod::Terminal(method.args(vec!["--login".into()]).description(how.to_owned()))
        } else {
            let how = "Run `blinkcode login` in a terminal, then try again.";
            AuthMethod::Agent(AuthMethodAgent::new("blink", "Sign in to Blink").description(how.to_owned()))
        };
        self.can = Some(request.client_capabilities);
        let us = Implementation::new("blinkcode", env!("CARGO_PKG_VERSION")).title("Blink Code".to_owned());
        AgentResponse::InitializeResponse(
            // The only version we speak. An editor that doesn't hangs up.
            InitializeResponse::new(ProtocolVersion::V1)
                .agent_capabilities(capabilities)
                .auth_methods(vec![sign_in])
                .agent_info(us),
        )
    }

    fn open(
        &mut self,
        id: &RequestId,
        opening: Opening,
        from: OpenFrom,
        cwd: PathBuf,
        more: &[PathBuf],
        servers: &[McpServer],
    ) -> Answer {
        let text = |path: &Path| path.to_str().map(str::to_owned);
        let folder = text(&cwd).ok_or_else(|| wrong("`cwd` is no text this program can read."))?;
        let known = match &from {
            OpenFrom::Session(session) => SessionId::new(session.as_str()),
            _ => SessionId::new(""),
        };
        if self.names.contains_key(&known) {
            return Err(wrong(format!("The session {known} is open already.")));
        }
        self.last_name += 1;
        let name = self.last_name.to_string();
        let open = OpenSession {
            session: name.clone(),
            cwd: folder,
            from,
            add_dir: more.iter().filter_map(|path| text(path)).collect(),
            // The protocol has no question with choices that every editor shows. Without the tool,
            // the model asks in its answer.
            disallowed_tools: vec!["AskUserQuestion".into()],
            ..OpenSession::default()
        };
        self.host.open(open).map_err(|failure| wrong(failure.message))?;
        let mut work = Work::new(cwd.clone());
        if !servers.is_empty() {
            work.notes.push("This version doesn't use the MCP servers of your editor yet.".into());
        }
        let session = Session {
            id: known,
            cwd,
            state: State::Opening(id.clone(), opening),
            modes: Vec::new(),
            work,
            prompts: Vec::new(),
            is_stopping: false,
            closing: Vec::new(),
        };
        self.sessions.insert(name, session);
        Ok(None)
    }

    fn prompt(&mut self, id: &RequestId, request: v1::PromptRequest) -> Answer {
        let name = self.name_of(&request.session_id)?;
        let parts = words::parts(request.prompt).map_err(wrong)?;
        let command = match words::compact(&parts) {
            Some(instructions) => Command::Compact { instructions },
            None => Command::Prompt { parts },
        };
        if let Some(session) = self.sessions.get_mut(&name) {
            let makes_room = matches!(command, Command::Compact { .. });
            let waits = if makes_room { Waits::ForRoom } else { Waits::Unread };
            session.is_stopping = false;
            session.prompts.push(Prompt { request: id.clone(), waits });
        }
        self.command(&name, command);
        Ok(None)
    }

    fn stop(&mut self, id: &SessionId) {
        let Ok(name) = self.name_of(id) else { return };
        if let Some(session) = self.sessions.get_mut(&name) {
            session.is_stopping = true;
        }
        self.command(&name, Command::Interrupt);
    }

    /// The other way to stop a turn: by the request that began it.
    fn cancel_request(&mut self, params: &Value) {
        let Ok(id) = serde_json::from_value::<RequestId>(params["requestId"].clone()) else { return };
        let asks = |session: &&Session| session.prompts.iter().any(|prompt| prompt.request == id);
        if let Some(session) = self.sessions.values().find(asks).map(|session| session.id.clone()) {
            self.stop(&session);
        }
    }

    /// The editor answered a question of ours. An answer to one that is gone opens nothing.
    fn answered(&mut self, id: i64, message: &Value) {
        let Some((name, asked)) = self.asked.remove(&id) else { return };
        // An error, or words we don't know, is no yes.
        let outcome = serde_json::from_value::<RequestPermissionResponse>(message["result"].clone());
        let picked = match outcome.map(|response| response.outcome) {
            Ok(v1::RequestPermissionOutcome::Selected(selected)) => Some(selected.option_id.0),
            _ => None,
        };
        self.command(&name, asked.answer(picked.as_deref()));
    }

    fn command(&self, name: &str, command: Command) {
        // A session that has ended says so itself, with `Closed`.
        self.host.send(name, command).ok();
    }

    fn name_of(&self, id: &SessionId) -> Result<String, Error> {
        self.names.get(id).cloned().ok_or_else(|| Error::session_not_found(id.clone()))
    }

    /// Something a session says.
    fn tell(&mut self, event: HostEvent) {
        match event {
            // The second one only comes from a session in the background.
            HostEvent::Hello { .. } | HostEvent::HandedOver { .. } => {}
            HostEvent::Opened(opened) => self.opened(opened),
            HostEvent::Refused { session, reason, message } => {
                let session = session.and_then(|name| self.sessions.remove(&name));
                if let Some(Session { state: State::Opening(request, _), .. }) = session {
                    let code =
                        if reason == "sign_in" { ErrorCode::AuthRequired } else { ErrorCode::InternalError };
                    self.answer(&request, Err(Error::new(code.into(), message)));
                }
            }
            HostEvent::Idle { session } => {
                let Some(ours) = self.sessions.get_mut(&session) else { return };
                let end = ours.work.rest(ours.is_stopping);
                for (request, answer) in ours.end_prompts(end) {
                    self.answer(&request, answer);
                }
            }
            HostEvent::Closed { session } => self.closed(&session),
            HostEvent::Event { session, event } => {
                let Some(ours) = self.sessions.get_mut(&session) else { return };
                let shows_notices = self
                    .can
                    .as_ref()
                    .is_some_and(|can| can.session.as_ref().is_some_and(|can| can.notices.is_some()));
                let id = ours.id.clone();
                let step = ours.work.step(event, shows_notices);
                let answers = step.end.map(|end| ours.end_prompts(end)).unwrap_or_default();
                for update in step.updates {
                    self.update(&id, update);
                }
                for asked in step.asks {
                    self.ask(&session, &id, asked);
                }
                for request_id in step.settled {
                    self.forget(&request_id);
                }
                for (request, answer) in answers {
                    self.answer(&request, answer);
                }
            }
        }
    }

    fn opened(&mut self, opened: Opened) {
        let Opened { session: name, id, permission_mode, modes, notes, waiting, .. } = opened;
        let Some(session) = self.sessions.get_mut(&name) else { return };
        let State::Opening(request, opening) = std::mem::replace(&mut session.state, State::Open) else {
            return;
        };
        session.id = SessionId::new(id.as_str());
        session.modes.clone_from(&modes);
        session.work.notes.extend(notes);
        if !waiting.is_empty() {
            session.work.notes.push(format!(
                "This folder brings things that wait for your yes, so they are off: {}. Run `blinkcode` in it and \
                 type /trust.",
                waiting.join(", ")
            ));
        }
        let id = session.id.clone();
        self.names.insert(id.clone(), name.clone());
        let modes = work::mode_state(permission_mode, &modes);
        let answer = match opening {
            Opening::New => {
                AgentResponse::NewSessionResponse(v1::NewSessionResponse::new(id.clone()).modes(modes))
            }
            Opening::Fork => {
                AgentResponse::ForkSessionResponse(v1::ForkSessionResponse::new(id.clone()).modes(modes))
            }
            Opening::Resume => {
                AgentResponse::ResumeSessionResponse(v1::ResumeSessionResponse::new().modes(modes))
            }
            Opening::Load => {
                let session_id = id.to_string();
                // It reads a file, and an editor that loads a session waits for it anyway.
                let before = tokio::task::block_in_place(|| earlier::events(&session_id, u64::MAX));
                let cwd = self.sessions[&name].cwd.clone();
                for update in Work::new(cwd).again(before) {
                    self.update(&id, update);
                }
                AgentResponse::LoadSessionResponse(v1::LoadSessionResponse::new().modes(modes))
            }
        };
        self.answer(&request, Ok(answer));
        let commands = words::commands();
        self.update(&id, SessionUpdate::AvailableCommandsUpdate(commands));
        let notes = self.sessions.get_mut(&name).map(|session| session.work.notes()).unwrap_or_default();
        for note in notes {
            self.update(&id, note);
        }
    }

    fn closed(&mut self, name: &str) {
        let Some(mut session) = self.sessions.remove(name) else { return };
        self.names.remove(&session.id);
        self.asked.retain(|_, (of, _)| of != name);
        for (request, answer) in session.end_prompts(work::End::Gone) {
            self.answer(&request, answer);
        }
        for request in session.closing {
            self.answer(&request, Ok(AgentResponse::CloseSessionResponse(v1::CloseSessionResponse::new())));
        }
    }

    fn ask(&mut self, name: &str, id: &SessionId, question: work::Question) {
        self.last_request += 1;
        let request = v1::RequestPermissionRequest::new(id.clone(), question.about, question.options);
        self.asked.insert(self.last_request, (name.to_owned(), question.asked));
        let method = "session/request_permission";
        self.out.push_back(
            json!({"jsonrpc": "2.0", "id": self.last_request, "method": method, "params": request}),
        );
    }

    /// A question was settled without the editor, by a rule, a new mode or an end.
    fn forget(&mut self, request_id: &str) {
        let gone: Vec<i64> =
            self.asked.iter().filter(|(_, (_, asked))| asked.is(request_id)).map(|(id, _)| *id).collect();
        for id in gone {
            self.asked.remove(&id);
            self.out.push_back(
                json!({"jsonrpc": "2.0", "method": "$/cancel_request", "params": {"requestId": id}}),
            );
        }
    }

    fn update(&mut self, id: &SessionId, update: SessionUpdate) {
        let params = v1::SessionNotification::new(id.clone(), update);
        self.out.push_back(json!({"jsonrpc": "2.0", "method": "session/update", "params": params}));
    }

    fn answer(&mut self, id: &RequestId, answer: Result<AgentResponse, Error>) {
        self.out.push_back(match answer {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err(error) => json!({"jsonrpc": "2.0", "id": id, "error": error}),
        });
    }
}

impl Session {
    /// The prompts an end answers, with the answer of each.
    fn end_prompts(&mut self, end: work::End) -> Vec<(RequestId, Result<AgentResponse, Error>)> {
        let unread = if self.is_stopping { StopReason::Cancelled } else { StopReason::Refusal };
        let (answered, mut left, answer) = match end {
            work::End::Read => {
                let unread = self.prompts.iter_mut().filter(|prompt| prompt.waits == Waits::Unread);
                unread.for_each(|prompt| prompt.waits = Waits::ForTurn);
                return Vec::new();
            }
            // Given back in the order they came.
            work::End::Returned(count) => (Some(Waits::Unread), count, Ok(unread)),
            work::End::Turn(answer) => (Some(Waits::ForTurn), usize::MAX, answer),
            work::End::Rest(answer) => (Some(Waits::ForRoom), usize::MAX, answer),
            work::End::Gone => (None, usize::MAX, Ok(StopReason::Cancelled)),
        };
        let ends = |prompt: &mut Prompt| {
            let ends = left > 0 && answered.is_none_or(|waits| waits == prompt.waits);
            left -= usize::from(ends);
            ends
        };
        let ended = self.prompts.extract_if(.., ends);
        ended.map(|prompt| (prompt.request, answer.clone().map(stopped))).collect()
    }
}

fn stopped(reason: StopReason) -> AgentResponse {
    AgentResponse::PromptResponse(v1::PromptResponse::new(reason))
}
