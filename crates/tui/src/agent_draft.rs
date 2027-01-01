//! A draft of an agent, out of a sentence of the person: what the model is asked, and what of its answer is taken.

use serde::Deserialize;

use crate::{
    agent_form::{AgentWords, READING, TOOLS, one_word},
    text,
};

/// What came of an answer.
#[derive(Debug, PartialEq, Eq)]
pub struct Draft {
    pub words: AgentWords,
    /// What the person should know about it.
    pub note: Option<String>,
}

#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    name: String,
    description: String,
    #[serde(default)]
    tools: Option<Vec<String>>,
    prompt: String,
}

/// `taken` are the names of the agents there are.
pub fn question(sentence: &str, taken: &[String]) -> String {
    let tools: Vec<String> = TOOLS.iter().map(|(name, does)| format!("{name} ({does})")).collect();
    let sentence = sentence.trim();
    format!(
        "Write the definition of an agent. An agent is a helper with a conversation of its own: it gets one task, \
         works on it with tools, and reports the result to whoever started it.\n\n\
         This is what the person wants it to do:\n<wish>\n{sentence}\n</wish>\n\n\
         Answer with one JSON object and nothing else. Its keys:\n\
         - `name`: one or two words in small letters, joined by a dash. These are taken: {}.\n\
         - `description`: one sentence that says when to start it.\n\
         - `tools`: the tools it needs, out of these: {}. Leave out what it doesn't need. For one that only looks at \
         things, take {}. null gives it all of them.\n\
         - `prompt`: what it is told at the start: what it has to do, in which order, what it has to leave alone, and \
         what its report says. Speak to it as `you`, in short sentences and less than 250 words.\n\
         Write `description` and `prompt` in the language of the wish. Add nothing to the wish that the person would \
         be surprised by.",
        taken.join(", "),
        tools.join(", "),
        READING.join(", "),
    )
}

/// What the model wrote, without anything that can't be seen. `None` when it is no such answer.
pub fn read(answer: &str, taken: &[String]) -> Option<Draft> {
    let object = answer.get(answer.find('{')?..=answer.rfind('}')?)?;
    let answer: Answer = serde_json::from_str(object).ok()?;
    let one_line = |text: &str| seen(text).split_whitespace().collect::<Vec<_>>().join(" ");
    let (about, prompt) = (one_line(&answer.description), seen(&answer.prompt).trim().to_owned());
    if about.is_empty() || prompt.is_empty() {
        return None;
    }
    let mut notes = Vec::new();
    let known = |tool: &String| TOOLS.iter().any(|(name, _)| name == tool);
    let tools = answer.tools.map(|tools| {
        let (known, unknown): (Vec<String>, Vec<String>) =
            tools.iter().map(|tool| one_line(tool)).partition(known);
        if !unknown.is_empty() {
            notes.push(format!("Left out, because there is no such tool: {}", unknown.join(", ")));
        }
        known
    });
    let mut name = one_word(&seen(&answer.name));
    if taken.iter().any(|taken| taken.eq_ignore_ascii_case(&name)) {
        notes.push(format!("There is an agent {name} already, so this one needs another name"));
        name.clear();
    }
    let words = AgentWords { name, about, tools, model: None, prompt };
    Some(Draft { words, note: (!notes.is_empty()).then(|| notes.join(". ")) })
}

/// Without control characters, and without signs that only a model would read.
fn seen(text: &str) -> String {
    let mut out = String::new();
    for letter in text.replace("\r\n", "\n").replace('\t', " ").chars() {
        let previous = out.chars().next_back().unwrap_or(' ');
        if letter == '\n' || !letter.is_control() && !text::is_hidden(letter, previous, true) {
            out.push(letter);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draft_has_only_what_there_is_and_what_is_seen() {
        let taken = ["explore".to_owned(), "critic".to_owned()];
        let asked = question(" Finds faults. ", &taken);
        assert!(
            asked.contains("<wish>\nFinds faults.\n</wish>") && asked.contains("explore, critic"),
            "{asked}"
        );

        let answer = "Here it is:\n```json\n{\"name\": \"Change Reviewer\", \"description\": \"Reviews\\na change.\", \
                      \"tools\": [\"Read\", \"Delete\"], \"prompt\": \"Read it.\\n\\u001b[2JSay\\u200b what.\"}\n```";
        let draft = read(answer, &taken).unwrap();
        let words = AgentWords {
            name: "change-reviewer".into(),
            about: "Reviews a change.".into(),
            tools: Some(vec!["Read".into()]),
            model: None,
            prompt: "Read it.\n[2JSay what.".into(),
        };
        assert_eq!(draft.words, words);
        assert!(draft.note.unwrap().ends_with("no such tool: Delete"));

        // None of its tools exists: it gets none, and not all of them.
        let none = r#"{"name": "critic", "description": "x", "tools": ["Delete"], "prompt": "y"}"#;
        let draft = read(none, &taken).unwrap();
        assert_eq!((draft.words.name.as_str(), draft.words.tools), ("", Some(Vec::new())));
        assert!(draft.note.unwrap().contains("needs another name"));
        for wrong in ["", "I can't do that.", "{}", r#"{"description": " ", "prompt": "x"}"#, "} {"] {
            assert!(read(wrong, &taken).is_none(), "{wrong}");
        }
    }
}
