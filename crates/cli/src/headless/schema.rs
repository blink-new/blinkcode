//! Holds the answer of a run to a JSON Schema.

use std::fs;

use serde_json::Value;

/// How often the model may correct its answer.
pub const CORRECTIONS: u32 = 4;

pub struct Schema {
    text: String,
    validator: jsonschema::Validator,
}

impl Schema {
    /// `given` is a schema, or the path of a file with one. A schema that is wrong is refused
    /// here, before anything is paid for.
    pub fn read(given: &str) -> Result<Self, String> {
        let text = if given.trim_start().starts_with('{') {
            given.to_owned()
        } else {
            fs::read_to_string(given)
                .map_err(|error| format!("The schema file {given} can't be read: {error}"))?
        };
        let text = text.trim_start_matches('\u{feff}').trim().to_owned();
        let schema: Value =
            serde_json::from_str(&text).map_err(|error| format!("The schema is not valid JSON: {error}"))?;
        if !schema.is_object() {
            return Err("The schema must be a JSON object.".into());
        }
        let validator = jsonschema::validator_for(&schema)
            .map_err(|error| format!("The schema is not valid: {error}"))?;
        Ok(Self { text, validator })
    }

    /// Added to the task. The provider's own schema mode isn't used, because many models then
    /// answer at once and never call a tool.
    pub fn instruction(&self) -> String {
        format!(
            "When the work is done, answer with one JSON value that fits this JSON Schema. Write nothing before \
             it and nothing after it, and no code fence.\n\n{}",
            self.text
        )
    }

    /// The value in the answer, or what is wrong with it, for the model.
    pub fn check(&self, answer: &str) -> Result<Value, String> {
        let value = find_json(answer).ok_or(
            "Your answer is not one JSON value. Answer again with the JSON value alone, without other words.",
        )?;
        let errors: Vec<String> = self
            .validator
            .iter_errors(&value)
            .take(5)
            .map(|error| match error.instance_path().to_string() {
                path if path.is_empty() => format!("- {error}"),
                path => format!("- at {path}: {error}"),
            })
            .collect();
        if errors.is_empty() {
            return Ok(value);
        }
        Err(format!(
            "Your answer does not fit the schema:\n{}\nAnswer again with the corrected JSON value alone.",
            errors.join("\n")
        ))
    }
}

/// The whole answer as JSON, or the last code block in it.
fn find_json(answer: &str) -> Option<Value> {
    if let Ok(value) = serde_json::from_str(answer.trim()) {
        return Some(value);
    }
    let end = answer.rfind("```")?;
    let start = answer[..end].rfind("```")? + 3;
    let block = &answer[start..end];
    let block = block.strip_prefix("json").unwrap_or(block);
    serde_json::from_str(block.trim()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NAME: &str = r#"{"type":"object","required":["name"],"properties":{"name":{"type":"string"}}}"#;

    /// CC-048, CX-048, MODEL-315
    #[test]
    fn an_answer_must_fit() {
        let schema = Schema::read(NAME).unwrap();
        let ada = json!({"name": "ada"});
        assert_eq!(schema.check(r#" {"name":"ada"} "#), Ok(ada.clone()));
        assert_eq!(schema.check("Here:\n```json\n{\"name\":\"ada\"}\n```"), Ok(ada.clone()));
        assert_eq!(schema.check("```\n{\"name\":\"ada\"}\n```\nDone."), Ok(ada));
        assert!(schema.check("The name is ada.").unwrap_err().contains("not one JSON value"));
        let wrong = schema.check(r#"{"name":7}"#).unwrap_err();
        assert!(wrong.contains("at /name") && wrong.contains("string"), "{wrong}");
    }

    /// MODEL-315
    #[test]
    fn a_wrong_schema_is_refused_before_the_run() {
        for schema in
            [r#"{"type":"nope"}"#, "{", "/no/such/file.json", r#"{"$ref":"https://example.invalid/s"}"#]
        {
            assert!(Schema::read(schema).is_err(), "{schema}");
        }
        let folder = std::env::temp_dir().join(format!("blinkcode-schema-{}", std::process::id()));
        fs::write(&folder, "\u{feff}{\"type\":\"array\"}\n").unwrap();
        let schema = Schema::read(folder.to_str().unwrap()).unwrap();
        fs::remove_file(&folder).unwrap();
        assert_eq!(schema.check("[1]"), Ok(json!([1])));
    }
}
