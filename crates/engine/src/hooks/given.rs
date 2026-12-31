//! What a hook is told, in the fields the public documentations of Claude Code and Codex name, so
//! that scripts written for them read what they expect. A field we know nothing about is left out
//! and never made up.

use std::{hash::BuildHasher, hash::RandomState, sync::Arc, time::Duration};

use blinkcode_protocol::{
    Access, Effort, ErrorKind, Part, PermissionMode, Schedule, ToolContent, ToolResult, When,
};
use serde_json::{Map, Value, json};

use super::Moment;
use crate::{host::AgentHost, lock};

const PATCH: &str = "apply_patch";
const TASK: &str = "Task";
/// The kinds of agents we have from the start, by their names there.
const KINDS: [(&str, &str); 3] = [("general", "general-purpose"), ("explore", "Explore"), ("plan", "Plan")];

/// The names a matcher may know a subject by, the documented one first.
pub(super) fn names_of<'a>(event: &str, subject: &'a str) -> Vec<&'a str> {
    match (event, subject) {
        ("SubagentStart" | "SubagentStop", kind) => {
            let theirs = KINDS.iter().find(|(ours, _)| *ours == kind).map(|(_, theirs)| *theirs);
            theirs.into_iter().chain([kind]).collect()
        }
        // `vendor/model` is known by its name alone too.
        ("PreModelSwitch" | "PostModelSwitch", model) => {
            let short = model.rsplit_once('/').map(|(_, short)| short);
            std::iter::once(model).chain(short).collect()
        }
        (_, TASK) => vec!["Agent", TASK],
        // A guard for edits guards all of them, whichever tool a model makes them with.
        (_, PATCH) => vec![PATCH, "Edit", "Write"],
        (_, subject) => vec![subject],
    }
}

fn kind_name(kind: &str) -> &str {
    names_of("SubagentStart", kind).first().copied().unwrap_or(kind)
}

/// The fields about one call that every event of a tool has.
pub(crate) fn call(name: &str, input: &Value, access: &Access) -> Map<String, Value> {
    let mut fields = Map::new();
    fields.insert("tool_name".into(), json!(names_of("PreToolUse", name)[0]));
    fields.insert("tool_input".into(), tool_input(name, input, access));
    if let Access::Mcp { server, .. } = access {
        fields.insert("mcp_server".into(), json!({ "name": server }));
    }
    fields
}

/// The arguments of a call. A path is always whole, so that a guard can't be passed by with `~` or
/// a path from here.
fn tool_input(name: &str, input: &Value, access: &Access) -> Value {
    let mut input = input.clone();
    let Some(fields) = input.as_object_mut() else { return input };
    if name == PATCH {
        if let Some(patch) = fields.remove("patch") {
            fields.insert("command".into(), patch);
        }
        return input;
    }
    if let Access::Read { paths } | Access::Write { paths } = access
        && let [path] = &paths[..]
        && let Some(given) = fields.get_mut("file_path")
    {
        *given = json!(path);
        if name == "NotebookEdit" {
            fields.insert("notebook_path".into(), json!(path));
        }
    }
    input
}

/// The arguments a hook gave back, as our tool reads them.
pub(crate) fn changed_input(name: &str, mut input: Value) -> Value {
    if let Some(fields) = input.as_object_mut() {
        if name == PATCH
            && let Some(patch) = fields.remove("command")
        {
            fields.insert("patch".into(), patch);
        }
        if name == "NotebookEdit"
            && let Some(path) = fields.remove("notebook_path")
        {
            fields.entry("file_path").or_insert(path);
        }
    }
    input
}

/// What came of a call.
pub(crate) struct Ran<'a> {
    pub name: &'a str,
    pub input: &'a Value,
    pub access: &'a Access,
    pub result: &'a ToolResult,
    /// What the tool says for the screen.
    pub display: Option<&'a Value>,
    pub exit_code: Option<i32>,
    pub took: Duration,
}

impl Ran<'_> {
    fn text(&self) -> String {
        texts(&self.result.content)
    }

    fn millis(&self) -> u64 {
        self.took.as_millis() as u64
    }

    /// The output of a command without what our tool wrote below it.
    fn printed(&self) -> String {
        let text = self.text();
        let notes = self.display.and_then(|display| display["notes"].as_str()).unwrap_or_default();
        text.strip_suffix(notes).unwrap_or(&text).trim_end().to_owned()
    }

    /// `tool_response` of a call that worked.
    pub fn response(&self, host: &AgentHost) -> Value {
        let text = |name: &str| self.input[name].clone();
        let path = match self.access {
            Access::Read { paths } | Access::Write { paths } => paths.first().map(|path| json!(path)),
            _ => None,
        };
        let path = path.unwrap_or_else(|| text("file_path"));
        match self.name {
            "Bash" => self.of_command(),
            "Read" => self.of_file(&path),
            "Write" => json!({
                "type": if self.text().starts_with("Created ") { "create" } else { "update" },
                "filePath": path,
                "content": text("content"),
                "structuredPatch": self.patch(),
                "originalFile": null,
                "userModified": false,
            }),
            "Edit" => {
                // Several edits of one file are one call here. The first stands for them.
                let first = self.input["edits"].get(0).unwrap_or(self.input);
                json!({
                    "filePath": path,
                    "oldString": first["old_string"],
                    "newString": first["new_string"],
                    "originalFile": null,
                    "structuredPatch": self.patch(),
                    "userModified": false,
                    "replaceAll": first["replace_all"] == true,
                })
            }
            "NotebookEdit" => json!({
                "notebook_path": path,
                "cell_id": text("cell_id"),
                "cell_type": text("cell_type"),
                "edit_mode": text("edit_mode"),
                "new_source": text("new_source"),
            }),
            "Glob" => {
                let names = self.names();
                json!({
                    "numFiles": names.len(),
                    "truncated": self.text().contains("\n[the newest "),
                    "durationMs": self.millis(),
                    "filenames": names,
                })
            }
            "Grep" => self.of_search(),
            "WebFetch" => json!({
                "url": text("url"),
                "result": self.text(),
                "bytes": self.text().len(),
                "durationMs": self.millis(),
            }),
            "WebSearch" => json!({
                "query": text("query"),
                "results": [self.text()],
                "durationSeconds": self.took.as_secs_f64(),
            }),
            "TodoWrite" => json!({ "newTodos": text("todos") }),
            "ExitPlanMode" => json!({"plan": text("plan"), "isAgent": host.id.is_some()}),
            TASK => self.of_agent(host),
            _ if matches!(self.access, Access::Mcp { .. }) => json!(self.result.content),
            _ => json!(self.text()),
        }
    }

    fn of_command(&self) -> Value {
        let mut response = json!({
            // One stream, with errors between the lines they belong to.
            "stdout": self.printed(),
            "stderr": "",
            "interrupted": false,
            "isImage": false,
        });
        let still_runs = self.exit_code.is_none();
        if let Some(id) = self.display.map(|display| &display["shell_id"]).filter(|_| still_runs) {
            response["backgroundTaskId"] = id.clone();
        }
        if let Some(file) = self.display.map(|display| &display["file"]).filter(|file| file.is_string()) {
            response["persistedOutputPath"] = file.clone();
        }
        response
    }

    /// The file without the numbers of its lines.
    fn of_file(&self, path: &Value) -> Value {
        for content in &self.result.content {
            if let ToolContent::Image { media_type, data } = content {
                return json!({"type": "image", "file": {"base64": data, "type": media_type}});
            }
        }
        let text = self.text();
        let numbered = |line: &'_ str| -> Option<(u64, String)> {
            let (number, rest) = line.split_once('\t').or_else(|| line.split_once('|'))?;
            let number = number.split(':').next()?.parse().ok()?;
            Some((number, rest.to_owned()))
        };
        let lines: Vec<(u64, String)> = text.lines().filter_map(numbered).collect();
        let first = lines.first().map_or(1, |(number, _)| *number);
        let last = lines.last().map_or(0, |(number, _)| *number);
        // `[lines 1-20 of 300; …]`, when it is not the whole file.
        let of = text.lines().rev().find_map(|line| line.strip_prefix("[lines ")?.split_once(" of "));
        let total = of.and_then(|(_, rest)| {
            rest.split(|c: char| !c.is_ascii_digit()).next().and_then(|number| number.parse().ok())
        });
        let content = lines.iter().map(|(_, line)| line.as_str()).collect::<Vec<_>>().join("\n");
        json!({"type": "text", "file": {
            "filePath": path,
            "content": content,
            "numLines": lines.len(),
            "startLine": first,
            "totalLines": total.unwrap_or(last),
        }})
    }

    /// The lines of a list of files. What our tool says about the list is in brackets.
    fn names(&self) -> Vec<String> {
        let text = self.text();
        let is_empty =
            ["No file fits.", "No file, but these folders:", "No file was searched", "No match in "];
        if is_empty.iter().any(|words| text.starts_with(words)) {
            return Vec::new();
        }
        let is_name = |line: &&str| !line.is_empty() && !line.starts_with('[');
        text.lines().filter(is_name).map(str::to_owned).collect()
    }

    fn of_search(&self) -> Value {
        let mode = self.input["output_mode"].as_str().unwrap_or("files_with_matches");
        let names = self.names();
        match mode {
            "content" => json!({"mode": mode, "numFiles": 0, "filenames": [], "content": self.text(),
                "numLines": names.len()}),
            "count" => {
                json!({"mode": mode, "numFiles": names.len(), "filenames": [], "content": self.text()})
            }
            _ => json!({"mode": mode, "numFiles": names.len(), "filenames": names}),
        }
    }

    fn of_agent(&self, host: &AgentHost) -> Value {
        let text = self.text();
        let id = text.strip_prefix("Agent ").and_then(|rest| rest.split_whitespace().next());
        let id = id.unwrap_or_default();
        let agent = host.shared.crew.host_of(id);
        let mut response = json!({
            "agentId": id,
            "prompt": self.input["prompt"],
            "description": self.input["description"],
        });
        if let Some(agent) = &agent {
            response["agentType"] = json!(agent.kind.as_deref().map(kind_name));
            response["resolvedModel"] = json!(lock(&agent.wanted).model);
        }
        if text.contains(" works in the background.") {
            response["status"] = json!("async_launched");
            return response;
        }
        response["status"] = json!("completed");
        response["content"] = json!([{"type": "text", "text": text}]);
        response["totalDurationMs"] = json!(self.millis());
        if let Some(agent) = agent {
            let usage = agent.purses.spent().usage;
            let calls = agent.tool_calls.load(std::sync::atomic::Ordering::Relaxed);
            response["totalToolUseCount"] = json!(calls);
            response["totalTokens"] = json!(usage.input + usage.output);
            response["usage"] = json!({
                "input_tokens": usage.input.saturating_sub(usage.cache_read),
                "output_tokens": usage.output,
                "cache_read_input_tokens": usage.cache_read,
                "cache_creation_input_tokens": usage.cache_write,
            });
        }
        response
    }

    /// The hunks of the diff the screen shows.
    fn patch(&self) -> Value {
        let diff = self.display.and_then(|display| display["diff"].as_str()).unwrap_or_default();
        let mut hunks: Vec<Value> = Vec::new();
        for line in diff.lines() {
            if let Some([old, new]) = hunk(line) {
                hunks.push(json!({"oldStart": old.0, "oldLines": old.1, "newStart": new.0,
                    "newLines": new.1, "lines": []}));
            } else if line.starts_with([' ', '+', '-', '\\'])
                && let Some(lines) = hunks.last_mut().and_then(|hunk| hunk["lines"].as_array_mut())
            {
                lines.push(json!(line));
            }
        }
        json!(hunks)
    }

    /// `error` of a call that failed. A command that ended says how in the first line.
    pub fn error(&self) -> String {
        match self.exit_code {
            Some(code) => format!("Exit code {code}\n{}", self.printed()).trim_end().to_owned(),
            None => self.text(),
        }
    }
}

/// `@@ -3,7 +3,8 @@` as two pairs of a start and a count.
fn hunk(line: &str) -> Option<[(u64, u64); 2]> {
    let (old, rest) = line.strip_prefix("@@ -")?.split_once(" +")?;
    let (new, _) = rest.split_once(" @@")?;
    let pair = |text: &str| {
        let (start, count) = text.split_once(',').unwrap_or((text, "1"));
        Some((start.parse().ok()?, count.parse().ok()?))
    };
    Some([pair(old)?, pair(new)?])
}

pub(crate) fn texts(content: &[ToolContent]) -> String {
    let texts = content.iter().filter_map(|content| match content {
        ToolContent::Text { text } => Some(text.as_str()),
        ToolContent::Image { .. } => None,
    });
    texts.collect::<Vec<_>>().join("\n")
}

/// The text in a value a hook puts in place of a result. It has the form of `tool_response`, is a
/// list of blocks, or just text.
pub(super) fn text_of_output(output: &Value) -> Option<String> {
    let text = |value: &Value| value.as_str().map(str::to_owned);
    match output {
        Value::Null => None,
        Value::String(text) => Some(text.clone()),
        Value::Array(blocks) if blocks.iter().all(|block| block["text"].is_string()) => {
            Some(blocks.iter().filter_map(|block| block["text"].as_str()).collect::<Vec<_>>().join("\n"))
        }
        Value::Object(_) if output["stdout"].is_string() => {
            let (out, err) = (text(&output["stdout"])?, text(&output["stderr"]).unwrap_or_default());
            Some([out, err].into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n"))
        }
        Value::Object(_) => ["content", "result"]
            .iter()
            .find_map(|name| text(&output[*name]).or_else(|| text_of_output(&output[*name])))
            .or_else(|| text(&output["file"]["content"]))
            .or_else(|| Some(output.to_string())),
        other => Some(other.to_string()),
    }
}

/// The kind of error of a turn that failed.
pub(crate) fn error_name(kind: ErrorKind) -> &'static str {
    match kind {
        ErrorKind::SignIn => "authentication_failed",
        ErrorKind::Payment => "billing_error",
        ErrorKind::RateLimited => "rate_limit",
        ErrorKind::ContextTooLong | ErrorKind::Refused | ErrorKind::BadRequest => "invalid_request",
        ErrorKind::Unavailable => "server_error",
        ErrorKind::EmptyAnswer | ErrorKind::Storage | ErrorKind::Internal => "unknown",
    }
}

/// `Bash(git push:*)` as an entry a hook can read and give back.
pub(crate) fn suggestion(rule: &str) -> Value {
    let (tool, content) = match rule.split_once('(') {
        Some((tool, rest)) => (tool, rest.strip_suffix(')')),
        None => (rule, None),
    };
    let mut rule = json!({ "toolName": tool });
    if let Some(content) = content {
        rule["ruleContent"] = json!(content);
    }
    json!({"type": "addRules", "rules": [rule], "behavior": "allow", "destination": "localSettings"})
}

/// Pictures that came with a prompt.
pub(crate) fn attachments(parts: &[Part]) -> Vec<Value> {
    let picture = |part: &Part| match part {
        Part::Image { media_type, .. } => Some(json!({"type": "image", "media_type": media_type})),
        _ => None,
    };
    parts.iter().filter_map(picture).collect()
}

/// A plan as a line for `cron`, in the time of this computer or of its own zone.
fn cron(schedule: &Schedule) -> String {
    match &schedule.when {
        When::Every { seconds } if *seconds >= 3_600 => format!("0 */{} * * *", seconds / 3_600),
        When::Every { seconds } => format!("*/{} * * * *", (seconds / 60).max(1)),
        When::Daily { hour, minute, .. } => format!("{minute} {hour} * * *"),
        When::Once | When::OwnPace => {
            let at = schedule.next.and_then(|at| i64::try_from(at).ok());
            let at = at.and_then(|at| jiff::Timestamp::from_millisecond(at).ok());
            at.map(|at| {
                let at = at.to_zoned_datetime(jiff::tz::TimeZone::system());
                format!("{} {} {} {} *", at.minute(), at.hour(), at.day(), at.month())
            })
            .unwrap_or_default()
        }
    }
}

/// Tells prompts apart, in the form scripts know. It is no secret.
pub(crate) fn new_id() -> String {
    let random = || RandomState::new().hash_one(0u8);
    let (a, b) = (random(), random());
    format!(
        "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
        a >> 32,
        (a >> 16) & 0xffff,
        a & 0xfff,
        0x8000 | (b >> 48) & 0x3fff,
        b & 0xffff_ffff_ffff
    )
}

/// The names scripts for Claude Code know.
fn mode_name(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::Default => "default",
        PermissionMode::AcceptEdits => "acceptEdits",
        PermissionMode::Plan => "plan",
        PermissionMode::Auto => "auto",
        PermissionMode::DontAsk => "dontAsk",
        PermissionMode::Bypass => "bypassPermissions",
    }
}

/// The levels scripts know. A model that doesn't think has none.
pub(super) fn level(effort: Effort) -> Option<Value> {
    match effort {
        Effort::Off => None,
        Effort::Minimal => Some(json!("low")),
        effort => Some(json!(effort)),
    }
}

impl AgentHost {
    /// How hard the model really thinks, which can be another level than the one that was chosen.
    pub(super) fn effort_now(&self) -> Option<Effort> {
        let using = lock(&self.wanted).clone();
        self.shared.parts.catalog.effort(&using.model, using.effort)
    }

    pub(super) fn hook_input(&self, moment: &Moment<'_>) -> Value {
        let set = &self.shared.hooks;
        let using = lock(&self.wanted).clone();
        let window = self.shared.parts.catalog.info(&using.model).context_window;
        let mut input = json!({
            "session_id": set.session_id,
            "transcript_path": set.setup.transcript,
            "cwd": self.place.cwd,
            "hook_event_name": moment.event,
            "permission_mode": mode_name(self.mode()),
            "model": using.model,
            "context_window": {"context_window_size": window},
        });
        if let Some(level) = self.effort_now().and_then(level) {
            input["effort"] = json!({ "level": level });
        }
        if let Some(id) = &*lock(&self.shared.prompt_id) {
            // Codex calls it by the other name.
            input["prompt_id"] = json!(id);
            input["turn_id"] = json!(id);
        }
        if let Some(id) = &self.id {
            input["agent_id"] = json!(id);
        }
        if let Some(kind) = &self.kind {
            input["agent_type"] = json!(kind_name(kind));
        }
        if let (Some(input), Value::Object(fields)) = (input.as_object_mut(), &moment.fields) {
            input.extend(fields.clone());
        }
        input
    }

    /// What still runs or will come by itself, for a hook at the end of a turn. It is that of the
    /// whole session, also for an agent.
    pub(crate) fn still_to_come(self: &Arc<Self>) -> (Vec<Value>, Vec<Value>) {
        let mut main = Arc::clone(self);
        while let Some(parent) = main.parent.clone() {
            main = parent;
        }
        let task = |(id, title): (&String, &String)| {
            let agent = self.shared.crew.host_of(id);
            let mut task = json!({"id": id, "type": "shell", "status": "running", "description": title});
            if let Some(agent) = agent {
                task["type"] = json!("subagent");
                task["agent_type"] = json!(agent.kind.as_deref().map(kind_name));
            } else if id.starts_with("mcp_") {
                task["type"] = json!("MCP task");
            } else {
                task["command"] = json!(title);
            }
            task
        };
        let plan = |schedule: &Schedule| {
            json!({
                "id": schedule.id,
                "schedule": cron(schedule),
                "recurring": schedule.when != When::Once,
                "prompt": schedule.prompt.chars().take(1_000).collect::<String>(),
            })
        };
        let tasks = lock(&main.background).iter().map(task).collect();
        let plans = lock(&self.shared.schedules).iter().map(plan).collect();
        (tasks, plans)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ran<'a>(name: &'a str, input: &'a Value, access: &'a Access, result: &'a ToolResult) -> Ran<'a> {
        Ran { name, input, access, result, display: None, exit_code: None, took: Duration::from_millis(7) }
    }

    /// CC-611, CX-183
    #[test]
    fn tools_and_agents_are_known_by_the_documented_names() {
        assert_eq!(names_of("PreToolUse", "Task"), ["Agent", "Task"]);
        assert_eq!(names_of("PreToolUse", "apply_patch"), ["apply_patch", "Edit", "Write"]);
        assert_eq!(names_of("SubagentStop", "explore"), ["Explore", "explore"]);
        assert_eq!(names_of("SubagentStart", "mine"), ["mine"]);
        assert_eq!(names_of("PreToolUse", "explore"), ["explore"]);
    }

    /// CC-619: `~/x`, `./x` and `/home/x` are the same file to a guard.
    #[test]
    fn a_guard_sees_the_whole_path() {
        let access = Access::Write { paths: vec!["/home/me/.env".into()] };
        let input = json!({"file_path": "~/.env", "content": "x"});
        assert_eq!(call("Write", &input, &access)["tool_input"]["file_path"], "/home/me/.env");
        let patch = json!({"patch": "*** Begin Patch"});
        let told = call("apply_patch", &patch, &access)["tool_input"].clone();
        assert_eq!(told, json!({"command": "*** Begin Patch"}));
        assert_eq!(changed_input("apply_patch", told), patch);
    }

    #[test]
    fn a_file_is_told_without_the_numbers_of_its_lines() {
        let access = Access::Read { paths: vec!["/p/a".into()] };
        let input = json!({"file_path": "a"});
        let read = |text: &str| {
            let result = ToolResult::ok("c", text);
            ran("Read", &input, &access, &result).of_file(&json!("/p/a"))["file"].clone()
        };
        let whole = read("1\tone\n2\t\n3\tthree\t3\n");
        assert_eq!(
            whole,
            json!({"filePath": "/p/a", "content": "one\n\nthree\t3", "numLines": 3, "startLine": 1, "totalLines": 3})
        );
        let part = read("12:k3f|x|y\n[lines 12-12 of 300; go on with offset=13]\n");
        assert_eq!((&part["content"], &part["startLine"]), (&json!("x|y"), &json!(12)));
        assert_eq!(part["totalLines"], 300);
        assert_eq!(read("a.txt is empty.")["numLines"], 0);
    }

    #[test]
    fn a_change_is_told_in_hunks() {
        let result = ToolResult::ok("c", "Created a, 1 lines.");
        let (input, access) = (json!({}), Access::None);
        let display = json!({"diff": "@@ -3,2 +3,3 @@\n a\n-b\n+c\n+d\n@@ -9 +10 @@\n-x\n+y\n[… 3 more lines of this diff]\n"});
        let ran = Ran { display: Some(&display), ..ran("Write", &input, &access, &result) };
        assert_eq!(
            ran.patch(),
            json!([
                {"oldStart": 3, "oldLines": 2, "newStart": 3, "newLines": 3, "lines": [" a", "-b", "+c", "+d"]},
                {"oldStart": 9, "oldLines": 1, "newStart": 10, "newLines": 1, "lines": ["-x", "+y"]},
            ])
        );
    }

    #[test]
    fn a_command_is_told_without_our_notes() {
        let (input, access) = (json!({}), Access::None);
        let display = json!({"notes": "[exit code 2]", "shell_id": "b1"});
        let result = ToolResult::error("c", "no such file\n[exit code 2]");
        let failed =
            Ran { display: Some(&display), exit_code: Some(2), ..ran("Bash", &input, &access, &result) };
        assert_eq!(failed.error(), "Exit code 2\nno such file");
        assert_eq!(failed.of_command()["stdout"], "no such file");
        assert_eq!(failed.of_command()["backgroundTaskId"], Value::Null);
    }

    /// CC-631
    #[test]
    fn a_result_is_replaced_in_any_documented_form() {
        let text = |output: Value| text_of_output(&output);
        assert_eq!(text(json!("[redacted]")).as_deref(), Some("[redacted]"));
        assert_eq!(
            text(json!({"stdout": "a", "stderr": "b", "interrupted": false})).as_deref(),
            Some("a\nb")
        );
        assert_eq!(
            text(json!([{"type": "text", "text": "a"}, {"type": "text", "text": "b"}])).as_deref(),
            Some("a\nb")
        );
        assert_eq!(text(json!({"type": "text", "file": {"content": "x"}})).as_deref(), Some("x"));
        assert_eq!(text(json!({"odd": 1})).as_deref(), Some(r#"{"odd":1}"#));
        assert_eq!(text(Value::Null), None);
    }

    /// CC-633
    #[test]
    fn a_rule_is_offered_as_an_entry() {
        let rule = suggestion("Bash(git push:*)")["rules"][0].clone();
        assert_eq!(rule, json!({"toolName": "Bash", "ruleContent": "git push:*"}));
        assert_eq!(suggestion("mcp__a__b")["rules"][0], json!({"toolName": "mcp__a__b"}));
    }

    #[test]
    fn plans_are_lines_for_cron() {
        let plan = |when| Schedule {
            id: "s1".into(),
            prompt: "check".into(),
            when,
            next: None,
            rounds: 0,
            spent_usd: 0.0,
            budget_usd: 5.0,
            until: None,
        };
        assert_eq!(cron(&plan(When::Every { seconds: 300 })), "*/5 * * * *");
        assert_eq!(cron(&plan(When::Every { seconds: 7_200 })), "0 */2 * * *");
        let daily = When::Daily { hour: 9, minute: 30, zone: "Europe/Berlin".into() };
        assert_eq!(cron(&plan(daily)), "30 9 * * *");
    }

    #[test]
    fn ids_have_the_form_of_a_uuid_and_differ() {
        let (one, two) = (new_id(), new_id());
        assert_ne!(one, two);
        let lengths: Vec<usize> = one.split('-').map(str::len).collect();
        assert_eq!(lengths, [8, 4, 4, 4, 12], "{one}");
    }
}
