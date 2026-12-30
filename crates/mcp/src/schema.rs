//! Turning the argument schema of a tool into one every model provider takes.

use serde_json::{Map, Value, json};

/// More of a schema than this helps no model and costs on every request.
const MAX_SIZE: usize = 64 * 1024;
const MAX_DEPTH: usize = 32;
/// Steps of work, against a schema whose references multiply.
const MAX_NODES: usize = 20_000;

/// The schema with one object at the top, its references filled in and what providers refuse
/// taken out. The error says why this tool can't be used.
pub(crate) fn repaired(schema: &Value) -> Result<Value, String> {
    if !schema.is_object() {
        return Err("its argument schema is not an object".into());
    }
    let mut work = Work { root: schema, nodes: 0 };
    let mut top = match work.simplify(schema, 0, &mut Vec::new())? {
        Value::Object(top) => top,
        _ => Map::new(),
    };
    for key in ["allOf", "anyOf", "oneOf"] {
        if let Some(Value::Array(branches)) = top.shift_remove(key) {
            merge(&mut top, branches, key == "allOf");
        }
    }
    match top.get("type") {
        None => {}
        Some(Value::String(kind)) if kind == "object" => {}
        Some(Value::Array(kinds)) if kinds.iter().any(|kind| kind == "object") => {}
        Some(other) => return Err(format!("its arguments must be an object, not {other}")),
    }
    top.insert("type".into(), json!("object"));
    if !top.get("properties").is_some_and(Value::is_object) {
        top.insert("properties".into(), json!({}));
    }
    let repaired = Value::Object(top);
    let size = repaired.to_string().len();
    if size > MAX_SIZE {
        return Err(format!("its argument schema is too large ({} KB)", size / 1024));
    }
    Ok(repaired)
}

/// One object that takes what any branch takes. Only what every branch needs stays required.
fn merge(top: &mut Map<String, Value>, branches: Vec<Value>, all_hold: bool) {
    let mut properties = match top.shift_remove("properties") {
        Some(Value::Object(properties)) => properties,
        _ => Map::new(),
    };
    let names = |branch: &Value| -> Vec<String> {
        let required = branch.get("required").and_then(Value::as_array);
        required.into_iter().flatten().filter_map(|name| name.as_str().map(str::to_owned)).collect()
    };
    let mut required = names(&Value::Object(top.clone()));
    let mut shared: Option<Vec<String>> = None;
    for branch in &branches {
        if let Some(Value::Object(more)) = branch.get("properties") {
            for (name, schema) in more {
                properties.entry(name.clone()).or_insert_with(|| schema.clone());
            }
        }
        let needed = names(branch);
        shared = Some(match shared {
            Some(shared) if !all_hold => shared.into_iter().filter(|name| needed.contains(name)).collect(),
            Some(shared) => shared.into_iter().chain(needed).collect(),
            None => needed,
        });
    }
    required.extend(shared.unwrap_or_default());
    required.sort();
    required.dedup();
    top.insert("properties".into(), Value::Object(properties));
    if !required.is_empty() {
        top.insert("required".into(), json!(required));
    }
}

struct Work<'a> {
    root: &'a Value,
    nodes: usize,
}

impl Work<'_> {
    fn simplify(&mut self, schema: &Value, depth: usize, open: &mut Vec<String>) -> Result<Value, String> {
        self.nodes += 1;
        if self.nodes > MAX_NODES || depth > MAX_DEPTH {
            return Err("its argument schema is too deep or too large".into());
        }
        match schema {
            Value::Object(map) => {
                if let Some(Value::String(reference)) = map.get("$ref") {
                    return self.follow(reference, map, depth, open);
                }
                let mut out = Map::new();
                for (key, value) in map {
                    let skipped = match key.as_str() {
                        "$schema" | "$id" | "$defs" | "definitions" | "$comment" | "$anchor" => {
                            value.is_string() || value.is_object()
                        }
                        // Look-around and back references work in no provider's grammar.
                        "pattern" => value.as_str().is_some_and(|p| p.contains("(?") || p.contains("\\1")),
                        _ => false,
                    };
                    if skipped {
                        continue;
                    }
                    let names_follow =
                        matches!(key.as_str(), "properties" | "patternProperties" | "dependentSchemas");
                    let value = match value {
                        Value::Object(named) if names_follow => {
                            let mut inner = Map::new();
                            for (name, schema) in named {
                                inner.insert(name.clone(), self.simplify(schema, depth + 1, open)?);
                            }
                            Value::Object(inner)
                        }
                        // Values, not schemas.
                        _ if matches!(
                            key.as_str(),
                            "enum" | "const" | "default" | "examples" | "required"
                        ) =>
                        {
                            value.clone()
                        }
                        _ => self.simplify(value, depth + 1, open)?,
                    };
                    out.insert(key.clone(), value);
                }
                Ok(Value::Object(out))
            }
            Value::Array(items) => items
                .iter()
                .map(|item| self.simplify(item, depth + 1, open))
                .collect::<Result<_, _>>()
                .map(Value::Array),
            simple => Ok(simple.clone()),
        }
    }

    /// Only references inside this schema. An address is never fetched, and a schema that
    /// contains itself allows anything at that place.
    fn follow(
        &mut self,
        reference: &str,
        beside: &Map<String, Value>,
        depth: usize,
        open: &mut Vec<String>,
    ) -> Result<Value, String> {
        let target = reference.strip_prefix('#').and_then(|pointer| self.root.pointer(pointer));
        let mut found = match target {
            Some(target) if !open.iter().any(|name| name == reference) => {
                let target = target.clone();
                open.push(reference.to_owned());
                let found = self.simplify(&target, depth + 1, open);
                open.pop();
                found?
            }
            _ => json!({}),
        };
        if let (Value::Object(found), Some(description)) = (&mut found, beside.get("description")) {
            found.insert("description".into(), description.clone());
        }
        Ok(found)
    }
}

/// Refuse arguments the schema doesn't know or misses. A misspelled safety switch such as
/// `dryrun` must stop the call: a server would ignore it and do the real thing.
pub(crate) fn check_arguments(schema: &Value, input: &Value) -> Result<(), String> {
    let Value::Object(given) = input else {
        return Err("the arguments must be a JSON object".into());
    };
    let empty = Map::new();
    let known = schema.get("properties").and_then(Value::as_object).unwrap_or(&empty);
    let open = known.is_empty()
        || schema.get("patternProperties").is_some()
        || schema.get("additionalProperties").is_some_and(|more| more != &Value::Bool(false));
    let unknown: Vec<&str> =
        given.keys().filter(|name| !open && !known.contains_key(*name)).map(String::as_str).collect();
    let required = schema.get("required").and_then(Value::as_array);
    let missing: Vec<&str> = required
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|name| !given.contains_key(*name))
        .collect();
    let mut wrong = Vec::new();
    if !unknown.is_empty() {
        wrong.push(format!("unknown: {}", unknown.join(", ")));
    }
    if !missing.is_empty() {
        wrong.push(format!("missing: {}", missing.join(", ")));
    }
    if wrong.is_empty() {
        return Ok(());
    }
    let all: Vec<&str> = known.keys().map(String::as_str).collect();
    Err(format!(
        "nothing was run, because the arguments are wrong ({}). They are: {}",
        wrong.join("; "),
        all.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MODEL-116, CC-814
    #[test]
    fn a_choice_at_the_top_becomes_one_object() {
        let schema = json!({
            "oneOf": [
                {"type": "object", "properties": {"id": {"type": "string"}, "all": {"type": "boolean"}}, "required": ["id", "all"]},
                {"type": "object", "properties": {"name": {"type": "string"}, "all": {"type": "boolean"}}, "required": ["name", "all"]}
            ]
        });
        assert_eq!(
            repaired(&schema).unwrap(),
            json!({"properties": {"id": {"type": "string"}, "all": {"type": "boolean"}, "name": {"type": "string"}}, "required": ["all"], "type": "object"})
        );
        assert_eq!(repaired(&json!({})).unwrap(), json!({"type": "object", "properties": {}}));
        assert!(repaired(&json!({"type": "string"})).unwrap_err().contains("must be an object"));
    }

    /// MODEL-116
    #[test]
    fn references_are_filled_in_and_never_fetched() {
        let schema = json!({
            "$schema": "https://json-schema.org/draft/2020-12/schema", "type": "object",
            "properties": {
                "a": {"$ref": "#/$defs/a", "description": "mine"},
                "b": {"$ref": "https://example.com/schema"},
                "definitions": {"type": "string", "pattern": "^(?!x)"}
            },
            "$defs": {"a": {"type": "object", "properties": {"again": {"$ref": "#/$defs/a"}}}}
        });
        assert_eq!(
            repaired(&schema).unwrap(),
            json!({"type": "object", "properties": {
                "a": {"type": "object", "properties": {"again": {}}, "description": "mine"},
                "b": {}, "definitions": {"type": "string"}
            }})
        );
    }

    #[test]
    fn a_schema_that_explodes_is_refused() {
        let mut defs = Map::new();
        for level in 0..20 {
            let next = json!({"$ref": format!("#/$defs/{}", level + 1)});
            defs.insert(level.to_string(), json!({"properties": {"a": next, "b": next}}));
        }
        let schema = json!({"type": "object", "properties": {"x": {"$ref": "#/$defs/0"}}, "$defs": defs});
        assert!(repaired(&schema).unwrap_err().contains("too deep or too large"));
        let large = json!({"type": "object", "description": "x".repeat(MAX_SIZE)});
        assert!(repaired(&large).unwrap_err().contains("too large"));
    }

    /// SAFE-215
    #[test]
    fn a_misspelled_switch_stops_the_call() {
        let schema =
            json!({"type": "object", "properties": {"path": {}, "dryRun": {}}, "required": ["path"]});
        assert!(check_arguments(&schema, &json!({"path": "a", "dryRun": true})).is_ok());
        let error = check_arguments(&schema, &json!({"dryrun": true})).unwrap_err();
        assert_eq!(
            error,
            "nothing was run, because the arguments are wrong (unknown: dryrun; missing: path). They are: path, dryRun"
        );
        let open = json!({"type": "object", "properties": {"a": {}}, "additionalProperties": true});
        assert!(check_arguments(&open, &json!({"b": 1})).is_ok());
        assert!(check_arguments(&json!({"type": "object", "properties": {}}), &json!({"b": 1})).is_ok());
    }
}
