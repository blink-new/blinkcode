//! Runs the tool calls of one answer and gives back exactly one result for each, in order.

use std::{
    path::PathBuf,
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

use blinkcode_api::{Confinement, Tool, ToolContext, ToolError, ToolOutput};
use blinkcode_protocol::{
    Access, AnsweredBy, Decision, EventBody, Masker, PermissionMode, ToolCall, ToolContent, ToolResult,
};
use serde_json::{Value, json};
use tokio::{
    sync::{Semaphore, mpsc},
    task::{JoinSet, spawn_blocking},
};
use tokio_util::sync::CancellationToken;

use crate::{
    Files, PermissionCheck, Verdict, Watch,
    agent::from_program,
    arguments::parse_arguments,
    crew::TASK,
    hooks::{
        Moment, Permission, Said,
        given::{self, Ran},
        moments::STEPS,
    },
    host::{AgentHost, Answered, PermissionQuestion},
    lock,
    loop_guard::LoopGuard,
};

/// A hook can change the call, or what is asked about it, with every yes. It would never end.
const MOST_YESES: usize = 3;
/// Calls that only read run side by side, up to this many.
const SIDE_BY_SIDE: usize = 10;
/// A last line of defence. Tools limit their results far below this and say where the rest is.
const LONGEST_RESULT: usize = 400_000;

/// What came of the calls of one answer.
pub(crate) struct CallsDone {
    pub results: Vec<ToolResult>,
    /// What hooks said about all calls together, for the model.
    pub notes: Vec<String>,
    /// Every call was unreadable, so the answer brought the work no further.
    pub all_unreadable: bool,
}

pub(crate) enum Plan {
    Run(Ready),
    /// The same writing call as an earlier one of this answer.
    SameAs(usize),
    /// Not run, with the reason for the model.
    Refused(String),
}

/// What a hook decided about a call before it runs.
struct Word {
    permission: Option<Permission>,
    /// Why the person is to decide.
    why: Option<String>,
    /// How often a hook has said yes to a question about this call.
    yeses: usize,
}

enum Permitted {
    AsItIs(Confinement),
    /// A hook said yes to other arguments. The rules look at these again.
    Changed(Value),
}

/// How a question about a call ended, when it was no no.
enum Asked {
    /// The person, or a hook in their place, has said yes.
    Yes,
    /// A new rule or mode ended it, which is nobody's yes: the call has to be looked at anew.
    LookAgain,
    /// A hook said yes to other arguments.
    Other(Value),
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
        let notes = self.after_batch(&plans, &results, cancel).await;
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
        CallsDone { results, notes, all_unreadable }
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
            lock(&self.touched).wrote(written(&access), false);
            let text = format!("A hook of the person refused this call, so it was not run. {reason}");
            return self.finish(&id, refused(text), Duration::ZERO, None);
        }
        let mut changed = before.updated_input.take();
        let mut word = Word { permission: before.permission, why: before.asks.take(), yeses: 0 };
        // A changed call goes the whole way again, so what is asked is what runs.
        loop {
            if let Some(input) = changed.take() {
                match ready.changed(input, &context) {
                    Ok(changed) => (ready, access) = changed,
                    Err(error) => {
                        let text = format!("A hook changed this call into one that can't run: {error}");
                        return self.finish(&id, refused(text), Duration::ZERO, None);
                    }
                }
            }
            match self.permit(&ready, &access, &mut word, &cancel).await {
                Ok(Permitted::AsItIs(confinement)) => break context.confinement = confinement,
                Ok(Permitted::Changed(input)) => {
                    changed = Some(input);
                    word = Word { permission: Some(Permission::Allow), why: None, ..word };
                }
                Err(refusal) => {
                    lock(&self.touched).wrote(written(&access), false);
                    return self.finish(&id, refusal, Duration::ZERO, None);
                }
            }
        }
        if ready.call.name == STEPS {
            let mut input = ready.input.clone();
            before.context.extend(self.ask_about_steps(&mut input, &cancel).await);
            if input != ready.input {
                // Only its own list is shorter or more open now, so nothing new is asked.
                match ready.with_input(input) {
                    Ok(changed) => ready = changed,
                    Err(error) => return self.finish(&id, refused(error), Duration::ZERO, None),
                }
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
        let title = self.shared.masker.mask(&ready.tool.title(&ready.input)).into_owned();
        self.tool_calls.fetch_add(1, Ordering::Relaxed);
        self.emit(EventBody::ToolStarted { call: ready.call.clone(), access: access.clone(), title });
        let touched = match &access {
            Access::Read { paths } | Access::Write { paths } => paths.clone(),
            _ => Vec::new(),
        };
        let watch = self.watch(&id, &access, &context.confinement).await;
        let began = self.shared.evidence.now();
        let started = Instant::now();
        let outcome = self.drive(&ready, context, &mut pieces, &cancel).await;
        let took = started.elapsed();
        if let (Access::Execute { command, .. }, Ok(ToolOutput { exit_code: Some(code), .. })) =
            (&access, &outcome)
        {
            lock(&self.touched).ended(&self.shared.masker.mask(command), *code);
        }
        self.note_evidence(&access, &outcome, began, watch).await;
        let exit_code = outcome.as_ref().ok().and_then(|output| output.exit_code);
        let (mut result, display) = to_result(&id, outcome, cancel.is_cancelled());
        lock(&self.touched).wrote(written(&access), !result.is_error);
        let ran = Ran {
            name: &ready.call.name,
            input: &ready.input,
            access: &access,
            result: &result,
            display: display.as_ref(),
            exit_code,
            took,
        };
        let after = self.after_call(&ready, &ran, &cancel).await;
        if let Some(to) = display.as_ref().and_then(|display| display["moved_to"].as_str()) {
            self.moved_to(to.into());
        }
        if !result.is_error {
            self.tell_instructions(&touched, &mut result).await;
            self.hear_news();
        }
        add_words(&mut result, before.context, after);
        self.finish(&id, result, took, display)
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

    /// Looks at the files before a command that may write.
    async fn watch(&self, id: &str, access: &Access, confinement: &Confinement) -> Option<Box<dyn Watch>> {
        let writes = match confinement {
            Confinement::None => true,
            Confinement::Sandbox { writable, .. } => !writable.is_empty(),
        };
        let Access::Execute { command, .. } = access else { return None };
        if !writes || self.is_apart() {
            return None;
        }
        let (files, agent) = (Arc::clone(&self.shared.parts.files), self.id.clone());
        let (id, command) = (id.to_owned(), command.clone());
        spawn_blocking(move || files.watch(agent.as_deref(), &id, &command)).await.ok().flatten()
    }

    /// Keeps what a call proves or changes, for the receipt.
    async fn note_evidence(
        &self,
        access: &Access,
        outcome: &Result<ToolOutput, ToolError>,
        began: u64,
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
                let changed = match watch {
                    Some(watch) => spawn_blocking(move || watch.finish()).await.unwrap_or_default(),
                    None => 0,
                };
                lock(&self.touched).ran(changed);
                match outcome {
                    // Whoever only looks works in a folder that can't be written, and tests can fail
                    // for that reason alone.
                    Ok(ToolOutput { exit_code: Some(code), .. })
                        if *code != 0 && self.mode() == PermissionMode::Plan => {}
                    Ok(ToolOutput { exit_code: Some(code), content, .. }) => {
                        evidence.ran(command, *code, &given::texts(content), began, changed > 0);
                    }
                    _ if changed > 0 => evidence.changed(),
                    _ => {}
                }
            }
            _ => {}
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
                unix_sockets: vec![],
                network: false,
                only_hosts: None,
            },
            files: Arc::clone(&self.place.files),
            session: Arc::clone(self) as Arc<dyn blinkcode_api::SessionHost>,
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

    async fn after_call(self: &Arc<Self>, ready: &Ready, ran: &Ran<'_>, cancel: &CancellationToken) -> Said {
        let event = if ran.result.is_error { "PostToolUseFailure" } else { "PostToolUse" };
        if !self.shared.hooks.has(event) {
            return Said::default();
        }
        let millis = ran.took.as_millis() as u64;
        let more = if ran.result.is_error {
            json!({"error": ran.error(), "is_interrupt": cancel.is_cancelled(), "duration_ms": millis})
        } else {
            json!({"tool_response": ran.response(self), "duration_ms": millis})
        };
        let said = self.call_hooks(event, ready, ran.access, more, cancel).await;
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
        let mut fields = given::call(&ready.call.name, &ready.input, access);
        // A question is about a call that isn't one yet.
        if event != "PermissionRequest" {
            fields.insert("tool_use_id".into(), json!(ready.call.id));
        }
        if let Value::Object(more) = more {
            fields.extend(more);
        }
        let fields = Value::Object(fields);
        let check = self.check(&ready.call.name, &ready.input, access);
        let fits = |rule: &str| self.shared.parts.permissions.rule_fits(rule, &check);
        self.hooks(Moment { event, subject: &ready.call.name, fields, fits: &fits }, cancel).await
    }

    /// Once for all calls of an answer. Gives what the model should know.
    async fn after_batch(
        self: &Arc<Self>,
        plans: &[Plan],
        results: &[Option<ToolResult>],
        cancel: &CancellationToken,
    ) -> Vec<String> {
        if !self.shared.hooks.has("PostToolBatch") {
            return Vec::new();
        }
        let calls: Vec<Value> = plans
            .iter()
            .zip(results)
            .filter_map(|(plan, result)| {
                let Plan::Run(ready) = plan else { return None };
                let access = ready.tool.access(&ready.input, &self.context_for(&ready.call.id));
                let mut call = given::call(&ready.call.name, &ready.input, &access.unwrap_or(Access::None));
                call.insert("tool_use_id".into(), json!(ready.call.id));
                if let Some(result) = result {
                    call.insert("tool_response".into(), json!(given::texts(&result.content)));
                }
                Some(Value::Object(call))
            })
            .collect();
        let said = self.hooks(Moment::new("PostToolBatch", "", json!({"tool_calls": calls})), cancel).await;
        self.stop_if_wanted(&Said { stop: said.stop.or(said.block), ..Said::default() });
        said.context.into_iter().map(|text| format!("From a hook of the person: {text}")).collect()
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
        hook: &mut Word,
        cancel: &CancellationToken,
    ) -> Result<Permitted, ToolResult> {
        let mut agreed: Option<Verdict> = None;
        loop {
            let check =
                PermissionCheck { mode: self.mode(), ..self.check(&ready.call.name, &ready.input, access) };
            let verdict = self.verdict(&check);
            let is_agreed = agreed.as_ref().is_some_and(|agreed| agreed.asks_the_same(&verdict));
            match &verdict {
                Verdict::Deny { reason } => return Err(self.deny(ready, access, reason.clone())),
                Verdict::Ask { confinement, .. } if is_agreed => {
                    return Ok(Permitted::AsItIs(confinement.clone()));
                }
                // A hook that wants the person to decide wants it once.
                Verdict::Allow { confinement, .. }
                    if agreed.is_some() || hook.permission != Some(Permission::Ask) =>
                {
                    return Ok(Permitted::AsItIs(confinement.clone()));
                }
                // The yes of a hook answers a question. It never beats a rule that says no.
                Verdict::Ask { confinement, answered_by, .. }
                    if hook.permission == Some(Permission::Allow) && *answered_by <= AnsweredBy::Hook =>
                {
                    return Ok(Permitted::AsItIs(confinement.clone()));
                }
                _ => match self.ask(ready, access, (&verdict, hook), cancel).await? {
                    Asked::Yes => agreed = Some(verdict),
                    Asked::LookAgain => agreed = None,
                    // The rules look at a changed call from the start.
                    Asked::Other(input) => return Ok(Permitted::Changed(input)),
                },
            }
        }
    }

    /// Returns when the question ended without a no.
    async fn ask(
        self: &Arc<Self>,
        ready: &Ready,
        access: &Access,
        (verdict, hook): (&Verdict, &mut Word),
        cancel: &CancellationToken,
    ) -> Result<Asked, ToolResult> {
        let id = &ready.call.id;
        // What the person refused holds for every agent below, without a new question. The main one
        // may ask again, and then only the person answers.
        let same = format!("{} {}", ready.call.name, ready.call.arguments);
        let was_refused = lock(&self.shared.refused).contains(&same);
        let (reason, suggested_rule, destructive, answered_by) = match verdict.clone() {
            Verdict::Ask { reason, suggested_rule, destructive, answered_by, .. } => {
                (reason, suggested_rule, destructive, answered_by)
            }
            _ => {
                let why = hook.why.as_ref().map(|why| format!(" {why}")).unwrap_or_default();
                (format!("A hook wants you to decide.{why}"), None, false, AnsweredBy::Hook)
            }
        };
        if self.shared.hooks.has("PermissionRequest") {
            let suggested: Vec<Value> = suggested_rule.iter().map(|rule| given::suggestion(rule)).collect();
            let more = json!({ "permission_suggestions": suggested });
            let said = self.call_hooks("PermissionRequest", ready, access, more, cancel).await;
            self.stop_if_wanted(&said);
            if let Some(reason) = said.block {
                return Err(self.deny(ready, access, format!("A hook of the person said no. {reason}")));
            }
            if said.permission == Some(Permission::Allow) && answered_by <= AnsweredBy::Hook {
                hook.yeses += 1;
                if hook.yeses > MOST_YESES {
                    let name = said.allowed_by.unwrap_or_default();
                    let reason = format!(
                        "The hook `{name}` said yes, and each time there was another question by then. After \
                         {MOST_YESES} times that is a no."
                    );
                    return Err(self.deny(ready, access, reason));
                }
                // The yes is for the call as the hook wants it, and for no other.
                let other = said.updated_input.filter(|input| !ready.is(input, access));
                return Ok(other.map_or(Asked::Yes, Asked::Other));
            }
        }
        if !self.shared.is_attended() {
            let reason = format!("It needs a person's permission, and nobody is here to give it. {reason}");
            return Err(self.deny(ready, access, reason));
        }
        if self.id.is_some() && was_refused {
            let reason = "The person already said no to exactly this call in this session.".into();
            return Err(self.deny(ready, access, reason));
        }
        let title = format!("{} needs your permission", ready.call.name);
        let fields = json!({"notification_type": "permission_prompt", "message": reason, "title": title});
        self.hooks_aside("Notification", "permission_prompt".into(), fields);
        let question = PermissionQuestion {
            call: &ready.call,
            input: &ready.input,
            access,
            reason,
            suggested_rule,
            destructive,
            of_hook: !matches!(verdict, Verdict::Ask { .. }),
        };
        match self.shared.ask_permission(self, question, cancel).await {
            None => Err(not_run(id)),
            Some(Answered::Settled { .. }) => Ok(Asked::LookAgain),
            Some(Answered::Person { decision: Decision::Deny { feedback }, .. }) => {
                lock(&self.shared.refused).insert(same);
                Err(ToolResult::error(id, words_of_refusal(feedback)))
            }
            Some(Answered::Person { .. }) => Ok(Asked::Yes),
        }
    }

    fn deny(self: &Arc<Self>, ready: &Ready, access: &Access, reason: String) -> ToolResult {
        if self.mode() == PermissionMode::Auto {
            let mut fields = given::call(&ready.call.name, &ready.input, access);
            fields.insert("tool_use_id".into(), json!(ready.call.id));
            fields.insert("reason".into(), json!(reason));
            self.hooks_aside("PermissionDenied", ready.call.name.clone(), Value::Object(fields));
        }
        self.emit(EventBody::PermissionDenied {
            call: ready.call.clone(),
            access: access.clone(),
            reason: reason.clone(),
        });
        ToolResult::error(&ready.call.id, format!("Not allowed, so it was not run. {reason}"))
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
    /// The same call with other arguments, checked like the model's own.
    fn with_input(&self, input: Value) -> Result<Self, String> {
        let input = self.tool.prepare(input).map_err(|error| error.to_string())?;
        let call = ToolCall { arguments: input.to_string(), ..self.call.clone() };
        Ok(Self { call, tool: Arc::clone(&self.tool), only_reads: self.tool.runs_in_parallel(&input), input })
    }

    /// What a hook made of the call, and what that touches.
    fn changed(&self, input: Value, context: &ToolContext) -> Result<(Self, Access), String> {
        let ready = self.with_input(given::changed_input(&self.call.name, input))?;
        let access = ready.tool.access(&ready.input, context).map_err(|error| error.to_string())?;
        Ok((ready, access))
    }

    /// Whether a hook gave the arguments back as it got them.
    fn is(&self, input: &Value, access: &Access) -> bool {
        given::call(&self.call.name, &self.input, access).get("tool_input") == Some(input)
    }
}

/// The files a call would change.
fn written(access: &Access) -> &[PathBuf] {
    if let Access::Write { paths } = access { paths } else { &[] }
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

fn words_of_refusal(feedback: Option<String>) -> String {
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
        Err(ToolError::Interrupted(text)) => {
            (ToolResult::error(id, format!("Interrupted by the user; it may have partly run: {text}")), None)
        }
    }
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

fn masked(value: Value, masker: &Masker) -> Value {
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
