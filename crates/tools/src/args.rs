//! What a tool takes, and the repair of what a model sent instead.
//!
//! A repair is made only when it has one possible meaning. Everything else goes back to the
//! model with what was wrong and with every argument the tool has.

use blinkcode_api::ToolError;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::tool::Form;

/// Other names models use, by the name we use. A name counts only where the tool has the
/// argument on the left and none with the name on the right.
const OTHER_NAMES: &[(&str, &[&str])] = &[
    (
        "file_path",
        &["path", "file", "filename", "absolute_path", "target_file", "relative_path", "notebook_path"],
    ),
    ("path", &["file_path", "dir", "directory", "dir_path", "folder", "root", "search_path", "cwd"]),
    ("old_string", &["old_str", "old_text", "old", "search", "find", "old_content"]),
    ("new_string", &["new_str", "new_text", "new", "replace", "replacement", "replace_with"]),
    ("content", &["contents", "text", "file_text", "file_content", "new_content", "data"]),
    ("replace_all", &["all", "replace_all_occurrences", "global"]),
    ("command", &["cmd", "script", "shell_command", "bash_command"]),
    ("timeout", &["timeout_ms", "timeout_millis"]),
    ("run_in_background", &["background", "is_background", "in_background"]),
    ("shell_id", &["bash_id", "task_id", "process_id", "session_id", "id"]),
    ("pattern", &["regex", "query", "search_term", "glob_pattern", "search", "text"]),
    ("glob", &["include", "file_pattern", "glob_filter", "includes"]),
    ("type", &["file_type", "language"]),
    ("-i", &["ignore_case", "case_insensitive"]),
    ("-n", &["line_numbers", "line_number", "show_line_numbers"]),
    ("-A", &["after_context", "after", "lines_after"]),
    ("-B", &["before_context", "before", "lines_before"]),
    ("-C", &["context", "context_lines"]),
    ("head_limit", &["limit", "max_results", "max_count", "num_results"]),
    ("limit", &["max_lines", "num_lines", "line_limit", "lines", "count"]),
    ("offset", &["start_line", "line_start", "from_line", "line_offset"]),
    ("url", &["uri", "link", "href"]),
    ("query", &["q", "search_query", "search_term", "keywords"]),
    ("todos", &["items", "tasks", "plan", "todo_list"]),
    ("patch", &["input", "patch_text", "diff", "patch_string"]),
    ("prompt", &["task", "instructions", "message"]),
    ("subagent_type", &["agent", "agent_type", "agent_name"]),
    ("skill", &["name", "skill_name"]),
    ("args", &["arguments", "argument"]),
    ("new_source", &["source", "content", "new_content"]),
    ("allowed_domains", &["include_domains", "domains"]),
    ("blocked_domains", &["exclude_domains"]),
];

/// A key around the real arguments, when it is the only one.
const WRAPPERS: &[&str] = &["input", "arguments", "parameters", "args", "params"];

/// Bring what a model sent into the form `spec` asks for, or say everything that is wrong.
pub fn prepare(spec: &Form, input: Value) -> Result<Value, ToolError> {
    let schema = spec.understood();
    let mut problems = Vec::new();
    let repaired = match unwrap(schema, input) {
        Ok(fields) => object(schema, fields, "", &mut problems),
        Err(problem) => {
            problems.push(problem);
            Value::Null
        }
    };
    if problems.is_empty() { Ok(repaired) } else { Err(refusal(spec, &problems)) }
}

/// Read prepared arguments into the type a tool works with.
pub fn parse<T: DeserializeOwned>(spec: &Form, input: Value) -> Result<T, ToolError> {
    let prepared = prepare(spec, input)?;
    serde_json::from_value(prepared).map_err(|error| refusal(spec, &[error.to_string()]))
}

/// An error that lets the next call be right: the problems, then all arguments that were sent.
pub fn refusal(spec: &Form, problems: &[String]) -> ToolError {
    let spec = spec.sent();
    ToolError::Failed(format!(
        "{} was not run: {}.\n{} takes {}",
        spec.name,
        problems.join("; "),
        spec.name,
        usage(&spec.input_schema)
    ))
}

fn unwrap(schema: &Value, input: Value) -> Result<Map<String, Value>, String> {
    let mut input = match input {
        Value::Null => return Ok(Map::new()),
        Value::String(text) => match serde_json::from_str(&text) {
            Ok(value @ Value::Object(_)) => value,
            _ => only_text_argument(schema, text)?,
        },
        other => other,
    };
    if let Value::Object(fields) = &mut input {
        let wrapper = WRAPPERS.iter().find(|name| {
            fields.len() == 1 && known_name(schema, name).is_none() && fields.contains_key(**name)
        });
        if let Some(inner) = wrapper.and_then(|name| fields.get(*name)).map(from_text)
            && inner.is_object()
        {
            input = inner;
        }
    }
    match input {
        Value::Object(fields) => Ok(fields),
        other => Err(format!("the arguments must be an object, not {}", kind(&other))),
    }
}

/// `"ls"` can only mean one thing to a tool with one required argument.
fn only_text_argument(schema: &Value, text: String) -> Result<Value, String> {
    let required = required(schema);
    match required.as_slice() {
        [name] if !text.trim().is_empty() && schema["properties"][name]["type"] == "string" => {
            Ok(Value::Object(Map::from_iter([((*name).to_owned(), Value::String(text))])))
        }
        _ => Err("the arguments must be an object, not text".to_owned()),
    }
}

fn object(schema: &Value, fields: Map<String, Value>, at: &str, problems: &mut Vec<String>) -> Value {
    let mut out = Map::new();
    for (given, value) in fields {
        let Some(name) = known_name(schema, &given) else {
            match similar_name(schema, &given) {
                Some(name) => problems.push(format!("`{at}{given}` is unknown, did you mean `{name}`")),
                None if schema["additionalProperties"] != false => drop(out.insert(given, value)),
                None => {}
            }
            continue;
        };
        if value.is_null() {
            continue;
        }
        // One that isn't in the form has only the name that the model gave it.
        let path = format!("{at}{}", if is_quiet(schema, name) { &given } else { name });
        match coerce(&schema["properties"][name], value, &path, problems) {
            Ok(value) => match out.get(name) {
                Some(earlier) if *earlier != value => {
                    problems.push(format!("`{path}` was given twice with different values"));
                }
                _ => drop(out.insert(name.to_owned(), value)),
            },
            Err(problem) => problems.push(format!("`{path}` {problem}")),
        }
    }
    for name in required(schema) {
        let reported = problems.iter().any(|p| p.contains(&format!("`{at}{name}`")));
        if !out.contains_key(name) && !reported {
            problems.push(format!("`{at}{name}` is missing"));
        }
    }
    Value::Object(out)
}

fn coerce(schema: &Value, value: Value, path: &str, problems: &mut Vec<String>) -> Result<Value, String> {
    let wanted = schema["type"].as_str().unwrap_or_default();
    let value = match wanted {
        "string" => text(value)?,
        "integer" => whole_number(value)?,
        "number" => number(value)?,
        "boolean" => boolean(value)?,
        "array" => list(schema, value, path, problems)?,
        "object" => match from_text(&value) {
            Value::Object(fields) => object(schema, fields, &format!("{path}."), problems),
            other => return Err(format!("must be an object, not {}", kind(&other))),
        },
        _ => value,
    };
    within_limits(schema, one_of(schema, value)?)
}

fn text(value: Value) -> Result<Value, String> {
    match value {
        Value::String(_) => Ok(value),
        Value::Number(_) | Value::Bool(_) => Ok(Value::String(value.to_string())),
        Value::Array(mut items) if items.len() == 1 && items[0].is_string() => Ok(items.remove(0)),
        other => Err(format!("must be text, not {}", kind(&other))),
    }
}

fn number(value: Value) -> Result<Value, String> {
    match &value {
        Value::Number(_) => Ok(value),
        Value::String(text) => match serde_json::from_str(text.trim()) {
            Ok(number @ Value::Number(_)) => Ok(number),
            _ => Err(format!("must be a number, not \"{}\"", shorten(text))),
        },
        other => Err(format!("must be a number, not {}", kind(other))),
    }
}

fn whole_number(value: Value) -> Result<Value, String> {
    let value = number(value)?;
    if value.is_i64() || value.is_u64() {
        return Ok(value);
    }
    // 9e15 is where a float stops counting in ones.
    match value.as_f64() {
        Some(float) if float.fract() == 0.0 && float.abs() <= 9.0e15 => Ok(Value::from(float as i64)),
        _ => Err(format!("must be a whole number of a sensible size, not {value}")),
    }
}

fn boolean(value: Value) -> Result<Value, String> {
    match &value {
        Value::Bool(_) => Ok(value),
        Value::String(text) if text.trim().eq_ignore_ascii_case("true") => Ok(Value::Bool(true)),
        Value::String(text) if text.trim().eq_ignore_ascii_case("false") => Ok(Value::Bool(false)),
        Value::String(text) => Err(format!("must be true or false, not \"{}\"", shorten(text))),
        other => Err(format!("must be true or false, not {}", kind(other))),
    }
}

fn list(schema: &Value, value: Value, path: &str, problems: &mut Vec<String>) -> Result<Value, String> {
    let items = match from_text(&value) {
        Value::Array(items) => items,
        single => vec![single],
    };
    let mut out = Vec::with_capacity(items.len());
    for (index, item) in items.into_iter().enumerate() {
        let path = format!("{path}[{index}]");
        match coerce(&schema["items"], item, &path, problems) {
            Ok(item) => out.push(item),
            Err(problem) => problems.push(format!("`{path}` {problem}")),
        }
    }
    let (least, most) = (schema["minItems"].as_u64(), schema["maxItems"].as_u64());
    let taken = schema["taken"].as_u64().or(most);
    if least.is_some_and(|least| (out.len() as u64) < least) {
        return Err(format!("needs at least {}", least.unwrap_or_default()));
    }
    if taken.is_some_and(|taken| out.len() as u64 > taken) {
        return Err(format!("takes at most {}", most.unwrap_or_default()));
    }
    Ok(Value::Array(out))
}

fn one_of(schema: &Value, value: Value) -> Result<Value, String> {
    let Some(allowed) = schema["enum"].as_array() else { return Ok(value) };
    if allowed.contains(&value) {
        return Ok(value);
    }
    let given = value.as_str().map(plain);
    let mut alike = allowed.iter().filter(|option| option.as_str().map(plain) == given);
    match (given.is_some(), alike.next(), alike.next()) {
        (true, Some(option), None) => Ok(option.clone()),
        _ => {
            let names: Vec<_> = allowed.iter().map(|v| v.as_str().unwrap_or_default()).collect();
            Err(format!("must be one of {}", names.join(", ")))
        }
    }
}

fn within_limits(schema: &Value, value: Value) -> Result<Value, String> {
    let Some(number) = value.as_f64() else { return Ok(value) };
    match (schema["minimum"].as_f64(), schema["maximum"].as_f64()) {
        (Some(least), _) if number < least => Err(format!("must be at least {least}, not {number}")),
        (_, Some(most)) if number > most => Err(format!("must be at most {most}, not {number}")),
        _ => Ok(value),
    }
}

/// The JSON inside a text, when it is a list or an object. Any other text stays a text.
fn from_text(value: &Value) -> Value {
    if let Value::String(text) = value
        && text.trim_start().starts_with(['[', '{'])
        && let Ok(inner @ (Value::Array(_) | Value::Object(_))) = serde_json::from_str(text)
    {
        return inner;
    }
    value.clone()
}

fn names(schema: &Value) -> impl Iterator<Item = &str> {
    schema["properties"].as_object().into_iter().flat_map(|fields| fields.keys().map(String::as_str))
}

fn is_quiet(schema: &Value, name: &str) -> bool {
    schema["properties"][name]["quiet"] == true
}

fn required(schema: &Value) -> Vec<&str> {
    schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str).collect()
}

/// Our name for an argument, when `given` means exactly one of them.
fn known_name<'a>(schema: &'a Value, given: &str) -> Option<&'a str> {
    if let Some(name) = names(schema).find(|name| *name == given) {
        return Some(name);
    }
    let wanted = plain(given);
    let mut same = names(schema).filter(|name| plain(name) == wanted);
    if let (Some(name), None) = (same.next(), same.next()) {
        return Some(name);
    }
    let mut other = names(schema).filter(|name| {
        OTHER_NAMES.iter().any(|(ours, theirs)| ours == name && theirs.iter().any(|t| plain(t) == wanted))
    });
    match (other.next(), other.next()) {
        (Some(name), None) => Some(name),
        _ => None,
    }
}

/// An argument that `given` is a slip of the pen away from. It is asked about, not assumed:
/// a misspelt switch that is dropped in silence does the opposite of what was meant. Nobody is asked about one that
/// isn't in the form.
fn similar_name<'a>(schema: &'a Value, given: &str) -> Option<&'a str> {
    let given = plain(given);
    names(schema).filter(|name| !is_quiet(schema, name)).find(|name| {
        let name = plain(name);
        given.len() >= 4 && name.len() >= 4 && distance_at_most_two(&given, &name)
    })
}

pub(crate) fn distance_at_most_two(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().abs_diff(b.len()) > 2 {
        return false;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let change = diagonal + usize::from(x != y);
            diagonal = row[j + 1];
            row[j + 1] = change.min(diagonal + 1).min(row[j] + 1);
        }
    }
    row[b.len()] <= 2
}

/// `filePath`, `file-path` and `FILE_PATH` are one name.
fn plain(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "true or false",
        Value::Number(_) => "a number",
        Value::String(_) => "text",
        Value::Array(_) => "a list",
        Value::Object(_) => "an object",
    }
}

fn shorten(text: &str) -> String {
    let mut short: String = text.chars().take(40).collect();
    if short.len() < text.len() {
        short.push('…');
    }
    short
}

/// `file_path (text, required), limit (whole number)`.
fn usage(schema: &Value) -> String {
    let required = required(schema);
    let all: Vec<String> = names(schema)
        .map(|name| {
            let must = if required.contains(&name) { ", required" } else { "" };
            format!("{name} ({}{must})", describe(&schema["properties"][name]))
        })
        .collect();
    if all.is_empty() { "no arguments.".to_owned() } else { format!("{}.", all.join(", ")) }
}

fn describe(schema: &Value) -> String {
    if let Some(options) = schema["enum"].as_array() {
        return options.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" | ");
    }
    match schema["type"].as_str().unwrap_or_default() {
        "string" => "text".to_owned(),
        "integer" => "whole number".to_owned(),
        "boolean" => "true or false".to_owned(),
        "array" if schema["items"]["type"] == "object" => {
            let fields: Vec<&str> = names(&schema["items"]).collect();
            format!("list of {{{}}}", fields.join(", "))
        }
        "array" => format!("list of {}", describe(&schema["items"])),
        "" => "any".to_owned(),
        other => other.to_owned(),
    }
}

#[cfg(test)]
#[path = "args_tests.rs"]
mod tests;
