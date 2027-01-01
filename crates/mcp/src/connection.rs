//! One living connection to one server.

use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError, RwLock},
    time::Duration,
};

use blinkcode_config::HeldBack;
use blinkcode_net::Net;
use rmcp::{
    ClientLifecycleMode, ClientServiceExt, Peer, RoleClient, ServiceError,
    model::{
        CallToolRequest, CallToolRequestParams, CallToolResult, CancelTaskParams, ClientRequest,
        GetPromptRequest, GetPromptRequestParams, GetPromptResult, GetTaskParams, InputRequest,
        InputRequests, InputRequiredResult, InputResponses, JsonObject, ListPromptsRequest,
        ListResourcesRequest, ListToolsRequest, PaginatedRequestParams, ProtocolVersion, ReadResourceRequest,
        ReadResourceRequestParams, ReadResourceResult, ServerResult, SubscriptionFilter, Task, TaskPayload,
        UpdateTaskParams,
    },
    service::{ClientInitializeError, PeerRequestOptions},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::{
    Host, Launch, Refusal, ServerConfig, ServerEntry, Transport,
    client::{Client, Progress},
    keys::Keys,
    offer::{Listing, MAX_OTHERS, MAX_TOOLS},
    process::{LastOutput, Process},
    remote::{Site, Trouble},
    start::Gatekeeper,
    text::one_line,
    tokens::TokenPlace,
    variables::Variables,
    wire::{Lines, Stray},
};

/// Rounds in which a server may ask for more before it answers a call.
const MAX_ROUNDS: usize = 10;
/// How long a server has to show that it still answers, after a call went wrong.
const SIGN_OF_LIFE: Duration = Duration::from_secs(10);
/// How often to ask about a job of the server, whatever it proposes.
const POLL: (Duration, Duration) = (Duration::from_millis(100), Duration::from_secs(30));
/// How often progress is passed on.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);

/// Whether a server knows the protocol without a handshake. Remembered, because finding out
/// can take ten seconds with a server that says nothing to a question it doesn't know.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Era {
    /// Up to 2025-11-25: begins with `initialize`.
    Handshake,
    /// From 2026-07-28: every request says all it needs.
    Stateless,
}

/// What all connections of a program share.
#[derive(Clone)]
pub(crate) struct Context {
    pub(crate) client: (String, String),
    pub(crate) host: Arc<dyn Host>,
    pub(crate) roots: Arc<RwLock<Vec<PathBuf>>>,
    pub(crate) variables: Arc<Variables>,
    pub(crate) sampling: bool,
    pub(crate) silence_timeout: Duration,
    pub(crate) net: Net,
    pub(crate) tokens: TokenPlace,
}

impl Context {
    /// The variables with the keys of this server, read for each start and not remembered.
    pub(crate) async fn variables_of(
        &self,
        entry: &ServerEntry,
        transport: &Transport,
    ) -> Result<Variables, String> {
        let keys = Keys::new(self.tokens.place.clone()).read(entry, transport).await?;
        Ok(Variables { keys, ..Variables::clone(&self.variables) })
    }

    fn client(&self, name: &str) -> Arc<Client> {
        Arc::new(Client::new(
            name,
            self.client.clone(),
            Arc::clone(&self.host),
            Arc::clone(&self.roots),
            self.sampling,
        ))
    }
}

/// Why a server isn't there. `reason` is for the person and holds no secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Failure {
    pub(crate) reason: String,
    pub(crate) output: Vec<String>,
    /// Trying again by itself can help: the network, or a server that is starting up.
    pub(crate) again: bool,
    /// The connection is as good as before.
    pub(crate) passing: bool,
    /// It wants a sign-in, and this is what it said about it.
    pub(crate) challenge: Option<String>,
    /// It was not started, because the person has to look at this first.
    pub(crate) held: Option<Box<HeldBack>>,
}

impl From<String> for Failure {
    fn from(reason: String) -> Self {
        Self { reason, output: Vec::new(), again: false, passing: false, challenge: None, held: None }
    }
}

impl From<Refusal> for Failure {
    fn from(refusal: Refusal) -> Self {
        let failure = Self::from(refusal.to_string());
        let Refusal::Held(question) = refusal else { return failure };
        Self { held: Some(question), ..failure }
    }
}

impl Failure {
    pub(crate) fn sign_in(challenge: String) -> Self {
        Self { challenge: Some(challenge), ..Self::from("Sign-in required".to_owned()) }
    }
}

pub(crate) struct Connection {
    pub(crate) peer: Peer<RoleClient>,
    pub(crate) client: Arc<Client>,
    pub(crate) era: Era,
    silence_timeout: Duration,
    /// Its address, when it has one.
    site: Option<Site>,
    /// Ask it to end.
    stop: CancellationToken,
    /// It has ended, and no process of it is left.
    pub(crate) ended: CancellationToken,
    ending: Arc<Mutex<Option<Failure>>>,
    /// `ending` says why, or never will.
    explained: CancellationToken,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CallError {
    /// The person interrupted it, or the server took it back.
    Cancelled,
    /// The server answered with an error.
    Refused(String),
    /// The call didn't get through or got no answer. It may have run.
    Broken(String),
    /// The server wants a sign-in first. Nothing ran.
    SignIn(String),
}

impl Connection {
    /// Start the server and agree on a version. The caller limits the time.
    pub(crate) async fn open(
        entry: &ServerEntry,
        config: &ServerConfig,
        gate: &Gatekeeper,
        context: &Context,
        era: Option<Era>,
        clues: &Clues,
    ) -> Result<Self, Failure> {
        let name = entry.name.as_str();
        let variables = &context.variables_of(entry, &config.transport).await?;
        let remote = match &config.transport {
            Transport::Stdio(launch) => {
                return Self::open_program(name, launch, gate, context, variables, era, clues).await;
            }
            Transport::Http(remote) | Transport::Sse(remote) => remote,
        };
        let site = Site::new(name, remote, gate, variables, &context.net, &context.tokens).await?;
        let handshake = ClientLifecycleMode::Initialize;
        if matches!(config.transport, Transport::Http(_)) {
            let mode = if era == Some(Era::Handshake) { handshake.clone() } else { any_version() };
            let client = context.client(name);
            let error = match site.streamable(Arc::clone(&client), mode).await {
                Ok(service) => return Ok(Self::keep(service, client, Watch::Site(site), context).await),
                Err(error) => error,
            };
            match site.trouble(cause(&error)) {
                Some(Trouble::OtherTransport(failure)) if !remote.guessed => return Err(failure),
                Some(Trouble::OtherTransport(_)) => {}
                Some(Trouble::Said(failure)) => return Err(failure),
                None => return Err(explain_start(&error).into()),
            }
        }
        let client = context.client(name);
        match Arc::clone(&client).serve_with_lifecycle(site.sse().await?, handshake).await {
            Ok(service) => Ok(Self::keep(service, client, Watch::Site(site), context).await),
            Err(error) => {
                Err(site.trouble(cause(&error)).map_or_else(|| explain_start(&error).into(), Failure::from))
            }
        }
    }

    async fn open_program(
        name: &str,
        launch: &Launch,
        gate: &Gatekeeper,
        context: &Context,
        variables: &Variables,
        era: Option<Era>,
        clues: &Clues,
    ) -> Result<Self, Failure> {
        let modes = match era {
            Some(Era::Handshake) => [ClientLifecycleMode::Initialize, any_version()],
            // Some older servers end at a question they don't know, and then need a new start.
            _ => [any_version(), ClientLifecycleMode::Initialize],
        };
        let mut failure = None;
        for mode in modes {
            let (process, stdout, stdin) = Process::start(gate.clear().await?, launch, variables).await?;
            let stray = Stray::default();
            clues.set(&stray, process.output());
            let transport = Lines::new(stdout, stdin, stray.clone());
            let mut watch = Watch::Process(process, stray);
            let client = context.client(name);
            match Arc::clone(&client).serve_with_lifecycle(transport, mode).await {
                Ok(service) => return Ok(Self::keep(service, client, watch, context).await),
                Err(error) => {
                    // The first reason is the better one: the second try is a guess.
                    if failure.is_none() {
                        failure = Some(watch.failure(&error).await);
                    }
                    watch.stop().await;
                    if !is_worth_another_way(&error) {
                        break;
                    }
                }
            }
        }
        Err(failure.unwrap_or_else(|| "Couldn't start the server".to_owned().into()))
    }

    async fn keep(
        service: rmcp::service::RunningService<RoleClient, Arc<Client>>,
        client: Arc<Client>,
        mut watch: Watch,
        context: &Context,
    ) -> Self {
        let peer = service.peer().clone();
        // We keep lists ourselves, and a call to see whether a server lives must reach it.
        peer.set_response_cache_config(rmcp::ClientCacheConfig::disabled()).await;
        let handshake = peer.peer_info().is_none_or(|info| info.protocol_version.has_initialize());
        let connection = Self {
            peer,
            client,
            era: if handshake { Era::Handshake } else { Era::Stateless },
            silence_timeout: context.silence_timeout,
            site: match &watch {
                Watch::Site(site) => Some(site.clone()),
                Watch::Process(..) => None,
            },
            stop: CancellationToken::new(),
            ended: CancellationToken::new(),
            ending: Arc::default(),
            explained: CancellationToken::new(),
        };
        let (stop, ended) = (connection.stop.clone(), connection.ended.clone().drop_guard());
        let (ending, explained) = (Arc::clone(&connection.ending), connection.explained.clone());
        tokio::spawn(async move {
            let _ended = ended;
            let end_service = service.cancellation_token();
            let waiting = service.waiting();
            tokio::pin!(waiting);
            tokio::select! {
                _ = &mut waiting => {
                    let failure = watch.ending().await;
                    ending.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert(failure);
                }
                () = stop.cancelled() => {
                    end_service.cancel();
                    // It waits for questions that are still open; ending the process ends those.
                    tokio::time::timeout(Duration::from_millis(300), &mut waiting).await.ok();
                }
            }
            explained.cancel();
            watch.stop().await;
        });
        connection
    }

    pub(crate) fn is_alive(&self) -> bool {
        !self.ended.is_cancelled() && !self.stop.is_cancelled() && !self.peer.is_transport_closed()
    }

    /// End the server and wait until nothing of it is left.
    pub(crate) async fn close(&self) {
        self.stop.cancel();
        self.ended.cancelled().await;
    }

    /// Why it ended, when it ended by itself.
    pub(crate) fn ending(&self) -> Option<Failure> {
        self.ending.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Read every list the server has.
    pub(crate) async fn list(&self) -> Result<Listing, String> {
        let info = self.peer.peer_info();
        let can = |check: fn(&rmcp::model::ServerCapabilities) -> bool| {
            info.as_ref().is_some_and(|info| check(&info.capabilities))
        };
        let mut listing = Listing {
            instructions: info.as_ref().and_then(|info| info.instructions.clone()),
            ..Listing::default()
        };
        if can(|server| server.tools.is_some()) {
            listing.tools = self.list_tools().await?;
        }
        // A server whose resources or prompts can't be read still has its tools.
        if can(|server| server.resources.is_some()) {
            listing.resources = self
                .pages(
                    |params| ClientRequest::ListResourcesRequest(ListResourcesRequest::with_param(params)),
                    |result| match result {
                        ServerResult::ListResourcesResult(page) => Some((page.resources, page.next_cursor)),
                        _ => None,
                    },
                    MAX_OTHERS,
                )
                .await
                .unwrap_or_default();
        }
        if can(|server| server.prompts.is_some()) {
            listing.prompts = self
                .pages(
                    |params| ClientRequest::ListPromptsRequest(ListPromptsRequest::with_param(params)),
                    |result| match result {
                        ServerResult::ListPromptsResult(page) => Some((page.prompts, page.next_cursor)),
                        _ => None,
                    },
                    MAX_OTHERS,
                )
                .await
                .unwrap_or_default();
        }
        Ok(listing)
    }

    async fn list_tools(&self) -> Result<Vec<Value>, String> {
        self.pages(
            |params| ClientRequest::ListToolsRequest(ListToolsRequest::with_param(params)),
            |result| match result {
                ServerResult::ListToolsResult(page) => {
                    let tools = page.tools.into_iter().filter_map(|tool| serde_json::to_value(tool).ok());
                    Some((tools.collect(), page.next_cursor))
                }
                // One tool that breaks the rules makes the whole page unknown to the SDK.
                ServerResult::CustomResult(page) => {
                    let cursor = page.0.get("nextCursor").and_then(Value::as_str).map(str::to_owned);
                    Some((page.0.get("tools")?.as_array()?.clone(), cursor))
                }
                _ => None,
            },
            MAX_TOOLS,
        )
        .await
    }

    async fn pages<T>(
        &self,
        request: impl Fn(PaginatedRequestParams) -> ClientRequest,
        read: impl Fn(ServerResult) -> Option<(Vec<T>, Option<String>)>,
        most: usize,
    ) -> Result<Vec<T>, String> {
        let mut all = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let params = PaginatedRequestParams::default().with_cursor(cursor.clone());
            let answer = self.peer.send_request(request(params)).await.map_err(|error| explain(&error))?;
            let (items, next) = read(answer).ok_or("its list is not in the form MCP asks for")?;
            let empty = items.is_empty();
            all.extend(items);
            // A server that hands out the same page for ever would never end.
            if next.is_none() || next == cursor || empty || all.len() >= most {
                all.truncate(most);
                return Ok(all);
            }
            cursor = next;
        }
    }

    pub(crate) async fn tell_roots(&self) {
        // Later versions ask for the folders each time.
        if self.era == Era::Handshake {
            // One that is gone doesn't need to know.
            self.peer.notify_roots_list_changed().await.ok();
        }
    }

    /// Hear about changed lists on a connection where the server doesn't tell by itself.
    pub(crate) async fn follow_lists(&self) {
        let info = self.peer.peer_info();
        let Some(info) = info.filter(|_| self.era == Era::Stateless) else {
            return self.ended.cancelled().await;
        };
        let all = SubscriptionFilter::builder()
            .tools_list_changed()
            .prompts_list_changed()
            .resources_list_changed();
        let wanted = all.build().supported_by(&info.capabilities);
        if wanted != SubscriptionFilter::new()
            && let Ok(mut subscription) = self.peer.listen(wanted).await
        {
            while let Ok(Some(_)) = subscription.next().await {
                self.client.lists_changed.notify_one();
            }
        }
        self.ended.cancelled().await;
    }

    pub(crate) async fn call_tool(
        &self,
        name: &str,
        arguments: JsonObject,
        limits: Limits<'_>,
    ) -> Result<CallToolResult, CallError> {
        enum Said {
            Result(CallToolResult),
            Task(Task),
        }
        let mut params = CallToolRequestParams::new(name.to_owned()).with_arguments(arguments);
        let said = self.rounds(
            &limits,
            |more| {
                if let Some((responses, state)) = more {
                    params.input_responses = responses;
                    params.request_state = state;
                }
                ClientRequest::CallToolRequest(CallToolRequest::new(params.clone()))
            },
            |result| match result {
                ServerResult::CallToolResult(result) => Some(Said::Result(result)),
                ServerResult::CreateTaskResult(created) => Some(Said::Task(created.task)),
                // A tool with nothing to say.
                ServerResult::EmptyResult(_) => Some(Said::Result(CallToolResult::success(Vec::new()))),
                _ => None,
            },
        );
        match said.await? {
            Said::Result(result) => Ok(result),
            Said::Task(task) => self.follow_task(task, &limits).await,
        }
    }

    /// The server does the work as a job of its own and we ask how far it is.
    async fn follow_task(&self, task: Task, limits: &Limits<'_>) -> Result<CallToolResult, CallError> {
        let id = task.task_id.clone();
        let mut wait = task.poll_interval_ms;
        let mut answered = BTreeSet::new();
        loop {
            let pause = Duration::from_millis(wait.unwrap_or(1000)).clamp(POLL.0, POLL.1);
            let stopped = tokio::select! {
                () = tokio::time::sleep(pause) => None,
                () = limits.cancel.cancelled() => Some(CallError::Cancelled),
                () = until(limits.deadline) => {
                    Some(CallError::Broken("it took longer than the time limit in its settings".into()))
                }
            };
            if let Some(error) = stopped {
                let (peer, id) = (self.peer.clone(), id.clone());
                // It works on for itself if it doesn't hear this.
                tokio::spawn(async move {
                    tokio::time::timeout(SIGN_OF_LIFE, peer.cancel_task(CancelTaskParams::new(id))).await.ok()
                });
                return Err(error);
            }
            let asked = self.peer.get_task(GetTaskParams::new(id.clone()));
            let now = match tokio::time::timeout(self.silence_timeout, asked).await {
                Ok(Ok(now)) => now.task,
                Ok(Err(ServiceError::McpError(error))) => return Err(self.refused(error)),
                Ok(Err(error)) => return Err(self.why(&error).await),
                Err(_) => return Err(CallError::Broken("it no longer says how far its job is".into())),
            };
            wait = now.task.poll_interval_ms;
            if let Some(message) = &now.task.status_message {
                (limits.progress)(&one_line(message, 200));
            }
            match now.payload {
                TaskPayload::Working => {}
                TaskPayload::InputRequired { mut input_requests } => {
                    // It may ask again before it has read our answer.
                    input_requests.retain(|key, _| answered.insert(key.clone()));
                    if !input_requests.is_empty() {
                        let responses = self.respond(input_requests, limits.cancel).await?;
                        let update = self.peer.update_task(UpdateTaskParams::new(id.clone(), responses));
                        if let Err(error) = update.await {
                            return Err(self.why(&error).await);
                        }
                    }
                }
                TaskPayload::Completed { result } => {
                    return serde_json::from_value(Value::Object(result))
                        .map_err(|_| CallError::Broken("its answer is not in the form MCP asks for".into()));
                }
                TaskPayload::Failed { error } => {
                    let message =
                        error.get("message").and_then(Value::as_str).unwrap_or("it doesn't say why");
                    return Err(CallError::Refused(format!("its job failed: {}", one_line(message, 1_000))));
                }
                _ => return Err(CallError::Refused("the server stopped its job".into())),
            }
        }
    }

    pub(crate) async fn read_resource(
        &self,
        uri: &str,
        limits: Limits<'_>,
    ) -> Result<ReadResourceResult, CallError> {
        let mut params = ReadResourceRequestParams::new(uri);
        self.rounds(
            &limits,
            |more| {
                if let Some((responses, state)) = more {
                    params.input_responses = responses;
                    params.request_state = state;
                }
                ClientRequest::ReadResourceRequest(ReadResourceRequest::new(params.clone()))
            },
            |result| match result {
                ServerResult::ReadResourceResult(result) => Some(result),
                _ => None,
            },
        )
        .await
    }

    pub(crate) async fn get_prompt(
        &self,
        name: &str,
        arguments: JsonObject,
        limits: Limits<'_>,
    ) -> Result<GetPromptResult, CallError> {
        let mut params = GetPromptRequestParams::new(name).with_arguments(arguments);
        self.rounds(
            &limits,
            |more| {
                if let Some((responses, state)) = more {
                    params.input_responses = responses;
                    params.request_state = state;
                }
                ClientRequest::GetPromptRequest(GetPromptRequest::new(params.clone()))
            },
            |result| match result {
                ServerResult::GetPromptResult(result) => Some(result),
                _ => None,
            },
        )
        .await
    }

    /// Send a request, answer what the server asks in between, and send it again with that.
    async fn rounds<T>(
        &self,
        limits: &Limits<'_>,
        mut request: impl FnMut(Option<(Option<InputResponses>, Option<String>)>) -> ClientRequest,
        read: impl Fn(ServerResult) -> Option<T>,
    ) -> Result<T, CallError> {
        let mut more = None;
        for _ in 0..MAX_ROUNDS {
            match self.request(request(more.take()), limits).await? {
                ServerResult::InputRequiredResult(asked) => {
                    more = Some(self.answer(asked, limits.cancel).await?)
                }
                other => {
                    return read(other).ok_or_else(|| {
                        CallError::Broken("its answer is not in the form MCP asks for".into())
                    });
                }
            }
        }
        Err(CallError::Refused(format!("it asked for more input {MAX_ROUNDS} times without an answer")))
    }

    async fn answer(
        &self,
        asked: InputRequiredResult,
        cancel: &CancellationToken,
    ) -> Result<(Option<InputResponses>, Option<String>), CallError> {
        let responses = self.respond(asked.input_requests.unwrap_or_default(), cancel).await?;
        if responses.is_empty() {
            // It only wants us to come back later.
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        Ok(((!responses.is_empty()).then_some(responses), asked.request_state))
    }

    async fn respond(
        &self,
        requests: InputRequests,
        cancel: &CancellationToken,
    ) -> Result<InputResponses, CallError> {
        let mut responses = InputResponses::new();
        for (key, request) in requests {
            let cancel = cancel.child_token();
            let response = match request {
                InputRequest::Elicitation(request) => {
                    serde_json::to_value(self.client.answer_question(request.params, cancel).await)
                }
                InputRequest::ListRoots(_) => serde_json::to_value(self.client.roots()),
                InputRequest::CreateMessage(request) => {
                    let answer = self.client.answer_sampling(request.params, cancel).await;
                    serde_json::to_value(
                        answer.map_err(|error| CallError::Refused(error.message.into_owned()))?,
                    )
                }
                _ => return Err(CallError::Refused("it asked for something we don't know".into())),
            };
            responses.insert(key, response.map_err(|error| CallError::Broken(error.to_string()))?);
        }
        if cancel.is_cancelled() {
            return Err(CallError::Cancelled);
        }
        Ok(responses)
    }

    async fn request(&self, request: ClientRequest, limits: &Limits<'_>) -> Result<ServerResult, CallError> {
        let sent = self.peer.send_cancellable_request(request, PeerRequestOptions::no_options());
        let handle = match sent.await {
            Ok(handle) => handle,
            Err(error) => return Err(self.why(&error).await),
        };
        let mut progress = self.client.follow_progress(handle.progress_token.clone());
        // Also when whoever waits for this call goes away.
        let mut waiting = Waiting { handle: Some(handle), peer: self.peer.clone() };
        let mut questions = self.client.questions.subscribe();
        let mut silent_since = Instant::now();
        let mut shown = (Instant::now() - PROGRESS_EVERY, Progress::default());
        loop {
            let asking = *questions.borrow_and_update() > 0;
            let silence_ends = silent_since + self.silence_timeout;
            let show_at = shown.0 + PROGRESS_EVERY;
            let unseen = progress.borrow().count != shown.1.count;
            let Some(handle) = waiting.handle.as_mut() else { return Err(CallError::Cancelled) };
            tokio::select! {
                biased;
                () = limits.cancel.cancelled() => {
                    waiting.give_up("Canceled by the user");
                    self.check_life();
                    return Err(CallError::Cancelled);
                }
                answer = &mut handle.rx => {
                    waiting.handle = None;
                    return match answer {
                        Ok(Ok(result)) => Ok(result),
                        Ok(Err(ServiceError::McpError(error))) => Err(self.refused(error)),
                        Ok(Err(ServiceError::Cancelled { .. })) => Err(CallError::Cancelled),
                        Ok(Err(error)) => Err(self.why(&error).await),
                        Err(_) => Err(self.why(&ServiceError::TransportClosed).await),
                    };
                }
                () = self.ended.cancelled() => {
                    waiting.handle = None;
                    return Err(self.why(&ServiceError::TransportClosed).await);
                }
                () = tokio::time::sleep_until(silence_ends), if !asking => {
                    waiting.give_up("no sign of life");
                    self.check_life();
                    let seconds = self.silence_timeout.as_secs_f32();
                    return Err(CallError::Broken(format!("it gave no sign of life for {seconds} s")));
                }
                () = until(limits.deadline), if !asking => {
                    waiting.give_up("out of time");
                    self.check_life();
                    return Err(CallError::Broken("it took longer than the time limit in its settings".into()));
                }
                // Time stands still while the person thinks.
                changed = questions.changed() => {
                    if changed.is_ok() {
                        silent_since = Instant::now();
                    }
                }
                Ok(()) = progress.changed() => silent_since = Instant::now(),
                () = tokio::time::sleep_until(show_at), if unseen => {
                    shown = (Instant::now(), progress.borrow().clone());
                    (limits.progress)(&shown.1.text);
                }
            }
        }
    }

    fn refused(&self, error: rmcp::ErrorData) -> CallError {
        let text = crate::text::shortened(&crate::text::clean(&error.message), 4_000);
        // Our own note about an answer that couldn't be read comes this way too.
        if error.code == rmcp::model::ErrorCode::PARSE_ERROR {
            CallError::Broken(text)
        } else {
            CallError::Refused(text)
        }
    }

    async fn why(&self, error: &ServiceError) -> CallError {
        if let (ServiceError::TransportSend(error), Some(site)) = (error, &self.site)
            && let Some(trouble) = site.trouble(error)
        {
            let failure = Failure::from(trouble);
            // Others may still be at work on this connection when a server only has a bad moment.
            if !failure.passing {
                // The next call begins with a new one.
                self.ending.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert(failure.clone());
                self.stop.cancel();
            }
            return match failure.challenge {
                Some(challenge) => CallError::SignIn(challenge),
                None => CallError::Broken(failure.reason),
            };
        }
        if matches!(error, ServiceError::TransportClosed | ServiceError::TransportSend(_)) {
            // The connection closes a moment before we know how the program ended.
            tokio::time::timeout(Duration::from_secs(1), self.explained.cancelled()).await.ok();
        }
        CallError::Broken(self.ending().map_or_else(|| explain(error), |failure| failure.reason))
    }

    /// After a call that got no answer: a server that is stuck in it is ended, so that the next
    /// call finds a fresh one.
    fn check_life(&self) {
        let (peer, stop) = (self.peer.clone(), self.stop.clone());
        tokio::spawn(async move {
            let question = ClientRequest::ListToolsRequest(ListToolsRequest::with_param(
                PaginatedRequestParams::default(),
            ));
            if tokio::time::timeout(SIGN_OF_LIFE, peer.send_request(question)).await.is_err() {
                stop.cancel();
            }
        });
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

/// What holds for one call.
pub(crate) struct Limits<'a> {
    pub(crate) cancel: &'a CancellationToken,
    pub(crate) deadline: Option<Instant>,
    pub(crate) progress: &'a (dyn Fn(&str) + Send + Sync),
}

async fn until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

/// Tells the server to stop when nobody waits for its answer any more.
struct Waiting {
    handle: Option<rmcp::service::RequestHandle<RoleClient>>,
    peer: Peer<RoleClient>,
}

impl Waiting {
    fn give_up(&mut self, reason: &str) {
        if let Some(handle) = self.handle.take()
            && !self.peer.is_transport_closed()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            let reason = reason.to_owned();
            // A server that no longer reads must not hold us up.
            runtime.spawn(async move {
                tokio::time::timeout(Duration::from_secs(5), handle.cancel(Some(reason))).await.ok()
            });
        }
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        self.give_up("no longer needed");
    }
}

/// What a server has shown so far, for when it runs out of time while it starts.
#[derive(Debug, Clone, Default)]
pub(crate) struct Clues(Arc<Mutex<Option<(Stray, LastOutput)>>>);

impl Clues {
    fn set(&self, stray: &Stray, output: &LastOutput) {
        let clues = (stray.clone(), output.clone());
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(clues);
    }

    pub(crate) fn explained(&self, reason: String) -> Failure {
        match &*self.0.lock().unwrap_or_else(PoisonError::into_inner) {
            Some((stray, output)) => explained(reason, stray, output),
            None => reason.into(),
        }
    }
}

fn explained(mut reason: String, stray: &Stray, output: &LastOutput) -> Failure {
    if let Some(stray) = stray.first() {
        reason.push_str(&format!(". It wrote {stray:?} where only MCP messages belong"));
    }
    Failure { output: output.lines(), ..Failure::from(reason) }
}

/// What is behind a connection.
enum Watch {
    Process(Process, Stray),
    Site(Site),
}

impl Watch {
    async fn failure(&mut self, error: &ClientInitializeError) -> Failure {
        match (error, &*self) {
            (
                ClientInitializeError::ConnectionClosed(_) | ClientInitializeError::TransportError { .. },
                _,
            ) => self.ending().await,
            (error, Self::Process(process, stray)) => {
                explained(explain_start(error), stray, process.output())
            }
            (error, Self::Site(_)) => explain_start(error).into(),
        }
    }

    async fn ending(&mut self) -> Failure {
        let closed = || "Server closed the connection".to_owned();
        match self {
            Self::Process(process, stray) => {
                let reason = process.ending().await.unwrap_or_else(closed);
                explained(reason, stray, process.output())
            }
            Self::Site(_) => Failure { again: true, ..Failure::from(closed()) },
        }
    }

    async fn stop(self) {
        if let Self::Process(process, _) = self {
            process.stop().await;
        }
    }
}

fn any_version() -> ClientLifecycleMode {
    ClientLifecycleMode::Auto {
        preferred_versions: vec![ProtocolVersion::V_2026_07_28],
        legacy_version: None,
    }
}

fn is_worth_another_way(error: &ClientInitializeError) -> bool {
    !matches!(error, ClientInitializeError::NoCompatibleProtocolVersion { .. })
}

/// What went wrong on the way. The SDK doesn't name it as the source of its error.
fn cause(error: &ClientInitializeError) -> &(dyn std::error::Error + 'static) {
    match error {
        ClientInitializeError::TransportError { error, .. } => error,
        ClientInitializeError::LegacyFallbackFailed { fallback, .. } => cause(fallback),
        error => error,
    }
}

pub(crate) fn explain_start(error: &ClientInitializeError) -> String {
    match error {
        ClientInitializeError::NoCompatibleProtocolVersion { server_supported, .. } => {
            let versions: Vec<&str> = server_supported.iter().map(ProtocolVersion::as_str).collect();
            format!(
                "No compatible MCP version. The server only supports MCP {}.",
                one_line(&versions.join(", "), 100)
            )
        }
        ClientInitializeError::JsonRpcError(error) => {
            format!("Server refused to start: {}", one_line(&error.message, 300))
        }
        ClientInitializeError::LegacyFallbackFailed { fallback, .. } => explain_start(fallback),
        ClientInitializeError::ConnectionClosed(_) => "Server closed the connection".into(),
        error => format!("MCP initialization failed: {}", one_line(&error.to_string(), 300)),
    }
}

fn explain(error: &ServiceError) -> String {
    match error {
        ServiceError::McpError(error) => one_line(&error.message, 1_000),
        ServiceError::TransportClosed => "the connection is closed".into(),
        ServiceError::TransportSend(_) => "Server stopped accepting messages".into(),
        error => one_line(&error.to_string(), 300),
    }
}
