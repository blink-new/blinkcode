use serde_json::json;

use super::*;

fn spec(properties: Value, required: &[&str]) -> ToolSpec {
    ToolSpec {
        name: "Sample".into(),
        description: String::new(),
        input_schema: json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        }),
    }
}

fn edit() -> ToolSpec {
    spec(
        json!({
            "file_path": {"type": "string"},
            "old_string": {"type": "string"},
            "new_string": {"type": "string"},
            "replace_all": {"type": "boolean"},
            "limit": {"type": "integer", "minimum": 1, "maximum": 5000},
            "mode": {"type": "string", "enum": ["content", "files_with_matches"]},
            "paths": {"type": "array", "items": {"type": "string"}},
            "edits": {"type": "array", "items": {
                "type": "object",
                "properties": {"old_string": {"type": "string"}, "new_string": {"type": "string"}},
                "required": ["old_string", "new_string"],
                "additionalProperties": false,
            }},
        }),
        &["file_path"],
    )
}

fn message(result: Result<Value, ToolError>) -> String {
    result.unwrap_err().to_string()
}

/// MODEL-108
#[test]
fn other_names_are_understood_at_every_level() {
    let sent = json!({"filePath": "a", "old_str": "x", "newText": "y", "explanation": "because",
        "edits": [{"old_text": "1", "replacement": "2"}]});
    assert_eq!(
        prepare(&edit(), sent).unwrap(),
        json!({"file_path": "a", "old_string": "x", "new_string": "y",
            "edits": [{"old_string": "1", "new_string": "2"}]})
    );
    // The same value under two names is no question; two values are.
    assert!(prepare(&edit(), json!({"file_path": "a", "filePath": "a"})).is_ok());
    assert!(message(prepare(&edit(), json!({"file_path": "a", "path": "b"}))).contains("given twice"));
}

/// MODEL-106
#[test]
fn numbers_and_switches_may_come_as_text() {
    let sent = json!({"path": "a", "limit": "30", "all": "True", "paths": "[\"a\",\"b\"]"});
    assert_eq!(
        prepare(&edit(), sent).unwrap(),
        json!({"file_path": "a", "limit": 30, "replace_all": true, "paths": ["a", "b"]})
    );
    for (field, bad) in [("limit", "30s"), ("replace_all", "yes")] {
        let error = message(prepare(&edit(), json!({"path": "a", field: bad})));
        assert!(error.contains(&format!("`{field}` must be")) && error.contains(bad), "{error}");
    }
}

/// MODEL-107
#[test]
fn null_means_absent() {
    let sent = json!({"file_path": "a", "limit": null, "replace_all": null});
    assert_eq!(prepare(&edit(), sent).unwrap(), json!({"file_path": "a"}));
    assert!(message(prepare(&edit(), json!({"file_path": null}))).contains("`file_path` is missing"));
}

/// MODEL-109
#[test]
fn numbers_out_of_range_are_refused() {
    let limit = |raw: &str| {
        let value: Value = serde_json::from_str(raw).unwrap();
        prepare(&edit(), json!({"file_path": "a", "limit": value}))
    };
    for bad in ["1e308", "-1", "0.5", "99999999999999999999", "\"NaN\"", "\"1e999\"", "0", "5001"] {
        assert!(message(limit(bad)).contains("`limit` must be"), "{bad}");
    }
    assert_eq!(limit("20.0").unwrap()["limit"], 20);
}

#[test]
fn one_value_becomes_a_list_and_text_becomes_an_object() {
    let sent = json!({"file_path": "a", "paths": "src", "edits": "{\"old\":\"1\",\"new\":\"2\"}"});
    let repaired = prepare(&edit(), sent).unwrap();
    assert_eq!(repaired["paths"], json!(["src"]));
    assert_eq!(repaired["edits"], json!([{"old_string": "1", "new_string": "2"}]));

    let whole = Value::String("{\"path\":\"a\"}".into());
    assert_eq!(prepare(&edit(), whole).unwrap(), json!({"file_path": "a"}));
    assert_eq!(prepare(&edit(), json!({"input": {"path": "a"}})).unwrap(), json!({"file_path": "a"}));
    assert_eq!(prepare(&edit(), json!("src/main.rs")).unwrap(), json!({"file_path": "src/main.rs"}));
}

#[test]
fn an_option_is_found_whatever_its_spelling() {
    let sent = json!({"file_path": "a", "mode": "filesWithMatches"});
    assert_eq!(prepare(&edit(), sent).unwrap()["mode"], "files_with_matches");
    let error = message(prepare(&edit(), json!({"file_path": "a", "mode": "lines"})));
    assert!(error.contains("must be one of content, files_with_matches"), "{error}");
}

/// SAFE-215: a misspelt switch is named, never dropped in silence.
#[test]
fn a_misspelt_name_is_asked_about() {
    let error = message(prepare(&edit(), json!({"file_path": "a", "replace_al": true})));
    assert!(error.contains("`replace_al` is unknown, did you mean `replace_all`"), "{error}");
}

#[test]
fn an_error_says_everything_the_next_call_needs() {
    let error = message(prepare(&edit(), json!({"limit": "x", "edits": [{"old_string": "a"}]})));
    for part in [
        "Sample was not run",
        "`limit` must be a number",
        "`edits[0].new_string` is missing",
        "`file_path` is missing",
        "file_path (text, required)",
        "edits (list of {old_string, new_string})",
        "limit (whole number)",
        "mode (content | files_with_matches)",
    ] {
        assert!(error.contains(part), "{part} is not in: {error}");
    }
}

/// A server's own schema may use words we don't know. We leave alone what we don't understand.
#[test]
fn an_unknown_schema_passes_through() {
    let odd = ToolSpec {
        name: "odd".into(),
        description: String::new(),
        input_schema: json!({"properties": {"a": {"oneOf": [{"type": "string"}, {"type": "null"}]}}}),
    };
    let sent = json!({"a": [1, {"b": null}], "extra": {"c": 1}});
    assert_eq!(prepare(&odd, sent.clone()).unwrap(), sent);
}
