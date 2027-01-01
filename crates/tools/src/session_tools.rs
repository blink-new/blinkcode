//! Tools that change nothing by themselves: the session does the work.

use std::sync::Arc;

use blinkcode_api::{AgentRequest, Isolation, Tool, ToolContext, ToolError, ToolOutput};
use blinkcode_protocol::{Access, Question, QuestionOption, Todo, TodoStatus, ToolSpec};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    args::parse,
    tool::{Form, from_spec, quiet, shown, spec},
};

pub fn all() -> Vec<Arc<dyn Tool>> {
    vec![
        Arc::new(TodoWrite::new()),
        Arc::new(AskUserQuestion::new()),
        Arc::new(ExitPlanMode::new()),
        Arc::new(Task::new()),
        Arc::new(Skill::new()),
        Arc::new(ToolSearch::new()),
        Arc::new(CallTool::new()),
    ]
}

struct TodoWrite {
    spec: Form,
}

#[derive(Deserialize)]
struct TodoArgs {
    todos: Vec<TodoArg>,
}

#[derive(Deserialize)]
struct TodoArg {
    content: String,
    #[serde(default)]
    status: Option<String>,
}

impl TodoWrite {
    fn new() -> Self {
        let status = ["pending", "in_progress", "completed"];
        Self {
            spec: spec(
                "TodoWrite",
                "Replace your to-do list, for work of several steps. Complete each as soon as it is done.",
                json!({"todos": {"type": "array", "items": {
                    "type": "object",
                    "properties": {
                        "content": {"type": "string"},
                        "status": {"type": "string", "enum": status},
                    },
                    "required": ["content"],
                }}}),
                &["todos"],
            ),
        }
    }
}

#[async_trait::async_trait]
impl Tool for TodoWrite {
    fn spec(&self) -> &ToolSpec {
        self.spec.sent()
    }

    fn prepare(&self, mut input: Value) -> Result<Value, ToolError> {
        // `protocol` and some models say `done`.
        for todo in input["todos"].as_array_mut().into_iter().flatten() {
            if todo["status"] == "done" {
                todo["status"] = json!("completed");
            }
        }
        crate::args::prepare(&self.spec, input)
    }

    fn access(&self, _input: &Value, _context: &ToolContext) -> Result<Access, ToolError> {
        Ok(Access::None)
    }

    fn title(&self, input: &Value) -> String {
        let todos = input["todos"].as_array().map(Vec::as_slice).unwrap_or_default();
        let done = todos.iter().filter(|todo| todo["status"] == "completed").count();
        format!("{done} of {} done", todos.len())
    }

    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let args: TodoArgs = parse(&self.spec, input)?;
        let todos: Vec<Todo> = args
            .todos
            .into_iter()
            .map(|todo| Todo {
                text: todo.content,
                status: match todo.status.as_deref() {
                    Some("in_progress") => TodoStatus::InProgress,
                    Some("completed") => TodoStatus::Done,
                    _ => TodoStatus::Pending,
                },
            })
            .collect();
        let done = todos.iter().filter(|todo| todo.status == TodoStatus::Done).count();
        let text = format!("Saved. {done} of {} done.", todos.len());
        context.session.set_todos(todos);
        Ok(ToolOutput::text(text))
    }
}

struct AskUserQuestion {
    spec: Form,
}

#[derive(Deserialize)]
struct AskArgs {
    questions: Vec<AskArg>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AskArg {
    question: String,
    #[serde(default)]
    header: String,
    options: Vec<OptionArg>,
    #[serde(default)]
    multi_select: bool,
}

#[derive(Deserialize)]
struct OptionArg {
    label: String,
    #[serde(default)]
    description: String,
}

impl AskUserQuestion {
    fn new() -> Self {
        let option = json!({
            "type": "object",
            "properties": {"label": {"type": "string"}, "description": {"type": "string"}},
            "required": ["label"],
        });
        Self {
            spec: spec(
                "AskUserQuestion",
                "Ask what only the person can decide. Best option first.",
                json!({"questions": {"type": "array", "minItems": 1, "maxItems": 4, "items": {
                    "type": "object",
                    "properties": {
                        "question": {"type": "string"},
                        "header": quiet(json!({"type": "string"})),
                        "options": {"type": "array", "minItems": 2, "maxItems": 4, "items": option},
                        "multiSelect": quiet(json!({"type": "boolean"})),
                    },
                    "required": ["question", "options"],
                }}}),
                &["questions"],
            ),
        }
    }
}

#[async_trait::async_trait]
impl Tool for AskUserQuestion {
    from_spec!();

    fn access(&self, _input: &Value, _context: &ToolContext) -> Result<Access, ToolError> {
        Ok(Access::None)
    }

    fn title(&self, input: &Value) -> String {
        shown(&input["questions"][0], "question")
    }

    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let args: AskArgs = parse(&self.spec, input)?;
        let asked: Vec<String> = args.questions.iter().map(|q| q.question.clone()).collect();
        let questions = args
            .questions
            .into_iter()
            .map(|q| Question {
                question: q.question,
                header: q.header,
                options: q
                    .options
                    .into_iter()
                    .map(|o| QuestionOption { label: o.label, description: o.description })
                    .collect(),
                multi_select: q.multi_select,
            })
            .collect();
        let answers = tokio::select! {
            answers = context.session.ask(questions) => answers?,
            () = context.cancel.cancelled() => {
                return Err(ToolError::Failed("Nobody answered the question. Nothing was run.".into()));
            }
        };
        let lines: Vec<String> = asked
            .iter()
            .enumerate()
            .map(|(index, question)| {
                let answer = answers.get(index).map_or("(no answer)", String::as_str);
                format!("{question}\n→ {answer}")
            })
            .collect();
        Ok(ToolOutput::text(lines.join("\n")))
    }
}

struct ExitPlanMode {
    spec: Form,
}

#[derive(Deserialize)]
struct PlanArgs {
    plan: String,
}

impl ExitPlanMode {
    fn new() -> Self {
        Self {
            spec: spec(
                "ExitPlanMode",
                "In plan mode: show the finished plan (Markdown) for approval. Not for answers \
                 to questions.",
                json!({"plan": {"type": "string"}}),
                &["plan"],
            ),
        }
    }
}

#[async_trait::async_trait]
impl Tool for ExitPlanMode {
    from_spec!();

    fn access(&self, _input: &Value, _context: &ToolContext) -> Result<Access, ToolError> {
        Ok(Access::None)
    }

    fn title(&self, _input: &Value) -> String {
        "Plan for approval".to_owned()
    }

    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let args: PlanArgs = parse(&self.spec, input)?;
        if args.plan.trim().is_empty() {
            return Err(crate::args::refusal(&self.spec, &["`plan` is empty".to_owned()]));
        }
        tokio::select! {
            // It ends with the turn by itself, and says so to everybody who shows the plan.
            biased;
            decided = context.session.propose_plan(args.plan) => decided,
            () = context.cancel.cancelled() => {
                Err(ToolError::Failed("Nobody approved the plan. It was only shown, so nothing was changed.".into()))
            }
        }
    }
}

struct Task {
    spec: Form,
}

#[derive(Deserialize)]
struct TaskArgs {
    #[serde(default)]
    description: String,
    prompt: String,
    subagent_type: Option<String>,
    model: Option<String>,
    #[serde(default)]
    run_in_background: bool,
    isolation: Option<String>,
    resume: Option<String>,
}

impl Task {
    fn new() -> Self {
        Self {
            spec: spec(
                "Task",
                "Give separate work to a subagent. It knows only `prompt`. Several in one answer run side by side.",
                json!({
                    "description": {"type": "string"},
                    "prompt": {"type": "string"},
                    "subagent_type": {"type": "string"},
                    "model": quiet(json!({"type": "string"})),
                    "run_in_background": {"type": "boolean"},
                    "isolation": quiet(json!({"type": "string", "enum": ["worktree"]})),
                    "resume": quiet(json!({"type": "string"})),
                }),
                &["description", "prompt"],
            ),
        }
    }
}

#[async_trait::async_trait]
impl Tool for Task {
    from_spec!();

    fn access(&self, _input: &Value, _context: &ToolContext) -> Result<Access, ToolError> {
        // The subagent asks for whatever it touches itself.
        Ok(Access::None)
    }

    fn title(&self, input: &Value) -> String {
        shown(input, "description")
    }

    fn runs_in_parallel(&self, _input: &Value) -> bool {
        true
    }

    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let args: TaskArgs = parse(&self.spec, input)?;
        let request = AgentRequest {
            description: args.description,
            prompt: args.prompt,
            agent: args.subagent_type,
            model: args.model,
            background: args.run_in_background,
            isolation: match args.isolation {
                Some(_) => Isolation::Worktree,
                None => Isolation::Shared,
            },
            resume: args.resume,
            call_id: context.call_id.clone(),
        };
        // The session stops the agent on an interrupt, and says what it had done.
        context.session.run_agent(request).await
    }
}

struct Skill {
    spec: Form,
}

#[derive(Deserialize)]
struct SkillArgs {
    skill: String,
    #[serde(default)]
    args: String,
}

impl Skill {
    fn new() -> Self {
        Self {
            spec: spec(
                "Skill",
                "Load a skill that fits the task, by its name. Or find one by words.",
                json!({"skill": {"type": "string"}, "args": {"type": "string"}}),
                &["skill"],
            ),
        }
    }
}

#[async_trait::async_trait]
impl Tool for Skill {
    from_spec!();

    fn access(&self, input: &Value, context: &ToolContext) -> Result<Access, ToolError> {
        let args: SkillArgs = parse(&self.spec, input.clone())?;
        context.session.access_of_skill(args.skill.trim_start_matches('/'), &args.args)
    }

    fn title(&self, input: &Value) -> String {
        let (name, args) = (shown(input, "skill"), shown(input, "args"));
        // A change of our settings is shown by itself.
        let args = args.split('{').next().unwrap_or_default();
        format!("{name} {args}").trim_end().to_owned()
    }

    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let args: SkillArgs = parse(&self.spec, input)?;
        context.session.load_skill(args.skill.trim_start_matches('/'), &args.args).await
    }
}

struct ToolSearch {
    spec: Form,
}

#[derive(Deserialize)]
struct FindArgs {
    query: String,
}

impl ToolSearch {
    fn new() -> Self {
        Self {
            spec: spec(
                "ToolSearch",
                "Finds tools of MCP servers, with their arguments. Run them with CallTool.",
                json!({"query": {"type": "string", "description": "Words, or select:name,name for several"}}),
                &["query"],
            ),
        }
    }
}

#[async_trait::async_trait]
impl Tool for ToolSearch {
    from_spec!();

    fn access(&self, _input: &Value, _context: &ToolContext) -> Result<Access, ToolError> {
        Ok(Access::None)
    }

    fn title(&self, input: &Value) -> String {
        shown(input, "query")
    }

    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let args: FindArgs = parse(&self.spec, input)?;
        let mut found = context.session.find_tools(&args.query);
        let mut is_starting = false;
        if found.is_empty() {
            tokio::select! {
                late = context.session.wait_for_tools() => is_starting = late,
                () = context.cancel.cancelled() => {
                    let reason = "it waited for a server that is still starting";
                    return Err(ToolError::Interrupted(reason.into()));
                }
            }
            found = context.session.find_tools(&args.query);
        }
        if found.is_empty() && is_starting {
            return Ok(ToolOutput::text(
                "A server is still starting, and no tool that is there fits. Call ToolSearch again to go on \
                 waiting, or do something else first.",
            ));
        }
        if found.is_empty() {
            return Ok(ToolOutput::text("No tool fits. Try other words, or do it with the tools you have."));
        }
        let (listed, others): (Vec<_>, Vec<_>) =
            found.into_iter().partition(|tool| context.session.is_listed(&tool.name));
        let mut text = Vec::new();
        if !listed.is_empty() {
            let names: Vec<String> = listed.into_iter().map(|tool| tool.name).collect();
            text.push(format!("In your list of tools already, so call them directly:\n{}", names.join("\n")));
        }
        if !others.is_empty() {
            let lines = others.iter().map(|tool| {
                json!({"name": tool.name, "description": tool.description, "arguments": tool.input_schema})
                    .to_string()
            });
            text.push(format!("Run these with CallTool:\n{}", lines.collect::<Vec<_>>().join("\n")));
        }
        Ok(ToolOutput::text(text.join("\n\n")))
    }
}

/// The way to a tool that is not in the list. The engine opens such a call and runs the tool that is
/// meant, so only one that can't be read comes here.
struct CallTool {
    spec: Form,
}

const HOW_TO_CALL: &str = "Nothing was run. CallTool wants the name of a tool and its arguments: \
    {\"name\": \"mcp__server__tool\", \"arguments\": {…}}. ToolSearch finds names.";

impl CallTool {
    fn new() -> Self {
        Self {
            spec: spec(
                "CallTool",
                "Run a tool of an MCP server that is not in your list of tools.",
                json!({
                    "name": {"type": "string", "description": "Such as mcp__server__tool"},
                    "arguments": {"type": "object", "description": "As ToolSearch describes them"},
                }),
                &["name", "arguments"],
            ),
        }
    }
}

#[async_trait::async_trait]
impl Tool for CallTool {
    fn spec(&self) -> &ToolSpec {
        self.spec.sent()
    }

    fn prepare(&self, _input: Value) -> Result<Value, ToolError> {
        Err(ToolError::Failed(HOW_TO_CALL.into()))
    }

    fn access(&self, _input: &Value, _context: &ToolContext) -> Result<Access, ToolError> {
        Ok(Access::None)
    }

    fn title(&self, input: &Value) -> String {
        shown(input, "name")
    }

    async fn run(&self, _input: Value, _context: ToolContext) -> Result<ToolOutput, ToolError> {
        Err(ToolError::Failed(HOW_TO_CALL.into()))
    }
}
