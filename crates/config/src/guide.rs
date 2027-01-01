//! The skill that comes with the program: how Blink Code itself is set up. People read the same text in
//! `docs/`, and the keys come from the types, so neither can get old.

use std::fmt::Write;

use crate::{
    Config, Entry, Settings, Skill,
    change::{leaves, told},
    shape::{Field, Shape, Shaped, Who},
};

/// Its name.
pub const GUIDE: &str = "blinkcode";
/// Behind its name: look whether what stands in the settings works.
pub const CHECK: &str = "check";

const SETTINGS: &str = include_str!("../../../docs/settings.md");
const MODELS: &str = include_str!("../../../docs/models.md");
const SANDBOX: &str = include_str!("../../../docs/sandbox.md");

/// What `docs/models.md` says about a setting, by its heading.
const IN_MODELS: &[(&str, &[&str])] = &[
    ("model", &["Which model answers"]),
    ("planModel", &["A strong model for the plan, a cheaper one for the work"]),
    ("models", &["Settings for one model"]),
    ("providers", &["Models of other providers", "What a provider does differently"]),
    ("effort", &["How hard a model thinks"]),
    ("zeroRetention", &["Only providers that keep nothing"]),
];

pub(crate) fn skill() -> Skill {
    let description = "How Blink Code itself works: models, permissions, MCP, hooks, keys. Load it to answer about it \
                       or to change its settings.";
    Skill {
        entry: Entry { name: GUIDE.into(), description: description.into(), ..Entry::default() },
        argument_hint: Some("setting".into()),
        for_person: true,
        for_model: true,
        ..Skill::default()
    }
}

/// The guide, or all keys of the setting that is asked for.
pub(crate) fn text(config: &Config, asked: &str) -> String {
    let Shape::Object(fields) = Settings::SHAPE else { return SETTINGS.into() };
    // The name of a setting is one word. More words are a question.
    let is_question = asked.split_whitespace().nth(1).is_some();
    let wanted = letters(asked.split('.').next().unwrap_or_default());
    if wanted.is_empty() || is_question {
        let asks = if is_question { format!("\nWhat is asked: {}\n", asked.trim()) } else { String::new() };
        return format!("{}\n\n{SETTINGS}{asks}", here(config));
    }
    let is_it = |field: &&Field| letters(field.key) == wanted;
    let begins = |field: &&Field| letters(field.key).starts_with(&wanted);
    let Some(field) = fields.iter().find(is_it).or_else(|| fields.iter().find(begins)) else {
        let names: Vec<&str> = fields.iter().map(|field| field.key).collect();
        return format!("There is no setting {asked:?}. There are: {}.", names.join(", "));
    };
    let mut out = format!("All keys of `{}`:\n\n", field.key);
    keys(field, "", Who::Anyone, &mut out);
    out.push_str(&now(config, field.key));
    let more = IN_MODELS.iter().find(|(key, _)| *key == field.key).map_or(&[][..], |(_, parts)| parts);
    more.iter().for_each(|heading| out.push_str(&format!("\n{}\n", section(MODELS, heading))));
    if field.key == "sandbox" {
        let _ = write!(out, "\n{SANDBOX}");
    }
    out
}

/// What only this computer knows, and how an agent changes a file that it never sees.
fn here(config: &Config) -> String {
    let (own, project) = (&config.paths().config, config.project().root.join(".blinkcode"));
    let place = |file: std::path::PathBuf| {
        let there = if file.is_file() { "" } else { ", which isn't there yet" };
        format!("`{}`{there}", file.display())
    };
    format!(
        "This is about Blink Code {}, the program you run in. Answer from this text, and say so when it doesn't hold \
         the answer.\n\n\
         On this computer the person's own settings are {}, those for this project {}, and their keys {}.\n\n\
         ## How you change a setting\n\n\
         You can't read or edit these files, because keys may be in them. Call `Skill` with `{GUIDE}` and one of \
         these as `args`, and the program changes only those lines. Comments and everything else stay.\n\n\
         - `providers`, or the name of another setting: every key it has, and what is set now. Look there before you \
         set something.\n\
         - `set {{\"providers\": {{\"llm\": {{\"baseUrl\": \"https://llm.example.com/v1\"}}}}}}`: what you write is \
         added, and a value that is there is replaced. A list gets new items and keeps the others. `null` takes one \
         out.\n\
         - `remove {{\"permissions\": {{\"allow\": [\"Bash(npm test)\"]}}}}`: takes items out of a list, or a \
         setting.\n\
         - `set project {{…}}` and `set local {{…}}`: for everybody in this project, or for the person in this \
         project.\n\
         - `{CHECK}`: reads the files again, and asks the person's own model servers whether they answer. Your \
         commands can't see keys, so `blinkcode models` in Bash doesn't show that.\n\n\
         The person sees the lines and decides, so don't ask before. Never put a key, password or token into it, and \
         don't ask for one: name its variable. Afterwards call `{CHECK}`, and say in one or two sentences what is set \
         now and how to use it.",
        env!("CARGO_PKG_VERSION"),
        place(own.join("settings.json")),
        place(project.join("settings.json")),
        place(own.join("keys.json")),
    )
}

/// What stands in the files for this setting, without anything that may be a key.
fn now(config: &Config, key: &str) -> String {
    let mut out = String::new();
    for found in config.explain_at(&[key]) {
        let mut all = Vec::new();
        leaves(&found.value, key, &mut all);
        let _ = writeln!(out, "\nIn {}:", found.origin.file.display());
        for (key, value) in all.iter().take(MOST) {
            let _ = writeln!(out, "- `{key}`: {}", told(key, value));
        }
        if let more @ 1.. = all.len().saturating_sub(MOST) {
            let _ = writeln!(out, "- and {more} more");
        }
    }
    if out.is_empty() { format!("\n`{key}` isn't set now.\n") } else { format!("\nSet now:\n{out}") }
}

/// Longer lists fill the conversation and help nobody.
const MOST: usize = 60;

/// One line for each key that holds a value, with the whole way to it.
fn keys(field: &Field, before: &str, who: Who, out: &mut String) {
    let path = format!("{before}{}", field.key);
    let only = match field.who {
        who_now if who_now == who => "",
        Who::Person => " Only in the person's own file.",
        Who::Company => " Only in the company's managed.json.",
        Who::Anyone | Who::Trusted => "",
    };
    let (kind, below, step) = kind(&field.shape);
    let _ = writeln!(out, "- `{path}{step}`{kind}: {}{only}", field.help.trim());
    for inner in below {
        keys(inner, &format!("{path}{step}."), field.who, out);
    }
}

/// What a value looks like, the keys inside it, and what stands between them and its own name.
fn kind(shape: &Shape) -> (String, &'static [Field], &'static str) {
    match shape {
        Shape::Any => (String::new(), &[], ""),
        Shape::Bool => (" (true or false)".into(), &[], ""),
        Shape::Whole(_) | Shape::Number => (" (number)".into(), &[], ""),
        Shape::Text => (" (text)".into(), &[], ""),
        Shape::Object(fields) => (String::new(), fields, ""),
        Shape::Choice(choices) => {
            let words: Vec<&str> = choices.iter().map(|choice| choice.name).collect();
            (format!(" ({})", words.join(", ")), &[], "")
        }
        Shape::List(item) => match kind(item) {
            (_, [], _) => (" (list)".into(), &[], ""),
            (_, fields, _) => (" (list)".into(), fields, "[]"),
        },
        Shape::Map(item) | Shape::Names(item) => {
            let (kind, fields, step) = kind(item);
            (kind, fields, if step == "[]" { ".<name>[]" } else { ".<name>" })
        }
    }
}

fn letters(text: &str) -> String {
    text.chars().filter(char::is_ascii_alphanumeric).map(|letter| letter.to_ascii_lowercase()).collect()
}

/// A part of a page, from its heading to the next one.
fn section<'a>(page: &'a str, heading: &str) -> &'a str {
    let Some(from) = page.find(&format!("## {heading}")) else { return "" };
    let rest = &page[from..];
    rest[3..].find("\n## ").map_or(rest, |end| &rest[..end + 3]).trim_end()
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::{read_json, settings_schema};

    /// What a path leads to in the schema. `<name>` stands for any name.
    fn at<'a>(schema: &'a Value, path: &[&str]) -> Option<&'a Value> {
        path.iter().try_fold(schema, |schema, key| {
            let schema = schema.get("anyOf").map_or(schema, |any| &any[0]);
            let schema = if schema["items"].is_object() { &schema["items"] } else { schema };
            schema["properties"]
                .get(key)
                .or_else(|| schema.get("additionalProperties").filter(|all| all.is_object()))
        })
    }

    /// Every key in a file that is shown, whole.
    fn paths<'a>(value: &'a Value, before: &[&'a str], out: &mut Vec<Vec<&'a str>>) {
        match value {
            Value::Object(all) => all.iter().for_each(|(key, value)| {
                let path = [before, &[key.as_str()]].concat();
                paths(value, &path, out);
                out.push(path);
            }),
            Value::Array(all) => all.iter().for_each(|value| paths(value, before, out)),
            _ => {}
        }
    }

    /// The examples and the names in the text are keys that there are.
    #[test]
    fn every_key_that_is_named_exists() {
        let schema = settings_schema();
        let top = |key: &str| schema["properties"].get(key).is_some();
        let readme = include_str!("../../../README.md");
        let mut count = 0;
        for page in [SETTINGS, MODELS, readme] {
            let blocks = page.split("```").skip(1).step_by(2);
            for block in blocks.filter_map(|block| block.strip_prefix("jsonc").or(block.strip_prefix("json")))
            {
                let value = read_json(block).unwrap_or_else(|why| panic!("{why}: {block}"));
                let mut all = Vec::new();
                paths(&value, &[], &mut all);
                // The one file that holds keys of the keyboard.
                for path in all.iter().filter(|path| !path[0].starts_with("ctrl+")) {
                    assert!(at(&schema, path).is_some(), "{path:?} in {block}");
                    count += 1;
                }
            }
            for name in
                page.split('`').skip(1).step_by(2).filter(|name| name.contains('.') && !name.contains(' '))
            {
                let first = name.split('.').next().unwrap_or_default();
                if top(first) && !name.ends_with(".json") {
                    let path: Vec<&str> = name.split('.').collect();
                    assert!(at(&schema, &path).is_some(), "{name}");
                    count += 1;
                }
            }
        }
        assert!(count > 60, "only {count} were found");
    }

    #[test]
    fn a_setting_is_told_with_all_its_keys() {
        let mut all = String::new();
        let Shape::Object(fields) = Settings::SHAPE else { panic!() };
        fields.iter().for_each(|field| keys(field, "", Who::Anyone, &mut all));
        for line in [
            "- `providers.<name>.baseUrl` (text): Where requests go",
            "- `providers.<name>.models.<name>.contextWindow` (number): ",
            "- `permissions.defaultMode` (default, accept-edits, plan, auto, dont-ask, bypass): ",
            "- `hooks.<name>[].hooks[].command` (text): ",
            "- `mcpServers.<name>.args` (list): ",
        ] {
            assert!(all.contains(line), "{line}\n{all}");
        }
        for (_, headings) in IN_MODELS {
            for heading in *headings {
                let part = section(MODELS, heading);
                assert!(part.len() > 200 && !part[3..].contains("\n## "), "{heading}: {part}");
            }
        }
    }
}
