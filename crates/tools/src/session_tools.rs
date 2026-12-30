//! Tools that change nothing by themselves: the session does the work.

use std::sync::Arc;

use blinkcode_api::{AgentRequest, Isolation, Tool, ToolContext, ToolError, ToolOutput};
use blinkcode_protocol::{Access, Question, QuestionOption, Todo, TodoStatus, ToolSpec};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    args::parse,
    tool::{from_spec, shown, spec},
};

pub fn all() -> Vec<Arc<dyn Tool>> {
    vec![
        Arc::new(TodoWrite::new()),
        Arc::new(AskUserQuestion::new()),
        Arc::new(ExitPlanMode::new()),
        Arc::new(Task::new()),
        Arc::new(Skill::new()),
        Arc::new(ToolSearch::new()),
    ]
}

struct TodoWrite {
    spec: ToolSpec,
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
                "Replace your to-do list. For work of three or more steps: write the steps first, \
                 keep one in_progress, and mark each completed as soon as it is done.",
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
        &self.spec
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
    spec: ToolSpec,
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
                "Ask the person when only they can decide. Put the option you recommend first. \
                 They can always answer in their own words, so add no \"Other\".",
                json!({"questions": {"type": "array", "minItems": 1, "maxItems": 4, "items": {
                    "type": "object",
                    "properties": {
                        "question": {"type": "string"},
                        "header": {"type": "string", "description": "One or two words"},
                        "options": {"type": "array", "minItems": 2, "maxItems": 4, "items": option},
                        "multiSelect": {"type": "boolean"},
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
                return Err(ToolError::Interrupted("the question was not answered".into()));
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
    spec: ToolSpec,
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
            decided = context.session.propose_plan(args.plan) => decided,
            () = context.cancel.cancelled() => {
                Err(ToolError::Interrupted("the plan was not decided on".into()))
            }
        }
    }
}

struct Task {
    spec: ToolSpec,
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
                "Give a separate piece of work to a subagent. It knows only `prompt`, so put in \
                 everything it needs and say what to report back. Several calls in one answer run \
                 side by side. Do small things yourself.",
                json!({
                    "description": {"type": "string", "description": "Three to five words"},
                    "prompt": {"type": "string"},
                    "subagent_type": {"type": "string"},
                    "model": {"type": "string"},
                    "run_in_background": {"type": "boolean", "description": "You are told when it ends"},
                    "isolation": {"type": "string", "enum": ["worktree"]},
                    "resume": {"type": "string", "description": "Id of an earlier agent to go on with"},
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
        };
        // The session stops the agent on an interrupt, and says what it had done.
        context.session.run_agent(request).await
    }
}

struct Skill {
    spec: ToolSpec,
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
                "Load the instructions of a skill, then follow them. Use it before you start when \
                 a listed skill fits the task.",
                json!({"skill": {"type": "string"}, "args": {"type": "string"}}),
                &["skill"],
            ),
        }
    }
}

#[async_trait::async_trait]
impl Tool for Skill {
    from_spec!();

    fn access(&self, _input: &Value, _context: &ToolContext) -> Result<Access, ToolError> {
        Ok(Access::None)
    }

    fn title(&self, input: &Value) -> String {
        shown(input, "skill")
    }

    async fn run(&self, input: Value, context: ToolContext) -> Result<ToolOutput, ToolError> {
        let args: SkillArgs = parse(&self.spec, input)?;
        context.session.load_skill(args.skill.trim_start_matches('/'), &args.args).await
    }
}

struct ToolSearch {
    spec: ToolSpec,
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
                "Find tools that are named but not loaded yet. You can call them from your next \
                 answer on.",
                json!({"query": {"type": "string", "description": "Words, or `select:Name,Name`"}}),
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
        let found = context.session.find_tools(&args.query);
        if found.is_empty() {
            return Ok(ToolOutput::text("No tool fits. Try other words, or do it with the tools you have."));
        }
        let lines: Vec<String> = found
            .iter()
            .map(|tool| format!("{}: {}", tool.name, tool.description.lines().next().unwrap_or_default()))
            .collect();
        Ok(ToolOutput::text(format!("Loaded, call them now:\n{}", lines.join("\n"))))
    }
}
