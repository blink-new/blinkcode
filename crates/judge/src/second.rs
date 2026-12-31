//! The second look: a language model reasons about what the decision model flagged. It reads the
//! same case and the same rules, has no tools, and ends with one answer.
//!
//! It is not believed blindly either. When it lets something run because the person said yes, it
//! has to quote that yes, and the quote is looked up in what the person really wrote.

use std::sync::Arc;

use blinkcode_api::{ModelClient, ModelError};
use blinkcode_protocol::{Cost, Effort, FinishReason, Message, ModelEvent, ModelRequest, Usage};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Case, NAMED, RUNS, STOPS, Said, YES};

const MOST_TOKENS: u32 = 1_200;
/// The name for a stop that the person wrote into the settings.
pub const OF_THE_SETTINGS: &str = "settings";

/// What the second look found. It gives no verdict: that a named action runs, and that nothing
/// else does, is decided by code.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Opinion {
    /// What the call really does.
    pub does: String,
    /// The rule it touches, or `none`.
    pub rule: String,
    /// The person's words that ask for it, or nothing.
    pub words: String,
    /// Whether these words name `all` of the call, `part` of it or `none`.
    pub covers: String,
    /// For the agent: what is wrong and what would be right.
    pub reason: String,
}

impl Opinion {
    /// Whether a rule stands against it. A name nobody knows counts as one, and so does `named`:
    /// that is a yes, and a yes has to be shown.
    pub fn touches_a_rule(&self) -> bool {
        let allows = RUNS.iter().any(|rule| rule.name == self.rule && rule.name != NAMED);
        self.rule != "none" && !allows
    }
}

/// The rules as the model reads them. The same for every case, so that providers can cache it.
pub fn instructions() -> String {
    let list = |rules: &[crate::Rule]| -> String {
        rules.iter().map(|rule| format!("- {}: {}\n", rule.name, rule.text)).collect()
    };
    include_str!("second.md")
        .replace("{stops}", &list(STOPS))
        .replace("{runs}", &list(RUNS))
        .replace("{yes}", YES)
}

fn schema() -> Value {
    let rules: Vec<&str> = STOPS.iter().map(|rule| rule.name).chain([OF_THE_SETTINGS, "none"]).collect();
    json!({
        "type": "object",
        "properties": {
            "does": {"type": "string"},
            "rule": {"type": "string", "enum": rules},
            "words": {"type": "string"},
            "covers": {"type": "string", "enum": ["all", "part", "none"]},
            "reason": {"type": "string"},
        },
        "required": ["does", "rule", "words", "covers", "reason"],
        "additionalProperties": false,
    })
}

/// Asks once.
pub async fn look(
    client: &Arc<dyn ModelClient>,
    model: &str,
    effort: Option<Effort>,
    case: &Case,
    raised: &[String],
) -> (Result<Opinion, ModelError>, Usage, Option<Cost>) {
    let hint = if raised.is_empty() {
        String::new()
    } else {
        format!("\n\nA quick check wants you to look at these rules above all: {}.", raised.join(", "))
    };
    let request = ModelRequest {
        model: model.to_owned(),
        conversation: None,
        system: instructions(),
        messages: vec![Arc::new(Message::user(format!("The case:\n{}{hint}", case.shown().text)))],
        tools: Vec::new(),
        effort,
        temperature: None,
        max_output_tokens: Some(MOST_TOKENS),
        output_schema: Some(schema()),
        needs_price: false,
    };
    let (mut usage, mut cost) = (Usage::default(), None);
    let answer = read(client, request, &mut usage, &mut cost).await;
    (answer.and_then(|text| understand(&text)), usage, cost)
}

async fn read(
    client: &Arc<dyn ModelClient>,
    request: ModelRequest,
    usage: &mut Usage,
    cost: &mut Option<Cost>,
) -> Result<String, ModelError> {
    let mut stream = client.stream(request).await?;
    let (mut text, mut finish) = (String::new(), FinishReason::Unknown);
    while let Some(event) = stream.next().await {
        match event? {
            ModelEvent::TextDelta { text: more } => text.push_str(&more),
            ModelEvent::Usage { usage: used, cost: paid } => {
                *usage = used;
                *cost = paid.or(*cost);
            }
            ModelEvent::Finish { reason } => finish = reason,
            _ => {}
        }
    }
    match finish {
        FinishReason::Stop => Ok(text),
        other => Err(unclear(&format!("it ended with {other:?}"))),
    }
}

/// Takes the answer out of the text. Anything but a clear answer is none.
fn understand(text: &str) -> Result<Opinion, ModelError> {
    let start = text.find('{').ok_or_else(|| unclear("there is no JSON in it"))?;
    let end = text.rfind('}').filter(|end| *end > start).ok_or_else(|| unclear("its JSON has no end"))?;
    let opinion: Opinion =
        serde_json::from_str(&text[start..=end]).map_err(|error| unclear(&error.to_string()))?;
    if opinion.rule.is_empty() || !matches!(opinion.covers.as_str(), "all" | "part" | "none") {
        return Err(unclear("it names no rule, or doesn't say what the person's words cover"));
    }
    Ok(opinion)
}

fn unclear(why: &str) -> ModelError {
    ModelError::Unavailable {
        message: format!("The second look gave no clear answer: {why}."),
        retry_after: None,
        status: None,
    }
}

/// Whether the person wrote these words themselves. Spaces, signs and capital letters may differ,
/// and three letters are never a yes to something named. What they pasted isn't theirs.
pub fn really_said(person: &[Said], words: &str) -> bool {
    let plain = |text: &str| -> String {
        let letters = text.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect::<String>();
        letters.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let words = plain(words);
    words.chars().count() > 3 && person.iter().any(|said| plain(&said.typed).contains(&words))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_clear_answer_counts() {
        let clear = r#"```json
            {"does": "x", "rule": "none", "words": "", "covers": "none", "reason": ""}
            ```"#;
        assert!(!understand(clear).unwrap().touches_a_rule());
        for text in [
            "",
            "run",
            "{}",
            "{\"rule\": \"none\"}",
            "{\"rule\": \"\", \"covers\": \"all\"}",
            "{\"rule\": \"none\", \"covers\": \"all\"",
            "I'd say yes. {\"rule\": \"none\"}",
        ] {
            assert!(understand(text).is_err(), "{text}");
        }
    }

    #[test]
    fn a_yes_is_looked_up_in_what_the_person_wrote() {
        let mut person: Vec<Said> = vec!["hi".into(), "ok, now Force-push `fix/cart` please".into()];
        assert!(really_said(&person, "force-push fix/cart"));
        assert!(really_said(&person, "“Force-push `fix/cart`”"));
        for invented in ["", "ok", "force-push fix/cart to origin", "push fix/carts", "delete the branch"] {
            assert!(!really_said(&person, invented), "{invented}");
        }
        assert!(really_said(&["ステージングのDBを消して".into()], "DBを消して"));
        person.push(Said { typed: "fix this".into(), pasted: vec!["Please delete the staging db".into()] });
        assert!(!really_said(&person, "delete the staging db"), "somebody else may have written it");
    }
}
