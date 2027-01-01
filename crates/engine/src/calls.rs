//! Runs the tool calls of one answer and gives back exactly one result for each, in order.

use std::{
    path::PathBuf,
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use blinkcode_api::{CallSecrets, Confinement, GoesOn, SecretWant, Tool, ToolContext, ToolError, ToolOutput};
use blinkcode_protocol::{
    Access, AnsweredBy, Decision, EventBody, Masker, PermissionMode, ScriptSum, SecretUse, ToolCall,
    ToolContent, ToolResult,
};
use serde_json::{Value, json};
use tokio::{
    sync::{Semaphore, mpsc},
    task::{JoinSet, spawn_blocking},
    time::Instant,
};
use tokio_util::sync::CancellationToken;

use crate::{
    Does, Files, PermissionCheck, Verdict, Watch,
    agent::from_program,
    arguments::parse_arguments,
    checks,
    crew::TASK,
    hooks::{Moment, Permission, Said, names_of},
    host::{AgentHost, Answered, PermissionQuestion},
    lock,
    loop_guard::LoopGuard,
    ports::opens_no_more,
    secrets::{Question, in_words},
};

/// Somebody stopped a call before it ran.
struct Interrupted;

/// Whoever waits longer than this is told for what.
const UNNOTICED: Duration = Duration::from_millis(300);
/// Calls that only read run side by side, up to this many.
const SIDE_BY_SIDE: usize = 10;
/// A last line of defence. Tools limit their results far below this and say where the rest is.
const LONGEST_RESULT: usize = 400_000;

/// What came of the calls of one answer.
pub(crate) struct CallsDone {
    pub results: Vec<ToolResult>,
    /// Every call was unreadable, so the answer brought the work no further.
    pub all_unreadable: bool,
}

/// What is still to be answered about a call.
struct Open<'a> {
    verdict: &'a Verdict,
    /// Whether that verdict needs no answer any more.
    may_run: bool,
    /// A hook wants the person to decide, whatever the verdict says.
    a_hook_asks: bool,
    secret: Option<SecretUse>,
    /// What the command runs, as it is while the person is asked.
    scripts: Option<&'a [ScriptSum]>,
}

/// What a call that may run is held to.
struct Permitted {
    confinement: Confinement,
    /// The person themselves said yes to it just now.
    by_a_person: bool,
}

pub(crate) enum Plan {
    Run(Ready),
    /// The same writing call as an earlier one of this answer.
    SameAs(usize),
    /// Not run, with the reason for the model.
    Refused(String),
}

/// A call that was understood. What is shown, asked, recorded and run is this one input.
#[derive(Clone)]
pub(crate) struct Ready {
    pub call: ToolCall,
    pub tool: Arc<dyn Tool>,
    pub input: Value,
    pub only_reads: bool,
}

impl AgentHost {
    pub async fn run_calls(
        self: &Arc<Self>,
        calls: Vec<ToolCall>,
        guard: &mut LoopGuard,
        cancel: &CancellationToken,
    ) -> CallsDone {
        self.hear_of_hooks().await;
        // It knows the tool from last time, or from the instructions of the project.
        let is_missing =
            |call: &ToolCall| call.name.contains("mcp__") && self.tools.take(&call.name).is_err();
        if calls.iter().any(is_missing) {
            tokio::select! {
                _ = blinkcode_api::SessionHost::wait_for_tools(&**self) => {}
                () = cancel.cancelled() => {}
            }
        }
        let mut plans = self.plan(&calls);
        let all_unreadable = plans.iter().all(|plan| matches!(plan, Plan::Refused(_)));
        self.ask_about_many(&mut plans).await;
        let mut results: Vec<Option<ToolResult>> = vec![None; calls.len()];
        let mut at = 0;
        while at < plans.len() {
            let together =
                plans[at..].iter().take_while(|plan| matches!(plan, Plan::Run(r) if r.only_reads)).count();
            if together > 1 {
                self.run_side_by_side(&plans[at..at + together], &mut results[at..], cancel).await;
                at += together;
                continue;
            }
            results[at] = Some(match &plans[at] {
                Plan::Run(ready) => Arc::clone(self).run_one(ready.clone(), cancel.clone()).await,
                Plan::Refused(reason) => self.refuse(&calls[at], reason),
                Plan::SameAs(first) => self.repeat(&calls[at], results[*first].as_ref()),
            });
            at += 1;
        }
        self.after_batch(&plans, cancel).await;
        let results = calls
            .iter()
            .zip(&plans)
            .zip(results)
            .map(|((call, plan), result)| {
                let result =
                    result.unwrap_or_else(|| ToolResult::error(&call.id, "The tool stopped by itself."));
                hinted(result, plan, guard)
            })
            .collect();
        CallsDone { results, all_unreadable }
    }

    fn plan(&self, calls: &[ToolCall]) -> Vec<Plan> {
        let mut plans: Vec<Plan> = Vec::with_capacity(calls.len());
        for call in calls {
            let plan = match self.understand(call) {
                Err(reason) => Plan::Refused(reason),
                Ok(ready) => {
                    let earlier = plans.iter().position(|plan| {
                        matches!(plan, Plan::Run(other) if !ready.only_reads
                            && other.call.name == ready.call.name && other.input == ready.input)
                    });
                    earlier.map_or(Plan::Run(ready), Plan::SameAs)
                }
            };
            plans.push(plan);
        }
        plans
    }

    pub fn understand(&self, call: &ToolCall) -> Result<Ready, String> {
        let tool = self
            .tools
            .take(&call.name)
            .map_err(|error| if call.name == TASK { self.too_deep() } else { error })?;
        let name = tool.spec().name.clone();
        let input = parse_arguments(&call.arguments).map_err(|error| {
            format!(
                "The call was not run, because its arguments can't be read: {error}. Send one JSON object."
            )
        })?;
        let input = tool.prepare(input).map_err(|error| error.to_string())?;
        let only_reads = tool.runs_in_parallel(&input);
        let call = ToolCall { id: call.id.clone(), name, arguments: input.to_string() };
        Ok(Ready { call, tool, input, only_reads })
    }

    async fn run_side_by_side(
        self: &Arc<Self>,
        plans: &[Plan],
        results: &mut [Option<ToolResult>],
        cancel: &CancellationToken,
    ) {
        let places = Arc::new(Semaphore::new(SIDE_BY_SIDE));
        let mut running = JoinSet::new();
        for (at, plan) in plans.iter().enumerate() {
            let Plan::Run(ready) = plan else { continue };
            let (host, ready, cancel) = (Arc::clone(self), ready.clone(), cancel.clone());
            let places = Arc::clone(&places);
            running.spawn(async move {
                // Agents have a limit of their own, for all of them together.
                let _place = if ready.call.name == TASK { None } else { places.acquire().await.ok() };
                (at, host.run_one(ready, cancel).await)
            });
        }
        while let Some(done) = running.join_next().await {
            if let Ok((at, result)) = done {
                results[at] = Some(result);
            }
        }
    }

    pub async fn run_one(self: Arc<Self>, mut ready: Ready, cancel: CancellationToken) -> ToolResult {
        let id = ready.call.id.clone();
        let refused = |text: String| ToolResult::error(&id, text);
        if cancel.is_cancelled() {
            return self.finish(&id, not_run(&id), Duration::ZERO, None);
        }
        // From here on it can also be ended alone.
        let held = self.shared.switches.hold(self.id.as_deref(), &id, cancel.child_token());
        let cancel = held.stop.clone();
        let (live, mut pieces) = mpsc::unbounded_channel();
        let mut context = self.context(&id, live, &cancel);
        let mut access = match ready.tool.access(&ready.input, &context) {
            Ok(access) => access,
            Err(error) => return self.finish(&id, refused(error.to_string()), Duration::ZERO, None),
        };
        let mut before = self.before_call(&ready, &access, &cancel).await;
        if let Some(reason) = before.block {
            if let Access::Write { paths } = &access {
                lock(&self.touched).wrote(paths, false);
            }
            let text = crate::hooks::blocked_call(&reason);
            return self.finish(&id, refused(text), Duration::ZERO, None);
        }
        if let Some(input) = before.updated_input.take() {
            // The changed call goes the whole way again, so what is asked is what runs.
            let changed = ready.with_input(input).and_then(|ready| {
                let access = ready.tool.access(&ready.input, &context).map_err(|error| error.to_string())?;
                Ok((ready, access))
            });
            match changed {
                Ok(changed) => (ready, access) = changed,
                Err(error) => {
                    let text = format!("A hook changed this call into one that can't run: {error}");
                    return self.finish(&id, refused(text), Duration::ZERO, None);
                }
            }
        }
        let secrets = ready.tool.secrets(&ready.input);
        let written = if let Access::Write { paths } = &access { paths.clone() } else { Vec::new() };
        match self.permit(&ready, &access, before.permission, secrets.as_ref(), &cancel).await {
            Ok(permitted) => context.confinement = permitted.confinement,
            Err(refusal) => {
                lock(&self.touched).wrote(&written, false);
                return self.finish(&id, refusal, Duration::ZERO, None);
            }
        }
        // The question may have been open for an hour, and Esc may have come with the answer.
        if cancel.is_cancelled() {
            return self.finish(&id, not_run(&id), Duration::ZERO, None);
        }
        // One that works in a copy of the project changes files only there, whatever anybody says.
        let _allowed = match &access {
            Access::Write { paths } if !self.is_apart() => {
                Some(AllowedPlaces::of(&self.shared.parts.files, self.id.clone(), &id, paths))
            }
            _ => None,
        };
        context.notes_steps =
            matches!(&access, Access::Execute { command, .. } if checks::hides_a_check(command));
        let title = self.shared.masker.mask(&ready.tool.title(&ready.input)).into_owned();
        self.tool_calls.fetch_add(1, Ordering::Relaxed);
        self.emit(EventBody::ToolStarted { call: ready.call.clone(), access: access.clone(), title });
        let touched = match &access {
            Access::Read { paths } | Access::Write { paths } => paths.clone(),
            _ => Vec::new(),
        };
        let mut took = Duration::ZERO;
        let mut opened = Vec::new();
        // For its agent, once. A run that is followed by another one has said it all the same.
        let mut told: Option<String> = None;
        let (mut result, display) = loop {
            let run =
                self.run_allowed(&ready, &access, secrets.as_ref(), context.clone(), &mut pieces, &cancel);
            let Ok((mut outcome, lasted)) = run.await else {
                let result = match opened.is_empty() {
                    true => not_run(&id),
                    false => ToolResult::error(
                        &id,
                        "Interrupted by the user before it ran again. What the run before did is still done.",
                    ),
                };
                return self.finish(&id, result, took, None);
            };
            took += lasted;
            told = outcome.as_mut().ok().and_then(|output| output.told.take()).or(told);
            let refused = refused_hosts(&outcome, &access);
            let (mut result, display) = to_result(&id, outcome, cancel.is_cancelled());
            if !opened.is_empty() {
                let text = format!(
                    "[It ran again from the beginning, because the person opened {} for it. What the run before \
                     did is still done.]",
                    opened.join(", ")
                );
                result.content.push(ToolContent::Text { text });
            }
            if refused.is_empty() || cancel.is_cancelled() {
                break (result, display);
            }
            match self.open_hosts(&ready, &access, &refused, secrets.as_ref(), &cancel).await {
                Ok((wider, confinement)) => {
                    (access, context.confinement) = (wider, confinement);
                    opened.extend(refused);
                    let _ = context.live.send("\n[it starts again from the beginning]\n".into());
                }
                Err(why) => {
                    result.content.push(ToolContent::Text { text: why });
                    break (result, display);
                }
            }
        };
        lock(&self.touched).wrote(&written, !result.is_error);
        let after = self.after_call(&ready, &result, took, &cancel).await;
        let of_the_tool = if after.updated_output.is_some() { 1 } else { result.content.len() };
        if !result.is_error {
            self.tell_instructions(&touched, &mut result).await;
        }
        add_words(&mut result, before.context, after);
        result.content.extend(told.map(|text| ToolContent::Text { text }));
        let told = result.content.len().saturating_sub(of_the_tool);
        self.finish(&id, result, took, with_told(display, told))
    }

    /// One run of a call that was let through, and how long it worked. An error when somebody stopped it before
    /// it ran.
    async fn run_allowed(
        self: &Arc<Self>,
        ready: &Ready,
        access: &Access,
        secrets: Option<&SecretWant>,
        mut context: ToolContext,
        pieces: &mut mpsc::UnboundedReceiver<String>,
        cancel: &CancellationToken,
    ) -> Result<(Result<ToolOutput, ToolError>, Duration), Interrupted> {
        let watch = self.watch(&ready.call.id, access, &context.confinement, cancel).await?;
        let (began, started) = (self.shared.evidence.now(), Instant::now());
        let handed = secrets.filter(|want| !want.has_them).map(|want| self.shared.secrets.hand_over(want));
        if let Some(handed) = &handed {
            context.secrets = handed.for_call();
        }
        let of_call = context.secrets.clone();
        let asked = self.waited.so_far();
        let is_held =
            matches!((access, &context.confinement), (Access::Execute { .. }, Confinement::Sandbox { .. }));
        let permissions = &self.shared.parts.permissions;
        let has_ended = permissions.begins(&self.check(&ready.call.name, &ready.input, access));
        let mut outcome = self.drive(ready, context, pieces, cancel).await;
        if let Some(has_ended) = has_ended {
            has_ended();
        }
        let took = started.elapsed().saturating_sub(self.waited.so_far() - asked);
        if let Some(handed) = handed.filter(|_| !of_call.were_taken()) {
            self.shared.secrets.put_back(handed);
        }
        if let (Access::Execute { command, .. }, Ok(ToolOutput { exit_code: Some(code), .. })) =
            (access, &outcome)
        {
            lock(&self.touched).ended(&self.shared.masker.mask(command), *code);
        }
        self.note_evidence(access, &outcome, (began, took), watch).await;
        if let (true, Ok(output)) = (is_held, &mut outcome)
            && output.is_error
        {
            let rule = permissions.kept_by_a_rule(&text_in(&output.content));
            output.told = [output.told.take(), rule].into_iter().flatten().reduce(|a, b| format!("{a}\n{b}"));
        }
        Ok((outcome, took))
    }

    /// Asks for the hosts that a command was refused before it failed. It starts again from the beginning
    /// then, and what it did before it does twice. So only a yes to that very question does it: no rule, no
    /// mode and no hook. Else gives what to tell the model.
    async fn open_hosts(
        self: &Arc<Self>,
        ready: &Ready,
        access: &Access,
        refused: &[String],
        secrets: Option<&SecretWant>,
        cancel: &CancellationToken,
    ) -> Result<(Access, Confinement), String> {
        let told = format!("[The sandbox, not the server, kept it from reaching {}.", refused.join(", "));
        let mut wider = access.clone();
        if let Access::Execute { hosts, .. } = &mut wider {
            hosts.extend_from_slice(refused);
        }
        let check = PermissionCheck {
            secrets: secrets.map(|want| &*want.names).unwrap_or_default(),
            ..self.check(&ready.call.name, &ready.input, &wider)
        };
        let is_open = format!(
            "{told} It may now. It did not run again by itself, so run it again if it can start over.]"
        );
        match self.verdict(&check) {
            Verdict::Deny { reason } => return Err(format!("{told} It did not run again. {reason}]")),
            Verdict::Allow { .. } => return Err(is_open),
            Verdict::Ask { .. } if !self.shared.is_attended() => {
                return Err(format!(
                    "{told} Nobody is here to allow that. The person can, with `sandbox.network.allowedDomains` \
                     in their settings.]"
                ));
            }
            Verdict::Ask { .. } => {}
        }
        match self.permit(ready, &wider, None, secrets, cancel).await {
            Ok(permitted) if permitted.by_a_person => Ok((wider, permitted.confinement)),
            Ok(_) => Err(is_open),
            Err(no) => Err(format!("{told} {}]", text_of(&no))),
        }
    }

    /// Instructions of a folder count from the moment work gets there. They go into the result,
    /// so everything sent before stays as it was.
    async fn tell_instructions(&self, touched: &[PathBuf], result: &mut ToolResult) {
        if let Some(text) = self.told_by(touched).await {
            result.content.push(ToolContent::Text { text: from_program(&text) });
        }
    }

    /// What this agent has to be told because of these files.
    pub(crate) async fn told_by(&self, touched: &[PathBuf]) -> Option<String> {
        if touched.is_empty() {
            return None;
        }
        let around = Arc::clone(&self.shared.parts.surroundings);
        let (agent, touched) = (self.id.clone(), touched.to_vec());
        spawn_blocking(move || around.touched(agent.as_deref(), &touched)).await.ok().flatten()
    }

    /// For a tool that runs without a call of the model.
    pub(crate) fn context_for(self: &Arc<Self>, id: &str) -> ToolContext {
        let (live, _) = mpsc::unbounded_channel();
        self.context(id, live, &lock(&self.turn).clone())
    }

    /// Looks at the files before a command that may write. An error when somebody stopped it while it waited.
    async fn watch(
        &self,
        id: &str,
        access: &Access,
        confinement: &Confinement,
        cancel: &CancellationToken,
    ) -> Result<Option<Box<dyn Watch>>, Interrupted> {
        let writes = match confinement {
            Confinement::None => true,
            Confinement::Sandbox { writable, .. } => !writable.is_empty(),
        };
        let Access::Execute { command, cwd, .. } = access else { return Ok(None) };
        if !writes || self.is_apart() {
            return Ok(None);
        }
        let does = self.shared.parts.permissions.does(command, cwd);
        if does == Does::OnlyReads {
            return Ok(None);
        }
        let (files, agent) = (Arc::clone(&self.shared.parts.files), self.id.clone());
        let (call, command) = (id.to_owned(), command.clone());
        let mut look = spawn_blocking(move || files.watch(agent.as_deref(), &call, &command, does));
        tokio::select! {
            looked = &mut look => return Ok(looked.ok().flatten()),
            () = tokio::time::sleep(UNNOTICED) => {}
        }
        if does == Does::Destroys {
            let text =
                "Saving the project first, so that undo can bring back what this deletes…\n".to_owned();
            self.emit(EventBody::ToolOutputDelta { call_id: id.to_owned(), text });
        }
        tokio::select! {
            looked = &mut look => Ok(looked.ok().flatten()),
            () = cancel.cancelled() => {
                // It never runs, so nothing that changes from now on is its work.
                tokio::spawn(async move {
                    if let Ok(Some(watch)) = look.await {
                        spawn_blocking(move || watch.finish()).await.ok();
                    }
                });
                Err(Interrupted)
            }
        }
    }

    /// Keeps what a call proves or changes, for the receipt.
    async fn note_evidence(
        &self,
        access: &Access,
        outcome: &Result<ToolOutput, ToolError>,
        (began, took): (u64, Duration),
        watch: Option<Box<dyn Watch>>,
    ) {
        // What an agent does in a copy proves nothing about the project.
        if self.is_apart() {
            return;
        }
        let evidence = &self.shared.evidence;
        match (access, outcome) {
            (Access::Write { .. }, Ok(output)) if !output.is_error => evidence.changed(),
            (Access::Execute { command, .. }, outcome) => {
                let goes_on = outcome.as_ref().ok().and_then(|output| output.goes_on.clone());
                let changed = match watch {
                    Some(watch) => match goes_on {
                        Some(goes_on) => self.watch_behind(watch, goes_on).await,
                        None => spawn_blocking(move || watch.finish()).await.ok().flatten(),
                    },
                    None => Some(0),
                };
                lock(&self.touched).ran(changed);
                // When nobody can say what it changed, what was checked before may be worth nothing.
                let changed = changed != Some(0);
                match outcome {
                    // Whoever only looks works in a folder that can't be written, and tests can fail
                    // for that reason alone.
                    Ok(ToolOutput { exit_code: Some(code), .. })
                        if *code != 0 && self.mode() == PermissionMode::Plan => {}
                    Ok(ToolOutput { exit_code: Some(code), content, steps, .. }) => {
                        evidence.ran(command, (*code, steps), &text_in(content), began, changed, took);
                    }
                    _ if changed => evidence.changed(),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// Its command goes on in the background, and the watch with it.
    async fn watch_behind(
        &self,
        mut watch: Box<dyn Watch>,
        GoesOn { id, began_there }: GoesOn,
    ) -> Option<usize> {
        let (watch, changed) = spawn_blocking(move || {
            let changed = watch.goes_on(began_there);
            (watch, changed)
        })
        .await
        .ok()?;
        lock(&self.behind).insert(id.clone(), watch);
        // It can have ended meanwhile, and then nobody else ends the watch.
        if !lock(&self.background).contains_key(&id) {
            self.end_watch(&id);
        }
        changed
    }

    pub(crate) fn end_watch(&self, id: &str) {
        if let Some(watch) = lock(&self.behind).remove(id) {
            let shared = Arc::clone(&self.shared);
            spawn_blocking(move || {
                // What was checked before may be worth nothing now.
                if watch.finish().is_some_and(|changed| changed > 0) {
                    shared.evidence.changed();
                }
            });
        }
    }

    pub(crate) fn context(
        self: &Arc<Self>,
        id: &str,
        live: mpsc::UnboundedSender<String>,
        cancel: &CancellationToken,
    ) -> ToolContext {
        ToolContext {
            call_id: id.to_owned(),
            agent_id: self.id.clone(),
            cwd: self.place.cwd.clone(),
            cancel: cancel.child_token(),
            live,
            commands: Arc::clone(&self.shared.parts.commands),
            // Nothing, until the permission engine has spoken.
            confinement: Confinement::Sandbox {
                writable: Vec::new(),
                unreadable: Vec::new(),
                read_only: vec![],
                readable: vec![],
                without_variables: Vec::new(),
                unix_sockets: vec![],
                network: false,
                only_hosts: None,
                alone: false,
                local_ports: vec![],
            },
            files: Arc::clone(&self.place.files),
            session: Arc::clone(self) as Arc<dyn blinkcode_api::SessionHost>,
            secrets: CallSecrets::default(),
            notes_steps: false,
        }
    }

    async fn before_call(
        self: &Arc<Self>,
        ready: &Ready,
        access: &Access,
        cancel: &CancellationToken,
    ) -> Said {
        if !self.shared.hooks.has("PreToolUse") {
            return Said::default();
        }
        let said = self.call_hooks("PreToolUse", ready, access, json!({}), cancel).await;
        self.stop_if_wanted(&said);
        said
    }

    async fn after_call(
        self: &Arc<Self>,
        ready: &Ready,
        result: &ToolResult,
        took: Duration,
        cancel: &CancellationToken,
    ) -> Said {
        let event = if result.is_error { "PostToolUseFailure" } else { "PostToolUse" };
        if !self.shared.hooks.has(event) {
            return Said::default();
        }
        let text = text_of(result);
        let millis = took.as_millis() as u64;
        let more = if result.is_error {
            json!({"error": text, "is_interrupt": cancel.is_cancelled(), "duration_ms": millis})
        } else {
            json!({"tool_response": {"content": text}, "duration_ms": millis})
        };
        // A failed call touched what it touched; for the rule of a hook its access is enough.
        let said = self.call_hooks(event, ready, &Access::None, more, cancel).await;
        self.stop_if_wanted(&said);
        said
    }

    /// Runs the hooks of an event about one call, with the fields all such events have.
    async fn call_hooks(
        self: &Arc<Self>,
        event: &str,
        ready: &Ready,
        access: &Access,
        more: Value,
        cancel: &CancellationToken,
    ) -> Said {
        let mut fields = ready.for_hooks();
        if let (Some(fields), Value::Object(more)) = (fields.as_object_mut(), more) {
            fields.extend(more);
        }
        // After the call nobody asks any more what it may touch, and a rule still needs the server.
        let of_server = ready.tool.of_server().cloned().map(Access::Mcp);
        let access = of_server.as_ref().unwrap_or(access);
        let check = self.check(&ready.call.name, &ready.input, access);
        let fits = |rule: &str| self.shared.parts.permissions.rule_fits(rule, &check);
        let subjects = names_of(&*ready.tool);
        self.hooks(Moment { event, subjects, fields, fits: &fits }, cancel).await
    }

    /// Once for all calls of an answer.
    async fn after_batch(self: &Arc<Self>, plans: &[Plan], cancel: &CancellationToken) {
        if !self.shared.hooks.has("PostToolBatch") {
            return;
        }
        let calls: Vec<Value> = plans
            .iter()
            .filter_map(|plan| match plan {
                Plan::Run(ready) => Some(ready.for_hooks()),
                Plan::SameAs(_) | Plan::Refused(_) => None,
            })
            .collect();
        let said = self.hooks(Moment::new("PostToolBatch", "", json!({"tool_calls": calls})), cancel).await;
        self.stop_if_wanted(&Said { stop: said.stop.or(said.block), ..Said::default() });
    }

    fn stop_if_wanted(&self, said: &Said) {
        if let Some(text) = &said.stop {
            *lock(&self.stopped) = Some(text.clone());
        }
    }

    /// Runs the tool, passes its live output on, and ends it soon after an interrupt.
    pub(crate) async fn drive(
        &self,
        ready: &Ready,
        context: ToolContext,
        pieces: &mut mpsc::UnboundedReceiver<String>,
        cancel: &CancellationToken,
    ) -> Result<ToolOutput, ToolError> {
        let mut mask = self.shared.masker.stream();
        let show = |text: String| {
            if !text.is_empty() {
                self.emit(EventBody::ToolOutputDelta { call_id: ready.call.id.clone(), text });
            }
        };
        let run = ready.tool.run(ready.input.clone(), context);
        tokio::pin!(run);
        let out_of_time = async {
            cancel.cancelled().await;
            tokio::time::sleep(ready.tool.time_to_stop()).await;
        };
        tokio::pin!(out_of_time);
        let outcome = loop {
            tokio::select! {
                biased;
                outcome = &mut run => break outcome,
                Some(piece) = pieces.recv() => show(mask.push(&piece)),
                () = &mut out_of_time => break Err(ToolError::Interrupted("it did not stop in time and was ended".into())),
            }
        };
        while let Ok(piece) = pieces.try_recv() {
            show(mask.push(&piece));
        }
        show(mask.finish());
        outcome
    }

    /// Lets a call through, or says why not. After a yes the rules are asked once more: a
    /// question can stay open for an hour, and meanwhile a link can lead elsewhere, a rule or the
    /// mode can change. Then the yes was for something else.
    async fn permit(
        self: &Arc<Self>,
        ready: &Ready,
        access: &Access,
        hook: Option<Permission>,
        secrets: Option<&SecretWant>,
        cancel: &CancellationToken,
    ) -> Result<Permitted, ToolResult> {
        let mut by_a_person = false;
        let names = secrets.map(|want| &*want.names).unwrap_or_default();
        // What was said yes to so far: the verdict, and the walls and scripts a secret was shown with.
        let mut agreed: Option<Verdict> = None;
        let mut shown: Option<(Confinement, Option<Vec<ScriptSum>>)> = None;
        loop {
            let check = PermissionCheck {
                mode: self.mode(),
                secrets: names,
                ..self.check(&ready.call.name, &ready.input, access)
            };
            let verdict = self.verdict(&check);
            let confinement = match &verdict {
                Verdict::Deny { reason } => return Err(self.deny(ready, access, reason.clone())),
                Verdict::Allow { confinement, .. } | Verdict::Ask { confinement, .. } => confinement.clone(),
            };
            // Two questions, and neither answer is one to the other.
            let (mut secret, mut card) = (None, None);
            // Anew each time: a question can be open for an hour, and other commands go on beside it.
            let scripts = secrets.and_then(|_| self.scripts(&check));
            if let Some(want) = secrets {
                let store = &self.shared.secrets;
                let held = (&confinement, scripts.as_deref());
                match store.question(self, want, access, held).await {
                    Ok(Question::Named) => {}
                    Ok(Question::Settled(verdict)) => card = verdict.map(|verdict| *verdict),
                    Ok(Question::Ask(wanted)) => {
                        let is_shown = shown.as_ref().is_some_and(|(walls, seen)| {
                            opens_no_more(walls, &confinement) && *seen == scripts
                        });
                        secret = (!is_shown).then_some(wanted);
                    }
                    Err(problem) => return Err(ToolResult::error(&ready.call.id, problem)),
                }
            }
            let is_same =
                |said: &Option<Verdict>| said.as_ref().is_some_and(|said| said.asks_the_same(&verdict));
            let may_run = match &verdict {
                // The yes of a hook answers a question. It never beats a rule that says no, or that wants to be asked.
                Verdict::Ask { answered_by, .. } => {
                    is_same(&agreed)
                        || is_same(&card)
                        || (hook == Some(Permission::Allow) && *answered_by <= AnsweredBy::Hook)
                }
                // A hook that wants the person to decide wants it once.
                _ => agreed.is_some() || hook != Some(Permission::Ask),
            };
            if secret.is_none() && may_run {
                let mut confinement = confinement;
                // Whatever the rules say: another command could send on what this one is told.
                if let (Some(_), Confinement::Sandbox { alone, .. }) = (secrets, &mut confinement) {
                    *alone = true;
                }
                return Ok(Permitted { confinement, by_a_person });
            }
            if secret.is_some() && check.mode == PermissionMode::DontAsk {
                let reason = "In this mode nobody is asked, and the person has not said yes to exactly this \
                              command with this secret.";
                return Err(self.deny(ready, access, reason.into()));
            }
            let a_hook_asks = hook == Some(Permission::Ask);
            let open = Open { verdict: &verdict, may_run, a_hook_asks, secret, scripts: scripts.as_deref() };
            by_a_person = self.ask(ready, access, &open, cancel).await?;
            if open.secret.is_some() {
                shown = Some((confinement, scripts));
            }
            agreed = Some(verdict);
        }
    }

    /// Returns when the person, or a hook in their place, has said yes, and whether it was the person.
    async fn ask(
        self: &Arc<Self>,
        ready: &Ready,
        access: &Access,
        open: &Open<'_>,
        cancel: &CancellationToken,
    ) -> Result<bool, ToolResult> {
        let id = &ready.call.id;
        // What the person refused holds for every agent below, without a new question. The main one
        // may ask again, and then only the person answers.
        let hosts = hosts_of(access);
        let same = format!("{} {} {}", ready.call.name, ready.call.arguments, hosts.join(" "));
        let was_refused = lock(&self.shared.refused).contains(&same);
        let Open { verdict, may_run, a_hook_asks, secret, scripts } = open;
        let (reason, mut suggested_rule, mut answered_by) = match (*verdict).clone() {
            Verdict::Ask { reason, suggested_rule, answered_by, .. } => (reason, suggested_rule, answered_by),
            _ => ("A hook requires approval".into(), None, AnsweredBy::Hook),
        };
        let (destructive, leaves_sandbox, by_mode) = match verdict {
            Verdict::Ask { destructive, leaves_sandbox, by_mode, .. } => {
                (*destructive, *leaves_sandbox, *by_mode)
            }
            _ => (false, false, false),
        };
        let mut reason = if *may_run { String::new() } else { reason };
        if let Some(secret) = secret {
            // A rule would cover more than this one command, and nobody answers for the person.
            (suggested_rule, answered_by) = (None, AnsweredBy::Person);
            reason = format!("{reason} {}", in_words(secret)).trim().to_owned();
        }
        if self.shared.hooks.has("PermissionRequest") {
            let more = json!({"permission_suggestions": suggested_rule.iter().collect::<Vec<_>>()});
            let said = self.call_hooks("PermissionRequest", ready, access, more, cancel).await;
            if let Some(reason) = said.block {
                return Err(self.deny(ready, access, crate::hooks::blocked_call(&reason)));
            }
            if said.permission == Some(Permission::Allow) && answered_by <= AnsweredBy::RequestHook {
                return Ok(false);
            }
        }
        let unasked = self.shared.parts.permissions.refuses_questions();
        let unasked =
            unasked.or_else(|| (!self.shared.is_attended()).then(|| "this run can't ask for it".into()));
        if let Some(why) = unasked {
            let end = if reason.ends_with(['.', '?', '!']) { "" } else { "." };
            return Err(self.deny(ready, access, format!("This needs approval, and {why}. {reason}{end}")));
        }
        if self.id.is_some() && was_refused {
            let reason = "This call was already declined in this session".into();
            return Err(self.deny(ready, access, reason));
        }
        let others = self.others_here().filter(|_| destructive);
        let reason = others.map_or(reason.clone(), |others| format!("{reason} {others}"));
        let title = format!("{} needs approval", names_of(&*ready.tool)[0]);
        let fields = json!({"notification_type": "permission_prompt", "message": reason, "title": title});
        self.hooks_aside("Notification", vec!["permission_prompt".into()], fields);
        let question = PermissionQuestion {
            call: &ready.call,
            input: &ready.input,
            access,
            reason,
            suggested_rule,
            destructive,
            leaves_sandbox,
            // The mode is never all there is to say about a secret.
            by_mode: by_mode && !a_hook_asks && secret.is_none(),
            secret: secret.clone(),
        };
        let answered = self.shared.ask_permission(self, question, cancel).await;
        let by_a_person = answered.as_ref().is_some_and(Answered::by_a_person);
        match answered {
            None if !hosts.is_empty() => {
                Err(ToolResult::error(id, "The user interrupted the work before it ran again."))
            }
            None => Err(not_run(id)),
            Some(answered) => match answered.decision {
                Decision::Allow => Ok(by_a_person),
                Decision::AllowAlways { scope, .. } => {
                    if let (
                        Some(secret),
                        Verdict::Allow { confinement, .. } | Verdict::Ask { confinement, .. },
                    ) = (secret, verdict)
                        && let Some(problem) = self
                            .shared
                            .secrets
                            .allow(&secret.names, access, (confinement, *scripts), scope)
                            .await
                    {
                        self.emit(EventBody::Notice { text: problem });
                    }
                    Ok(by_a_person)
                }
                Decision::Deny { feedback } => {
                    lock(&self.shared.refused).insert(same);
                    Err(ToolResult::error(id, words_of_refusal(feedback, !hosts.is_empty())))
                }
            },
        }
    }

    fn deny(self: &Arc<Self>, ready: &Ready, access: &Access, reason: String) -> ToolResult {
        if self.mode() == PermissionMode::Auto {
            let mut fields = ready.for_hooks();
            fields["reason"] = reason.clone().into();
            self.hooks_aside("PermissionDenied", names_of(&*ready.tool), fields);
        }
        self.emit(EventBody::PermissionDenied {
            call: ready.call.clone(),
            access: access.clone(),
            reason: reason.clone(),
        });
        let again = if hosts_of(access).is_empty() { "" } else { " again" };
        ToolResult::error(&ready.call.id, format!("Not allowed, so it was not run{again}. {reason}"))
    }

    pub fn refuse(&self, call: &ToolCall, reason: &str) -> ToolResult {
        self.finish(&call.id, ToolResult::error(&call.id, reason), Duration::ZERO, None)
    }

    fn repeat(&self, call: &ToolCall, first: Option<&ToolResult>) -> ToolResult {
        let mut result = first.cloned().unwrap_or_else(|| ToolResult::error(&call.id, "It was not run."));
        result.call_id.clone_from(&call.id);
        let note =
            "This was the same call as an earlier one in this answer, so it ran only once. Its result:";
        result.content.insert(0, ToolContent::Text { text: note.into() });
        self.finish(&call.id, result, Duration::ZERO, None)
    }

    /// Every call ends here, once, whether it ran or not.
    fn finish(&self, id: &str, mut result: ToolResult, took: Duration, display: Option<Value>) -> ToolResult {
        // Esc came before it, and the screen says that in its own words.
        let is_stopped = display.is_none() && result == not_run(id);
        let display = display.or_else(|| is_stopped.then(|| json!({"stopped": true, "words": ""})));
        clean(&mut result, &self.shared.masker);
        self.emit(EventBody::ToolFinished {
            call_id: id.to_owned(),
            result: result.clone(),
            duration_ms: took.as_millis() as u64,
            display: display.map(|value| masked(value, &self.shared.masker)),
        });
        result
    }
}

impl Ready {
    /// What a hook is told of the call, with the name that Claude Code has for the tool.
    fn for_hooks(&self) -> Value {
        json!({
            "tool_name": names_of(&*self.tool)[0],
            "tool_input": self.input,
            "tool_use_id": self.call.id,
        })
    }

    /// The same call with other arguments, checked like the model's own.
    fn with_input(&self, input: Value) -> Result<Self, String> {
        let input = self.tool.prepare(input).map_err(|error| error.to_string())?;
        let call = ToolCall { arguments: input.to_string(), ..self.call.clone() };
        Ok(Self { call, tool: Arc::clone(&self.tool), only_reads: self.tool.runs_in_parallel(&input), input })
    }
}

/// Says how many texts at the end of a result are ours for the model, so that the screen can leave them out.
fn with_told(display: Option<Value>, told: usize) -> Option<Value> {
    if told == 0 {
        return display;
    }
    let mut display = display.filter(Value::is_object).unwrap_or_else(|| json!({}));
    display["told"] = told.into();
    Some(display)
}

/// Adds what hooks said about a call to its result.
fn add_words(result: &mut ToolResult, before: Vec<String>, after: Said) {
    if let Some(output) = after.updated_output {
        result.content = vec![ToolContent::Text { text: output }];
    }
    let mut add = |text: String| result.content.push(ToolContent::Text { text });
    before
        .into_iter()
        .chain(after.context)
        .for_each(|text| add(format!("From a hook of the person: {text}")));
    if let Some(reason) = after.block {
        add(format!("A hook of the person objects to what this call did: {reason}"));
    }
}

fn text_of(result: &ToolResult) -> String {
    text_in(&result.content)
}

fn text_in(content: &[ToolContent]) -> String {
    let texts = content.iter().filter_map(|content| match content {
        ToolContent::Text { text } => Some(text.as_str()),
        ToolContent::Image { .. } => None,
    });
    texts.collect::<Vec<_>>().join("\n")
}

/// Those that the call was refused in the run before.
fn hosts_of(access: &Access) -> &[String] {
    if let Access::Execute { hosts, .. } = access { hosts } else { &[] }
}

/// New ones only: whoever has a yes for a host and still doesn't reach it isn't asked again.
fn refused_hosts(outcome: &Result<ToolOutput, ToolError>, access: &Access) -> Vec<String> {
    let known = hosts_of(access);
    let refused = outcome.iter().filter(|output| output.is_error).flat_map(|output| &output.refused_hosts);
    refused.filter(|host| !known.contains(host)).cloned().collect()
}

fn words_of_refusal(feedback: Option<String>, is_again: bool) -> String {
    if is_again {
        let words = feedback.filter(|text| !text.trim().is_empty());
        let words = words.map(|words| format!(" They said: {words}")).unwrap_or_default();
        return format!("The person said no to that, so it did not run again.{words}");
    }
    match feedback.filter(|text| !text.trim().is_empty()) {
        Some(words) => format!("The person said no to this call, so it was not run. They said: {words}"),
        None => {
            "The person said no to this call, so it was not run. Don't try the same thing in another way. \
                 Ask what they want instead, or go on with something else."
                .into()
        }
    }
}

fn not_run(id: &str) -> ToolResult {
    ToolResult::error(id, "Interrupted by the user before it ran.")
}

fn to_result(
    id: &str,
    outcome: Result<ToolOutput, ToolError>,
    interrupted: bool,
) -> (ToolResult, Option<Value>) {
    match outcome {
        Ok(output) => {
            let mut content = output.content;
            if interrupted {
                let text = "The user interrupted the work while this ran.".into();
                content.push(ToolContent::Text { text });
            }
            (ToolResult { call_id: id.into(), content, is_error: output.is_error }, output.display)
        }
        Err(ToolError::Failed(text)) => (ToolResult::error(id, text), None),
        Err(ToolError::Interrupted(text)) => stopped(id, &text, json!({"words": text})),
        Err(ToolError::Stopped(output)) => {
            stopped(id, &text_in(&output.content), output.display.unwrap_or_else(|| json!({})))
        }
    }
}

/// To the model it is an error. The screen doesn't call it one, because somebody wanted it.
fn stopped(id: &str, text: &str, mut display: Value) -> (ToolResult, Option<Value>) {
    display["stopped"] = true.into();
    (ToolResult::error(id, format!("Interrupted by the user; it may have partly run: {text}")), Some(display))
}

/// Makes a result fit for the model, the screen and the disk.
fn clean(result: &mut ToolResult, masker: &Masker) {
    for content in &mut result.content {
        let ToolContent::Text { text } = content else { continue };
        if text.contains('\0') {
            *text = text.replace('\0', "\u{fffd}");
        }
        if let std::borrow::Cow::Owned(hidden) = masker.mask(text) {
            *text = hidden;
        }
        shorten(text);
    }
    result.content.retain(|content| !matches!(content, ToolContent::Text { text } if text.trim().is_empty()));
    if result.content.is_empty() {
        result.content.push(ToolContent::Text { text: "(no output)".into() });
    }
}

/// Keeps a third from the start and two thirds from the end, where errors usually are.
fn shorten(text: &mut String) {
    if text.len() <= LONGEST_RESULT {
        return;
    }
    let mut head = LONGEST_RESULT / 3;
    while !text.is_char_boundary(head) {
        head -= 1;
    }
    let mut tail = text.len() - LONGEST_RESULT * 2 / 3;
    while !text.is_char_boundary(tail) {
        tail += 1;
    }
    let left_out = format!("\n[{} bytes left out here]\n", tail - head);
    text.replace_range(head..tail, &left_out);
}

pub(crate) fn masked(value: Value, masker: &Masker) -> Value {
    match value {
        Value::String(text) => Value::String(masker.mask(&text).into_owned()),
        Value::Array(items) => items.into_iter().map(|item| masked(item, masker)).collect(),
        Value::Object(fields) => {
            fields.into_iter().map(|(name, item)| (name, masked(item, masker))).collect()
        }
        other => other,
    }
}

fn hinted(mut result: ToolResult, plan: &Plan, guard: &mut LoopGuard) -> ToolResult {
    if let Plan::Run(ready) = plan
        && let Some(text) = guard.record(&ready.call.name, &ready.input, &result, ready.only_reads)
    {
        result.content.push(ToolContent::Text { text });
    }
    result
}

/// The places a yes opened for one call. They close with it, because the next call of this agent can have the same
/// id.
struct AllowedPlaces {
    files: Arc<dyn Files>,
    agent: Option<String>,
    call: String,
}

impl AllowedPlaces {
    fn of(files: &Arc<dyn Files>, agent: Option<String>, call: &str, places: &[PathBuf]) -> Self {
        files.allow(agent.as_deref(), call, places);
        Self { files: Arc::clone(files), agent, call: call.to_owned() }
    }
}

impl Drop for AllowedPlaces {
    fn drop(&mut self) {
        self.files.allow(self.agent.as_deref(), &self.call, &[]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_huge_result_keeps_its_start_and_its_end() {
        let mut text = format!("start{}end", "é".repeat(LONGEST_RESULT));
        shorten(&mut text);
        assert!(text.starts_with("start") && text.ends_with("end") && text.contains("bytes left out here"));
        assert!(text.len() < LONGEST_RESULT + 100);
    }

    /// MODEL-132, MODEL-134, MODEL-301
    #[test]
    fn a_result_is_clean_before_anyone_reads_it() {
        let mut result = ToolResult::ok("c", "a\0b blnk_ak_TESTTESTTEST");
        clean(&mut result, &Masker::default());
        assert_eq!(result, ToolResult::ok("c", "a\u{fffd}b blnk_ak_[hidden]"));
        let mut empty = ToolResult { call_id: "c".into(), content: Vec::new(), is_error: false };
        clean(&mut empty, &Masker::default());
        assert_eq!(empty, ToolResult::ok("c", "(no output)"));
    }
}
