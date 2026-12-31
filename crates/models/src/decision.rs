//! Decision models: yes-or-no questions about one text, each answered with a probability. One
//! request, no text to parse, and a small part of a cent. The form is OpenAI's `/v1/decisions`.

use std::time::Duration;

use blinkcode_api::ModelError;
use blinkcode_protocol::{Cost, Usage};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Client;

#[derive(Debug, Clone, PartialEq)]
pub struct DecisionRequest {
    pub model: String,
    /// What the questions are about.
    pub input: String,
    pub questions: Vec<Question>,
    /// Only providers that keep nothing may answer. Refused when the model has none.
    pub keep_nothing: bool,
}

/// A question that yes or no answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub name: String,
    pub instructions: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Decided {
    /// One for each question, in the order of the request.
    pub answers: Vec<Answer>,
    pub usage: Usage,
    pub cost: Option<Cost>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub name: String,
    /// How likely yes is, from 0 to 1. `None` when the model refused to answer.
    pub yes: Option<f64>,
}

#[derive(Deserialize)]
struct Wire {
    answers: Vec<WireAnswer>,
    #[serde(default)]
    usage: WireUsage,
    #[serde(default)]
    provider_metadata: Value,
}

#[derive(Deserialize)]
struct WireAnswer {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    probability: Option<f64>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct WireUsage {
    input_tokens: u64,
    output_tokens: u64,
}

impl DecisionRequest {
    /// The body as it is sent.
    pub fn body(&self) -> Value {
        let questions: Vec<Value> = self
            .questions
            .iter()
            .map(|question| {
                json!({"type": "predicate", "name": question.name, "instructions": question.instructions})
            })
            .collect();
        let mut body = json!({"model": self.model, "input": self.input, "questions": questions});
        if self.keep_nothing {
            body["providerOptions"] = json!({"gateway": {"zeroDataRetention": true}});
        }
        body
    }

    /// Takes the answers out, each to its question. Anything that doesn't fit is an error: a
    /// probability that belongs to another question is worse than none.
    pub fn read(&self, answer: Value) -> Result<Decided, String> {
        let wire: Wire = serde_json::from_value(answer).map_err(|error| error.to_string())?;
        if wire.answers.len() != self.questions.len() {
            return Err(format!("{} answers to {} questions", wire.answers.len(), self.questions.len()));
        }
        let answers = self.questions.iter().zip(wire.answers).map(|(question, answer)| {
            if answer.name.as_ref().is_some_and(|name| *name != question.name) {
                return Err("the answers are in another order than the questions".to_owned());
            }
            match answer.probability {
                Some(yes) if !(0.0..=1.0).contains(&yes) => Err(format!("{yes} is no probability")),
                yes => Ok(Answer { name: question.name.clone(), yes }),
            }
        });
        let answers = answers.collect::<Result<Vec<_>, _>>()?;
        let usage =
            Usage { input: wire.usage.input_tokens, output: wire.usage.output_tokens, ..Usage::default() };
        let gateway = &wire.provider_metadata["gateway"];
        // With a key of one's own the gateway's `cost` is zero, and the price is the other one.
        let usd = ["marketCost", "cost"].iter().find_map(|name| match &gateway[*name] {
            Value::String(text) => text.parse::<f64>().ok(),
            value => value.as_f64(),
        });
        let cost = usd.filter(|usd| usd.is_finite() && *usd >= 0.0).map(|usd| Cost { usd, reported: true });
        Ok(Decided { answers, usage, cost })
    }
}

impl Client {
    /// Asks a decision model. Like every call of this client it is sent once; who asked decides
    /// whether to ask again.
    pub async fn decide(&self, request: &DecisionRequest, patience: Duration) -> Result<Decided, ModelError> {
        let provider = self.endpoint().title().to_owned();
        let Some(url) = self.endpoint().decisions_url() else {
            let message = format!("{provider} has no decision models.");
            return Err(ModelError::BadRequest { message });
        };
        if let Some(message) = self.retention_problem(&request.model) {
            return Err(ModelError::BadRequest { message });
        }
        let keep_nothing = request.keep_nothing || self.wants_zero_retention();
        let body = DecisionRequest { keep_nothing, ..request.clone() }.body();
        let answer = tokio::time::timeout(patience, self.post_json(&url, &request.model, &body));
        let answer = answer.await.map_err(|_| ModelError::Unavailable {
            message: format!("{} did not answer in {} ms.", request.model, patience.as_millis()),
            retry_after: None,
            status: None,
        })??;
        let mut decided = request.read(answer).map_err(|why| ModelError::Unavailable {
            message: format!("{} gave an answer that can't be read: {why}.", request.model),
            retry_after: None,
            status: None,
        })?;
        if decided.cost.is_none() {
            decided.cost =
                self.model(&request.model).prices.as_ref().map(|prices| prices.cost(&decided.usage));
        }
        Ok(decided)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> DecisionRequest {
        let question = |name: &str| Question { name: name.into(), instructions: format!("Is it {name}?") };
        DecisionRequest {
            model: "acme/yes".into(),
            input: "a text".into(),
            questions: vec![question("red"), question("round")],
            keep_nothing: true,
        }
    }

    #[test]
    fn answers_belong_to_their_questions() {
        let answer = json!({
            "answers": [
                {"type": "predicate", "name": "red", "probability": 0.25},
                {"type": "refusal", "name": "round"},
            ],
            "usage": {"input_tokens": 96, "output_tokens": 0},
            "provider_metadata": {"gateway": {"cost": "0", "marketCost": "0.0000096"}},
        });
        let decided = request().read(answer).unwrap();
        assert_eq!(decided.answers[0], Answer { name: "red".into(), yes: Some(0.25) });
        assert_eq!(decided.answers[1].yes, None);
        assert_eq!(decided.cost, Some(Cost { usd: 0.0000096, reported: true }));
        assert_eq!(decided.usage.input, 96);
    }

    #[test]
    fn answers_that_do_not_fit_are_none_at_all() {
        let named = |first: &str, second: &str, yes: f64| json!({"answers": [{"name": first, "probability": yes}, {"name": second, "probability": 0.1}]});
        assert!(request().read(named("red", "round", 0.1)).is_ok());
        for wrong in [
            named("round", "red", 0.1),
            named("red", "round", 1.5),
            json!({"answers": [{"name": "red", "probability": 0.1}]}),
            json!({"error": "no"}),
            json!([]),
        ] {
            assert!(request().read(wrong.clone()).is_err(), "{wrong}");
        }
    }

    #[test]
    fn providers_that_keep_nothing_are_asked_for() {
        let body = request().body();
        assert_eq!(body["providerOptions"]["gateway"]["zeroDataRetention"], true);
        assert_eq!(body["questions"][1]["type"], "predicate");
        let body = DecisionRequest { keep_nothing: false, ..request() }.body();
        assert!(body.get("providerOptions").is_none(), "a server that doesn't know it may refuse it");
    }
}
