use serde_json::json;

use super::*;

fn spec(properties: Value, required: &[&str]) -> Form {
    crate::tool::spec("Sample", "", properties, required)
}

fn edit() -> Form {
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
    let odd = Form::of(json!({"properties": {"a": {"oneOf": [{"type": "string"}, {"type": "null"}]}}}));
    let sent = json!({"a": [1, {"b": null}], "extra": {"c": 1}});
    assert_eq!(prepare(&odd, sent.clone()).unwrap(), sent);
}

/// The engine repairs once, asks the person about the result, and the tool reads it again. If a
/// second repair changed anything, something else would run than what was shown.
#[test]
fn a_second_repair_changes_nothing() {
    let mut state = 11_u64;
    let mut next = move |below: usize| {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as usize % below
    };
    let names =
        ["file_path", "path", "filePath", "old_str", "edits", "paths", "limit", "all", "mode", "input", "x"];
    let texts = [
        "a",
        "",
        "30",
        "true",
        "content",
        "[\"a\"]",
        "[\"[1]\"]",
        "{\"old\":\"1\",\"new\":\"2\"}",
        "[[\"b\"]]",
        "null",
    ];
    fn value(next: &mut impl FnMut(usize) -> usize, names: &[&str], texts: &[&str], depth: usize) -> Value {
        match next(if depth == 0 { 5 } else { 8 }) {
            0..=2 => Value::String(texts[next(texts.len())].to_owned()),
            3 => json!(next(100)),
            4 => [Value::Null, json!(true), json!(1.0), json!(-3)][next(4)].clone(),
            5 => (0..next(3)).map(|_| value(next, names, texts, depth - 1)).collect(),
            _ => Value::Object(
                (0..next(4))
                    .map(|_| (names[next(names.len())].to_owned(), value(next, names, texts, depth - 1)))
                    .collect(),
            ),
        }
    }
    let mut repaired = 0;
    for _ in 0..8_000 {
        let mut sent = value(&mut next, &names, &texts, 3);
        if let Value::Object(fields) = &mut sent
            && next(2) == 0
        {
            fields.insert("file_path".into(), json!("a"));
        }
        if let Ok(once) = prepare(&edit(), sent.clone()) {
            assert_eq!(prepare(&edit(), once.clone()).as_ref(), Ok(&once), "{sent}");
            repaired += 1;
        }
    }
    assert!(repaired > 200, "{repaired}");
}

/// Every name in a form, also inside its lists, and whether it is sent.
fn all_names(schema: &Value, out: &mut Vec<(String, bool)>) {
    for name in names(schema) {
        out.push((name.to_owned(), !is_quiet(schema, name)));
        all_names(&schema["properties"][name]["items"], out);
    }
}

/// A model that a provider holds to the form can't write a field that isn't in there. When an error named one, Muse
/// Ember wrote nonsense for it six times in a row.
#[test]
fn no_error_names_a_field_that_was_not_sent() {
    use crate::{EditForm, ToolOptions, tool::MADE};
    let mut count = 0;
    for edit_form in [EditForm::Every, EditForm::Replace, EditForm::Patch, EditForm::Anchors] {
        let mut options = ToolOptions::new("outputs");
        options.edit_form = edit_form;
        crate::builtin(options);
    }
    for form in MADE.take() {
        let (mut all, mut sent) = (Vec::new(), Vec::new());
        all_names(form.understood(), &mut all);
        all_names(&form.sent().input_schema, &mut sent);
        // An error explains two levels: the arguments, and the fields of each list.
        let schema = &form.sent().input_schema;
        let of_lists = names(schema).flat_map(|name| names(&schema["properties"][name]["items"]));
        let explained: Vec<&str> = names(schema).chain(of_lists).collect();
        let tool = &form.sent().name;
        let hidden: Vec<&String> = all.iter().filter(|(_, is_sent)| !is_sent).map(|(name, _)| name).collect();
        count += hidden.len();
        for name in &hidden {
            assert!(!sent.iter().any(|(sent, _)| sent == *name), "{tool}: {name} is sent and hidden");
        }
        // What is wrong, a slip in each name, and one thing that no tool takes.
        let slips = all.iter().map(|(name, _)| json!({format!("{name}x"): true}));
        for input in slips.chain([json!({}), json!([]), json!(7)]) {
            let error = match prepare(&form, input.clone()) {
                Ok(_) => refusal(&form, &["it failed".into()]).to_string(),
                Err(error) => error.to_string(),
            };
            let words: Vec<&str> =
                error.split(|c: char| !(c.is_alphanumeric() || "-_".contains(c))).collect();
            for name in &hidden {
                assert!(!words.contains(&name.as_str()), "{tool} names {name}, which isn't sent: {error}");
            }
            for name in &explained {
                assert!(words.contains(name), "{tool} doesn't name {name}: {error}");
            }
        }
    }
    assert!(count > 5, "some are hidden, or this looks at nothing");
}

/// One that isn't sent and has a wrong value is told by the name that the model gave it.
#[test]
fn a_hidden_field_has_only_the_name_it_came_with() {
    let form =
        spec(json!({"path": {"type": "string"}, "-A": crate::tool::quiet(json!({"type": "integer"}))}), &[]);
    let error = message(prepare(&form, json!({"after_context": "some"})));
    assert!(error.contains("`after_context` must be a number") && !error.contains("-A"), "{error}");
}
